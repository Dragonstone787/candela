//! `pipboy` adapters: Fallout 4 as it talks to its companion app on a phone (see
//! [`crate::pipboy`] for its messages). Candela connects as the app would and only
//! listens; it never sends one of the app's commands.
//!
//! The adapter runs while connected. The document is a state: the player's values
//! under `/PlayerInfo`, `/Status` and `/Stats`. It is made again with everything that
//! arrived since the last poll, so a hit and the healing after it within 50 ms are one
//! step.

use crate::core::AdapterCore;
use crate::pipboy::{self, Database, KEEP_ALIVE, Message};
use candela_core::{EventDesc, GameSource, GameStatus, GameUpdate, SignalDesc, SourceDiagnostics};
use std::io::{ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::{Duration, Instant};

/// Poll interval while connected.
const ACTIVE_INTERVAL: Duration = Duration::from_millis(50);
/// Wait before connecting again.
const RETRY: Duration = Duration::from_secs(2);
/// Longest wait for a connection (see `tcp.rs`).
const CONNECT_TIMEOUT: Duration = Duration::from_millis(500);
/// How often the game hears that the app is still there.
const KEEP_ALIVE_EVERY: Duration = Duration::from_secs(1);
/// The game says something every second; after this long without, it is gone.
const SILENT: Duration = Duration::from_secs(10);
/// Most bytes read per poll, so a flood cannot stall the poll thread.
const MAX_READ_PER_POLL: usize = 8 << 20;

/// A connection to the game.
struct Link {
    stream: TcpStream,
    /// Received bytes that aren't a whole message yet.
    pending: Vec<u8>,
    data: Database,
    heard: Instant,
    said: Instant,
}

/// Reads what Fallout 4 tells its companion app.
pub(crate) struct PipboySource {
    core: AdapterCore,
    addr: SocketAddr,
    link: Option<Link>,
    next_connect: Instant,
    chunk: Box<[u8]>,
}

impl PipboySource {
    pub(crate) fn new(core: AdapterCore, addr: SocketAddr) -> Self {
        Self { core, addr, link: None, next_connect: Instant::now(), chunk: vec![0; 64 << 10].into_boxed_slice() }
    }

    fn connect(&mut self, now: Instant) {
        let result = TcpStream::connect_timeout(&self.addr, CONNECT_TIMEOUT).and_then(|s| {
            s.set_nonblocking(true)?;
            Ok(s)
        });
        match result {
            Ok(stream) => {
                self.link = Some(Link { stream, pending: Vec::new(), data: Database::default(), heard: now, said: now });
                self.core.diag.clear_error();
                self.core.diag.log(format!("connected to tcp://{}", self.addr));
            }
            Err(e) => {
                self.next_connect = now + RETRY;
                match e.kind() {
                    // Expected whenever the game isn't running: no log line.
                    ErrorKind::ConnectionRefused | ErrorKind::TimedOut | ErrorKind::WouldBlock => {
                        self.core.diag.quiet_error(format!(
                            "tcp://{}: connection refused (the game is not running, or Pip-Boy App Enabled is off in its settings)",
                            self.addr
                        ));
                    }
                    _ => self.core.diag.error(format!("cannot connect to tcp://{}: {e}", self.addr)),
                }
            }
        }
    }

    fn disconnect(&mut self, why: &str, now: Instant) {
        if self.link.take().is_some() {
            self.core.diag.error(why.to_string());
        }
        self.next_connect = now + RETRY;
    }

    /// Reads what has arrived; the end of the connection as an error.
    fn read(&mut self, now: Instant) -> Result<(), String> {
        let Some(link) = self.link.as_mut() else { return Ok(()) };
        let mut total = 0;
        let mut end = None;
        while total < MAX_READ_PER_POLL {
            match link.stream.read(&mut self.chunk) {
                Ok(0) => {
                    end = Some("the game closed the connection".to_string());
                    break;
                }
                Ok(n) => {
                    total += n;
                    link.heard = now;
                    link.pending.extend_from_slice(&self.chunk[..n]);
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) => {
                    end = Some(format!("connection lost: {e}"));
                    break;
                }
            }
        }
        let mut start = 0;
        let mut changed = false;
        while let Some((message, len)) = pipboy::message(&link.pending[start..])? {
            match message {
                Message::Data(data) => {
                    link.data.update(data)?;
                    changed = true;
                }
                Message::Refused => return Err("the game already talks to another Pip-Boy app: close that one".into()),
                Message::KeepAlive | Message::Accepted | Message::Other => {}
            }
            start += len;
        }
        link.pending.drain(..start);
        if changed {
            self.core.document(&link.data.document(), now);
        }
        if let Some(why) = end {
            return Err(why);
        }
        if now.duration_since(link.heard) > SILENT {
            return Err("the game doesn't answer any more".into());
        }
        if now.duration_since(link.said) >= KEEP_ALIVE_EVERY {
            link.said = now;
            // Five bytes, once a second: a full buffer means the game stands still,
            // which `SILENT` finds out.
            if let Err(e) = link.stream.write_all(&KEEP_ALIVE)
                && e.kind() != ErrorKind::WouldBlock
            {
                return Err(format!("connection lost: {e}"));
            }
        }
        Ok(())
    }
}

impl GameSource for PipboySource {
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
            self.link = None;
            let process = self.core.process().unwrap_or_default().to_string();
            self.core.diag.quiet_error(format!("waiting for {process} to run"));
            return self.core.update(false);
        }
        if self.link.is_none() && now >= self.next_connect {
            self.connect(now);
        }
        if let Err(why) = self.read(now) {
            self.disconnect(&why, now);
        }
        self.core.update(self.link.is_some())
    }

    fn diagnostics(&self) -> SourceDiagnostics {
        self.core.diag.snapshot()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::tests::core;
    use crate::pipboy::made;
    use serde_json::json;
    use std::net::TcpListener;

    fn source(addr: SocketAddr) -> PipboySource {
        let def = json!({
            "signals": [ { "name": "hp", "path": "/PlayerInfo/CurrHP" } ],
            "events": [ { "name": "died", "path": "/Status/IsPlayerDead", "on": "match", "pattern": "true" } ] });
        PipboySource::new(core("pipboy", def), addr)
    }

    fn polled(s: &mut PipboySource, until: impl Fn(&GameUpdate) -> bool) -> GameUpdate {
        for _ in 0..200 {
            let u = s.poll();
            if until(&u) {
                return u;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("nothing in time: {:?}", s.diagnostics());
    }

    #[test]
    fn the_games_values_arrive_and_its_end_shows() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut s = source(listener.local_addr().unwrap());
        s.poll();
        let (mut game, _) = listener.accept().unwrap();
        let mut data = Vec::new();
        made::entries(&json!({ "PlayerInfo": { "CurrHP": 85.0 }, "Status": { "IsPlayerDead": false } }), 0, &mut 0, &mut data);
        game.write_all(&made::message(1, b"{\"lang\": \"en\"}")).unwrap();
        // In two pieces, the second one later.
        let message = made::message(3, &data);
        game.write_all(&message[..20]).unwrap();
        assert!(s.poll().signals.is_empty());
        game.write_all(&message[20..]).unwrap();
        let u = polled(&mut s, |u| !u.signals.is_empty());
        assert!(u.status.running);
        assert!(u.signals.contains(&("t.hp".to_string(), 85.0)), "{u:?}");
        // The app says it's there.
        s.link.as_mut().unwrap().said -= KEEP_ALIVE_EVERY;
        s.poll();
        let mut said = [1; 5];
        game.read_exact(&mut said).unwrap();
        assert_eq!(said, KEEP_ALIVE);
        // Everything has a number; the player's death is the last one made.
        let mut dead = made::message(3, &[&[0u8][..], &4u32.to_le_bytes(), &[1]].concat());
        assert_eq!(s.link.as_ref().unwrap().data.document()["Status"]["IsPlayerDead"], false);
        dead.extend(made::message(0, b""));
        game.write_all(&dead).unwrap();
        let u = polled(&mut s, |u| !u.events.is_empty());
        assert_eq!(u.events[0].name, "t.died");
        drop(game);
        let u = polled(&mut s, |u| !u.status.running);
        assert!(u.events.is_empty());
        assert!(s.diagnostics().last_error.unwrap().contains("closed the connection"));
    }

    #[test]
    fn a_game_that_talks_to_another_app_says_so() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut s = source(listener.local_addr().unwrap());
        s.poll();
        let (mut game, _) = listener.accept().unwrap();
        game.write_all(&made::message(2, b"")).unwrap();
        polled(&mut s, |u| !u.status.running);
        assert!(s.diagnostics().last_error.unwrap().contains("another Pip-Boy app"));
        // Something else on the port is let go too.
        s.next_connect = Instant::now();
        s.poll();
        let (mut game, _) = listener.accept().unwrap();
        game.write_all(b"HTTP/1.1 400 Bad Request").unwrap();
        polled(&mut s, |u| !u.status.running);
        assert!(s.diagnostics().last_error.unwrap().contains("isn't Fallout 4's"));
    }

    #[test]
    fn silence_is_the_end() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut s = source(listener.local_addr().unwrap());
        s.poll();
        let _game = listener.accept().unwrap();
        assert!(s.poll().status.running);
        s.link.as_mut().unwrap().heard -= SILENT + Duration::from_secs(1);
        assert!(!s.poll().status.running);
        assert!(s.diagnostics().last_error.unwrap().contains("doesn't answer"));
    }
}
