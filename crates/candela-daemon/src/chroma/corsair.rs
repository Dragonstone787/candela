//! Games with Corsair's lighting SDK: the service answers them in iCUE's place, on the
//! pipes their own library opens (`candela_games::corsair` has the conversation).
//!
//! - `server`: taking games in and serving them, over anything that behaves like the
//!   pipes, so the tests run it anywhere;
//! - `win`: Windows' named pipes for it. Elsewhere there is nothing to answer on.

use candela_games::chroma::ChromaHub;
use candela_games::maker_games::MakerGames;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

use super::lock;

/// Why games can't connect, where Windows isn't.
#[cfg(not(windows))]
const ONLY_WINDOWS: &str = "Games with Corsair's SDK reach Candela only on Windows";
/// The start of the text that says iCUE runs (`server::ICUE_RUNS`).
const ICUE_RUNS_STARTS: &str = "Corsair iCUE is running";

/// `sources.corsair.reason`: the kind of an error, for programs that show it in their
/// own words. `icue`: iCUE runs; `windows`: this isn't Windows; `other`.
fn reason(error: &str) -> &'static str {
    if error.starts_with(ICUE_RUNS_STARTS) {
        return "icue";
    }
    #[cfg(not(windows))]
    if error == ONLY_WINDOWS {
        return "windows";
    }
    "other"
}

#[cfg(any(windows, test))]
mod server;
#[cfg(windows)]
mod win;

/// How serving Corsair's games goes.
#[derive(Clone, Debug, Default, PartialEq)]
struct Status {
    /// Games can connect.
    listening: bool,
    /// Why they can't.
    error: Option<String>,
    /// Games connected now.
    clients: usize,
}

#[cfg(any(windows, test))]
struct Running {
    stop: tokio::sync::watch::Sender<bool>,
    task: tokio::task::JoinHandle<()>,
}

/// The switch and the status of answering Corsair's games.
#[derive(Default)]
pub(super) struct Corsair {
    status: Arc<Mutex<Status>>,
    #[cfg(any(windows, test))]
    running: Option<Running>,
    /// The one stopped last, which may still be closing its pipes: the next waits for it.
    #[cfg(any(windows, test))]
    ended: Option<tokio::task::JoinHandle<()>>,
}

impl Corsair {
    /// Starts or stops, if that changes anything. Call it from within the service's
    /// async runtime.
    #[cfg(windows)]
    pub(super) fn set(&mut self, on: bool, hub: &Arc<ChromaHub>, makers: &Arc<MakerGames>) {
        match (on, self.running.is_some()) {
            (true, false) => self.start(win::Pipes, hub, makers, server::Timing::default()),
            (false, true) => self.stop(),
            _ => {}
        }
    }

    #[cfg(not(windows))]
    pub(super) fn set(&mut self, on: bool, _hub: &Arc<ChromaHub>, _makers: &Arc<MakerGames>) {
        let error = on.then(|| ONLY_WINDOWS.to_string());
        lock(&self.status).error = error;
    }

    #[cfg(any(windows, test))]
    fn start<T: server::Transport>(&mut self, transport: T, hub: &Arc<ChromaHub>, makers: &Arc<MakerGames>, timing: server::Timing) {
        let (stop, stopped) = tokio::sync::watch::channel(false);
        // A status of its own: the one before may still be writing to its.
        self.status = Arc::default();
        let server = server::Server::new(transport, Arc::clone(hub), Arc::clone(makers), Arc::clone(&self.status), timing);
        let task = tokio::spawn(Arc::new(server).run(self.ended.take(), stopped));
        self.running = Some(Running { stop, task });
    }

    /// Stops: the pipes close and every game is let go, in a moment.
    pub(super) fn stop(&mut self) {
        #[cfg(any(windows, test))]
        if let Some(Running { stop, task }) = self.running.take() {
            let _ = stop.send(true);
            self.ended = Some(task);
        }
        self.status = Arc::default();
    }

    /// `sources.corsair` of `GET /api/chroma`.
    pub(super) fn status(&self, enabled: bool) -> Value {
        let Status { listening, error, clients } = lock(&self.status).clone();
        let reason = error.as_deref().map(reason);
        json!({ "enabled": enabled, "listening": listening, "error": error, "reason": reason, "clients": clients })
    }
}

#[cfg(test)]
mod tests;
