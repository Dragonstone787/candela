//! "Keep it stopped": while the user wants a program stopped, the keep-off
//! thread ([`super::spawn`]) ends it again whenever its processes appear, the
//! same way Stop does (`vendors::stop`: its windows and helpers first, then the
//! services among them through Windows), but without asking for administrator
//! rights: a prompt out of nowhere would be worse than a program left running.
//!
//! It turns off nothing that starts the program (that is "Start with Windows");
//! it only ends what runs. Something unknown may start a program again and
//! again (a service Windows restarts, an updater): so after each stop Candela
//! waits longer before the next ([`FIRST_WAIT`], doubled each time), and after
//! [`LIMIT`] stops within [`WINDOW`] it gives up, says so once, and leaves the
//! program running until Candela starts again or the user clicks Stop or turns
//! the choice on again. Processes Candela can't stop (a service, while it runs
//! without administrator rights) are left running and don't count: the program
//! is stopped again only when something else of it appears.
//!
//! Candela has no action of its own that opens these programs, so nothing here
//! needs to tell a start by the user apart: the page says that a program kept
//! stopped is ended even when the user opens it.

use super::Note;
use crate::state::{AppState, lock};
use crate::vendors::Stopped;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Stops within [`WINDOW`] before Candela gives up.
pub const LIMIT: usize = 5;
pub const WINDOW: Duration = Duration::from_secs(10 * 60);
/// The wait after the first stop before another; doubled after each.
pub const FIRST_WAIT: Duration = Duration::from_secs(5);

/// One program's stops, to keep Candela from fighting a program forever.
#[derive(Clone, Debug, Default)]
pub struct Guard {
    stops: Vec<Instant>,
    gave_up: bool,
}

/// What to do about a program kept stopped that runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    Stop,
    /// Too soon after the last stop.
    Wait,
    /// The limit is reached now: say so once.
    GiveUp,
    /// It was reached before.
    GivenUp,
}

impl Guard {
    pub fn decide(&mut self, now: Instant) -> Decision {
        if self.gave_up {
            return Decision::GivenUp;
        }
        self.stops.retain(|t| now.saturating_duration_since(*t) < WINDOW);
        if self.stops.len() >= LIMIT {
            self.gave_up = true;
            return Decision::GiveUp;
        }
        if let Some(last) = self.stops.last() {
            let wait = FIRST_WAIT * 2u32.pow(self.stops.len() as u32 - 1);
            if now < *last + wait {
                return Decision::Wait;
            }
        }
        Decision::Stop
    }

    pub fn stopped(&mut self, now: Instant) {
        self.stops.push(now);
    }

    pub fn gave_up(&self) -> bool {
        self.gave_up
    }
}

/// The service's part: each program's guard and its latest note.
#[derive(Default)]
pub struct Keepers {
    guards: Mutex<BTreeMap<String, Guard>>,
    notes: Mutex<BTreeMap<String, Note>>,
    /// Each program's processes Candela couldn't stop (a service without
    /// administrator rights): left running, and no reason to stop the program
    /// again while they are all that runs of it.
    left: Mutex<BTreeMap<String, Vec<String>>>,
}

impl Keepers {
    /// Starts over for `app` (the user clicked): a give-up is forgotten.
    pub fn reset(&self, app: &str) {
        lock(&self.guards).remove(app);
        lock(&self.notes).remove(app);
        lock(&self.left).remove(app);
    }
}

/// `app`'s "Keep it stopped" for the page: `{"on", "gave_up", "note"}`.
pub fn view(state: &AppState, app: &str) -> Value {
    let on = lock(&state.config).vendor_autostart.get(app).is_some_and(|c| c.keep_stopped);
    let keepers = &state.system.startups.stopped;
    let gave_up = lock(&keepers.guards).get(app).is_some_and(Guard::gave_up);
    let note = lock(&keepers.notes).get(app).cloned();
    json!({ "on": on, "gave_up": on && gave_up, "note": if on { json!(note) } else { Value::Null } })
}

/// What `POST /api/conflicts/keep-stopped` asks for.
#[derive(Clone, Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Change {
    pub app: String,
    pub keep_stopped: bool,
}

/// Saves the choice, starts over for the program, and returns its view.
pub fn set(state: &AppState, change: Change) -> Result<Value, String> {
    let app = crate::vendors::name_of(&change.app).ok_or_else(|| format!("unknown program {:?}", change.app))?;
    let mut choice = lock(&state.config).vendor_autostart.get(app).cloned().unwrap_or_default();
    choice.keep_stopped = change.keep_stopped;
    super::save_choice(state, app, choice);
    state.system.startups.stopped.reset(app);
    tracing::info!("{app}: keep it stopped {}", if change.keep_stopped { "on" } else { "off" });
    Ok(json!({ "app": app, "keep_stopped": view(state, app) }))
}

/// How a program is stopped: given its name and its processes, as `vendors::stop`.
pub type StopFn<'a> = dyn FnMut(&str, &[String]) -> Result<Stopped, String> + 'a;

/// One look: each program kept stopped that runs (`running` as
/// `vendors::conflicts` takes it) is stopped with `stop` (`vendors::stop`'s
/// way, given the program and its processes), as its [`Guard`] allows. `at` is
/// the time for the notes (seconds since 1970).
pub fn tick(state: &AppState, running: &[String], now: Instant, at: u64, stop: &mut StopFn) {
    let kept: Vec<String> = {
        let cfg = lock(&state.config);
        cfg.vendor_autostart
            .iter()
            .filter(|(app, c)| c.keep_stopped && crate::vendors::matters(app, &cfg, &state.overrides))
            .map(|(app, _)| app.clone())
            .collect()
    };
    let keepers = &state.system.startups.stopped;
    lock(&keepers.guards).retain(|app, _| kept.contains(app));
    lock(&keepers.left).retain(|app, _| kept.contains(app));
    if kept.is_empty() {
        return;
    }
    for c in crate::vendors::conflicts(running) {
        if !kept.iter().any(|k| k == c.app) {
            continue;
        }
        {
            let mut left = lock(&keepers.left);
            let mine = left.entry(c.app.to_string()).or_default();
            mine.retain(|p| c.processes.contains(p));
            if c.processes.iter().all(|p| mine.contains(p)) {
                continue;
            }
        }
        let decision = lock(&keepers.guards).entry(c.app.to_string()).or_default().decide(now);
        match decision {
            Decision::Wait | Decision::GivenUp => {}
            Decision::GiveUp => {
                let text = format!(
                    "{} kept starting again, so Candela stopped it {LIMIT} times in {} minutes and now leaves it running. Click Stop, or turn Keep it stopped off and on, to try again.",
                    c.app,
                    WINDOW.as_secs() / 60
                );
                tracing::warn!("{text}");
                lock(&keepers.notes).insert(c.app.to_string(), Note { text, at });
            }
            Decision::Stop => {
                let out = match stop(c.app, &c.processes) {
                    Ok(out) => out,
                    Err(e) => {
                        tracing::warn!("{}: couldn't keep it stopped: {e}", c.app);
                        continue;
                    }
                };
                if out.stopped.is_empty() && out.failed.is_empty() {
                    // Gone by itself meanwhile.
                    continue;
                }
                if out.stopped.is_empty() {
                    // Nothing could be stopped: leave these until something
                    // else of the program appears, rather than fight them.
                    tracing::warn!("{}: Candela can't stop {} and leaves them running: {}", c.app, c.processes.join(", "), out.failed.join("; "));
                    lock(&keepers.left).insert(c.app.to_string(), c.processes.clone());
                    continue;
                }
                lock(&keepers.guards).entry(c.app.to_string()).or_default().stopped(now);
                if !out.stopped.is_empty() {
                    tracing::info!("{}: started again, Candela stopped it (keep it stopped): {}", c.app, out.stopped.join(", "));
                    let text = format!("{} started again, and Candela stopped it: {}.", c.app, out.stopped.join(", "));
                    lock(&keepers.notes).insert(c.app.to_string(), Note { text, at });
                }
                for f in &out.failed {
                    tracing::warn!("{}: couldn't keep it stopped: {f}", c.app);
                }
                // What still runs after a stop that ended others is left too.
                if !out.failed.is_empty() {
                    let gone: Vec<String> = c.processes.iter().filter(|p| !out.stopped.contains(p)).cloned().collect();
                    lock(&keepers.left).insert(c.app.to_string(), gone);
                }
            }
        }
    }
}
