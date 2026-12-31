//! Helpers shared by the integration tests: temporary folders, a tiny HTTP
//! server, fixtures and a game context.

#![allow(dead_code)]

use candela_core::{GameSource, GameUpdate};
use candela_games::{GameContext, ProcessWatcher, PushRegistry};
use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// A fixture file's text (`tests/fixtures/<path>`).
pub fn fixture(path: &str) -> String {
    let full = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(path);
    std::fs::read_to_string(&full).unwrap_or_else(|e| panic!("{}: {e}", full.display()))
}

/// A fixture file parsed as JSON.
pub fn fixture_json(path: &str) -> serde_json::Value {
    serde_json::from_str(&fixture(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
}

/// A fresh folder in the system's temporary directory, removed on drop.
pub struct TempDir(pub PathBuf);

impl TempDir {
    pub fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "candela-games-it-{name}-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }

    pub fn write(&self, file: &str, text: &str) {
        std::fs::write(self.0.join(file), text).unwrap();
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A game context for adapters in `dir`.
pub fn context(dir: &Path) -> GameContext {
    GameContext {
        adapters_dir: dir.to_path_buf(),
        processes: ProcessWatcher::spawn(Duration::from_secs(2)),
        push: PushRegistry::new(),
        steam_roots: Vec::new,
    }
}

/// Polls `src` until `done` accepts an update, collecting every event on the way.
/// Returns the accepting update and all events (including its own).
pub fn poll_until(
    src: &mut Box<dyn GameSource>,
    what: &str,
    done: impl Fn(&GameUpdate) -> bool,
) -> (GameUpdate, Vec<candela_core::Event>) {
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut events = Vec::new();
    loop {
        let u = src.poll();
        events.extend(u.events.iter().cloned());
        if done(&u) {
            return (u, events);
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {what}; last update {u:?}; diagnostics {:?}",
            src.diagnostics()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Names of events.
pub fn names(events: &[candela_core::Event]) -> Vec<String> {
    events.iter().map(|e| e.name.clone()).collect()
}

/// A signal's value in an update.
pub fn value(u: &GameUpdate, name: &str) -> Option<f32> {
    u.signals.iter().find(|(n, _)| n == name).map(|(_, v)| *v)
}

/// A tiny HTTP/1.1 server: answers every request with the handler's status and
/// body for the request target (path and query), closing each connection. For a
/// 3xx status the body is the `Location`.
pub struct HttpServer {
    pub addr: SocketAddr,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl HttpServer {
    pub fn start(
        addr: &str,
        handler: impl Fn(&str) -> (u16, String) + Send + Sync + 'static,
    ) -> std::io::Result<Self> {
        let listener = TcpListener::bind(addr)?;
        listener.set_nonblocking(true)?;
        let addr = listener.local_addr()?;
        let stop = Arc::new(AtomicBool::new(false));
        let stop2 = Arc::clone(&stop);
        let thread = std::thread::spawn(move || {
            while !stop2.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, _)) => serve(stream, &handler),
                    Err(_) => std::thread::sleep(Duration::from_millis(2)),
                }
            }
        });
        Ok(Self {
            addr,
            stop,
            thread: Some(thread),
        })
    }

    pub fn url(&self) -> String {
        format!("http://{}", self.addr)
    }
}

impl Drop for HttpServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn serve(stream: TcpStream, handler: &impl Fn(&str) -> (u16, String)) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let Ok(clone) = stream.try_clone() else { return };
    let mut reader = BufReader::new(clone);
    let mut request_line = String::new();
    if reader.read_line(&mut request_line).is_err() {
        return;
    }
    loop {
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) if line == "\r\n" => break,
            Ok(_) => {}
        }
    }
    let target = request_line.split_whitespace().nth(1).unwrap_or("/").to_string();
    let (status, body) = handler(&target);
    let mut s = stream;
    // A redirect's body is where it goes.
    let location = if (300..400).contains(&status) { format!("Location: {body}\r\n") } else { String::new() };
    let _ = write!(
        s,
        "HTTP/1.1 {status} X\r\n{location}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = s.flush();
}
