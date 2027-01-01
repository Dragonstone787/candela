//! Games that light the devices through a maker's SDK (see `candela_games::chroma`):
//! the receiver for Candela's game libraries (UDP `127.0.0.1:47235`; one each for
//! Razer's Chroma SDK, Logitech's LED SDK and Alienware's LightFX), Razer's REST API
//! on `localhost:54235` (with a listener per session, as Razer's Synapse has), the pipes
//! on which Corsair's games find iCUE ([`corsair`]), the web servers SteelSeries' and
//! ASUS' games post to ([`steelseries`], [`asus`]), which game's lighting the render
//! loop shows, and installing the libraries into Windows' system folders ([`library`]).

use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path, Request, State};
use axum::http::{Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, put};
use candela_core::{ChromaFrame, LightingSdk};
use candela_games::chroma::{ChromaHub, GameLighting, REST_PORT, full_order, rest, wire};
use candela_games::maker_games::MakerGames;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tokio::sync::watch;

mod asus;
mod corsair;
pub mod library;
mod local;
mod logitech_registry;
pub mod makers;
mod steelseries;

/// Most REST sessions open at once (each has its own listener).
const MAX_SESSIONS: usize = 16;
/// How often the app in front is looked up.
const FOREGROUND_EVERY: Duration = Duration::from_millis(250);
/// The version the REST API reports (`GET /razer/chromasdk`), Razer's at the time.
const SDK_VERSION: &str = "3.36.1";

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// A REST session's listener.
struct Session {
    port: u16,
    stop: watch::Sender<bool>,
}

type Sessions = Arc<Mutex<HashMap<u32, Session>>>;

/// What runs while a source whose games load one of Candela's libraries is on: the
/// receiver, and the task that forgets ended apps.
struct Receiver {
    stop: Arc<AtomicBool>,
    stop_task: watch::Sender<bool>,
    udp: Option<std::thread::JoinHandle<()>>,
}

#[derive(Default)]
struct Inner {
    receiver: Option<Receiver>,
    /// Razer's REST API, while Razer Chroma is on.
    rest: Option<watch::Sender<bool>>,
    rest_error: Option<String>,
    library_error: Option<String>,
    /// When the REST API last stopped: its listeners may still hold the port for a
    /// moment.
    rest_stopped_at: Option<Instant>,
    corsair: corsair::Corsair,
    steelseries: local::Local<steelseries::SteelSeries>,
    asus: local::Local<asus::Asus>,
}

/// The games that light the devices, as the service serves them.
pub struct ChromaService {
    pub hub: Arc<ChromaHub>,
    /// The games that light through a maker's program, as games of their own.
    pub makers: Arc<MakerGames>,
    /// Names of theirs being tried out.
    trials: makers::Trials,
    cfg: Mutex<GameLighting>,
    inner: Mutex<Inner>,
    /// The open REST sessions.
    sessions: Sessions,
    /// The app in front: when it was last looked up, and its process.
    foreground: Mutex<(Option<Instant>, Option<u32>)>,
}

impl ChromaService {
    pub fn new(cfg: &GameLighting) -> Self {
        let hub = ChromaHub::new();
        hub.configure(cfg);
        let makers = Arc::new(MakerGames::new());
        // The stages leave out what the running profile shows its own way.
        hub.take_over(makers.taken());
        Self {
            hub: Arc::new(hub),
            makers,
            trials: makers::Trials::default(),
            cfg: Mutex::new(cfg.clone()),
            inner: Mutex::new(Inner::default()),
            sessions: Sessions::default(),
            foreground: Mutex::new((None, None)),
        }
    }

    /// Takes new settings: starts or stops what they switch on or off, and forgets
    /// the apps of sources that are off now. Call it from within the service's async
    /// runtime (it starts tasks on it).
    pub fn apply(&self, cfg: &GameLighting) {
        *lock(&self.cfg) = cfg.clone();
        let mut inner = lock(&self.inner);
        if cfg.chroma.enabled != inner.rest.is_some() {
            if cfg.chroma.enabled { self.start_rest(&mut inner) } else { self.stop_rest(&mut inner) }
        }
        if cfg.any_library_enabled() != inner.receiver.is_some() {
            if cfg.any_library_enabled() { self.start_receiver(&mut inner) } else { stop_receiver(&mut inner) }
        }
        inner.corsair.set(cfg.corsair.enabled, &self.hub, &self.makers);
        inner.steelseries.set(cfg.steelseries.enabled, || steelseries::SteelSeries::new(&self.hub, &self.makers));
        inner.asus.set(cfg.asus.enabled, || asus::Asus::new(&self.hub, &self.makers));
        self.hub.configure(cfg);
    }

    /// Stops the endpoints (shutting down).
    pub fn shutdown(&self) {
        let mut inner = lock(&self.inner);
        self.stop_rest(&mut inner);
        stop_receiver(&mut inner);
        inner.corsair.stop();
        inner.steelseries.stop();
        inner.asus.stop();
    }

    fn stop_rest(&self, inner: &mut Inner) {
        let Some(stop) = inner.rest.take() else {
            return;
        };
        let _ = stop.send(true);
        for (_, s) in lock(&self.sessions).drain() {
            let _ = s.stop.send(true);
        }
        inner.rest_error = None;
        inner.rest_stopped_at = Some(Instant::now());
        tracing::info!("Razer Chroma REST endpoint stopped");
    }

    fn start_receiver(&self, inner: &mut Inner) {
        let stop = Arc::new(AtomicBool::new(false));
        // The libraries' datagrams.
        let udp = match std::net::UdpSocket::bind((Ipv4Addr::LOCALHOST, wire::PORT)) {
            Ok(socket) => {
                inner.library_error = None;
                let (hub, stop) = (Arc::clone(&self.hub), Arc::clone(&stop));
                std::thread::Builder::new()
                    .name("chroma-udp".into())
                    .spawn(move || receive(socket, &hub, &stop))
                    .map_err(|e| inner.library_error = Some(format!("cannot start the receiver: {e}")))
                    .ok()
            }
            Err(e) => {
                let msg = format!(
                    "cannot listen on 127.0.0.1:{} ({e}); is another copy of Candela running?",
                    wire::PORT
                );
                tracing::warn!("Game libraries' receiver: {msg}");
                inner.library_error = Some(msg);
                None
            }
        };
        // Forgets ended apps and closes their sessions' listeners.
        let (stop_task, mut rx) = watch::channel(false);
        let (hub, sessions) = (Arc::clone(&self.hub), Arc::clone(&self.sessions));
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(1));
            loop {
                tokio::select! {
                    _ = tick.tick() => {}
                    _ = rx.wait_for(|stop| *stop) => break,
                }
                let running = running_pids();
                hub.expire(Instant::now(), |pid| running.as_ref().is_none_or(|r| r.contains(&pid)));
                let open = hub.rest_sessions();
                let mut map = lock(&sessions);
                let gone: Vec<u32> = map.keys().copied().filter(|s| !open.contains(s)).collect();
                for s in gone {
                    if let Some(session) = map.remove(&s) {
                        let _ = session.stop.send(true);
                    }
                }
            }
        });
        if inner.library_error.is_none() {
            tracing::info!("Game libraries' receiver on 127.0.0.1:{}", wire::PORT);
        }
        inner.receiver = Some(Receiver { stop, stop_task, udp });
    }

    /// Razer's REST API. Just after a stop, the old listeners may still be closing:
    /// tries a few times.
    fn start_rest(&self, inner: &mut Inner) {
        let recent = inner.rest_stopped_at.is_some_and(|t| t.elapsed() < Duration::from_secs(3));
        let mut listeners = rest_listeners();
        for _ in 0..if recent { 8 } else { 0 } {
            if listeners.is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(150));
            listeners = rest_listeners();
        }
        let (stop, stop_rx) = watch::channel(false);
        inner.rest_error = match listeners {
            Ok(listeners) => {
                let app = rest_router(Arc::clone(&self.hub), Arc::clone(&self.sessions));
                for l in listeners {
                    let (app, mut rx) = (app.clone(), stop_rx.clone());
                    tokio::spawn(async move {
                        let quit = async move {
                            let _ = rx.wait_for(|stop| *stop).await;
                        };
                        if let Err(e) = axum::serve(l, app).with_graceful_shutdown(quit).await {
                            tracing::warn!("Chroma REST endpoint: {e}");
                        }
                    });
                }
                tracing::info!("Razer Chroma REST endpoint on localhost:{REST_PORT}");
                None
            }
            Err(e) => {
                tracing::warn!("Chroma REST endpoint: {e}");
                Some(e)
            }
        };
        inner.rest = Some(stop);
    }

    /// The process whose window is in front, looked up at most every
    /// [`FOREGROUND_EVERY`].
    fn foreground(&self) -> Option<u32> {
        let mut fg = lock(&self.foreground);
        let now = Instant::now();
        if fg.0.is_none_or(|t| now.duration_since(t) >= FOREGROUND_EVERY) {
            *fg = (Some(now), foreground_pid());
        }
        fg.1
    }

    /// The settings of the games' lighting now.
    pub fn lighting(&self) -> GameLighting {
        lock(&self.cfg).clone()
    }

    /// The lighting to show now, if an app is in charge. Called every frame.
    pub fn current_frame(&self) -> Option<Arc<ChromaFrame>> {
        // Off, only the test pattern can show: no need to look at windows.
        let enabled = lock(&self.cfg).any_enabled();
        let fg = if enabled { self.foreground() } else { None };
        let cfg = lock(&self.cfg);
        self.hub.current(fg, &|name| cfg.is_blocked(name))
    }

    /// `GET /api/chroma`.
    pub fn status(&self) -> Value {
        let fg = self.foreground();
        let cfg = lock(&self.cfg).clone();
        let apps = self.hub.status(fg, &|name| cfg.is_blocked(name), Instant::now());
        let inner = lock(&self.inner);
        let ports: Vec<u16> = lock(&self.sessions).values().map(|s| s.port).collect();
        let stats = self.hub.datagram_stats();
        json!({
            "enabled": cfg.chroma.enabled,
            "blocked": cfg.chroma.blocked,
            "order": full_order(cfg.lighting.order.iter().copied()),
            "rest": {
                "port": REST_PORT,
                "listening": inner.rest.is_some() && inner.rest_error.is_none(),
                "error": inner.rest_error,
                "sessions": ports.len(),
                "session_ports": ports,
            },
            "library": {
                "port": wire::PORT,
                "listening": inner.receiver.is_some() && inner.library_error.is_none(),
                "error": inner.library_error,
                "datagrams": stats.received,
                "invalid": stats.invalid,
                "last_error": stats.last_error,
            },
            // Razer's, as before the other sources; theirs are under `sources`.
            "files": library::status(LightingSdk::Razer),
            "sources": {
                "razer": { "enabled": cfg.chroma.enabled },
                "logitech": {
                    "enabled": cfg.logitech.enabled,
                    "files": library::status(LightingSdk::Logitech),
                    "registry": library::registry(),
                },
                "lightfx": {
                    "enabled": cfg.lightfx.enabled,
                    "files": library::status(LightingSdk::LightFx),
                },
                "corsair": inner.corsair.status(cfg.corsair.enabled),
                "steelseries": inner.steelseries.status(cfg.steelseries.enabled),
                "asus": inner.asus.status(cfg.asus.enabled),
            },
            "active": apps.iter().find(|a| a.active).map(|a| a.name.clone()),
            "apps": apps,
        })
    }
}

fn stop_receiver(inner: &mut Inner) {
    let Some(run) = inner.receiver.take() else {
        return;
    };
    run.stop.store(true, Ordering::Relaxed);
    let _ = run.stop_task.send(true);
    if let Some(t) = run.udp {
        let _ = t.join();
    }
    inner.library_error = None;
    tracing::info!("Game libraries' receiver stopped");
}

/// Room for any UDP datagram, so even one far beyond [`wire::MAX_MESSAGE`] is
/// read whole and then refused, instead of being an error to recover from.
const RECEIVE_BUFFER: usize = 65_536;

/// Whether a receive failed because the datagram didn't fit (Windows reports
/// `WSAEMSGSIZE`, and has dropped the rest of it): just a datagram to refuse.
fn oversized(e: &std::io::Error) -> bool {
    const WSAEMSGSIZE: i32 = 10040;
    cfg!(windows) && e.raw_os_error() == Some(WSAEMSGSIZE)
}

/// Receives the libraries' datagrams until `stop`. Oversized and garbage
/// datagrams are counted and dropped at once: nothing but a socket error makes
/// the receiver wait.
fn receive(socket: std::net::UdpSocket, hub: &ChromaHub, stop: &AtomicBool) {
    let _ = socket.set_read_timeout(Some(Duration::from_millis(300)));
    let mut buf = vec![0u8; RECEIVE_BUFFER];
    let mut logged = 0u32;
    while !stop.load(Ordering::Relaxed) {
        match socket.recv_from(&mut buf) {
            Ok((n, from)) => {
                // Bound to loopback; a datagram from elsewhere would be odd.
                if !from.ip().is_loopback() {
                    continue;
                }
                if let Err(e) = hub.datagram(&buf[..n], Instant::now())
                    && logged < 5
                {
                    logged += 1;
                    tracing::debug!("Game libraries: ignored a datagram: {e}");
                }
            }
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
            // Windows reports an earlier send's "port unreachable" on the next
            // receive; nothing to do about it.
            Err(e) if e.kind() == std::io::ErrorKind::ConnectionReset => {}
            // Counted like any other datagram the library wouldn't send.
            Err(e) if oversized(&e) => {
                let _ = hub.datagram(&buf, Instant::now());
            }
            Err(e) => {
                tracing::warn!("Game libraries' receiver: {e}");
                std::thread::sleep(Duration::from_millis(200));
            }
        }
    }
}

/// Binds Razer's REST port on localhost (IPv4, and IPv6 where there is one). Fails
/// when something already answers there: Razer's own Chroma SDK (Synapse) serves
/// the same API, and Candela doesn't take its place.
fn rest_listeners() -> Result<Vec<tokio::net::TcpListener>, String> {
    let v4 = SocketAddr::from((Ipv4Addr::LOCALHOST, REST_PORT));
    // On Windows a second program may bind a port another one listens on for all
    // addresses, so look first.
    if std::net::TcpStream::connect_timeout(&v4, Duration::from_millis(200)).is_ok() {
        return Err(format!(
            "another program already serves port {REST_PORT} (Razer Synapse's Chroma SDK?); Candela leaves it alone"
        ));
    }
    let mut out = Vec::new();
    for (addr, required) in [(v4, true), (SocketAddr::from((Ipv6Addr::LOCALHOST, REST_PORT)), false)] {
        let bound = std::net::TcpListener::bind(addr)
            .and_then(|l| l.set_nonblocking(true).map(|_| l))
            .and_then(tokio::net::TcpListener::from_std);
        match bound {
            Ok(l) => out.push(l),
            Err(e) if required => {
                return Err(format!("cannot listen on localhost:{REST_PORT} ({e}); is Razer Synapse running?"));
            }
            Err(_) => {}
        }
    }
    Ok(out)
}

#[derive(Clone)]
struct RestState {
    hub: Arc<ChromaHub>,
    sessions: Sessions,
}

#[derive(Clone)]
struct SessionState {
    hub: Arc<ChromaHub>,
    session: u32,
    ticks: Arc<AtomicU64>,
}

fn rest_router(hub: Arc<ChromaHub>, sessions: Sessions) -> Router {
    Router::new()
        .route("/razer/chromasdk", get(sdk_version).post(open_session))
        .layer(axum::extract::DefaultBodyLimit::max(64 * 1024))
        .layer(axum::middleware::from_fn(local_only))
        .with_state(RestState { hub, sessions })
}

fn session_router(state: SessionState) -> Router {
    Router::new()
        .route("/chromasdk", axum::routing::delete(close_session))
        .route("/chromasdk/heartbeat", put(heartbeat))
        .route("/chromasdk/effect", put(set_effects).delete(delete_effects))
        .route("/chromasdk/{device}", put(show_effect).post(store_effect))
        .layer(axum::extract::DefaultBodyLimit::max(256 * 1024))
        .layer(axum::middleware::from_fn(local_only))
        .with_state(state)
}

/// Only programs on this PC: the `Host` must be a loopback name (no DNS
/// rebinding), and requests from web pages (which carry an `Origin`) are refused,
/// so a website can't drive the lighting.
async fn local_only(req: Request, next: Next) -> Response {
    let host_ok = req
        .headers()
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        .is_none_or(loopback_host);
    if !host_ok || req.headers().contains_key(header::ORIGIN) {
        return (StatusCode::FORBIDDEN, axum::Json(json!({ "result": 5 }))).into_response();
    }
    next.run(req).await
}

/// `localhost`, `127.0.0.1` or `[::1]`, with or without a port.
fn loopback_host(host: &str) -> bool {
    let name = if let Some(rest) = host.strip_prefix('[') {
        rest.split(']').next().unwrap_or_default()
    } else {
        host.rsplit_once(':').map_or(host, |(h, p)| if p.bytes().all(|b| b.is_ascii_digit()) { h } else { host })
    };
    name.eq_ignore_ascii_case("localhost") || name == "127.0.0.1" || name == "::1"
}

fn result(code: i64) -> axum::Json<Value> {
    axum::Json(json!({ "result": code }))
}

fn body_json(body: &Bytes) -> Option<Value> {
    if body.iter().all(u8::is_ascii_whitespace) {
        return Some(Value::Null);
    }
    serde_json::from_slice(body).ok()
}

async fn sdk_version() -> axum::Json<Value> {
    axum::Json(json!({ "core": SDK_VERSION, "device": SDK_VERSION, "version": SDK_VERSION }))
}

/// `POST /razer/chromasdk`: a new session with its own listener; the reply's `uri`
/// is where the app sends its effects.
async fn open_session(State(st): State<RestState>, body: Bytes) -> Response {
    let info = body_json(&body).unwrap_or(Value::Null);
    let title = info.get("title").and_then(Value::as_str).unwrap_or_default();
    if lock(&st.sessions).len() >= MAX_SESSIONS {
        return result(rest::RzError::NotValidState.code()).into_response();
    }
    let session = st.hub.rest_open(title, Instant::now());
    let listener = match tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await {
        Ok(l) => l,
        Err(e) => {
            tracing::warn!("Chroma REST: no port for a session: {e}");
            st.hub.rest_close(session);
            return result(-1).into_response();
        }
    };
    let port = listener.local_addr().map(|a| a.port()).unwrap_or_default();
    let v6 = tokio::net::TcpListener::bind((Ipv6Addr::LOCALHOST, port)).await.ok();
    let (stop, quit) = watch::channel(false);
    let quit = Quit(quit);
    let app = session_router(SessionState {
        hub: Arc::clone(&st.hub),
        session,
        ticks: Arc::default(),
    });
    {
        let (app, quit) = (app.clone(), quit.clone());
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).with_graceful_shutdown(quit.wait()).await;
        });
    }
    if let Some(v6) = v6 {
        tokio::spawn(async move {
            let _ = axum::serve(v6, app).with_graceful_shutdown(quit.wait()).await;
        });
    }
    lock(&st.sessions).insert(session, Session { port, stop });
    tracing::info!("Chroma REST: {title:?} opened session {session} on port {port}");
    axum::Json(json!({ "sessionid": session, "uri": format!("http://localhost:{port}/chromasdk") })).into_response()
}

/// A stop signal several listeners can wait for.
#[derive(Clone)]
struct Quit(watch::Receiver<bool>);

impl Quit {
    async fn wait(mut self) {
        let _ = self.0.wait_for(|q| *q).await;
    }
}

/// `DELETE /chromasdk`: the app is done.
async fn close_session(State(st): State<SessionState>) -> axum::Json<Value> {
    st.hub.rest_close(st.session);
    result(0)
}

/// `PUT /chromasdk/heartbeat`.
async fn heartbeat(State(st): State<SessionState>) -> axum::Json<Value> {
    if !st.hub.rest_touch(st.session, Instant::now()) {
        return result(rest::RzError::NotValidState.code());
    }
    let tick = st.ticks.fetch_add(1, Ordering::Relaxed) + 1;
    axum::Json(json!({ "tick": tick }))
}

fn device_of(name: &str) -> Option<wire::Device> {
    wire::Device::from_rest_name(&name.to_ascii_lowercase())
}

async fn effect(st: SessionState, device: String, body: Bytes, store: bool) -> axum::Json<Value> {
    let Some(device) = device_of(&device) else {
        return result(rest::RzError::NotSupported.code());
    };
    let Some(body) = body_json(&body) else {
        return result(rest::RzError::InvalidParameter.code());
    };
    match st.hub.rest_effect(st.session, device, &body, store, Instant::now()) {
        Ok(Some(id)) => axum::Json(json!({ "id": id, "result": 0 })),
        Ok(None) => result(0),
        Err(e) => result(e.code()),
    }
}

/// `PUT /chromasdk/keyboard` (and the other devices): show an effect now.
async fn show_effect(State(st): State<SessionState>, Path(device): Path<String>, body: Bytes) -> axum::Json<Value> {
    effect(st, device, body, false).await
}

/// `POST /chromasdk/keyboard`: store an effect, reply with its id.
async fn store_effect(State(st): State<SessionState>, Path(device): Path<String>, body: Bytes) -> axum::Json<Value> {
    effect(st, device, body, true).await
}

async fn effects(st: SessionState, body: Bytes, method: Method) -> axum::Json<Value> {
    let ids = match body_json(&body).as_ref().map(rest::effect_ids) {
        Some(Ok(ids)) => ids,
        Some(Err(e)) => return result(e.code()),
        None => return result(rest::RzError::InvalidParameter.code()),
    };
    let now = Instant::now();
    let done = if method == Method::DELETE {
        st.hub.rest_delete(st.session, &ids, now)
    } else {
        st.hub.rest_set(st.session, &ids, now)
    };
    result(done.err().map_or(0, rest::RzError::code))
}

/// `PUT /chromasdk/effect` with `{"id"}` or `{"ids"}`: show stored effects.
async fn set_effects(State(st): State<SessionState>, body: Bytes) -> axum::Json<Value> {
    effects(st, body, Method::PUT).await
}

/// `DELETE /chromasdk/effect`: forget stored effects.
async fn delete_effects(State(st): State<SessionState>, body: Bytes) -> axum::Json<Value> {
    effects(st, body, Method::DELETE).await
}

/// The ids of the running processes, to tell which apps that loaded a game
/// library are gone: from the process list (Windows, `candela_osd::processes`;
/// `/proc` on Linux), never by opening an app's process, which is a game's. `None`
/// when the list can't be read: every app then counts as running.
fn running_pids() -> Option<std::collections::HashSet<u32>> {
    #[cfg(windows)]
    {
        candela_osd::processes::list().map(|l| l.into_keys().collect())
    }
    #[cfg(target_os = "linux")]
    {
        let dir = std::fs::read_dir("/proc").ok()?;
        Some(dir.flatten().filter_map(|e| e.file_name().to_str()?.parse().ok()).collect())
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        None
    }
}

/// The process whose window is in front.
#[cfg(windows)]
fn foreground_pid() -> Option<u32> {
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    // SAFETY: parameterless and read-only window queries.
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_invalid() {
            return None;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        (pid != 0).then_some(pid)
    }
}

#[cfg(not(windows))]
fn foreground_pid() -> Option<u32> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosts_must_be_loopback() {
        for ok in ["localhost", "localhost:54235", "127.0.0.1:55001", "[::1]:54235", "LOCALHOST"] {
            assert!(loopback_host(ok), "{ok}");
        }
        for bad in ["evil.example", "evil.example:54235", "192.168.1.5:54235", "127.0.0.1.evil.example", "[::2]:1"] {
            assert!(!loopback_host(bad), "{bad}");
        }
    }

    /// The library's datagrams, through the receive loop on a real socket.
    #[test]
    fn library_datagrams_reach_the_hub() {
        let hub = Arc::new(ChromaHub::new());
        let socket = std::net::UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let addr = socket.local_addr().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let worker = {
            let (hub, stop) = (Arc::clone(&hub), Arc::clone(&stop));
            std::thread::spawn(move || receive(socket, &hub, &stop))
        };
        let sender = std::net::UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let mut buf = Vec::new();
        wire::encode(wire::Library::Razer, 4321, &wire::Message::Hello { title: "UDP Game", exe: "udp.exe" }, &mut buf);
        sender.send_to(&buf, addr).unwrap();
        wire::encode(
            wire::Library::Razer, 4321,
            &wire::Message::Frame { device: wire::Device::Mouse, rows: 1, cols: 1, rgb: &[0, 0, 255] },
            &mut buf,
        );
        sender.send_to(&buf, addr).unwrap();
        sender.send_to(b"garbage", addr).unwrap();
        let deadline = Instant::now() + Duration::from_secs(30);
        while hub.datagram_stats().received < 3 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        stop.store(true, Ordering::Relaxed);
        worker.join().unwrap();
        let f = hub.current(None, &|_| false).expect("the frame arrived");
        assert_eq!(f.app, "UDP Game");
        assert_eq!(f.grid(candela_core::ChromaDevice::Mouse).unwrap().at(7, 3), candela_core::Rgb::new(0, 0, 255));
        assert_eq!(hub.datagram_stats().invalid, 1);
    }

    /// Oversized and garbage datagrams are dropped at once: a flood of them doesn't
    /// hold up the library's real ones.
    #[test]
    fn bad_datagrams_cost_nothing() {
        let hub = Arc::new(ChromaHub::new());
        let socket = std::net::UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let addr = socket.local_addr().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let worker = {
            let (hub, stop) = (Arc::clone(&hub), Arc::clone(&stop));
            std::thread::spawn(move || receive(socket, &hub, &stop))
        };
        let sender = std::net::UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        // A few at a time: what doesn't fit the socket's buffer is lost before the receiver sees it.
        let arrived = |n: u64| {
            let deadline = Instant::now() + Duration::from_secs(30);
            while hub.datagram_stats().received < n && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        let started = Instant::now();
        for i in 0..50 {
            sender.send_to(&vec![0xAB; 4096 + i], addr).unwrap();
            sender.send_to(&[0x55; 12], addr).unwrap();
            arrived(2 * (i as u64 + 1));
        }
        let mut buf = Vec::new();
        wire::encode(wire::Library::Razer, 77, &wire::Message::Hello { title: "After the flood", exe: "game.exe" }, &mut buf);
        sender.send_to(&buf, addr).unwrap();
        arrived(101);
        let took = started.elapsed();
        stop.store(true, Ordering::Relaxed);
        worker.join().unwrap();
        let stats = hub.datagram_stats();
        assert_eq!((stats.received, stats.invalid), (101, 100), "{stats:?}");
        // The receiver's pause after an error (0.2 s) for each oversized one would make 10 s.
        assert!(took < Duration::from_secs(10), "{took:?}");
        assert!(stats.last_error.is_some());
    }

    /// The REST API end to end, on real sockets: a session, effects, heartbeat,
    /// stored effects, and the hub seeing them.
    #[tokio::test]
    async fn rest_sessions_work_over_http() {
        let hub = Arc::new(ChromaHub::new());
        let sessions: Sessions = Arc::default();
        let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let app = rest_router(Arc::clone(&hub), Arc::clone(&sessions));
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let base = format!("http://127.0.0.1:{port}");
        let send = |method: &'static str, url: String, body: Option<Value>| {
            tokio::task::spawn_blocking(move || {
                let agent = ureq::Agent::new_with_defaults();
                let resp = match (method, body) {
                    ("GET", _) => agent.get(&url).call(),
                    ("POST", Some(b)) => agent.post(&url).send_json(b),
                    ("PUT", Some(b)) => agent.put(&url).send_json(b),
                    ("PUT", None) => agent.put(&url).send_empty(),
                    ("DELETE", None) => agent.delete(&url).call(),
                    ("DELETE", Some(b)) => agent.delete(&url).force_send_body().send_json(b),
                    _ => unreachable!(),
                };
                resp.unwrap().body_mut().read_json::<Value>().unwrap()
            })
        };
        let v = send("GET", format!("{base}/razer/chromasdk"), None).await.unwrap();
        assert_eq!(v["version"], SDK_VERSION);
        let opened = send(
            "POST",
            format!("{base}/razer/chromasdk"),
            Some(json!({"title": "REST Game", "device_supported": ["keyboard"], "category": "game"})),
        )
        .await
        .unwrap();
        let uri = opened["uri"].as_str().unwrap().replace("localhost", "127.0.0.1");
        assert!(opened["sessionid"].as_u64().is_some());
        assert_eq!(lock(&sessions).len(), 1);
        let shown = send(
            "PUT",
            format!("{uri}/chromalink"),
            Some(json!({"effect": "CHROMA_STATIC", "param": {"color": 0x00FF00}})),
        )
        .await
        .unwrap();
        assert_eq!(shown["result"], 0);
        let f = hub.current(None, &|_| false).unwrap();
        assert_eq!(f.app, "REST Game");
        assert_eq!(f.ambient(), Some(candela_core::Rgb::new(0, 255, 0)));
        let stored = send(
            "POST",
            format!("{uri}/keyboard"),
            Some(json!({"effect": "CHROMA_STATIC", "param": {"color": 0xFF}})),
        )
        .await
        .unwrap();
        let id = stored["id"].as_str().unwrap().to_string();
        let set = send("PUT", format!("{uri}/effect"), Some(json!({"id": id}))).await.unwrap();
        assert_eq!(set["result"], 0);
        let f = hub.current(None, &|_| false).unwrap();
        assert_eq!(f.grid(candela_core::ChromaDevice::Keyboard).unwrap().at(1, 1), candela_core::Rgb::new(255, 0, 0));
        let beat = send("PUT", format!("{uri}/heartbeat"), None).await.unwrap();
        assert_eq!(beat["tick"], 1);
        let bad = send("PUT", format!("{uri}/toaster"), Some(json!({"effect": "CHROMA_NONE"}))).await.unwrap();
        assert_eq!(bad["result"], 50);
        let gone = send("DELETE", format!("{uri}/effect"), Some(json!({"ids": [id]}))).await.unwrap();
        assert_eq!(gone["result"], 0);
        let closed = send("DELETE", uri.clone(), None).await.unwrap();
        assert_eq!(closed["result"], 0);
        assert!(hub.current(None, &|_| false).is_none());
        // Web pages are refused. No body: the refusal comes before it is read, and
        // Windows may then reset the connection before the answer is read.
        let refused = tokio::task::spawn_blocking(move || {
            ureq::Agent::new_with_defaults()
                .post(&format!("{base}/razer/chromasdk"))
                .header("Origin", "https://evil.example")
                .send_empty()
        })
        .await
        .unwrap();
        assert!(matches!(refused, Err(ureq::Error::StatusCode(403))), "{refused:?}");
    }
}
