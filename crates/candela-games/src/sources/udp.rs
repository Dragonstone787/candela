//! `udp_json` and `udp_binary` adapters: datagrams on a local UDP port, as JSON
//! documents (and line-protocol lines), or as binary records decoded with a
//! field layout (`udp_binary`, such as Forza's "Data Out").
//!
//! A binary datagram becomes the document `{"<field>": value, ...}` (each value
//! times its `scale`), which goes through the rules like any other: each field is
//! a signal, and event rules, `in_match` and `detail` point at the fields
//! (`/is_race_on`). Datagrams of another `length`, or without the `magic` bytes,
//! are ignored; the adapter's status says so when nothing else arrives. With
//! `packets`, each datagram is decoded by the first kind it matches (see
//! `binary.rs`).

use crate::binary::Packet;
use crate::core::{AdapterCore, MAX_LINE_BYTES};
use candela_core::{EventDesc, GameSource, GameStatus, GameUpdate, SignalDesc, SourceDiagnostics};
use serde_json::Value;
use std::io::ErrorKind;
use std::net::{SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

/// Poll interval while data arrives.
const ACTIVE_INTERVAL: Duration = Duration::from_millis(50);
/// Poll interval while nothing arrives.
const IDLE_INTERVAL: Duration = Duration::from_millis(250);
/// Wait before trying to bind again after a failure (the previous instance may
/// still hold the port during a reload).
const REBIND_DELAY: Duration = Duration::from_secs(1);
/// Most datagrams read per poll, so a flood cannot stall the poll thread.
const MAX_DATAGRAMS_PER_POLL: usize = 1024;
/// With a `process`, the port is let go this long after the game ended, so wheel
/// software and dashboards get it for other games meanwhile.
const RELEASE_AFTER: Duration = Duration::from_secs(60);

/// How datagrams are read.
pub(crate) enum Format {
    /// JSON documents or line-protocol lines (`udp_json`).
    Json,
    /// Binary records (`udp_binary`): the kinds of datagram read.
    Binary { packets: Vec<Packet> },
}

/// Listens for datagrams on a non-blocking socket.
pub(crate) struct UdpSource {
    core: AdapterCore,
    bind: SocketAddr,
    format: Format,
    socket: Option<UdpSocket>,
    next_bind: Instant,
    buf: Vec<u8>,
    /// Why the last binary datagram was ignored, and when.
    ignored: Option<(String, Instant)>,
    /// Since when the game's process hasn't run while the port is held.
    gone_since: Option<Instant>,
}

impl UdpSource {
    pub(crate) fn new(core: AdapterCore, bind: SocketAddr, format: Format) -> Self {
        Self {
            core,
            bind,
            format,
            socket: None,
            next_bind: Instant::now(),
            buf: vec![0; 65_536],
            ignored: None,
            gone_since: None,
        }
    }

    /// The address the socket is bound to (for tests binding port 0).
    #[cfg(test)]
    pub(crate) fn local_addr(&self) -> Option<SocketAddr> {
        self.socket.as_ref().and_then(|s| s.local_addr().ok())
    }

    fn try_bind(&mut self, now: Instant) {
        let result = UdpSocket::bind(self.bind).and_then(|s| {
            s.set_nonblocking(true)?;
            Ok(s)
        });
        match result {
            Ok(socket) => {
                self.socket = Some(socket);
                self.core.diag.clear_error();
                self.core.diag.log(format!("listening on udp://{}", self.bind));
                if !self.bind.ip().is_loopback() {
                    self.core.diag.log(
                        "this address takes datagrams from other computers too; use 127.0.0.1 to \
                         listen on this PC only",
                    );
                }
            }
            // Only one program gets a port's datagrams.
            Err(e) if e.kind() == ErrorKind::AddrInUse => {
                self.core.diag.error(format!(
                    "another program listens on udp://{}: only one of the two gets the game's data, and it has to pass it on to the other (retrying)",
                    self.bind
                ));
                self.next_bind = now + REBIND_DELAY;
            }
            Err(e) => {
                self.core
                    .diag
                    .error(format!("cannot listen on udp://{}: {e} (retrying)", self.bind));
                self.next_bind = now + REBIND_DELAY;
            }
        }
    }

    /// One datagram, as the format says.
    fn datagram(&mut self, len: usize, now: Instant) {
        match &self.format {
            Format::Json => self.json(len, now),
            Format::Binary { .. } => self.binary(len, now),
        }
    }

    /// A binary record: checked against `length` and `magic`, then decoded.
    fn binary(&mut self, len: usize, now: Instant) {
        let Format::Binary { packets } = &self.format else {
            return;
        };
        let data = &self.buf[..len];
        let why = if let [one @ Packet { name: None, .. }] = packets.as_slice() {
            let (lengths, magic) = (&one.lengths, &one.magic);
            if !lengths.is_empty() && !lengths.contains(&len) {
                let want: Vec<String> = lengths.iter().map(usize::to_string).collect();
                Some(format!(
                    "a {len}-byte datagram was ignored: `length` is {} bytes",
                    want.join(" or ")
                ))
            } else if magic.iter().any(|m| !m.matches(data)) {
                Some(format!("a {len}-byte datagram was ignored: it doesn't have the `magic` bytes"))
            } else {
                None
            }
        } else if !packets.iter().any(|p| p.matches(data)) {
            Some(format!("a {len}-byte datagram was ignored: it is none of the `packets`"))
        } else {
            None
        };
        if let Some(why) = why {
            if self.ignored.as_ref().is_none_or(|(w, _)| *w != why) {
                self.core.diag.log(&why);
            }
            self.ignored = Some((why, now));
            return;
        }
        // The first kind it is; none when its array index points nowhere.
        if let Some(doc) = packets.iter().find(|p| p.matches(data)).and_then(|p| p.decode(data)) {
            self.core.document(&Value::Object(doc), now);
        }
    }

    /// A JSON document (possibly spread over several lines), or several
    /// documents or protocol lines separated by newlines.
    fn json(&mut self, len: usize, now: Instant) {
        let bytes = &self.buf[..len.min(MAX_LINE_BYTES)];
        let text = String::from_utf8_lossy(bytes).into_owned();
        match serde_json::from_str::<Value>(text.trim()) {
            Ok(Value::Object(map)) => self.core.object(map, now),
            Ok(doc @ Value::Array(_)) => self.core.document(&doc, now),
            _ => {
                for line in text.lines() {
                    self.core.line(line, now);
                }
            }
        }
    }
}

impl GameSource for UdpSource {
    fn id(&self) -> &str {
        &self.core.id
    }

    fn display_name(&self) -> &str {
        &self.core.name
    }

    fn signals(&self) -> Vec<SignalDesc> {
        self.core.signal_descs()
    }

    fn events(&self) -> Vec<EventDesc> {
        self.core.event_descs()
    }

    fn poll_interval(&self, last: &GameStatus) -> Duration {
        if last.running {
            ACTIVE_INTERVAL
        } else {
            IDLE_INTERVAL
        }
    }

    fn poll(&mut self) -> GameUpdate {
        let now = Instant::now();
        // With a `process`, the port is taken only while it runs, and let go a minute
        // after it ended.
        let active = self.core.process_ok();
        if active {
            self.gone_since = None;
        } else if self.socket.is_some() {
            let since = *self.gone_since.get_or_insert(now);
            if now.saturating_duration_since(since) >= RELEASE_AFTER {
                self.socket = None;
                self.gone_since = None;
                self.core.diag.log(format!("let go of udp://{} until the game runs again", self.bind));
            }
        }
        if self.socket.is_none() && active && now >= self.next_bind {
            self.try_bind(now);
        }
        for _ in 0..MAX_DATAGRAMS_PER_POLL {
            let Some(socket) = &self.socket else { break };
            match socket.recv_from(&mut self.buf) {
                Ok((len, _from)) => {
                    if active {
                        self.datagram(len, now);
                    }
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                // Windows reports ICMP "port unreachable" for earlier sends here.
                Err(e) if e.kind() == ErrorKind::ConnectionReset => continue,
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) => {
                    self.core.diag.error(format!("receiving on udp://{}: {e}", self.bind));
                    break;
                }
            }
        }
        if !active {
            let process = self.core.process().unwrap_or_default().to_string();
            self.core
                .diag
                .quiet_error(format!("waiting for {process} to run, then listening on udp://{}", self.bind));
            return self.core.update(false);
        }
        let running = self.core.fresh(now);
        if running {
            self.core.diag.clear_error();
        } else if self.socket.is_some() {
            let stale = self.core.stale;
            let ignoring = self
                .ignored
                .as_ref()
                .filter(|(_, at)| now.saturating_duration_since(*at) <= stale)
                .map(|(why, _)| why.clone());
            self.core.diag.quiet_error(match ignoring {
                Some(why) => format!("datagrams arrive on udp://{}, but {why}", self.bind),
                None => format!(
                    "no datagrams on udp://{} within {} s",
                    self.bind,
                    stale.as_secs_f32()
                ),
            });
        }
        self.core.update(running)
    }

    fn diagnostics(&self) -> SourceDiagnostics {
        self.core.diag.snapshot()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::tests::core;
    use serde_json::json;
    use std::sync::Arc;

    fn source(extra: Value, bind: SocketAddr) -> UdpSource {
        UdpSource::new(core("udp_json", extra), bind, Format::Json)
    }

    fn any_port() -> SocketAddr {
        "127.0.0.1:0".parse().unwrap()
    }

    /// Polls until `f` accepts the update (datagrams may take a moment).
    fn poll_until(s: &mut UdpSource, f: impl Fn(&GameUpdate) -> bool) -> GameUpdate {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let u = s.poll();
            if f(&u) {
                return u;
            }
            assert!(Instant::now() < deadline, "timed out; last update {u:?}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn datagrams_carry_documents_and_protocol_lines() {
        let mut s = source(
            json!({ "signals": [{ "name": "ias", "path": "/ias" }],
                    "events": [{ "name": "gear", "path": "/gear", "on": "change" }] }),
            any_port(),
        );
        assert!(!s.poll().status.running);
        let addr = s.local_addr().expect("bound on the first poll");
        let tx = UdpSocket::bind("127.0.0.1:0").unwrap();
        tx.send_to(br#"{"ias": 100, "gear": 1}"#, addr).unwrap();
        let u = poll_until(&mut s, |u| u.status.running);
        assert_eq!(u.signals, vec![("t.ias".to_string(), 100.0)]);
        // Several lines in one datagram, a pretty-printed document, protocol lines.
        tx.send_to(b"{\"ias\": 110, \"gear\": 0}\n{\"signal\": \"rpm\", \"value\": 900}\nhello", addr).unwrap();
        tx.send_to(b"{\n  \"ias\": 120\n}", addr).unwrap();
        let u = poll_until(&mut s, |u| u.signals.iter().any(|(n, v)| n == "t.ias" && *v == 120.0));
        assert!(u.signals.contains(&("t.rpm".to_string(), 900.0)));
        assert!(s.diagnostics().log.iter().any(|l| l == "hello"));
        assert_eq!(s.poll_interval(&u.status), ACTIVE_INTERVAL);
    }

    #[test]
    fn a_taken_port_is_retried() {
        // Another test may grab the freed port in between; then try a new one.
        for _ in 0..5 {
            let holder = UdpSocket::bind("127.0.0.1:0").unwrap();
            let addr = holder.local_addr().unwrap();
            let mut s = source(json!({}), addr);
            assert!(!s.poll().status.running);
            assert!(s.local_addr().is_none());
            assert!(s.diagnostics().last_error.unwrap().contains("another program listens"));
            let before = s.next_bind;
            assert!(before > Instant::now(), "the next attempt waits");
            drop(holder);
            // Skip the rebind delay.
            s.next_bind = Instant::now();
            s.poll();
            if s.local_addr() == Some(addr) {
                assert!(s.diagnostics().log.iter().any(|l| l.contains("listening")));
                return;
            }
        }
        panic!("could not bind a freed port in five attempts");
    }

    #[test]
    fn the_port_is_held_only_while_the_game_runs_and_a_minute_after() {
        let processes = crate::process::ProcessWatcher::pretend();
        let core = crate::core::tests::core_with("udp_json", json!({ "process": "f1_25.exe" }), Arc::clone(&processes));
        let mut s = UdpSource::new(core, any_port(), Format::Json);
        s.poll();
        assert!(s.local_addr().is_none(), "not taken while the game doesn't run");
        assert_eq!(s.diagnostics().last_error.as_deref(), Some("waiting for f1_25.exe to run, then listening on udp://127.0.0.1:0"));
        processes.pretend_running(&["f1_25.exe"]);
        s.poll();
        assert!(s.local_addr().is_some(), "taken as soon as it runs");
        processes.pretend_running(&[]);
        s.poll();
        assert!(s.local_addr().is_some(), "kept for a minute after it ended");
        s.gone_since = Instant::now().checked_sub(RELEASE_AFTER);
        s.poll();
        assert!(s.local_addr().is_none(), "then let go");
        assert!(s.diagnostics().log.iter().any(|l| l.starts_with("let go of udp://")));
    }

    #[test]
    fn a_port_another_program_has_is_named_with_what_it_means() {
        let holder = UdpSocket::bind("127.0.0.1:0").unwrap();
        let addr = holder.local_addr().unwrap();
        let mut s = source(json!({}), addr);
        s.poll();
        let why = s.diagnostics().last_error.unwrap();
        assert_eq!(why, format!("another program listens on udp://{addr}: only one of the two gets the game's data, and it has to pass it on to the other (retrying)"));
    }

    #[test]
    fn stale_data_means_not_running() {
        let mut s = source(json!({ "stale_ms": 100 }), any_port());
        s.poll();
        let addr = s.local_addr().unwrap();
        let tx = UdpSocket::bind("127.0.0.1:0").unwrap();
        tx.send_to(br#"{"status": {"in_match": true}}"#, addr).unwrap();
        poll_until(&mut s, |u| u.status.running && u.status.in_match);
        std::thread::sleep(Duration::from_millis(150));
        assert!(!s.poll().status.running);
    }
}
