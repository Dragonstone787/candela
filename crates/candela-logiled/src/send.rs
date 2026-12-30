//! Sending messages to the service: UDP datagrams from one socket per process to
//! 127.0.0.1:[`wire::PORT`], fire and forget. The socket is non-blocking and send
//! errors are ignored, so a game never waits for the service or notices it's gone.
//! `candela-lightfx` includes this file too; each library names itself in
//! `crate::LIBRARY`.

use std::net::{Ipv4Addr, SocketAddrV4, UdpSocket};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use crate::LIBRARY;
use crate::wire::{self, Message};

/// How often Hello is repeated while the game sets lighting, so a service started
/// (or restarted) after the game learns which app is talking.
const HELLO_EVERY: Duration = Duration::from_secs(3);
/// How long to wait before trying again when the socket couldn't be created.
const RETRY_SOCKET: Duration = Duration::from_secs(1);

pub(crate) struct Sender {
    socket: Option<UdpSocket>,
    socket_failed: Option<Instant>,
    last_hello: Option<Instant>,
    /// The name the game gave, at most `wire::MAX_NAME` bytes.
    title: String,
    /// The message being sent.
    buf: Vec<u8>,
}

impl Sender {
    pub(crate) const fn new() -> Self {
        Sender { socket: None, socket_failed: None, last_hello: None, title: String::new(), buf: Vec::new() }
    }

    /// Says hello with this title.
    pub(crate) fn init(&mut self, title: &str, now: Instant) {
        self.title.clear();
        self.title.push_str(wire::clip(title, wire::MAX_NAME));
        self.hello(now);
    }

    pub(crate) fn bye(&mut self) {
        self.send(&Message::Bye);
        self.last_hello = None;
    }

    /// Repeats Hello every [`HELLO_EVERY`]. True when it did: the service may be a new
    /// one, so it should hear the whole lighting again.
    pub(crate) fn hello_if_due(&mut self, now: Instant) -> bool {
        let due = self.last_hello.is_none_or(|t| now.saturating_duration_since(t) >= HELLO_EVERY);
        if due {
            self.hello(now);
        }
        due
    }

    fn hello(&mut self, now: Instant) {
        let title = std::mem::take(&mut self.title);
        self.send(&Message::Hello { title: &title, exe: exe_name() });
        self.title = title;
        self.last_hello = Some(now);
    }

    /// Sends a message, creating the socket on first use.
    pub(crate) fn send(&mut self, msg: &Message<'_>) {
        wire::encode(LIBRARY, std::process::id(), msg, &mut self.buf);
        if self.socket.is_none() && self.socket_failed.is_none_or(|t| t.elapsed() >= RETRY_SOCKET) {
            match open_socket() {
                Ok(socket) => self.socket = Some(socket),
                Err(_) => self.socket_failed = Some(Instant::now()),
            }
        }
        if let Some(socket) = &self.socket {
            // Nobody listening, a full buffer: the message is lost, the game goes on.
            let _ = socket.send_to(&self.buf, SocketAddrV4::new(Ipv4Addr::LOCALHOST, port()));
        }
    }
}

fn open_socket() -> std::io::Result<UdpSocket> {
    let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))?;
    socket.set_nonblocking(true)?;
    Ok(socket)
}

/// The program's file name (`game.exe`).
fn exe_name() -> &'static str {
    static NAME: OnceLock<String> = OnceLock::new();
    NAME.get_or_init(|| {
        let path = std::env::current_exe().unwrap_or_default();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        wire::clip(&name, wire::MAX_NAME).to_owned()
    })
}

#[cfg(not(test))]
fn port() -> u16 {
    wire::PORT
}

// Each test sends to its own socket.
#[cfg(test)]
thread_local! {
    static TEST_PORT: std::cell::Cell<u16> = const { std::cell::Cell::new(9) };
}

/// Where this thread's messages go in tests (by default the discard port, never a
/// running service).
#[cfg(test)]
pub(crate) fn set_test_port(port: u16) {
    TEST_PORT.with(|p| p.set(port));
}

#[cfg(test)]
fn port() -> u16 {
    TEST_PORT.with(|p| p.get())
}
