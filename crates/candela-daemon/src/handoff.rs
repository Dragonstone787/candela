//! Handing a device to another lighting program while that program runs
//! (`DeviceSettings::hand_to`, saved): Candela keeps a device by default; with
//! "Hand it to iCUE", it hands the device back when iCUE starts and takes it back
//! when iCUE ends. With only some parts named (a memory kit's sticks), those
//! parts are left to the program instead (their `lit_by` option, set live and not
//! saved), and the rest of the device stays lit by Candela.
//!
//! - A thread looks every [`EVERY`]: only while some device has such a choice, or
//!   something is handed to a program, does it read the process list (the one the
//!   games use, refreshed every 2 s while in use).
//! - Hand-backs it makes are the program's (`handback::By::App`). It only ever
//!   takes back those; never one of the user's, nor a capture's. The user handing
//!   back the same device makes it theirs.
//! - Taking such a device back by hand (the Take back button) holds while the
//!   program runs: it isn't handed to it again until the program has ended
//!   ([`Handoff::decline`]).
//! - A device whose fans would stay at a speed nothing else changes goes only once
//!   the user confirmed it (`HandTo::confirmed`, asked when the choice is made);
//!   otherwise Candela keeps it and says so in its log, once.
//! - Devices turned off are left alone: they are with the other program already.
//!
//! Route: `PUT /api/devices/{id}/hand_to` (see docs/develop/api/device-connection.md).

use crate::config::HandTo;
use crate::handback::{self, By, Refusal, Unit};
use crate::state::{AppState, lock};
use candela_core::products::corsair::memory::{LIT_BY_CANDELA, LIT_BY_OTHER, OPT_LIT_BY};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// How often it looks.
pub const EVERY: Duration = Duration::from_secs(3);

/// What the thread remembers, part of [`AppState`].
#[derive(Default)]
pub struct Handoff {
    inner: Mutex<Inner>,
}

#[derive(Default)]
struct Inner {
    /// Parts it left to a program live: (device id, option key).
    left: BTreeSet<(String, String)>,
    /// Devices the user took back from a program while it ran, by id: the
    /// program's name. Not handed to it again until it ends.
    declined: BTreeMap<String, String>,
    /// Devices it couldn't hand over for want of a confirmation, already logged.
    warned: BTreeSet<String>,
}

impl Handoff {
    /// The user took back `ids` from program `app` while it runs.
    pub fn decline(&self, ids: impl IntoIterator<Item = String>, app: &str) {
        let mut inner = lock(&self.inner);
        for id in ids {
            inner.declined.insert(id, app.to_string());
        }
    }

    /// Forgets that the user took `id` back (they chose again).
    pub fn forget(&self, id: &str) {
        let mut inner = lock(&self.inner);
        inner.declined.remove(id);
        inner.warned.remove(id);
    }

    /// The devices the user took back from a program while it runs.
    #[cfg(test)]
    pub fn declined(&self) -> BTreeMap<String, String> {
        lock(&self.inner).declined.clone()
    }

    /// The parts of `id` left to a program now (`"s19"`).
    pub fn left_of(&self, id: &str) -> Vec<String> {
        let suffix = format!("_{OPT_LIT_BY}");
        lock(&self.inner)
            .left
            .iter()
            .filter(|(d, _)| d == id)
            .filter_map(|(_, k)| k.strip_suffix(&suffix).map(str::to_string))
            .collect()
    }
}

/// Starts the thread.
pub fn spawn(state: Arc<AppState>) {
    let started = std::thread::Builder::new()
        .name("hand-off".into())
        .spawn(move || {
            loop {
                std::thread::sleep(EVERY);
                tick(&state);
            }
        });
    if let Err(e) = started {
        tracing::error!("cannot start handing devices to other programs: {e}");
    }
}

/// A device as [`plan`] sees it.
#[derive(Clone, Debug, Default)]
pub struct Listed {
    pub id: String,
    /// Handed back now (by anyone).
    pub handed: bool,
    /// Its parts' `lit_by` options: key and value now.
    pub lit_by: Vec<(String, String)>,
}

/// What [`plan`] works from.
#[derive(Clone, Debug, Default)]
pub struct Facts {
    /// The choices of devices turned on, by id.
    pub rules: BTreeMap<String, HandTo>,
    /// The lighting programs running now.
    pub running: BTreeSet<String>,
    /// What is handed back now.
    pub units: Vec<Unit>,
    pub devices: Vec<Listed>,
    /// The saved `lit_by` options: (device id, key) → value.
    pub saved: BTreeMap<(String, String), String>,
    pub left: BTreeSet<(String, String)>,
    pub declined: BTreeMap<String, String>,
}

/// One thing to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// Take back a program's hand-back (by its tickets): the program ended, or the
    /// device no longer goes to it.
    TakeBack { tickets: BTreeSet<u64>, app: String },
    /// Hand device `id` to `app`.
    HandBack { id: String, app: String, confirmed: bool },
    /// Set part option `key` of `id` to `value`, live.
    Set { id: String, key: String, value: String },
}

/// The option key of part `part`'s `lit_by`.
pub fn lit_by_key(part: &str) -> String {
    format!("{part}_{OPT_LIT_BY}")
}

/// What to do now: pure, for the tests.
pub fn plan(f: &Facts) -> Vec<Step> {
    let goes_to = |id: &str| -> Option<&str> {
        let rule = f.rules.get(id)?;
        let app = rule.app.as_str();
        let free = f.running.contains(app) && f.declined.get(id).is_none_or(|d| d != app);
        free.then_some(app)
    };
    let mut steps = Vec::new();
    // A program's hand-backs it should no longer have.
    for u in f.units.iter().filter(|u| u.by == By::App) {
        let app = u.app.clone().unwrap_or_default();
        let keep = u.members.iter().any(|m| {
            m.kind == handback::Kind::Device
                && f.rules.get(&m.id).is_some_and(|r| r.parts.is_empty())
                && goes_to(&m.id) == Some(app.as_str())
        });
        if !keep {
            steps.push(Step::TakeBack { tickets: u.tickets.clone(), app });
        }
    }
    for d in &f.devices {
        let rule = f.rules.get(&d.id);
        // Whole devices.
        if let Some(r) = rule.filter(|r| r.parts.is_empty())
            && !d.handed
            && let Some(app) = goes_to(&d.id)
        {
            steps.push(Step::HandBack { id: d.id.clone(), app: app.to_string(), confirmed: r.confirmed });
        }
        // Parts.
        if d.handed {
            continue;
        }
        let leaving: BTreeSet<String> = match rule {
            Some(r) if goes_to(&d.id).is_some() => r.parts.iter().map(|p| lit_by_key(p)).collect(),
            _ => BTreeSet::new(),
        };
        for (key, now) in &d.lit_by {
            let mine = f.left.contains(&(d.id.clone(), key.clone()));
            let want = if leaving.contains(key) {
                LIT_BY_OTHER.to_string()
            } else if mine {
                f.saved
                    .get(&(d.id.clone(), key.clone()))
                    .cloned()
                    .unwrap_or_else(|| LIT_BY_CANDELA.to_string())
            } else {
                continue;
            };
            if *now != want || (mine && !leaving.contains(key)) {
                steps.push(Step::Set { id: d.id.clone(), key: key.clone(), value: want });
            }
        }
    }
    steps
}

/// Looks once, and does what [`plan`] says.
pub fn tick(state: &AppState) {
    let rules: BTreeMap<String, HandTo> = lock(&state.config)
        .devices
        .iter()
        .filter(|(_, d)| d.enabled)
        .filter_map(|(id, d)| d.hand_to.clone().map(|h| (id.clone(), h)))
        .collect();
    let units = state.hand_back.units();
    let (left, declined) = {
        let inner = lock(&state.handoff.inner);
        (inner.left.clone(), inner.declined.clone())
    };
    let ours = units.iter().any(|u| u.by == By::App);
    if rules.is_empty() && !ours && left.is_empty() && declined.is_empty() {
        return; // Nothing to watch: the process list isn't read.
    }
    let running: BTreeSet<String> = crate::vendors::running_apps(&state.game_ctx.processes.running())
        .into_iter()
        .map(str::to_string)
        .collect();
    // A program that ended forgets what the user took back from it.
    let declined: BTreeMap<String, String> = {
        let mut inner = lock(&state.handoff.inner);
        inner.declined.retain(|_, app| running.contains(app));
        inner.declined.clone()
    };
    let suffix = format!("_{OPT_LIT_BY}");
    let devices: Vec<Listed> = state
        .devices
        .snapshot()
        .into_iter()
        .map(|d| Listed {
            handed: d.handed_back,
            lit_by: d
                .options
                .iter()
                .filter(|o| o.key.ends_with(&suffix))
                .map(|o| (o.key.clone(), o.value.as_str().unwrap_or_default().to_string()))
                .collect(),
            id: d.info.id,
        })
        .collect();
    let saved = {
        let cfg = lock(&state.config);
        devices
            .iter()
            .flat_map(|d| d.lit_by.iter().map(move |(k, _)| (d.id.clone(), k.clone())))
            .filter_map(|(id, key)| {
                let v = cfg.devices.get(&id)?.options.get(&key)?.as_str()?.to_string();
                Some(((id, key), v))
            })
            .collect()
    };
    let facts = Facts { rules, running, units, devices, saved, left, declined };
    for step in plan(&facts) {
        run(state, step);
    }
}

fn run(state: &AppState, step: Step) {
    match step {
        Step::TakeBack { tickets, app } => {
            let (members, _) = handback::take_back_where(state, |u| u.by == By::App && u.tickets == tickets);
            if !members.is_empty() {
                tracing::info!("{app} no longer has them: taken back");
            }
        }
        Step::HandBack { id, app, confirmed } => match handback::hand_back_to_app(state, &id, &app, confirmed) {
            Ok(o) => {
                if o.ticket.is_some() {
                    tracing::info!("{app} is running: handed {id} to it");
                }
                lock(&state.handoff.inner).warned.remove(&id);
            }
            Err(Refusal::Confirm(_)) => {
                if lock(&state.handoff.inner).warned.insert(id.clone()) {
                    tracing::warn!(
                        "{app} is running, but {id} stays with Candela: some of its fans would stay at a speed, choose \"Hand it to {app}\" again to confirm"
                    );
                }
            }
            Err(e) => tracing::debug!("handing {id} to {app}: {e:?}"),
        },
        Step::Set { id, key, value } => {
            let left = value == LIT_BY_OTHER;
            match state.devices.set_option(&id, &key, Some(Value::String(value)), false) {
                Ok(change) => {
                    {
                        let mut inner = lock(&state.handoff.inner);
                        if left {
                            inner.left.insert((id.clone(), key.clone()));
                        } else {
                            inner.left.remove(&(id.clone(), key.clone()));
                        }
                    }
                    if change.zones_changed {
                        state.rebuild_engine();
                    }
                }
                Err(e) => tracing::debug!("{id} {key}: {e}"),
            }
        }
    }
}

/// For the device views: the saved choice (`null`: Candela keeps it), the
/// programs it can be handed to (by its maker and driver), and the parts left to a
/// program now.
pub fn view(
    state: &AppState,
    cfg: &crate::config::Config,
    id: &str,
    (vendor, driver): (&str, &str),
) -> (Value, Value, Value) {
    let choice = cfg.devices.get(id).and_then(|d| d.hand_to.as_ref());
    let apps = crate::vendors::for_device(vendor, driver, |app| crate::vendors::matters(app, cfg, &state.overrides));
    (json!(choice), json!(apps), json!(state.handoff.left_of(id)))
}

#[cfg(test)]
mod tests;
