//! `tcp_json` adapters: the game sends JSON messages on a TCP connection that
//! Candela makes to it, such as Rocket League's Stats API (port 49123). The
//! messages follow each other on the stream, with or without whitespace or NUL
//! bytes between them; each one is a document for the rules, and a record of its
//! own, as the lines of a log file are (see `rules.rs`).
//!
//! The adapter runs while connected. Without an `in_match` pointer it is in a
//! match while messages arrive (within `stale_ms`): Rocket League only sends
//! during a match. A lost connection is made again every few seconds.

use crate::core::{AdapterCore, MAX_LINE_BYTES};
use candela_core::{EventDesc, GameSource, GameStatus, GameUpdate, SignalDesc, SourceDiagnostics};
use serde_json::Value;
use std::io::{ErrorKind, Read};
use std::net::{SocketAddr, TcpStream};
use std::time::{Duration, Instant};

/// Poll interval while connected.
const ACTIVE_INTERVAL: Duration = Duration::from_millis(50);
/// Wait before connecting again.
const RETRY: Duration = Duration::from_secs(2);
/// Longest wait for a connection: a game on this PC accepts at once (Windows
/// retries a refused connection for about two seconds instead of failing).
const CONNECT_TIMEOUT: Duration = Duration::from_millis(500);
/// Most bytes read per poll, so a flood cannot stall the poll thread.
const MAX_READ_PER_POLL: usize = 8 << 20;

/// Reads a game's JSON messages from a TCP connection.
pub(crate) struct TcpSource {
    core: AdapterCore,
    addr: SocketAddr,
    stream: Option<TcpStream>,
    next_connect: Instant,
    /// Received bytes that aren't a whole message yet.
    pending: Vec<u8>,
    chunk: Box<[u8]>,
    /// Bytes that weren't JSON were skipped on this connection (logged once).
    skipped: bool,
}

impl TcpSource {
    pub(crate) fn new(core: AdapterCore, addr: SocketAddr) -> Self {
        Self {
            core,
            addr,
            stream: None,
            next_connect: Instant::now(),
            pending: Vec::new(),
            chunk: vec![0; 64 << 10].into_boxed_slice(),
            skipped: false,
        }
    }

    fn connect(&mut self, now: Instant) {
        let result = TcpStream::connect_timeout(&self.addr, CONNECT_TIMEOUT).and_then(|s| {
            s.set_nonblocking(true)?;
            Ok(s)
        });
        match result {
            Ok(stream) => {
                self.stream = Some(stream);
                self.pending.clear();
                self.skipped = false;
                self.core.diag.clear_error();
                self.core.diag.log(format!("connected to tcp://{}", self.addr));
            }
            Err(e) => {
                self.next_connect = now + RETRY;
                match e.kind() {
                    // Expected whenever the game isn't running: no log line.
                    ErrorKind::ConnectionRefused | ErrorKind::TimedOut | ErrorKind::WouldBlock => {
                        self.core.diag.quiet_error(format!(
                            "tcp://{}: connection refused (the game is not running, or its data output is off)",
                            self.addr
                        ));
                    }
                    _ => self.core.diag.error(format!("cannot connect to tcp://{}: {e}", self.addr)),
                }
            }
        }
    }

    fn disconnect(&mut self, why: &str, now: Instant) {
        if self.stream.take().is_some() {
            self.core.diag.log(format!("tcp://{}: {why}", self.addr));
        }
        self.pending.clear();
        self.next_connect = now + RETRY;
    }

    /// Reads what has arrived and handles every whole message.
    fn read(&mut self, now: Instant) {
        let mut total = 0;
        while total < MAX_READ_PER_POLL {
            let Some(stream) = self.stream.as_mut() else { return };
            match stream.read(&mut self.chunk) {
                Ok(0) => return self.disconnect("the game closed the connection", now),
                Ok(n) => {
                    total += n;
                    self.pending.extend_from_slice(&self.chunk[..n]);
                    self.messages(now);
                    if self.pending.len() > MAX_LINE_BYTES {
                        self.core.diag.error(format!(
                            "a message longer than {} KiB was dropped; connecting again",
                            MAX_LINE_BYTES >> 10
                        ));
                        return self.disconnect("message too long", now);
                    }
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => return,
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) => return self.disconnect(&format!("connection lost: {e}"), now),
            }
        }
    }

    /// Takes every whole message off the front of `pending`.
    fn messages(&mut self, now: Instant) {
        let mut docs = Vec::new();
        // Where the bytes not handled yet start.
        let mut start = 0;
        while start < self.pending.len() {
            let mut stream = serde_json::Deserializer::from_slice(&self.pending[start..]).into_iter::<Value>();
            let mut used = 0;
            let mut bad = false;
            loop {
                match stream.next() {
                    Some(Ok(v)) => {
                        used = stream.byte_offset();
                        docs.push(v);
                    }
                    // The rest of the message is still on its way.
                    Some(Err(e)) if e.is_eof() => break,
                    Some(Err(_)) => {
                        bad = true;
                        break;
                    }
                    None => {
                        used = stream.byte_offset();
                        break;
                    }
                }
            }
            start += used;
            if !bad {
                break;
            }
            // Skip to the next message: NUL bytes between messages quietly,
            // other bytes with a note.
            let rest = &self.pending[start..];
            let next = rest.iter().skip(1).position(|b| matches!(b, b'{' | b'[')).map_or(rest.len(), |i| i + 1);
            let noise = rest[..next].iter().any(|b| *b != 0 && !b.is_ascii_whitespace());
            if noise && !self.skipped {
                self.skipped = true;
                let text = String::from_utf8_lossy(&rest[..next.min(80)]).into_owned();
                self.core.diag.log(format!("skipped bytes that aren't JSON: {}", crate::json::truncate(&text, 80)));
            }
            start += next;
        }
        self.pending.drain(..start);
        for doc in docs {
            if doc.is_object() || doc.is_array() {
                self.core.document(&doc, now);
            }
        }
    }
}

impl GameSource for TcpSource {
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
        if last.running { ACTIVE_INTERVAL } else { RETRY }
    }

    fn poll(&mut self) -> GameUpdate {
        let now = Instant::now();
        if !self.core.process_ok() {
            self.disconnect("the game stopped", now);
            let process = self.core.process().unwrap_or_default().to_string();
            self.core.diag.quiet_error(format!("waiting for {process} to run"));
            return self.core.update(false);
        }
        if self.stream.is_none() && now >= self.next_connect {
            self.connect(now);
        }
        if self.stream.is_some() {
            self.read(now);
        }
        let connected = self.stream.is_some();
        let mut update = self.core.update(connected);
        if connected && !self.core.engine.has_in_match() {
            update.status.in_match = self.core.fresh(Instant::now());
        }
        update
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
    use std::io::Write;
    use std::net::TcpListener;

    /// A source for `extra` that connects to a listener of the test's.
    fn source(extra: Value) -> (TcpSource, TcpListener) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let mut def = extra;
        def["connect"] = json!(addr.to_string());
        (TcpSource::new(core("tcp_json", def), addr), listener)
    }

    /// Polls until `f` accepts the update.
    fn poll_until(s: &mut TcpSource, f: impl Fn(&GameUpdate) -> bool) -> GameUpdate {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let u = s.poll();
            if f(&u) {
                return u;
            }
            assert!(Instant::now() < deadline, "timed out; last update {u:?}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn messages_on_the_stream_are_records() {
        let (mut s, listener) = source(json!({
            "decode": "/Data",
            "signals": [{ "name": "time_left", "path": "/Data/Game/TimeSeconds" }],
            "events": [{ "name": "goal", "path": "/Event", "on": "match", "pattern": "^GoalScored$" }]
        }));
        let u = s.poll();
        assert!(u.status.running && !u.status.in_match, "connected, nothing sent yet");
        let (mut game, _) = listener.accept().unwrap();
        // One message cut in two, then two goals in a row with no space between.
        let update = br#"{"Event":"UpdateState","Data":"{\"Game\":{\"TimeSeconds\":299}}"}"#;
        game.write_all(&update[..20]).unwrap();
        game.flush().unwrap();
        std::thread::sleep(Duration::from_millis(20));
        s.poll();
        game.write_all(&update[20..]).unwrap();
        game.write_all(br#"{"Event":"GoalScored","Data":"{}"}{"Event":"GoalScored","Data":"{}"}"#).unwrap();
        let u = poll_until(&mut s, |u| !u.events.is_empty());
        assert!(u.status.in_match);
        assert_eq!(u.signals, vec![("t.time_left".to_string(), 299.0)]);
        let goals = u.events.iter().filter(|e| e.name == "t.goal").count();
        assert_eq!(goals, 2, "two goals in a row are two goals");
    }

    #[test]
    fn bytes_between_messages_are_skipped() {
        let (mut s, listener) = source(json!({ "signals": [{ "name": "n", "path": "/n" }] }));
        s.poll();
        let (mut game, _) = listener.accept().unwrap();
        game.write_all(b"{\"n\": 1}\0\0\n{\"n\": 2}\0oops{\"n\": 3}").unwrap();
        poll_until(&mut s, |u| u.signals == vec![("t.n".to_string(), 3.0)]);
        let log = s.diagnostics().log;
        assert_eq!(log.iter().filter(|l| l.contains("skipped bytes")).count(), 1, "{log:?}");
        assert!(log.iter().any(|l| l.contains("oops")));
    }

    #[test]
    fn in_match_while_messages_arrive_and_reconnects() {
        let (mut s, listener) = source(json!({ "stale_ms": 100, "signals": [{ "name": "n", "path": "/n" }] }));
        s.poll();
        let (mut game, _) = listener.accept().unwrap();
        game.write_all(br#"{"n": 1}"#).unwrap();
        poll_until(&mut s, |u| u.status.in_match);
        std::thread::sleep(Duration::from_millis(150));
        let u = s.poll();
        assert!(u.status.running && !u.status.in_match, "connected, but the match is over");
        // The game goes away: not running; the next attempt connects again.
        drop(game);
        poll_until(&mut s, |u| !u.status.running);
        assert!(s.diagnostics().log.iter().any(|l| l.contains("closed the connection")));
        s.next_connect = Instant::now();
        assert!(s.poll().status.running);
        assert!(listener.accept().is_ok());
    }

    #[test]
    fn a_closed_port_is_tried_again_later() {
        let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let addr: SocketAddr = format!("127.0.0.1:{port}").parse().unwrap();
        let mut s = TcpSource::new(core("tcp_json", json!({ "connect": port })), addr);
        assert!(!s.poll().status.running);
        let d = s.diagnostics();
        assert!(d.last_error.unwrap().contains("connection refused"));
        assert!(d.log.is_empty(), "refused connections aren't logged");
        assert!(s.next_connect > Instant::now());
        assert_eq!(s.poll_interval(&GameStatus::default()), RETRY);
    }

    #[test]
    fn too_long_a_message_drops_the_connection() {
        let (mut s, listener) = source(json!({}));
        s.poll();
        let (mut game, _) = listener.accept().unwrap();
        let mut long = b"{\"x\": \"".to_vec();
        long.resize(MAX_LINE_BYTES + 10, b'a');
        let writer = std::thread::spawn(move || {
            let _ = game.write_all(&long);
        });
        poll_until(&mut s, |u| !u.status.running);
        assert!(s.diagnostics().last_error.unwrap().contains("was dropped"));
        writer.join().unwrap();
    }
}
