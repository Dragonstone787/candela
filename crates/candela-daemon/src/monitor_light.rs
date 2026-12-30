//! The monitors' own brightness ([`Lights`], over the cable with DDC/CI): the sliders,
//! the hotkeys and the profiles (`displays.rs`) all come through here.
//!
//! - **Threads.** A monitor may take seconds to answer, or never do. So each has a thread
//!   of its own while there is something to ask it, and none otherwise, and whoever asks
//!   waits [`LIMIT`] at most. A monitor with a call out for longer "doesn't answer", and
//!   is asked nothing more until that call comes back.
//! - **Writes.** A monitor may store every value it gets. So a change is one write, there
//!   is no fading, and while a slider moves there is a write every [`PACE`] at most: the
//!   newest value wins.
//! - **What is known.** The value last read or set is kept. It is read again when it is
//!   older than [`FRESH`] and a page opens, or older than [`STEP_FRESH`] before a step: the
//!   monitor has buttons too. Nothing is read regularly, as some monitors wake up from it.
//!
//! Windows and the demo. Routes: `GET|PUT /api/displays/brightness`.

use crate::state::{AppState, lock};
use crate::web::{ApiError, ApiJson, ApiResult, Peer, St, blocking, from_this_pc};
use axum::extract::{Query, State};
use axum::routing::get;
use axum::{Json, Router};
use candela_displays::{Light, Lights, NO_ANSWER, NOT_THERE};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// How long a monitor may take before it counts as not answering.
const LIMIT: Duration = Duration::from_secs(3);
/// The least time between two writes to a monitor.
const PACE: Duration = Duration::from_millis(250);
/// How old a value may be when a page opens.
const FRESH: Duration = Duration::from_secs(5);
/// How old a value may be that a step goes on from, and how long a monitor that didn't
/// answer is left out of a change of all of them.
const STEP_FRESH: Duration = Duration::from_secs(30);
/// How old a value may be to say that a monitor has what is asked for already.
const SAME_FRESH: Duration = Duration::from_secs(1);
/// What a step changes, in percent.
const STEP: u32 = 10;

/// No monitor could be set.
pub const NONE_ANSWERS: &str = "No monitor lets Candela set its brightness";
/// Where there is no way to.
pub const NOT_HERE: &str = "The brightness of monitors can’t be set on this system";

/// What is known of a monitor, and what is asked of it.
#[derive(Default)]
struct One {
    /// As last read or set.
    light: Option<Light>,
    /// When that was.
    at: Option<Instant>,
    /// Why it wasn't read or set the last time, and when that was.
    trouble: Option<(String, Instant)>,
    /// It is to be read.
    look: bool,
    /// What it is to be set to, in percent.
    wish: Option<u32>,
    /// When it was last written to.
    wrote: Option<Instant>,
    /// A call is out.
    out: bool,
    /// That call takes longer than anybody waits.
    stuck: bool,
    /// It has its thread.
    working: bool,
}

impl One {
    /// In percent, with what is on its way.
    fn level(&self) -> Option<u32> {
        self.wish.or(self.light.map(Light::percent))
    }

    fn failed(&mut self, why: String) {
        (self.light, self.at, self.wish) = (None, None, None);
        self.trouble = Some((why, Instant::now()));
    }
}

/// A monitor as the page shows it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Shown {
    pub id: String,
    pub name: String,
    /// HDR is on: many monitors then ignore their brightness.
    pub hdr: bool,
    /// In percent; `None` while it isn't known.
    pub level: Option<u32>,
    /// Why it can't be read or set.
    pub error: Option<String>,
}

/// The monitors' brightness, for the whole service.
pub struct MonitorLight {
    backend: Arc<dyn Lights>,
    all: Mutex<BTreeMap<String, One>>,
    /// Told whenever a call came back or something new is asked.
    more: Condvar,
    limit: Duration,
    pace: Duration,
}

impl MonitorLight {
    pub fn new(backend: Arc<dyn Lights>) -> Arc<Self> {
        Self::with(backend, LIMIT, PACE)
    }

    pub(crate) fn with(backend: Arc<dyn Lights>, limit: Duration, pace: Duration) -> Arc<Self> {
        Arc::new(Self { backend, all: Mutex::default(), more: Condvar::new(), limit, pace })
    }

    pub fn supported(&self) -> bool {
        self.backend.supported()
    }

    /// Asks something of monitor `id`, which its thread then does.
    fn ask(self: &Arc<Self>, id: &str, change: impl FnOnce(&mut One)) -> Result<(), String> {
        let mut all = lock(&self.all);
        let one = all.entry(id.to_string()).or_default();
        if one.stuck {
            return Err(NO_ANSWER.into());
        }
        change(one);
        if !one.working {
            let (me, monitor) = (Arc::clone(self), id.to_string());
            let started = std::thread::Builder::new().name("monitor-light".into()).spawn(move || me.work(&monitor));
            if let Err(e) = started {
                (one.look, one.wish) = (false, None);
                return Err(format!("no thread for the monitor: {e}"));
            }
            one.working = true;
        }
        Ok(())
    }

    /// Monitor `id`'s thread: does what is asked until nothing is.
    fn work(&self, id: &str) {
        let _guard = Working { of: self, id };
        let mut all = lock(&self.all);
        loop {
            let one = all.entry(id.to_string()).or_default();
            let now = Instant::now();
            // (The value to go on from may be none any more: the monitor has buttons.)
            let same = one.wish.zip(one.light).is_some_and(|(percent, light)| light.at(percent) == light.now);
            let old = one.at.is_none_or(|at| at.elapsed() >= if same { SAME_FRESH } else { STEP_FRESH });
            if one.look || (one.wish.is_some() && (old || one.light.is_none())) {
                (one.look, one.out) = (false, true);
                drop(all);
                let read = self.backend.read(id);
                all = lock(&self.all);
                let one = all.entry(id.to_string()).or_default();
                (one.out, one.stuck) = (false, false);
                match read {
                    Ok(light) => (one.light, one.at, one.trouble) = (Some(light), Some(Instant::now()), None),
                    Err(why) => one.failed(why),
                }
            } else if let (Some(percent), Some(light)) = (one.wish, one.light) {
                let left = one.wrote.map_or(Duration::ZERO, |at| (at + self.pace).saturating_duration_since(now));
                if !left.is_zero() {
                    all = self.more.wait_timeout(all, left).unwrap_or_else(PoisonError::into_inner).0;
                    continue;
                }
                one.wish = None;
                let value = light.at(percent);
                if value != light.now {
                    // (Shown as it will be, not as it was.)
                    (one.light, one.out) = (Some(Light { now: value, ..light }), true);
                    drop(all);
                    let written = self.backend.write(id, value);
                    all = lock(&self.all);
                    let one = all.entry(id.to_string()).or_default();
                    (one.out, one.stuck) = (false, false);
                    let done = Instant::now();
                    match written {
                        Ok(()) => (one.at, one.wrote, one.trouble) = (Some(done), Some(done), None),
                        Err(why) => one.failed(why),
                    }
                }
            } else {
                one.working = false;
                self.more.notify_all();
                return;
            }
            self.more.notify_all();
        }
    }

    /// Waits until what was asked of monitor `id` is done, or `until`: its brightness in
    /// percent then.
    fn wait(&self, id: &str, until: Instant) -> Result<u32, String> {
        let mut all = lock(&self.all);
        loop {
            let one = all.entry(id.to_string()).or_default();
            if one.stuck {
                return Err(NO_ANSWER.into());
            }
            if !one.look && one.wish.is_none() && !one.out {
                return match (&one.trouble, one.level()) {
                    (None, Some(level)) => Ok(level),
                    (why, _) => Err(why.as_ref().map_or(NO_ANSWER, |(why, _)| why).to_string()),
                };
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                // What waits behind the call that is out isn't done any more: nobody
                // expects it by then.
                (one.look, one.wish, one.stuck) = (false, None, one.out);
                self.more.notify_all();
                return Err(NO_ANSWER.into());
            }
            all = self.more.wait_timeout(all, left).unwrap_or_else(PoisonError::into_inner).0;
        }
    }

    /// The monitors shown on now; what was known of the others is forgotten.
    fn monitors(&self) -> Vec<candela_displays::Monitor> {
        let there = self.backend.monitors();
        lock(&self.all).retain(|id, one| one.working || there.iter().any(|m| m.id == *id));
        there
    }

    /// Reads monitor `id`'s brightness, in percent. Blocking, as the others are.
    pub fn read(self: &Arc<Self>, id: &str) -> Result<u32, String> {
        self.ask(id, |one| one.look = true)?;
        self.wait(id, Instant::now() + self.limit)
    }

    /// Sets monitor `id` to `percent`.
    pub fn set(self: &Arc<Self>, id: &str, percent: u32) -> Result<u32, String> {
        self.ask(id, |one| one.wish = Some(percent.min(100)))?;
        self.wait(id, Instant::now() + self.limit)
    }

    /// The ids of those worth asking: all but those that didn't answer just now, unless
    /// none did.
    fn answering(&self) -> Vec<String> {
        let ids: Vec<String> = self.monitors().into_iter().map(|m| m.id).collect();
        let all = lock(&self.all);
        let silent = |id: &&String| {
            all.get(*id).is_some_and(|one| {
                one.stuck || one.trouble.as_ref().is_some_and(|(_, at)| at.elapsed() < STEP_FRESH)
            })
        };
        let some: Vec<String> = ids.iter().filter(|id| !silent(id)).cloned().collect();
        if some.is_empty() { ids } else { some }
    }

    /// Sets every monitor that answers to `percent`: what each has then.
    pub fn set_all(self: &Arc<Self>, percent: u32) -> Result<Vec<u32>, String> {
        let ids = self.answering();
        let asked: Vec<String> = ids.into_iter().filter(|id| self.ask(id, |one| one.wish = Some(percent.min(100))).is_ok()).collect();
        let until = Instant::now() + self.limit;
        some_of(asked.iter().filter_map(|id| self.wait(id, until).ok()).collect())
    }

    /// A step brighter or darker on every monitor that answers: what each will have. It
    /// waits for a value to go on from, not until the new one is set.
    pub fn step(self: &Arc<Self>, up: bool) -> Result<Vec<u32>, String> {
        let ids = self.answering();
        let old = |one: &One| one.wish.is_none() && one.at.is_none_or(|at| at.elapsed() >= STEP_FRESH);
        for id in &ids {
            let _ = self.ask_if(id, old, |one| one.look = true);
        }
        let until = Instant::now() + self.limit;
        let mut levels = Vec::new();
        for id in &ids {
            let known = |one: &One| !old(one) && !one.look;
            if !lock(&self.all).get(id).is_some_and(known) && self.wait(id, until).is_err() {
                continue;
            }
            let mut to = None;
            let asked = self.ask(id, |one| {
                to = one.level().map(|level| stepped(level, up));
                one.wish = to.or(one.wish);
            });
            levels.extend(asked.ok().and(to));
        }
        some_of(levels)
    }

    /// [`Self::ask`], where `when` holds.
    fn ask_if(self: &Arc<Self>, id: &str, when: impl Fn(&One) -> bool, change: impl FnOnce(&mut One)) -> Result<(), String> {
        let holds = when(lock(&self.all).entry(id.to_string()).or_default());
        if holds { self.ask(id, change) } else { Ok(()) }
    }

    /// The monitors and what is known of them; `fresh`: values that are old are read first.
    pub fn shown(self: &Arc<Self>, fresh: bool) -> Vec<Shown> {
        let monitors = self.monitors();
        if fresh {
            let old = |one: &One| one.wish.is_none() && one.at.is_none_or(|at| at.elapsed() >= FRESH);
            for m in &monitors {
                let _ = self.ask_if(&m.id, old, |one| one.look = true);
            }
            let until = Instant::now() + self.limit;
            for m in &monitors {
                let _ = self.wait(&m.id, until);
            }
        }
        let all = lock(&self.all);
        let shown = |m: candela_displays::Monitor| {
            let one = all.get(&m.id);
            let error = if one.is_some_and(|o| o.stuck) { Some(NO_ANSWER.to_string()) } else { one.and_then(|o| o.trouble.clone()).map(|(why, _)| why) };
            Shown { level: one.filter(|_| error.is_none()).and_then(One::level), id: m.id, name: m.name, hdr: m.hdr, error }
        };
        monitors.into_iter().map(shown).collect()
    }
}

/// A thread that fell over leaves its monitor as one that failed, not as one at work.
struct Working<'a> {
    of: &'a MonitorLight,
    id: &'a str,
}

impl Drop for Working<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            if let Some(one) = lock(&self.of.all).get_mut(self.id) {
                one.failed("Candela stumbled over the monitor's answer".into());
                (one.working, one.look, one.out, one.stuck) = (false, false, false, false);
            }
            self.of.more.notify_all();
        }
    }
}

fn some_of(levels: Vec<u32>) -> Result<Vec<u32>, String> {
    if levels.is_empty() { Err(NONE_ANSWERS.into()) } else { Ok(levels) }
}

/// The next multiple of [`STEP`] above or below.
fn stepped(level: u32, up: bool) -> u32 {
    if up { ((level / STEP + 1) * STEP).min(100) } else { level.saturating_sub(1) / STEP * STEP }
}

/// Tells the open pages what the monitors have now.
pub fn tell(state: &AppState) {
    state.broadcast_json(&json!({ "type": "monitors", "monitors": state.monitor_light.shown(false) }));
}

pub fn routes() -> Router<Arc<AppState>> {
    Router::new().route("/api/displays/brightness", get(get_light).put(put_light))
}

fn view(state: &AppState, fresh: bool) -> Value {
    let light = &state.monitor_light;
    let monitors = if light.supported() { light.shown(fresh) } else { Vec::new() };
    json!({ "supported": light.supported(), "monitors": monitors })
}

#[derive(Deserialize)]
struct Fresh {
    #[serde(default = "yes")]
    fresh: bool,
}

fn yes() -> bool {
    true
}

/// `GET /api/displays/brightness`: every monitor with its brightness; with
/// `?fresh=false`, and for other computers, as it was last seen, without asking the
/// monitors.
async fn get_light(State(s): St, peer: Option<Peer>, Query(q): Query<Fresh>) -> ApiResult {
    let fresh = q.fresh && from_this_pc(peer).is_ok();
    Ok(Json(blocking(move || view(&s, fresh)).await?))
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Set {
    /// `None`: all of them.
    #[serde(default)]
    id: Option<String>,
    /// In percent.
    level: u32,
}

/// `PUT /api/displays/brightness`: `{"id": "...", "level": 60}`, without an id for all of
/// them. Answers like the `GET`, once it is set.
async fn put_light(State(s): St, peer: Option<Peer>, ApiJson(body): ApiJson<Value>) -> ApiResult {
    from_this_pc(peer)?;
    let set: Set = crate::web::parse_checked(body)?;
    if set.level > 100 {
        return Err(ApiError::bad("level: the brightness is 0 to 100"));
    }
    if !s.monitor_light.supported() {
        return Err(ApiError::not_found(NOT_HERE));
    }
    let done = blocking(move || {
        match &set.id {
            Some(id) => {
                if !s.monitor_light.monitors().iter().any(|m| m.id == *id) {
                    return Err(ApiError::not_found(NOT_THERE));
                }
                s.monitor_light.set(id, set.level).map(drop)
            }
            None => s.monitor_light.set_all(set.level).map(drop),
        }
        .map_err(ApiError::busy)?;
        tell(&s);
        Ok(view(&s, false))
    })
    .await?;
    done.map(Json)
}

#[cfg(test)]
mod tests;
