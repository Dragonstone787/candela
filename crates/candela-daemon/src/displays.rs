//! What a profile sets on the monitors (see `profile_settings.rs`): HDR on or off, the
//! refresh rate and their brightness. A game's profile can turn HDR on while the game runs.
//!
//! - A thread waits until a profile runs that sets a monitor, or something has to go
//!   back. It acts once the running profile has stayed for [`SETTLE`]: switching
//!   back and forth quickly changes nothing on the monitors. A profile that a rule for
//!   a program started is set at once: some games look for HDR only as they start, and
//!   such a rule ends 10 s after its program, so it doesn't flap.
//! - Once a profile runs that sets nothing on a monitor, the monitor gets back what
//!   it had before the first profile that did. A value the user changes meanwhile
//!   (in Windows' settings, or a game its own refresh rate) stays, and nothing is
//!   put back over it.
//! - What it had before is written to [`JOURNAL_FILE`] first, so it goes back after
//!   a crash too, and after the PC was shut down with a profile running: then
//!   nothing is put back at once, because switching a monitor holds up the
//!   shutdown. Windows drops the refresh rate by itself, so its notes count only in
//!   the Windows session they were made in ([`Stored::session`]): after another
//!   sign-in the rate is Windows' own, not a change by the user.
//! - Windows may report another rate than the one it was asked for (59 Hz for 60). What
//!   it reports then is what is compared later ([`Changed::asked`]).
//! - A monitor that isn't connected is looked for every [`LOOK_AGAIN`]: one the profile
//!   sets, and one that still has something of an earlier profile. One that
//!   refuses a value isn't asked again until the profile or its settings change.
//! - **Brightness** (`monitor_light.rs`) is the monitor's own and may be another one in
//!   HDR: it is set after HDR and the refresh rate, and what a profile set goes back before
//!   HDR changes. Asking wakes some monitors up: one that doesn't answer is tried
//!   [`TRIES`] times, no more, and none is asked while Windows has the screens off.
//!
//! Windows and the demo (`candela-displays`). Route: `GET /api/displays`.

use crate::monitor_light::MonitorLight;
use crate::state::{AppState, lock};
use crate::web::{ApiResult, St, blocking};
use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};
use candela_displays::{Display, Displays};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// How long the running profile must stay before its monitors are set.
const SETTLE: Duration = Duration::from_secs(2);
/// How often a monitor that isn't connected is looked for.
const LOOK_AGAIN: Duration = Duration::from_secs(15);
/// How often a monitor that doesn't answer is asked for its brightness.
const TRIES: u32 = 3;
/// How long a monitor may be dark after HDR or the refresh rate changed: it doesn't
/// answer until then.
const DARK: Duration = Duration::from_millis(1500);
/// How long a monitor may still say the old brightness after it got another.
const TAKEN: Duration = Duration::from_millis(200);
/// The journal's file name, in Candela's settings folder.
pub const JOURNAL_FILE: &str = "displays-journal.json";
/// Limits for what a profile may name.
const MAX_ID: usize = 256;
const MAX_NAME: usize = 64;
const MAX_DISPLAYS: usize = 16;
const MAX_REFRESH: u32 = 1000;

/// What a profile sets on one monitor.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ProfileDisplay {
    /// HDR on or off; `None` leaves it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hdr: Option<bool>,
    /// The refresh rate in Hz; `None` leaves it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refresh: Option<u32>,
    /// Its brightness in percent; `None` leaves it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub brightness: Option<u32>,
    /// The monitor's name when it was set up, to show it by while it isn't connected.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
}

impl ProfileDisplay {
    fn is_empty(&self) -> bool {
        self.hdr.is_none() && self.refresh.is_none() && self.brightness.is_none()
    }
}

/// By the monitor's lasting id.
pub type ProfileDisplays = BTreeMap<String, ProfileDisplay>;

/// Checks a profile's monitors and leaves out those it sets nothing on.
pub fn check(displays: ProfileDisplays) -> Result<ProfileDisplays, String> {
    let kept: ProfileDisplays = displays.into_iter().filter(|(_, d)| !d.is_empty()).collect();
    if kept.len() > MAX_DISPLAYS {
        return Err(format!("a profile sets at most {MAX_DISPLAYS} monitors"));
    }
    for (id, d) in &kept {
        if id.trim().is_empty() || id.len() > MAX_ID || id.chars().any(char::is_control) {
            return Err("a monitor's id is 1 to 256 characters".into());
        }
        if d.name.chars().count() > MAX_NAME || d.name.chars().any(char::is_control) {
            return Err(format!("a monitor's name is at most {MAX_NAME} characters"));
        }
        if d.refresh.is_some_and(|hz| !(2..=MAX_REFRESH).contains(&hz)) {
            return Err(format!("refresh must be from 2 to {MAX_REFRESH} Hz"));
        }
        if d.brightness.is_some_and(|b| b > 100) {
            return Err("a monitor's brightness is 0 to 100".into());
        }
    }
    Ok(kept)
}

/// A value a profile changed.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
struct Changed<T> {
    before: T,
    /// What the monitor has since then.
    set: T,
    /// What was asked for, where the monitor made something else of it.
    #[serde(skip_serializing_if = "Option::is_none")]
    asked: Option<T>,
}

impl<T: Copy + PartialEq> Changed<T> {
    fn new(before: T, set: T) -> Self {
        Self { before, set, asked: None }
    }

    fn asked(&self) -> T {
        self.asked.unwrap_or(self.set)
    }
}

/// What profiles changed on one monitor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct OnDisplay {
    #[serde(skip_serializing_if = "Option::is_none")]
    hdr: Option<Changed<bool>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    refresh: Option<Changed<u32>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    brightness: Option<Changed<u32>>,
}

/// What to do about one value: what to set, and what to remember after.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Next<T> {
    set: Option<T>,
    keep: Option<Changed<T>>,
    /// The user changed it since the profile set it: theirs stays.
    theirs: bool,
}

/// From the profile's wish, what profiles changed so far and the value `now`.
fn next<T: Copy + PartialEq>(want: Option<T>, changed: Option<Changed<T>>, now: T) -> Next<T> {
    match (want, changed) {
        (None, None) => Next { set: None, keep: None, theirs: false },
        // Back to what it was, unless somebody changed it.
        (None, Some(c)) => Next { set: (now == c.set && now != c.before).then_some(c.before), keep: None, theirs: false },
        // As the profile wants it already.
        (Some(w), Some(c)) if now == c.set && w == c.asked() => Next { set: None, keep: Some(c), theirs: false },
        (Some(w), Some(c)) if now == c.set => {
            Next { set: (w != now).then_some(w), keep: (w != c.before).then_some(Changed::new(c.before, w)), theirs: false }
        }
        // Changed by the user since, and this wish is the one that was met.
        (Some(w), Some(c)) if w == c.asked() => Next { set: None, keep: Some(c), theirs: true },
        (Some(w), _) => Next { set: (w != now).then_some(w), keep: (w != now).then_some(Changed::new(now, w)), theirs: false },
    }
}

#[derive(Default, Serialize, Deserialize)]
struct Stored {
    version: u32,
    /// The Windows session it was written in: when its user signed in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    session: Option<i64>,
    displays: BTreeMap<String, OnDisplay>,
}

/// What became of a monitor the running profile sets, for the page.
#[derive(Clone, Debug, PartialEq, Serialize)]
struct Status {
    /// `applied`, `changed` (the user changed it since: theirs stays),
    /// `not_connected` or `failed`.
    state: &'static str,
    error: Option<String>,
}

#[derive(Default)]
struct Inner {
    /// Something changed since the thread last looked.
    changed: bool,
    /// What profiles changed, by monitor; the journal.
    on: BTreeMap<String, OnDisplay>,
    status: BTreeMap<String, Status>,
    /// What a monitor refused, and why: not asked for again until something changes.
    refused: BTreeMap<String, String>,
    /// How often a monitor didn't answer for its brightness.
    tries: BTreeMap<String, u32>,
    ended: bool,
    /// Counts the changes of the journal, so an older copy never replaces a newer one.
    version: u64,
}

/// The service's part: the monitors, what profiles did to them, the thread's wake-up.
pub struct DisplayProfiles {
    supported: bool,
    backend: Mutex<Box<dyn Displays>>,
    light: Arc<MonitorLight>,
    /// Windows has turned the screens off.
    dark: AtomicBool,
    /// Held while the monitors are brought to something, which may take seconds.
    turn: Mutex<()>,
    /// [`DARK`] and [`TAKEN`].
    pauses: (Duration, Duration),
    inner: Mutex<Inner>,
    wake: Condvar,
    journal: Option<PathBuf>,
    /// The writers' lock, with the journal's version on disk. The journal is copied
    /// under `inner` and written under this one alone: nobody but the writer waits for
    /// the disk.
    written: Mutex<u64>,
    /// This Windows session, for the journal; `None` where the system doesn't say.
    session: Option<i64>,
}

impl DisplayProfiles {
    /// The demo's monitors (`demo`) or this PC's; the journal in `journal` (`None`:
    /// in memory).
    pub fn new(demo: bool, journal: Option<PathBuf>) -> DisplayProfiles {
        let (backend, light) = candela_displays::open(demo);
        Self::with(backend, MonitorLight::new(light), (DARK, TAKEN), journal, session())
    }

    fn with(
        backend: Box<dyn Displays>,
        light: Arc<MonitorLight>,
        pauses: (Duration, Duration),
        journal: Option<PathBuf>,
        session: Option<i64>,
    ) -> DisplayProfiles {
        let stored = journal.as_ref().map(read_journal).unwrap_or_default();
        let mut on = stored.displays;
        // Signed in again since: Windows has gone back to its own refresh rates.
        if stored.session.is_some() && session.is_some() && stored.session != session {
            on.values_mut().for_each(|d| d.refresh = None);
            on.retain(|_, d| *d != OnDisplay::default());
        }
        DisplayProfiles {
            supported: backend.supported(),
            backend: Mutex::new(backend),
            light,
            dark: AtomicBool::new(false),
            turn: Mutex::new(()),
            pauses,
            inner: Mutex::new(Inner { changed: !on.is_empty(), on, ..Inner::default() }),
            wake: Condvar::new(),
            journal,
            written: Mutex::new(0),
            session,
        }
    }

    /// Another profile runs, or the running one's settings changed: look again.
    pub fn changed(&self) {
        if self.supported {
            lock(&self.inner).changed = true;
            self.wake.notify_all();
        }
    }

    /// Windows turned the screens off, or on again: the brightness waits until then.
    pub fn screens_off(&self, off: bool) {
        self.dark.store(off, Ordering::SeqCst);
        if !off {
            self.changed();
        }
    }

    /// The monitors' brightness.
    pub fn light(&self) -> &Arc<MonitorLight> {
        &self.light
    }

    /// The monitors now. Blocking.
    pub fn list(&self) -> Vec<Display> {
        lock(&self.backend).list()
    }

    /// What became of the monitors the running profile sets, by id.
    pub fn status(&self) -> Value {
        json!(lock(&self.inner).status)
    }

    /// The service stops: the monitors get back what they had. Blocking. When the
    /// session ends (`ending`) they are left, and the next start puts them back.
    pub fn end(&self, ending: bool) {
        lock(&self.inner).ended = true;
        self.wake.notify_all();
        if ending {
            return;
        }
        let _turn = lock(&self.turn);
        if !lock(&self.inner).on.is_empty() {
            self.apply(&ProfileDisplays::new());
        }
    }

    /// Brings the monitors to `wanted`; whether to look again soon: one it sets, or one
    /// that still has something of an earlier profile, isn't connected or doesn't answer.
    fn apply(&self, wanted: &ProfileDisplays) -> bool {
        let list = self.list();
        let ids: Vec<String> = {
            let inner = lock(&self.inner);
            let mut ids: Vec<String> = wanted.keys().chain(inner.on.keys()).cloned().collect();
            ids.sort_unstable();
            ids.dedup();
            ids
        };
        let mut status = BTreeMap::new();
        let mut missing = false;
        for id in &ids {
            let want = wanted.get(id);
            let state = match list.iter().find(|d| d.id == *id) {
                Some(d) => self.set_one(d, want.cloned().unwrap_or_default(), &mut missing),
                // What it had goes back when it is there again.
                None => {
                    missing = true;
                    self.answers_again(id);
                    Status { state: "not_connected", error: None }
                }
            };
            if want.is_some() {
                status.insert(id.clone(), state);
            }
        }
        lock(&self.inner).status = status;
        missing
    }

    /// Brings monitor `d` to `want`. `again`: it is worth another look soon.
    fn set_one(&self, d: &Display, want: ProfileDisplay, again: &mut bool) -> Status {
        let on = lock(&self.inner).on.get(&d.id).copied().unwrap_or_default();
        let mut problems = Vec::new();
        let mut theirs = false;
        let mut silent = false;
        // A brightness set in one of HDR and not HDR goes back in the same.
        let hdr = d.hdr.map(|now| next(want.hdr, on.hdr, now));
        if on.brightness.is_some()
            && hdr.as_ref().is_some_and(|next| next.set.is_some())
            && let Err(e) = self.set_light(d, None, again)
        {
            silent = true;
            problems.push(e);
        }
        let mut changed = false;
        {
            let mut backend = lock(&self.backend);
            // HDR first: the refresh rates a monitor has may differ with it.
            let mut now = d.clone();
            match hdr {
                Some(next) => {
                    theirs |= next.theirs;
                    changed = next.set.is_some();
                    let run = || self.carry_out(d, "HDR", next, on.hdr, |on, c| on.hdr = c, |v| backend.set_hdr(&d.id, v).map(|()| None));
                    if let Err(e) = self.once(d, "HDR", next.set, run) {
                        problems.push(e);
                    } else if changed && let Some(d) = backend.list().into_iter().find(|x| x.id == d.id) {
                        now = d;
                    }
                }
                None if want.hdr == Some(true) => problems.push(candela_displays::NO_HDR.to_string()),
                None => {}
            }
            let next = next(want.refresh, on.refresh, now.refresh);
            theirs |= next.theirs;
            changed |= next.set.is_some();
            let set = |hz| {
                backend.set_refresh(&d.id, hz)?;
                // What Windows calls it. (The rate from before: it doesn't know yet.)
                let is = backend.list().into_iter().find(|x| x.id == d.id).map(|x| x.refresh);
                Ok(is.filter(|is| *is > 0 && *is != now.refresh))
            };
            let run = || self.carry_out(d, "refresh rate", next, on.refresh, |on, c| on.refresh = c, set);
            if let Err(e) = self.once(d, "refresh rate", next.set, run) {
                problems.push(e);
            }
        }
        if changed && (want.brightness.is_some() || lock(&self.inner).on.get(&d.id).is_some_and(|on| on.brightness.is_some())) {
            std::thread::sleep(self.pauses.0);
        }
        // (One that didn't answer just now is asked again another time.)
        if !silent {
            match self.set_light(d, want.brightness, again) {
                Ok(changed) => theirs |= changed,
                Err(e) => problems.push(e),
            }
        }
        match problems.is_empty() {
            false => Status { state: "failed", error: Some(problems.join("; ")) },
            true => Status { state: if theirs { "changed" } else { "applied" }, error: None },
        }
    }

    /// Brings the brightness of monitor `d` to `want`, or back to its own; whether the
    /// user changed it since the profile set it. A monitor nothing is wanted of isn't asked.
    fn set_light(&self, d: &Display, want: Option<u32>, again: &mut bool) -> Result<bool, String> {
        let on = lock(&self.inner).on.get(&d.id).and_then(|on| on.brightness);
        if want.is_none() && on.is_none() || self.dark.load(Ordering::SeqCst) {
            return Ok(false);
        }
        let key = light_key(&d.id);
        if let Some(why) = lock(&self.inner).refused.get(&key) {
            return Err(why.clone());
        }
        let done = self.light.read(&d.id).and_then(|now| {
            let next = next(want, on, now);
            let set = |percent| {
                self.light.set(&d.id, percent)?;
                // Many have the value next to it then, some their own lowest.
                std::thread::sleep(self.pauses.1);
                Ok(self.light.read(&d.id).ok().filter(|is| *is != now))
            };
            self.carry_out(d, "brightness", next, on, |on, c| on.brightness = c, set)?;
            Ok(next.theirs)
        });
        match &done {
            Ok(_) => self.answers_again(&d.id),
            Err(why) => {
                let mut inner = lock(&self.inner);
                let tries = inner.tries.entry(d.id.clone()).or_default();
                *tries += 1;
                if *tries < TRIES {
                    *again = true;
                } else {
                    inner.refused.insert(key, why.clone());
                }
            }
        }
        done
    }

    /// Monitor `id` answered, or went away: it has all its tries again.
    fn answers_again(&self, id: &str) {
        let mut inner = lock(&self.inner);
        inner.tries.remove(id);
        inner.refused.remove(&light_key(id));
    }

    /// Runs `run`, which sets `value` on monitor `d`, unless the monitor refused just that
    /// already.
    fn once<T: std::fmt::Debug>(&self, d: &Display, what: &str, value: Option<T>, run: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
        let Some(value) = value else { return run() };
        let asked = format!("{} {what} {value:?}", d.id);
        if let Some(why) = lock(&self.inner).refused.get(&asked) {
            return Err(why.clone());
        }
        run().inspect_err(|e| drop(lock(&self.inner).refused.insert(asked, e.clone())))
    }

    /// Notes what `step` changes, then sets it. `set` answers what the monitor has then,
    /// if it says. When the monitor refuses, the note is
    /// what it was.
    fn carry_out<T: Copy + PartialEq + std::fmt::Debug>(
        &self,
        d: &Display,
        what: &str,
        step: Next<T>,
        was: Option<Changed<T>>,
        note: impl Fn(&mut OnDisplay, Option<Changed<T>>),
        set: impl FnOnce(T) -> Result<Option<T>, String>,
    ) -> Result<(), String> {
        let id = d.id.as_str();
        let write = |keep: Option<Changed<T>>| {
            let copy = {
                let mut inner = lock(&self.inner);
                let entry = inner.on.entry(id.to_string()).or_default();
                let before = *entry;
                note(entry, keep);
                let changed = *entry != before;
                if *entry == OnDisplay::default() {
                    inner.on.remove(id);
                }
                if !changed {
                    return Ok(());
                }
                inner.version += 1;
                (inner.version, inner.on.clone())
            };
            self.write_journal(copy)
        };
        let Some(value) = step.set else { return write(step.keep) };
        // A value going back is forgotten only once it is back.
        if step.keep.is_some() {
            write(step.keep)?;
        }
        match set(value) {
            Ok(is) => {
                tracing::info!("monitors: {what} of {} is now {:?}", d.name, is.unwrap_or(value));
                let other = is.filter(|is| *is != value);
                write(step.keep.map(|c| other.map_or(c, |is| Changed { set: is, asked: Some(value), ..c })))
            }
            Err(e) => {
                tracing::warn!("monitors: {what} of {} can't be set to {value:?}: {e}", d.name);
                write(was)?;
                Err(e)
            }
        }
    }

    /// Writes a copy of the journal (its version, the monitors), unless a newer one is on
    /// disk already.
    fn write_journal(&self, (version, on): (u64, BTreeMap<String, OnDisplay>)) -> Result<(), String> {
        let Some(path) = &self.journal else { return Ok(()) };
        let mut written = lock(&self.written);
        if *written >= version {
            return Ok(());
        }
        *written = version;
        let done = if on.is_empty() {
            match candela_games::files::remove(path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            }
        } else {
            let text = serde_json::to_vec_pretty(&Stored { version: 1, session: self.session, displays: on }).map_err(|e| e.to_string())?;
            candela_games::files::write(path, &text)
        };
        done.map_err(|e| format!("writing {}: {e}", path.display()))
    }
}

/// What a crash or a shutdown left; a file that can't be read is set aside.
fn read_journal(path: &PathBuf) -> Stored {
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|e| {
            tracing::warn!("monitors: the journal {} can't be read ({e}); set aside", path.display());
            let _ = candela_core::files::rename(path, &path.with_extension("json.bad"));
            Stored::default()
        }),
        Err(e) => {
            if e.kind() != std::io::ErrorKind::NotFound {
                tracing::warn!("monitors: reading the journal {}: {e}", path.display());
            }
            Stored::default()
        }
    }
}

/// When this Windows session's user signed in, which no other session has.
fn session() -> Option<i64> {
    #[cfg(windows)]
    {
        crate::system::win::signed_in_at()
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// What a monitor that doesn't answer for its brightness is kept as.
fn light_key(id: &str) -> String {
    format!("{id} brightness")
}

/// What the running profile sets on the monitors.
fn wanted(state: &AppState) -> ProfileDisplays {
    crate::profile_settings::active(state).1.displays
}

/// Starts the thread, where monitors can be set.
pub fn spawn(state: &Arc<AppState>) {
    if !state.displays.supported {
        return;
    }
    state.displays.changed();
    let st = Arc::clone(state);
    let spawned = std::thread::Builder::new().name("displays".into()).spawn(move || run(&st));
    if let Err(e) = spawned {
        tracing::warn!("monitors: profiles can't set them: {e}");
    }
}

fn run(state: &AppState) {
    let me = &state.displays;
    let mut guard = crate::supervise::Guard::new("the monitors' thread");
    // When a monitor that wasn't connected is looked for again.
    let mut again: Option<Instant> = None;
    loop {
        // Waits for a change, or for that time.
        {
            let mut inner = lock(&me.inner);
            while !inner.changed && !inner.ended {
                inner = match again.map(|t| t.saturating_duration_since(Instant::now())) {
                    None => me.wake.wait(inner).unwrap_or_else(PoisonError::into_inner),
                    Some(left) if left.is_zero() => break,
                    Some(left) => me.wake.wait_timeout(inner, left).unwrap_or_else(PoisonError::into_inner).0,
                };
            }
            if inner.changed {
                inner.refused.clear();
                inner.tries.clear();
            }
        }
        // Then until the same profile has stayed a while.
        let Some(want) = settled(state) else { return };
        let round = guard.run(|| {
            let nothing = want.is_empty() && {
                let mut inner = lock(&me.inner);
                inner.status.clear();
                inner.on.is_empty()
            };
            if nothing {
                return false;
            }
            let _turn = lock(&me.turn);
            // (The service may have stopped while this waited.)
            let again = !lock(&me.inner).ended && me.apply(&want);
            crate::monitor_light::tell(state);
            again
        });
        again = match round {
            Ok(true) => Some(Instant::now() + LOOK_AGAIN),
            Ok(false) => None,
            Err(pause) => Some(Instant::now() + pause),
        };
    }
}

/// How long the running profile has to stay before its monitors are set: nothing when
/// a rule for a program started it, else [`SETTLE`].
fn settle(state: &AppState) -> Duration {
    if state.started_by_a_program() { Duration::ZERO } else { SETTLE }
}

/// What the running profile wants once it has wanted the same for [`settle`];
/// `None` when the service stops.
fn settled(state: &AppState) -> Option<ProfileDisplays> {
    let me = &state.displays;
    let mut want = wanted(state);
    let mut until = Instant::now() + settle(state);
    loop {
        // The profile's lock is never taken inside this one.
        let mut inner = lock(&me.inner);
        if inner.ended || state.shutdown.load(Ordering::SeqCst) {
            return None;
        }
        if std::mem::take(&mut inner.changed) {
            drop(inner);
            let now = wanted(state);
            if now != want {
                (want, until) = (now, Instant::now() + settle(state));
            }
            continue;
        }
        // Nothing to do and nothing to put back needs no wait.
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() || want.is_empty() && inner.on.is_empty() {
            return Some(want);
        }
        drop(me.wake.wait_timeout(inner, left).unwrap_or_else(PoisonError::into_inner));
    }
}

pub fn routes() -> Router<Arc<AppState>> {
    Router::new().route("/api/displays", get(get_displays))
}

/// `GET /api/displays`: whether monitors can be set here, and each with what it has.
async fn get_displays(State(s): St) -> ApiResult {
    let supported = s.displays.supported;
    let list = if supported { blocking(move || s.displays.list()).await? } else { Vec::new() };
    Ok(Json(json!({ "supported": supported, "displays": list })))
}

#[cfg(test)]
mod tests;
