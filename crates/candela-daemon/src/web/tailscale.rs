//! The service on this PC's Tailscale address: a second listener beside the main
//! one, while the setting `tailscale` is on. Devices in the user's own Tailscale
//! network then reach Candela, also away from home, without `bind` opening it to
//! the home network.
//!
//! - It serves the same router, behind the same checks, and takes its places for
//!   connections from the same [`Places`] as the main listener. Its connections are
//!   other computers' (they need the pairing code, the routes for this PC alone
//!   refuse them), but this PC's own to its own address (`ConnAddrs::as_seen`).
//! - It listens on exactly the addresses `crate::tailscale` finds, never on a
//!   wildcard, with the port the main listener really has.
//! - One task owns it ([`run`]). It looks every [`LOOK_EVERY`] while the setting is
//!   on (an address that came, went or changed), and at once when asked
//!   ([`Tailscale::apply`]); with the setting off it sleeps until asked. An address
//!   that is gone, or the setting turned off, ends its connections too.
//! - A failure here (nothing found, a port taken) is shown and logged, and never
//!   touches the main listener.

use super::listener::{Capped, Gate, Places};
use crate::state::{AppState, lock};
use crate::tailscale::Found;
use axum::Router;
use serde_json::{Value, json};
use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{Notify, watch};
use tokio::task::JoinHandle;

/// How often the addresses are looked at while the setting is on.
#[cfg(not(test))]
const LOOK_EVERY: Duration = Duration::from_secs(5);
#[cfg(test)]
const LOOK_EVERY: Duration = Duration::from_millis(100);
/// How long one look may take; longer counts as finding nothing.
const LOOK_TIMEOUT: Duration = Duration::from_secs(2);
/// How long a changed setting waits for the listener to follow it.
const APPLY_TIMEOUT: Duration = Duration::from_secs(3);

/// What finds Tailscale on this PC.
type Look = Arc<dyn Fn() -> Found + Send + Sync>;

/// What the listener's task last did.
#[derive(Clone, Default)]
struct Round {
    /// The [`Tailscale::apply`] calls it knew of.
    asked: u64,
    found: Found,
    /// Where it listens, IPv4 first.
    open: Vec<SocketAddr>,
    /// Where the main listener already answers at the Tailscale address.
    covered: Option<SocketAddr>,
    /// Why it listens nowhere, when it should.
    error: Option<String>,
}

/// The second listener as the rest of the service sees it.
pub(crate) struct Tailscale {
    look: Mutex<Look>,
    running: AtomicBool,
    asked: AtomicU64,
    ask: Notify,
    round: watch::Sender<Round>,
    /// Tests: the address connections to the second listener seem to come from
    /// (they really come from loopback, which is this PC).
    #[cfg(test)]
    pub(crate) pretend_peer: Mutex<Option<IpAddr>>,
}

impl Default for Tailscale {
    fn default() -> Self {
        // Tests find nothing unless they say what: they never listen on a real one.
        #[cfg(not(test))]
        let look: Look = Arc::new(crate::tailscale::find);
        #[cfg(test)]
        let look: Look = Arc::new(Found::default);
        Self {
            look: Mutex::new(look),
            running: AtomicBool::new(false),
            asked: AtomicU64::new(0),
            ask: Notify::new(),
            round: watch::Sender::new(Round::default()),
            #[cfg(test)]
            pretend_peer: Mutex::new(None),
        }
    }
}

impl Tailscale {
    /// Has the listener follow the setting and the addresses now, and waits until it
    /// has (at most [`APPLY_TIMEOUT`]).
    pub(crate) async fn apply(&self) {
        if !self.running.load(Ordering::SeqCst) {
            return;
        }
        let mine = self.asked.fetch_add(1, Ordering::SeqCst) + 1;
        let mut round = self.round.subscribe();
        self.ask.notify_one();
        let _ = tokio::time::timeout(APPLY_TIMEOUT, round.wait_for(|r| r.asked >= mine)).await;
    }

    /// Looks for Tailscale (off the async threads: it asks the system).
    async fn find(&self) -> Found {
        let look = Arc::clone(&lock(&self.look));
        match tokio::time::timeout(LOOK_TIMEOUT, tokio::task::spawn_blocking(move || look())).await {
            Ok(Ok(found)) => found,
            // Took too long, or panicked (logged by the hook): as if not there.
            _ => Found::default(),
        }
    }

    /// Tests: finds `found` from now on.
    #[cfg(test)]
    pub(crate) fn pretend(&self, found: Found) {
        self.pretend_with(move || found.clone());
    }

    #[cfg(test)]
    pub(crate) fn pretend_with(&self, look: impl Fn() -> Found + Send + Sync + 'static) {
        *lock(&self.look) = Arc::new(look);
    }
}

/// Tailscale's part of `GET /api/pairing` (see docs/develop/api/settings.md), as it is now, and
/// whether other devices reach Candela through it.
pub(super) async fn view(s: &AppState) -> (Value, bool) {
    let on = lock(&s.config).tailscale;
    let ts = &s.tailscale;
    let round = if on && ts.running.load(Ordering::SeqCst) {
        ts.apply().await;
        ts.round.borrow().clone()
    } else {
        Round { found: ts.find().await, ..Default::default() }
    };
    let connected = !round.found.addresses.is_empty();
    let at = round.covered.or_else(|| round.open.first().copied()).filter(|_| on);
    let state = match at {
        _ if !on => "off",
        _ if !connected => "not_connected",
        Some(_) if round.covered.is_some() => "covered",
        Some(_) => "listening",
        None => "failed",
    };
    let view = json!({
        "installed": round.found.installed,
        "on": on,
        "connected": connected,
        "state": state,
        "address": at.map(|a| a.ip().to_string()),
        "bind": at.map(|a| a.to_string()),
        "error": round.error.filter(|_| state == "failed"),
    });
    (view, at.is_some())
}

/// Whether a listener at `main` already answers at `ip`.
fn covers(main: SocketAddr, ip: IpAddr) -> bool {
    match main.ip() {
        IpAddr::V4(any) if any.is_unspecified() => ip.is_ipv4(),
        // Windows keeps an IPv6 socket to IPv6; Linux lets it take IPv4 too.
        IpAddr::V6(any) if any.is_unspecified() => ip.is_ipv6() || !cfg!(windows),
        own => own.to_canonical() == ip,
    }
}

/// Where to listen for `found`, beside a listener at `main`: `Err` with the address
/// when the main one answers there already.
fn targets(main: SocketAddr, found: &Found) -> Result<Vec<SocketAddr>, SocketAddr> {
    let at = |ip: &IpAddr| SocketAddr::new(*ip, main.port());
    match found.addresses.first() {
        Some(first) if covers(main, *first) => Err(at(first)),
        _ => Ok(found.addresses.iter().filter(|ip| !covers(main, **ip)).map(at).collect()),
    }
}

/// One address listened on: its connections end with its gate.
struct Open {
    at: SocketAddr,
    gate: Gate,
    task: JoinHandle<std::io::Result<()>>,
}

impl Open {
    /// Ends its connections and frees the address, both before this returns.
    async fn close(self) {
        drop(self.gate);
        self.task.abort();
        let _ = self.task.await;
    }
}

/// Marks the task as running while it does.
struct Running<'a>(&'a Tailscale);

impl Drop for Running<'_> {
    fn drop(&mut self) {
        self.0.running.store(false, Ordering::SeqCst);
        self.0.round.send_replace(Round::default());
    }
}

/// Runs the second listener until `stopping` says so: then its open connections get
/// `grace` to finish, like the main one's. `main` is where that one listens.
pub(super) async fn run(
    s: Arc<AppState>,
    app: Router,
    main: SocketAddr,
    places: Places,
    mut stopping: watch::Receiver<bool>,
    grace: Duration,
) {
    let ts = &s.tailscale;
    ts.running.store(true, Ordering::SeqCst);
    let _running = Running(ts);
    let mut open: Vec<Open> = Vec::new();
    let mut said = None;
    loop {
        let asked = ts.asked.load(Ordering::SeqCst);
        let mut round = Round { asked, ..Default::default() };
        if lock(&s.config).tailscale {
            round.found = tokio::select! {
                biased;
                () = stopped(&mut stopping) => break,
                // Turned off meanwhile, perhaps: that doesn't wait for the look.
                () = ts.ask.notified() => continue,
                found = ts.find() => found,
            };
        }
        // Asked again: it may have been turned off while the system was asked.
        let on = lock(&s.config).tailscale;
        let wanted = match targets(main, &round.found) {
            Ok(wanted) if on => wanted,
            Err(at) if on => {
                round.covered = Some(at);
                Vec::new()
            }
            _ => Vec::new(),
        };
        for o in std::mem::take(&mut open) {
            if wanted.contains(&o.at) && !o.task.is_finished() {
                open.push(o);
            } else {
                tracing::info!("Tailscale: no longer listening on {}", o.at);
                o.close().await;
            }
        }
        for at in &wanted {
            if open.iter().any(|o| o.at == *at) {
                continue;
            }
            match listen(&s, &app, *at, &places, &stopping, grace) {
                Ok(o) => {
                    tracing::info!("Tailscale: also listening on {at}");
                    open.push(o);
                }
                Err(e) => {
                    round.error.get_or_insert_with(|| why(&e, main.port()));
                }
            }
        }
        open.sort_by_key(|o| o.at.is_ipv6());
        if round.error != said {
            if let Some(e) = &round.error {
                tracing::warn!("Tailscale: {e}");
            }
            said.clone_from(&round.error);
        }
        round.open = open.iter().map(|o| o.at).collect();
        ts.round.send_replace(round);
        tokio::select! {
            biased;
            // Also when the main listener ended by itself.
            () = stopped(&mut stopping) => break,
            () = ts.ask.notified() => {}
            () = tokio::time::sleep(LOOK_EVERY), if on => {}
        }
    }
    // Each stops taking connections now and ends within the grace.
    for Open { gate, task, .. } in open {
        let _ = task.await;
        drop(gate);
    }
}

/// Resolves once the service stops (its sender gone counts too).
async fn stopped(stopping: &mut watch::Receiver<bool>) {
    let _ = stopping.wait_for(|stop| *stop).await;
}

/// Listens on `at` and serves `app` there.
fn listen(
    s: &AppState,
    app: &Router,
    at: SocketAddr,
    places: &Places,
    stopping: &watch::Receiver<bool>,
    grace: Duration,
) -> std::io::Result<Open> {
    let listener = std::net::TcpListener::bind(at)?;
    listener.set_nonblocking(true)?;
    let listener = tokio::net::TcpListener::from_std(listener)?;
    let gate = Gate::new();
    let capped = Capped::gated(listener, places.clone(), &gate);
    #[cfg(test)]
    let capped = capped.pretending(*lock(&s.tailscale.pretend_peer));
    #[cfg(not(test))]
    let _ = s;
    let (mut stopping, closed) = (stopping.clone(), gate.closed());
    let stop = async move {
        tokio::select! {
            () = stopped(&mut stopping) => {}
            () = closed => {}
        }
    };
    let task = tokio::spawn(super::serve_on(capped, app.clone(), stop, grace));
    Ok(Open { at, gate, task })
}

/// Why it can't listen, for the page: without the address, which is private.
fn why(e: &std::io::Error, port: u16) -> String {
    if crate::instance::taken(e) {
        format!("another program already uses port {port} on this PC's Tailscale address")
    } else {
        format!("cannot listen on this PC's Tailscale address: {e}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_main_listener_may_be_there_already() {
        let addr = |s: &str| s.parse::<SocketAddr>().unwrap();
        let found = Found { installed: true, addresses: vec!["100.101.102.103".parse().unwrap(), "fd7a:115c:a1e0::5".parse().unwrap()] };
        let v4 = addr("100.101.102.103:7735");
        let v6 = addr("[fd7a:115c:a1e0::5]:7735");
        // This PC only, or a home network address: both, with the main one's port.
        assert_eq!(targets(addr("127.0.0.1:7735"), &found), Ok(vec![v4, v6]));
        assert_eq!(targets(addr("192.168.1.20:7735"), &found), Ok(vec![v4, v6]));
        // Every address, or that very one: nothing more.
        assert_eq!(targets(addr("0.0.0.0:7735"), &found), Err(v4));
        assert_eq!(targets(v4, &found), Err(v4));
        let any = targets(addr("[::]:7735"), &found);
        assert_eq!(any, if cfg!(windows) { Ok(vec![v4]) } else { Err(v4) });
        assert_eq!(targets(v6, &found), Ok(vec![v4]));
        assert_eq!(targets(addr("127.0.0.1:7735"), &Found::default()), Ok(vec![]));
        assert_eq!(targets(addr("0.0.0.0:7735"), &Found::default()), Ok(vec![]));
    }
}
