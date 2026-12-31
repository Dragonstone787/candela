//! Standing in for a maker's web server on this PC, for games that post to one:
//! SteelSeries' ([`super::steelseries`]) and ASUS' ([`super::asus`]). What the servers
//! answer is in `candela_games`; here is what they share: one address on localhost,
//! programs on this PC only, whose program each request is, and stepping aside while
//! the maker's own software runs.

use super::{local_only, lock};
use axum::Router;
use axum::body::Bytes;
use axum::extract::connect_info::{ConnectInfo, Connected};
use axum::extract::{DefaultBodyLimit, State};
use axum::http::{Method, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use axum::serve::IncomingStream;
use candela_games::chroma::served::{Reply, Sender};
use serde_json::{Value, json};
use std::io;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::sync::watch;
use tokio::task::JoinHandle;

/// Why games can't reach Candela.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Why {
    /// The kind, for programs that show it in their own words: `maker` (the maker's
    /// software runs), `taken` (another program answers in its place), `windows` (this
    /// isn't Windows) or `other`.
    pub reason: &'static str,
    pub text: String,
}

impl Why {
    pub fn new(reason: &'static str, text: impl Into<String>) -> Self {
        Self { reason, text: text.into() }
    }
}

/// A maker's server that Candela stands in for. The functions may wait for files and
/// other programs: none is called on the async runtime's own threads.
pub(super) trait Stand: Send + Sync + 'static {
    /// The maker's name, for the log.
    const NAME: &'static str;
    /// The largest request read, in bytes.
    const MAX_BODY: usize;
    /// Why Candela has to stay away, if it has to. `own` is where it answers now.
    fn away(&self, own: Option<SocketAddr>) -> Option<Why>;
    fn listen(&self) -> Result<std::net::TcpListener, Why>;
    /// Makes sure games find the server at `own`; called again now and then.
    fn announce(&self, own: SocketAddr) -> Result<(), Why>;
    /// Takes that back.
    fn withdraw(&self) {}
    fn answer(&self, method: &str, path: &str, body: &[u8], sender: &Sender) -> Reply;
    /// Forgets games that are gone.
    fn expire(&self);
    /// Forgets every game.
    fn clear(&self);
    /// Games that light the devices.
    fn playing(&self) -> usize;
}

/// How often it is looked whether the maker's software runs, and tried again after a
/// failure.
const CHECK: Duration = Duration::from_secs(10);
/// How often it is looked for games that are gone.
const TICK: Duration = Duration::from_secs(1);

#[derive(Clone, Debug, Default, PartialEq)]
struct Status {
    listening: bool,
    why: Option<Why>,
}

struct Running<S> {
    stand: Arc<S>,
    stop: watch::Sender<bool>,
    task: JoinHandle<()>,
}

/// The switch and the status of one stand-in.
pub(super) struct Local<S> {
    status: Arc<Mutex<Status>>,
    running: Option<Running<S>>,
    /// The one stopped last, which may still be closing: the next waits for it.
    ended: Option<JoinHandle<()>>,
}

impl<S> Default for Local<S> {
    fn default() -> Self {
        Self { status: Arc::default(), running: None, ended: None }
    }
}

impl<S: Stand> Local<S> {
    /// Starts or stops, if that changes anything. Call it from within the service's
    /// async runtime.
    pub(super) fn set(&mut self, on: bool, stand: impl FnOnce() -> S) {
        match (on, self.running.is_some()) {
            (true, false) => self.start(stand(), CHECK),
            (false, true) => self.stop(),
            _ => {}
        }
    }

    fn start(&mut self, stand: S, check: Duration) {
        let (stop, stopped) = watch::channel(false);
        let stand = Arc::new(stand);
        // A status of its own: the one before may still be writing to its.
        self.status = Arc::default();
        let run = run(Arc::clone(&stand), Arc::clone(&self.status), check, self.ended.take(), stopped);
        self.running = Some(Running { stand, stop, task: tokio::spawn(run) });
    }

    pub(super) fn stop(&mut self) {
        if let Some(Running { stand, stop, task }) = self.running.take() {
            let _ = stop.send(true);
            // At once: when Candela ends, the task may not get to it any more.
            stand.withdraw();
            stand.clear();
            self.ended = Some(task);
        }
        self.status = Arc::default();
    }

    /// Its part of `GET /api/chroma`.
    pub(super) fn status(&self, enabled: bool) -> Value {
        let Status { listening, why } = lock(&self.status).clone();
        let clients = self.running.as_ref().map_or(0, |r| r.stand.playing());
        json!({
            "enabled": enabled,
            "listening": listening,
            "error": why.as_ref().map(|w| &w.text),
            "reason": why.as_ref().map(|w| w.reason),
            "clients": clients,
        })
    }
}

/// Calls a function of a stand-in that may wait.
async fn aside<S: Stand, T: Send + 'static>(stand: &Arc<S>, f: impl FnOnce(&S) -> T + Send + 'static) -> Option<T> {
    let stand = Arc::clone(stand);
    tokio::task::spawn_blocking(move || f(&stand)).await.ok()
}

/// Answers games until `stop`, once `before` (the last one) has ended. Steps aside while
/// the maker's software runs, and tries again now and then after a failure.
async fn run<S: Stand>(
    stand: Arc<S>,
    status: Arc<Mutex<Status>>,
    check: Duration,
    before: Option<JoinHandle<()>>,
    mut stop: watch::Receiver<bool>,
) {
    if let Some(before) = before {
        let _ = before.await;
    }
    let mut logged = None;
    loop {
        let why = tokio::select! {
            biased;
            _ = stop.wait_for(|stop| *stop) => break,
            why = serve(&stand, &status, check) => why,
        };
        aside(&stand, |s| {
            s.withdraw();
            s.clear();
        })
        .await;
        if logged.as_ref() != Some(&why) {
            tracing::warn!("Games with {}'s SDK: {}", S::NAME, why.text);
        }
        *lock(&status) = Status { listening: false, why: Some(why.clone()) };
        logged = Some(why);
        tokio::select! {
            _ = stop.wait_for(|stop| *stop) => break,
            _ = tokio::time::sleep(check) => {}
        }
    }
    aside(&stand, |s| {
        s.withdraw();
        s.clear();
    })
    .await;
    tracing::info!("Games with {}'s SDK: stopped", S::NAME);
}

/// Answers games; returns why it can't, or can't any more. The server ends with it.
async fn serve<S: Stand>(stand: &Arc<S>, status: &Mutex<Status>, check: Duration) -> Why {
    let broken = || Why::new("other", "a part of Candela failed");
    let started = aside(stand, |s| match s.away(None) {
        Some(why) => Err(why),
        None => s.listen(),
    });
    let listener = match started.await {
        Some(Ok(listener)) => listener,
        Some(Err(why)) => return why,
        None => return broken(),
    };
    let listener = listener.set_nonblocking(true).and_then(|()| TcpListener::from_std(listener));
    let (listener, own) = match listener.and_then(|l| Ok((l.local_addr()?, l))) {
        Ok((own, listener)) => (listener, own),
        Err(e) => return Why::new("other", format!("cannot listen for games: {e}")),
    };
    // Dropped, it closes the server and every connection.
    let mut server = tokio::task::JoinSet::new();
    let app = router(Arc::clone(stand), own);
    server.spawn(async move { axum::serve(listener, app.into_make_service_with_connect_info::<Peer>()).await });
    let mut checks = tokio::time::interval(check);
    let mut ticks = tokio::time::interval(TICK);
    loop {
        tokio::select! {
            ended = server.join_next() => {
                let e = match ended {
                    Some(Ok(Err(e))) => e.to_string(),
                    _ => "the server ended".into(),
                };
                return Why::new("other", format!("cannot listen for games: {e}"));
            }
            _ = checks.tick() => {
                let checked = aside(stand, move |s| s.away(Some(own)).map_or_else(|| s.announce(own), Err)).await;
                match checked {
                    Some(Ok(())) => {}
                    Some(Err(why)) => return why,
                    None => return broken(),
                }
                let mut status = lock(status);
                if !status.listening {
                    *status = Status { listening: true, why: None };
                    tracing::info!("Games with {}'s SDK: answering on {own}", S::NAME);
                }
            }
            _ = ticks.tick() => {
                if stand.playing() > 0 {
                    aside(stand, S::expire).await;
                }
            }
        }
    }
}

/// The program at the other end of a connection, looked up once.
#[derive(Clone)]
struct Peer {
    address: SocketAddr,
    who: Arc<OnceLock<Sender>>,
}

impl Connected<IncomingStream<'_, TcpListener>> for Peer {
    fn connect_info(stream: IncomingStream<'_, TcpListener>) -> Self {
        Self { address: *stream.remote_addr(), who: Arc::default() }
    }
}

struct Site<S> {
    stand: Arc<S>,
    own: SocketAddr,
}

fn router<S: Stand>(stand: Arc<S>, own: SocketAddr) -> Router {
    Router::new()
        .fallback(answer::<S>)
        .layer(DefaultBodyLimit::max(S::MAX_BODY))
        .layer(axum::middleware::from_fn(local_only))
        .with_state(Arc::new(Site { stand, own }))
}

async fn answer<S: Stand>(
    State(site): State<Arc<Site<S>>>,
    ConnectInfo(peer): ConnectInfo<Peer>,
    method: Method,
    uri: Uri,
    body: Bytes,
) -> Response {
    let reply = tokio::task::spawn_blocking(move || {
        let sender = peer.who.get_or_init(|| who_is(peer.address, site.own));
        site.stand.answer(method.as_str(), uri.path(), &body, sender)
    });
    match reply.await {
        Ok(Reply { status, body }) => {
            let status = StatusCode::from_u16(status).unwrap_or(StatusCode::OK);
            (status, [(header::CONTENT_TYPE, "application/json")], body).into_response()
        }
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

/// The program that has the other end of a connection to `own`, as far as the system
/// tells (Windows does). Asked of the system's lists: the game's process isn't opened.
fn who_is(peer: SocketAddr, own: SocketAddr) -> Sender {
    let pid = pid_of(peer, own);
    let exe = pid.and_then(candela_osd::processes::name_of).unwrap_or_default();
    Sender { pid, exe }
}

#[cfg(not(windows))]
fn pid_of(_peer: SocketAddr, _own: SocketAddr) -> Option<u32> {
    None
}

/// The process of the connection from `peer` to `own`, both IPv4.
#[cfg(windows)]
fn pid_of(peer: SocketAddr, own: SocketAddr) -> Option<u32> {
    use windows_sys::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, NO_ERROR};
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GetExtendedTcpTable, MIB_TCPROW_OWNER_PID, TCP_TABLE_OWNER_PID_CONNECTIONS,
    };
    use windows_sys::Win32::Networking::WinSock::AF_INET;
    let mut size = 0u32;
    let mut table: Vec<u32> = Vec::new();
    // The table may grow between asking for its size and reading it.
    for _ in 0..5 {
        let buffer = if table.is_empty() { std::ptr::null_mut() } else { table.as_mut_ptr().cast() };
        // SAFETY: no buffer with a size of 0, or one of `size` bytes, aligned for the
        // table's numbers.
        let status = unsafe {
            GetExtendedTcpTable(buffer, &mut size, 0, AF_INET.into(), TCP_TABLE_OWNER_PID_CONNECTIONS, 0)
        };
        match status {
            NO_ERROR if !table.is_empty() => {
                const ROW: usize = size_of::<MIB_TCPROW_OWNER_PID>() / 4;
                let count = usize::try_from(table[0]).ok()?;
                // State, own address and port, the other's address and port, process;
                // addresses and ports are in network order.
                let is = |ip: u32, port: u32, a: SocketAddr| {
                    std::net::IpAddr::from(ip.to_ne_bytes()) == a.ip() && u16::from_be(port as u16) == a.port()
                };
                return table[1..]
                    .chunks_exact(ROW)
                    .take(count)
                    .find(|r| is(r[1], r[2], peer) && is(r[3], r[4], own))
                    .map(|r| r[5]);
            }
            NO_ERROR | ERROR_INSUFFICIENT_BUFFER => {
                size = size.saturating_add(4096);
                table = vec![0; (size as usize).div_ceil(4)];
                size = u32::try_from(table.len() * 4).ok()?;
            }
            _ => return None,
        }
    }
    None
}

/// Whether a program of one of these names runs.
pub(super) fn runs(names: &[&str]) -> bool {
    let is = |name: &String| names.iter().any(|n| n.eq_ignore_ascii_case(name));
    candela_osd::processes::list().is_some_and(|l| l.values().any(is))
}

/// Whether a web server answers at an address on this PC.
pub(super) fn answers(address: SocketAddr) -> bool {
    use std::io::{Read, Write};
    const PATIENCE: Duration = Duration::from_millis(500);
    let ask = || -> io::Result<bool> {
        let mut s = std::net::TcpStream::connect_timeout(&address, PATIENCE)?;
        s.set_read_timeout(Some(PATIENCE))?;
        s.set_write_timeout(Some(PATIENCE))?;
        write!(s, "GET /supports_multiple_game_events HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n\r\n")?;
        let mut start = [0; 5];
        s.read_exact(&mut start)?;
        Ok(&start == b"HTTP/")
    };
    address.ip().is_loopback() && ask().unwrap_or(false)
}

#[cfg(test)]
pub(super) mod tests;
