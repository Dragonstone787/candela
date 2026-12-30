//! One connection to Wave Link: the WebSocket and its handshake, requests and
//! their answers, notifications, keep-alive pings, and [`Connection::write`], the
//! only function that writes to Wave Link.
//!
//! The handshake presents the origin the sources say Wave Link requires,
//! `streamdeck://`, and names the client in its `User-Agent` (`Candela/<version>`):
//! the API itself has no field for a client's name (`setPluginInfo` only lists
//! Stream Deck models). Then `getApplicationInfo` must answer as Wave Link 3
//! (`model.rs`, `identify`); otherwise the port belongs to something else and the
//! next one is tried. After the handshake the socket doesn't block: it is read
//! when the service's loop looks, so a timed-out read never leaves it half done.
//! After 20 seconds without a word from Wave Link a ping goes out, and the
//! connection counts as lost when 20 more pass without an answer.
//!
//! Ported from wavelink-ts (<https://github.com/Raphiiko/wavelink-ts>, commit
//! 5fef568416, MIT, see `mod.rs` for the licence): `src/client.ts` (`tryConnect`,
//! `call`, `handleMessage`, `handleResponse`, `handleDisconnect`) and `PROTOCOL.md`
//! ("Connection Details", "Initial Connection"). The ping timing and the check
//! before a connection is accepted (`appID` `EWL`, an interface revision) are from
//! WaveLinkAdapter (<https://github.com/Nekit678/WaveLinkAdapter>, commit
//! 13856f7556, MIT): `src/wavelink_adapter/client.py` (`_connect`).

use super::model::{AppInfo, Identity, identify};
use super::protocol::{Incoming, Refused, Request, RpcError, guard, parse};
use serde_json::Value;
use std::io;
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::time::{Duration, Instant};
use tungstenite::client::IntoClientRequest;
use tungstenite::handshake::HandshakeError;
use tungstenite::http::HeaderValue;
use tungstenite::{Message, WebSocket};

/// The origin the handshake presents, as the sources say Wave Link requires.
pub(crate) const ORIGIN: &str = "streamdeck://";
/// The client's name and version, in the handshake's `User-Agent`.
pub(crate) const AGENT: &str = concat!("Candela/", env!("CARGO_PKG_VERSION"));
/// How often a call looks for its answer.
const CALL_STEP: Duration = Duration::from_millis(5);

/// How long the steps of a connection may take.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Limits {
    /// Connecting, and the WebSocket handshake.
    pub connect: Duration,
    /// An answer to a request.
    pub answer: Duration,
    /// Silence before a ping, and then before the connection counts as lost.
    pub ping: Duration,
}

/// Why no connection came of a port.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum OpenError {
    /// Nothing listens there, or something that isn't Wave Link.
    Absent,
    /// Wave Link, but not a version or an interface Candela knows: why.
    Incompatible(String),
}

/// Why a request got no result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CallError {
    /// The connection is gone: closed, broken, or Wave Link stopped answering.
    Lost(String),
    /// Wave Link answered with an error.
    Rpc(RpcError),
    /// The allow-list stopped the request; nothing was sent.
    Refused(Refused),
}

impl std::fmt::Display for CallError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CallError::Lost(why) => write!(f, "the connection to Wave Link was lost: {why}"),
            CallError::Rpc(e) => write!(f, "Wave Link answered: {e}"),
            CallError::Refused(r) => r.fmt(f),
        }
    }
}

/// A frame for [`Connection::write`].
enum Out {
    /// A request, as JSON text: it goes out only through the allow-list.
    Request(String),
    /// WebSocket's keep-alive ping (no payload).
    Ping,
    /// WebSocket's closing handshake.
    Close,
}

/// One open connection to Wave Link.
pub(crate) struct Connection {
    socket: WebSocket<TcpStream>,
    /// The last request's id; they count up from 1.
    last_id: u64,
    limits: Limits,
    /// When anything last came from Wave Link.
    heard: Instant,
    /// When the ping now waiting for an answer went out.
    pinged: Option<Instant>,
    /// Notifications not yet taken, oldest first.
    notes: Vec<(String, Value)>,
    /// The port it is on.
    pub port: u16,
    /// What Wave Link said about itself.
    pub info: AppInfo,
}

impl Connection {
    /// Connects to Wave Link on this port of 127.0.0.1 and checks that it is Wave
    /// Link 3.
    pub(crate) fn open(port: u16, limits: Limits) -> Result<Connection, OpenError> {
        let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        let stream = TcpStream::connect_timeout(&address, limits.connect).map_err(|_| OpenError::Absent)?;
        let _ = stream.set_nodelay(true);
        // From here on the socket doesn't block, the handshake included.
        stream.set_nonblocking(true).map_err(|_| OpenError::Absent)?;
        let mut request = format!("ws://127.0.0.1:{port}").into_client_request().map_err(|_| OpenError::Absent)?;
        let headers = request.headers_mut();
        headers.insert("Origin", HeaderValue::from_static(ORIGIN));
        headers.insert("User-Agent", HeaderValue::from_static(AGENT));
        let until = Instant::now() + limits.connect;
        let mut attempt = tungstenite::client::client(request, stream);
        let socket = loop {
            match attempt {
                Ok((socket, _)) => break socket,
                Err(HandshakeError::Interrupted(mid)) if Instant::now() < until => {
                    std::thread::sleep(CALL_STEP);
                    attempt = mid.handshake();
                }
                Err(_) => return Err(OpenError::Absent),
            }
        };
        let mut connection = Connection {
            socket,
            last_id: 0,
            limits,
            heard: Instant::now(),
            pinged: None,
            notes: Vec::new(),
            port,
            info: AppInfo::default(),
        };
        let answer = connection.call(&Request::ApplicationInfo).map_err(|_| OpenError::Absent)?;
        match identify(&answer) {
            Identity::WaveLink(info) => {
                connection.info = info;
                Ok(connection)
            }
            Identity::Other => Err(OpenError::Absent),
            Identity::Incompatible(why) => Err(OpenError::Incompatible(why)),
        }
    }

    /// Sends a request and waits for its answer. Notifications that come first are
    /// kept for [`Connection::take_notes`].
    pub(crate) fn call(&mut self, request: &Request) -> Result<Value, CallError> {
        self.last_id += 1;
        let id = self.last_id;
        self.write(Out::Request(request.frame(id)))?;
        let until = Instant::now() + self.limits.answer;
        loop {
            while let Some(message) = self.next()? {
                match message {
                    Incoming::Answer { id: answered, result } if answered == id => return result.map_err(CallError::Rpc),
                    // A late answer to an earlier request.
                    Incoming::Answer { .. } => {}
                    Incoming::Note { method, params } => self.notes.push((method, params)),
                }
            }
            if Instant::now() >= until {
                return Err(CallError::Lost(format!("no answer to {} within {} s", request.method(), self.limits.answer.as_secs_f32())));
            }
            std::thread::sleep(CALL_STEP);
        }
    }

    /// Reads what has come in (without waiting) and keeps the connection alive.
    pub(crate) fn poll(&mut self) -> Result<(), CallError> {
        while let Some(message) = self.next()? {
            if let Incoming::Note { method, params } = message {
                self.notes.push((method, params));
            }
        }
        self.keep_alive()
    }

    /// The notifications that came in since the last call, oldest first.
    pub(crate) fn take_notes(&mut self) -> Vec<(String, Value)> {
        std::mem::take(&mut self.notes)
    }

    /// Closes the connection politely (on the way out).
    pub(crate) fn close(mut self) {
        let _ = self.write(Out::Close);
    }

    /// The next message, if one has come in.
    fn next(&mut self) -> Result<Option<Incoming>, CallError> {
        loop {
            match self.socket.read() {
                Ok(Message::Text(text)) => {
                    self.heard();
                    if let Some(message) = parse(text.as_str()) {
                        return Ok(Some(message));
                    }
                }
                Ok(Message::Close(_)) => return Err(CallError::Lost("Wave Link closed the connection".into())),
                // Binary frames, pings (the library answers them) and pongs.
                Ok(_) => self.heard(),
                Err(tungstenite::Error::Io(e)) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => return Ok(None),
                Err(e) => return Err(CallError::Lost(e.to_string())),
            }
        }
    }

    fn heard(&mut self) {
        self.heard = Instant::now();
        self.pinged = None;
    }

    /// A ping after a silence; the connection is lost when that goes unanswered too.
    fn keep_alive(&mut self) -> Result<(), CallError> {
        let now = Instant::now();
        match self.pinged {
            Some(at) if now.duration_since(at) >= self.limits.ping => Err(CallError::Lost("Wave Link stopped answering".into())),
            Some(_) => Ok(()),
            None if now.duration_since(self.heard) >= self.limits.ping => {
                self.write(Out::Ping)?;
                self.pinged = Some(now);
                Ok(())
            }
            None => Ok(()),
        }
    }

    /// The only function that writes to Wave Link. A request goes out only when the
    /// allow-list ([`guard`]) lets its exact text through; the other frames are
    /// WebSocket's own: the keep-alive ping and the closing handshake. (The library
    /// also answers Wave Link's pings with pongs, and its close with a close.)
    fn write(&mut self, out: Out) -> Result<(), CallError> {
        let sent = match out {
            Out::Request(text) => {
                guard(&text).map_err(CallError::Refused)?;
                self.socket.send(Message::text(text))
            }
            Out::Ping => self.socket.send(Message::Ping(Default::default())),
            Out::Close => self.socket.close(None),
        };
        // The socket doesn't block: what didn't fit yet goes out by `flush`.
        let until = Instant::now() + self.limits.answer;
        let mut result = sent;
        loop {
            match result {
                Ok(()) => return Ok(()),
                Err(tungstenite::Error::Io(e)) if e.kind() == io::ErrorKind::WouldBlock && Instant::now() < until => {
                    std::thread::sleep(CALL_STEP);
                    result = self.socket.flush();
                }
                Err(e) => return Err(CallError::Lost(e.to_string())),
            }
        }
    }
}
