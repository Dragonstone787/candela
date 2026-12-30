//! What the running profile sets on devices for now (a mouse's DPI stages and
//! polling rate): options a device keeps itself that can also be set until it loses
//! power ([`DeviceOption::for_now`]). `profile_devices.rs` says what is wanted;
//! everything else is decided here, on the device's own thread, which also does it.
//!
//! - **Settling**: a wish counts once it stood for [`SETTLE`], as for the monitors, so
//!   switching back and forth quickly sends nothing.
//! - **The own values**: before a value is set, the one the device had is written to
//!   the journal ([`JOURNAL_FILE`]). It is set again when no profile wants another
//!   value, when the device is let go of (paused, turned off, the service ends), and
//!   after a crash as soon as the device is there. Two profiles after each other keep
//!   the first note: what the first one set is never taken for the device's own.
//! - **Changed meanwhile**: a value that is neither the one set nor the own one was
//!   changed by somebody else (the mouse's maker's program). It stays, now and when
//!   the profile ends, until the profile asks for something else or starts again.
//! - **Forgotten**: a wireless mouse may lose what was set for now when it sleeps or is
//!   switched off. It is set again as soon as the driver notices that the device is
//!   back ([`Device::times_back`]), and a look every [`CHECK`] finds what it missed. One
//!   that doesn't answer is asked again every [`AGAIN`].
//! - **Saving**: a device may store everything it has at the moment when one setting
//!   is saved. So a setting the user changes for good goes out only after the own
//!   values are back on the device and were read back ([`ForNow::change`]); what the
//!   profile wants comes after it. The user's value wins over the profile's until the
//!   profile starts again.
//! - **One device, two connections**: notes go by the device itself
//!   ([`Device::itself`]). What a profile sets on a mouse on its cable holds through its
//!   receiver too, once Candela has seen both.
//!
//! Nothing here ever saves on the device: values go out with
//! [`Device::set_option_for_now`] alone.

use candela_core::device::plain_number;
use candela_core::{Device, DeviceError, DeviceOption, DeviceResult};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// How long a profile must run before its devices are set.
pub const SETTLE: Duration = Duration::from_secs(2);
/// How often a device that didn't answer is asked again.
const AGAIN: Duration = Duration::from_secs(15);
/// How often a device with something set is looked at.
const CHECK: Duration = Duration::from_secs(60);
/// Tries at a value the device answers but doesn't take, before it is left alone.
const TRIES: u32 = 3;
/// The journal's file name, in Candela's settings folder.
pub const JOURNAL_FILE: &str = "devices-journal.json";
/// Devices whose other name is remembered at most.
const MAX_NAMES: usize = 64;

/// Values by option key.
pub type Values = BTreeMap<String, Value>;
/// Values by device id.
pub type Wishes = BTreeMap<String, Values>;

/// One value a profile changed on a device.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Held {
    /// The device's own value.
    before: Value,
    /// What the profile asked for.
    asked: Value,
    /// What the device has for it: the same, or what it made of it.
    set: Value,
    /// It isn't known yet whether the device took `set`: it may still have this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    may: Option<Value>,
    /// No profile asked for it: the device changed it along with this option.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    by: Option<String>,
    /// Reading shows the own value even right after another was set.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    blind: bool,
    /// Noted by an earlier run of the service.
    #[serde(skip)]
    old: bool,
}

impl Held {
    fn new(before: Value, asked: Value) -> Self {
        Self { set: asked.clone(), before, asked, may: None, by: None, blind: false, old: false }
    }

    /// Whether the device still has what was set.
    fn ours(&self, now: &Value) -> bool {
        self.set == *now || self.may.as_ref() == Some(now)
    }
}

type Notes = BTreeMap<String, Held>;

/// Why a value a profile wants is left alone, until it wants another.
#[derive(Clone, Debug, PartialEq)]
enum Left {
    /// The user changed it.
    Theirs,
    /// The device doesn't take it, and why.
    Refused(String),
}

/// Why a round with a device isn't done.
#[derive(Debug)]
enum Stuck {
    /// It doesn't answer at all: asleep, off, out of range.
    Away(DeviceError),
    /// It answers, and something didn't get through.
    Open(DeviceError),
}

impl std::fmt::Display for Stuck {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (Stuck::Away(e) | Stuck::Open(e)) = self;
        e.fmt(f)
    }
}

#[derive(Serialize, Deserialize)]
struct Stored {
    version: u32,
    #[serde(default)]
    devices: BTreeMap<String, Notes>,
    /// The device's own name by the id of a connection, where they differ.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    names: BTreeMap<String, String>,
}

#[derive(Default)]
struct Inner {
    /// What is wanted; `None` until the service said so the first time.
    wish: Option<Wishes>,
    /// Another wish, and when it counts.
    next: Option<(Wishes, Instant)>,
    /// The journal, by the device's own name.
    on: BTreeMap<String, Notes>,
    names: BTreeMap<String, String>,
    /// By the device's own name and option, with the value wanted.
    left: BTreeMap<(String, String), (Value, Left)>,
    /// Why the last round with a device didn't get through, by its id: of a mouse's two
    /// connections one never answers.
    failed: BTreeMap<String, String>,
    /// Counts the changes of the journal, so an older copy never replaces a newer one.
    version: u64,
}

impl Inner {
    fn name<'a>(&'a self, id: &'a str) -> &'a str {
        self.names.get(id).map_or(id, String::as_str)
    }

    /// What `wish` asks of the device called `name`, whichever connection it names.
    fn of(&self, wish: &Wishes, name: &str) -> Values {
        let its = wish.iter().filter(|(id, _)| self.name(id) == name);
        its.flat_map(|(_, v)| v.clone()).collect()
    }

    /// The next wish becomes the wish once it is due.
    fn settle(&mut self, now: Instant) {
        if self.next.as_ref().is_none_or(|(_, at)| now < *at) {
            return;
        }
        self.wish = self.next.take().map(|(w, _)| w);
        let wish = self.wish.clone().unwrap_or_default();
        let mut left = std::mem::take(&mut self.left);
        left.retain(|(name, key), (value, _)| self.of(&wish, name).get(key) == Some(value));
        self.left = left;
    }
}

/// How far a device is with what the profile wants, for the page.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Progress {
    /// `applied`, `waiting` (not tried yet), `not_answering`, `changed` (the user
    /// changed some of it: theirs stays) or `failed`; the manager adds others.
    pub state: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// The options that keep the user's value.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub changed: Vec<String>,
}

/// What profiles want of devices and what they changed on them, shared by the
/// device manager and every worker.
#[derive(Default)]
pub struct ForNow {
    inner: Mutex<Inner>,
    journal: Option<PathBuf>,
    /// The writers' lock, with the journal's version on disk. The journal is copied
    /// under `inner` and written under this one alone: nobody but the writer waits for
    /// the disk.
    written: Mutex<u64>,
}

/// The journal as it is, to be written once `inner` is let go.
struct Unwritten {
    version: u64,
    /// None: nothing is noted, the file goes.
    stored: Option<Stored>,
}

impl ForNow {
    /// With its journal in `journal` (`None`: in memory).
    pub fn new(journal: Option<PathBuf>) -> Self {
        let stored = journal.as_deref().and_then(read_journal);
        let (mut on, names) = stored.map(|s| (s.devices, s.names)).unwrap_or_default();
        on.values_mut().flat_map(BTreeMap::values_mut).for_each(|h| h.old = true);
        Self { inner: Mutex::new(Inner { on, names, ..Inner::default() }), journal, written: Mutex::default() }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The profile that runs wants `wish`. True when that is news for the workers.
    pub fn want(&self, mut wish: Wishes, now: Instant) -> bool {
        wish.retain(|_, v| !v.is_empty());
        let mut i = self.lock();
        i.settle(now);
        if i.wish.as_ref() == Some(&wish) {
            i.next = None;
            return false;
        }
        if i.next.as_ref().is_some_and(|(n, _)| *n == wish) {
            return false;
        }
        i.next = Some((wish, now + SETTLE));
        true
    }

    /// The device `id` was opened, and calls itself `name`.
    pub(super) fn know(&self, id: &str, name: &str) {
        let copy = {
            let mut i = self.lock();
            if id == name || i.name(id) == name || i.names.len() >= MAX_NAMES {
                return;
            }
            i.names.insert(id.into(), name.into());
            self.copy(&mut i)
        };
        self.write(copy).unwrap_or_else(|e| tracing::warn!("devices: {e}"));
    }

    /// Whether anything is set on the device called `name`.
    pub(super) fn holds(&self, name: &str) -> bool {
        self.lock().on.contains_key(name)
    }

    /// The device's own values of what a profile has set on `id` at the moment.
    pub fn own(&self, id: &str) -> Values {
        let i = self.lock();
        let notes = i.on.get(i.name(id));
        notes.into_iter().flatten().filter(|(_, h)| h.before != h.set).map(|(k, h)| (k.clone(), h.before.clone())).collect()
    }

    /// The device's own name, if that isn't its id.
    pub fn itself(&self, id: &str) -> Option<String> {
        self.lock().names.get(id).cloned()
    }

    /// Whether two ids are one device.
    pub fn same(&self, a: &str, b: &str) -> bool {
        let i = self.lock();
        i.name(a) == i.name(b)
    }

    /// The ids the running profile sets something on.
    pub fn wanted(&self) -> Vec<String> {
        let mut i = self.lock();
        i.settle(Instant::now());
        i.next.as_ref().map(|(w, _)| w).or(i.wish.as_ref()).map(|w| w.keys().cloned().collect()).unwrap_or_default()
    }

    /// How far the device `id` is, which runs as `running` (its ids).
    pub fn progress(&self, id: &str, running: &[&str]) -> Progress {
        let i = self.lock();
        let name = i.name(id).to_string();
        let state = |state, error| Progress { state, error, changed: Vec::new() };
        if i.next.is_some() {
            return state("waiting", None);
        }
        let want = i.wish.as_ref().map(|w| i.of(w, &name)).unwrap_or_default();
        let left = |key: &String| i.left.get(&(name.clone(), key.clone())).map(|(_, l)| l);
        let refused: BTreeSet<&str> = want
            .keys()
            .filter_map(|k| match left(k) {
                Some(Left::Refused(why)) => Some(why.as_str()),
                _ => None,
            })
            .collect();
        if !refused.is_empty() {
            return state("failed", Some(refused.into_iter().collect::<Vec<_>>().join("; ")));
        }
        let mut failed = running.iter().map(|id| i.failed.get(*id));
        if let Some(Some(why)) = failed.next()
            && failed.all(|f| f.is_some())
        {
            return state("not_answering", Some(why.clone()));
        }
        let notes = i.on.get(&name);
        let done = |k: &String| notes.and_then(|n| n.get(k)).is_some_and(|h| h.may.is_none());
        let changed: Vec<String> = want.keys().filter(|k| left(k) == Some(&Left::Theirs)).cloned().collect();
        if want.keys().any(|k| !changed.contains(k) && !done(k)) {
            return state("waiting", None);
        }
        Progress { state: if changed.is_empty() { "applied" } else { "changed" }, error: None, changed }
    }

    /// Brings `device` to `want`. `look`: only a look whether it still has it. `Err`:
    /// not all of it got through; it is worth another try.
    fn bring(&self, device: &mut dyn Device, want: &Values, look: bool) -> Result<(), Stuck> {
        let name = device.itself();
        let (id, shown) = (device.info().id.clone(), device.info().said());
        let mut notes = self.lock().on.get(&name).cloned().unwrap_or_default();
        if want.is_empty() && notes.is_empty() {
            self.lock().failed.remove(&id);
            return Ok(());
        }
        let r = device.refresh_for_now().map_err(Stuck::Away).and_then(|()| {
            self.bring_noted(device, &name, &shown, want, look, &mut notes).map_err(Stuck::Open)
        });
        let mut i = self.lock();
        match &r {
            Ok(()) => drop(i.failed.remove(&id)),
            Err(e) => drop(i.failed.insert(id, e.to_string())),
        }
        r
    }

    /// The same for one that has just been read, with its `notes`.
    fn bring_noted(
        &self,
        device: &mut dyn Device,
        name: &str,
        shown: &str,
        want: &Values,
        look: bool,
        notes: &mut Notes,
    ) -> DeviceResult<()> {
        let options: Vec<DeviceOption> = device.options().into_iter().filter(|o| o.for_now).collect();
        let mut failed: Option<DeviceError> = None;
        // What each option should be set to now: the profile's value, or its own.
        let mut to_set: BTreeMap<String, Value> = BTreeMap::new();
        let mut to_put_back: BTreeSet<String> = BTreeSet::new();
        for key in want.keys().filter(|k| !options.iter().any(|o| o.key == **k)) {
            self.leave(name, key, &want[key], Left::Refused(format!("{shown} has no setting {key} for a profile")));
        }
        for o in &options {
            let held = notes.get(&o.key).cloned();
            if held.is_none() && !want.contains_key(&o.key) {
                continue;
            }
            if o.value.is_null() {
                failed = Some(DeviceError::Protocol(format!("{} couldn't be read", o.label)));
                continue;
            }
            let now = plain(&o.value);
            let Some(wish) = want.get(&o.key) else {
                let Some(h) = held else { continue };
                // Changed along with an option the profile still sets: judged after that.
                if h.by.as_ref().is_some_and(|by| want.contains_key(by)) {
                    continue;
                }
                if h.ours(&now) || (h.blind && now == h.before) {
                    if now != h.before || h.blind {
                        to_put_back.insert(o.key.clone());
                    } else {
                        notes.remove(&o.key);
                    }
                } else {
                    // It has its own value again, or one somebody gave it since.
                    notes.remove(&o.key);
                }
                continue;
            };
            if self.is_left(name, &o.key, wish) {
                continue;
            }
            let value = match o.fit(wish) {
                Ok(v) => v,
                Err(e) => {
                    self.leave(name, &o.key, wish, Left::Refused(e.to_string()));
                    continue;
                }
            };
            let mut note = match held {
                None => Held::new(now.clone(), value.clone()),
                Some(h) if h.ours(&now) || now == h.before => {
                    let same = h.asked == value && h.may.is_none();
                    if same && (now == h.set || (h.blind && look)) {
                        // As it should be.
                        notes.insert(o.key.clone(), Held { by: None, old: false, ..h });
                        continue;
                    }
                    Held { blind: h.blind, ..Held::new(h.before, value.clone()) }
                }
                Some(h) if h.asked == value && !h.old => {
                    tracing::info!("{shown}: {} was changed to {now} since the profile set it; it stays", o.label);
                    self.leave(name, &o.key, wish, Left::Theirs);
                    notes.remove(&o.key);
                    continue;
                }
                // Changed since an earlier profile, or since an earlier run: its own now.
                Some(_) => Held::new(now.clone(), value.clone()),
            };
            if now != value {
                note.may = Some(now);
                to_set.insert(o.key.clone(), value);
            }
            notes.insert(o.key.clone(), note);
        }
        // Noted before anything is set: whatever ends the service now, the own values
        // are known at the next start.
        self.keep(name, notes)?;
        if to_set.is_empty() && to_put_back.is_empty() {
            return failed.map_or(Ok(()), Err);
        }
        let mut done: BTreeSet<String> = BTreeSet::new();
        // What the device changed along with one of them.
        let mut along: BTreeSet<String> = BTreeSet::new();
        for o in &options {
            let key = &o.key;
            let back = to_put_back.contains(key) || {
                // Changed along with an option before, but not with the value that has now.
                let by = notes.get(key).and_then(|h| h.by.as_ref());
                by.is_some_and(|by| done.contains(by)) && !along.contains(key) && !want.contains_key(key)
            };
            let value = match notes.get(key) {
                Some(h) if back => h.before.clone(),
                Some(h) if want.contains_key(key) && !self.is_left(name, key, &want[key]) => h.asked.clone(),
                _ => continue,
            };
            let before = values(device);
            let blind = notes.get(key).is_some_and(|h| h.blind) && (back || to_set.contains_key(key));
            if before.get(key) == Some(&value) && !blind {
                // (An option set before this one may have brought it.)
                if back {
                    notes.remove(key);
                }
                continue;
            }
            match device.set_option_for_now(key, &value) {
                Ok(()) => {
                    done.insert(key.clone());
                    if back {
                        tracing::info!("{shown}: {} is {value} again, as before the profile", o.label);
                    } else {
                        tracing::info!("{shown}: {} is {value} while the profile runs", o.label);
                    }
                    // What the device changed along with it.
                    for (other, is) in values(device) {
                        let Some(was) = before.get(&other).filter(|was| other != *key && **was != is) else { continue };
                        along.insert(other.clone());
                        match notes.get_mut(&other) {
                            Some(h) => {
                                h.set = is;
                                if !want.contains_key(&other) {
                                    h.by = Some(key.clone());
                                }
                            }
                            None if back => {}
                            None => {
                                notes.insert(other, Held { by: Some(key.clone()), ..Held::new(was.clone(), is) });
                            }
                        }
                    }
                }
                Err(DeviceError::Unsupported(why)) if back => {
                    // As long as something else isn't back, that may be why.
                    if failed.is_none() && !notes.get(key).is_some_and(|h| h.by.is_some()) {
                        tracing::warn!("{shown}: {} can't be set back to {value}: {why}", o.label);
                        notes.remove(key);
                    }
                }
                Err(DeviceError::Unsupported(why)) => {
                    tracing::warn!("{shown}: {} can't be {value} while the profile runs: {why}", o.label);
                    self.leave(name, key, &want[key], Left::Refused(why));
                    if let Some(h) = notes.get_mut(key) {
                        (h.set, h.may) = (before.get(key).cloned().unwrap_or(Value::Null), None);
                    }
                }
                Err(e) => {
                    tracing::debug!("{shown}: {} = {value} for now: {e}", o.label);
                    let gone = matches!(e, DeviceError::Disconnected | DeviceError::NotAnswering(_));
                    failed = Some(e);
                    if gone {
                        break;
                    }
                }
            }
        }
        // Read again: what the device made of it.
        if !done.is_empty() && failed.is_none() {
            match device.refresh_for_now() {
                Ok(()) => failed = settle_read(notes, &done, &to_put_back, &values(device), shown),
                Err(e) => failed = Some(e),
            }
        }
        self.keep(name, notes)?;
        failed.map_or(Ok(()), Err)
    }

    /// A setting the user changes for good, while a profile may have set others for
    /// now: the device may save all it has, so its own values are put back first, and
    /// nothing is changed when that fails.
    pub(super) fn change(&self, device: &mut dyn Device, key: &str, value: &Value) -> DeviceResult<()> {
        let name = device.itself();
        if !self.holds(&name) {
            return device.set_option(key, value);
        }
        let back = self.bring(device, &Values::new(), false);
        if back.is_err() || self.holds(&name) {
            let why = back.err().map(|e| format!(": {e}")).unwrap_or_default();
            return Err(DeviceError::Protocol(format!(
                "nothing was saved: what the running profile set couldn't be put back first{why}"
            )));
        }
        let changed = device.set_option(key, value);
        let want = self.wish(&name);
        if let (Ok(()), Some(wish)) = (&changed, want.get(key)) {
            self.leave(&name, key, wish, Left::Theirs);
        }
        if let Err(e) = self.bring(device, &want, false) {
            tracing::debug!("{}: the profile's values after a change: {e}", device.info().said());
        }
        changed
    }

    /// Puts the device's own values back, as Candela lets go of it.
    pub(super) fn let_go(&self, device: &mut dyn Device) {
        if self.holds(&device.itself())
            && let Err(e) = self.bring(device, &Values::new(), false)
        {
            tracing::info!("{}: its own settings go back at the next start: {e}", device.info().said());
        }
    }

    /// What is wanted of the device called `name` now.
    fn wish(&self, name: &str) -> Values {
        let i = self.lock();
        i.wish.as_ref().map(|w| i.of(w, name)).unwrap_or_default()
    }

    fn leave(&self, name: &str, key: &str, wish: &Value, why: Left) {
        self.lock().left.insert((name.into(), key.into()), (wish.clone(), why));
    }

    fn is_left(&self, name: &str, key: &str, wish: &Value) -> bool {
        self.lock().left.get(&(name.into(), key.into())).is_some_and(|(w, _)| w == wish)
    }

    /// Tries at values the device doesn't take are over: they are left alone.
    fn give_up(&self, name: &str, why: &Stuck) {
        let want = self.wish(name);
        let mut i = self.lock();
        let open: Vec<String> = i.on.get(name).into_iter().flatten().filter(|(_, h)| h.may.is_some()).map(|(k, _)| k.clone()).collect();
        for key in open {
            if let Some(w) = want.get(&key) {
                i.left.insert((name.into(), key), (w.clone(), Left::Refused(why.to_string())));
            }
        }
    }

    /// Keeps the notes of the device called `name`, on disk too if they changed.
    fn keep(&self, name: &str, notes: &Notes) -> DeviceResult<()> {
        let copy = {
            let mut i = self.lock();
            if i.on.get(name).map_or(notes.is_empty(), |n| n == notes) {
                return Ok(());
            }
            if notes.is_empty() {
                i.on.remove(name);
            } else {
                i.on.insert(name.into(), notes.clone());
            }
            self.copy(&mut i)
        };
        self.write(copy).map_err(DeviceError::Protocol)
    }

    /// The journal as it is now, for [`ForNow::write`] (none: it stays in memory).
    fn copy(&self, i: &mut Inner) -> Option<Unwritten> {
        self.journal.as_ref()?;
        i.version += 1;
        let stored = (!i.on.is_empty() || !i.names.is_empty())
            .then(|| Stored { version: 1, devices: i.on.clone(), names: i.names.clone() });
        Some(Unwritten { version: i.version, stored })
    }

    /// Writes a copy of the journal, unless a newer one is on disk already.
    fn write(&self, copy: Option<Unwritten>) -> Result<(), String> {
        let (Some(path), Some(copy)) = (&self.journal, copy) else { return Ok(()) };
        let mut written = self.written.lock().unwrap_or_else(PoisonError::into_inner);
        if *written >= copy.version {
            return Ok(());
        }
        *written = copy.version;
        let done = match copy.stored {
            None => match candela_games::files::remove(path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            },
            Some(stored) => {
                let text = serde_json::to_vec_pretty(&stored).map_err(|e| e.to_string())?;
                candela_games::files::write(path, &text)
            }
        };
        done.map_err(|e| format!("writing {}: {e}", path.display()))
    }

    /// Holds the writers' lock, as a write that waits for a slow disk.
    #[cfg(test)]
    pub(super) fn slow_disk(&self) -> MutexGuard<'_, u64> {
        self.written.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Takes what the device reads back after the options `done` were set into the notes.
/// `Err`: an own value isn't on it.
fn settle_read(
    notes: &mut Notes,
    done: &BTreeSet<String>,
    back: &BTreeSet<String>,
    now: &Values,
    shown: &str,
) -> Option<DeviceError> {
    let mut failed = None;
    for key in done {
        let Some(is) = now.get(key) else { continue };
        let by = notes.get(key).is_some_and(|h| h.by.is_some());
        let Some(h) = notes.get_mut(key) else { continue };
        if back.contains(key) || by {
            if *is == h.before || h.blind {
                notes.remove(key);
            } else {
                failed = Some(DeviceError::Protocol(format!("{shown} still has {is} for {key}")));
            }
            continue;
        }
        let before = h.may.take();
        if *is == h.asked {
            h.set = is.clone();
            h.blind = false;
        } else if before.as_ref() == Some(is) {
            tracing::debug!("{shown}: {key} still reads {is} right after it was set for now");
            h.blind = true;
        } else {
            h.set = is.clone();
        }
    }
    failed
}

/// The options that can be set for now, with the values the device has.
fn values(device: &dyn Device) -> Values {
    device.options().into_iter().filter(|o| o.for_now && !o.value.is_null()).map(|o| (o.key, plain(&o.value))).collect()
}

/// A value as [`DeviceOption::fit`] writes it.
fn plain(v: &Value) -> Value {
    v.as_f64().map_or_else(|| v.clone(), plain_number)
}

/// What an earlier run left; a file that can't be read is set aside.
fn read_journal(path: &Path) -> Option<Stored> {
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) => {
            if e.kind() != std::io::ErrorKind::NotFound {
                tracing::warn!("devices: reading the journal {}: {e}", path.display());
            }
            return None;
        }
    };
    serde_json::from_slice(&bytes)
        .map_err(|e| {
            tracing::warn!("devices: the journal {} can't be read ({e}); set aside", path.display());
            let _ = candela_core::files::rename(path, &path.with_extension("json.bad"));
        })
        .ok()
}

/// When a worker next brings its device to what is wanted.
#[derive(Debug, Default)]
pub(super) struct Keeper {
    due: Option<Instant>,
    /// More than a look: something changed.
    told: bool,
    /// [`Device::times_back`] at the last round.
    seen: u32,
    /// Rounds in a row in which it answered and not all got through.
    tries: u32,
    /// It was logged that it waits.
    said: bool,
}

impl Keeper {
    /// Something changed: the wish, or the device was started or left alone for a while.
    pub fn tell(&mut self, now: Instant) {
        *self = Self { due: Some(now), told: true, seen: self.seen, ..Self::default() };
    }

    /// Once it is due, brings `device` to what is wanted. Only while Candela drives it.
    pub fn round(&mut self, store: &ForNow, device: &mut dyn Device, now: Instant) {
        let seen = device.times_back();
        if std::mem::replace(&mut self.seen, seen) != seen {
            self.tell(now);
        }
        if self.due.is_none_or(|at| now < at) {
            return;
        }
        let name = device.itself();
        let want = {
            let mut i = store.lock();
            i.settle(now);
            if let Some((_, at)) = i.next {
                // As soon as that counts. (What is on the device stays until then.)
                self.due = Some(at);
                return;
            }
            // Not told yet what runs: what an earlier run set stays until then.
            let Some(wish) = &i.wish else {
                self.due = None;
                return;
            };
            i.of(wish, &name)
        };
        let look = !std::mem::take(&mut self.told);
        self.due = match store.bring(device, &want, look) {
            Ok(()) => {
                (self.tries, self.said) = (0, false);
                (!want.is_empty()).then_some(now + CHECK)
            }
            Err(e) => {
                self.told = !look;
                if !std::mem::replace(&mut self.said, true) {
                    tracing::info!("{}: its settings for the profile wait: {e}", device.info().said());
                }
                // One that answers and refuses a value won't change its mind.
                self.tries = if matches!(e, Stuck::Open(_)) { self.tries + 1 } else { 0 };
                if self.tries >= TRIES {
                    store.give_up(&name, &e);
                }
                Some(now + if self.tries > TRIES { CHECK } else { AGAIN })
            }
        };
    }
}
