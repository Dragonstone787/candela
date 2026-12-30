//! How many stored writes the devices that only take lighting that stands still have
//! used ([`candela_core::OutputMode::Still`]), kept in [`STILL_FILE`] next to the
//! settings, so that a restart of the service, of a device's worker or of the PC gives
//! no fresh allowance: only time does.
//!
//! Each device (by its id, which stays the same across restarts) may take
//! [`STILL_BURST`] stored writes at once; then one comes back every [`MAY_STORE_REFILL`],
//! or every [`STORES_REFILL`] for one that stores every change for certain. A change
//! costs what its driver says ([`StillWear::writes`]). The times are the wall clock's,
//! which goes on while Candela or the PC is off; one that went back gives nothing back,
//! and a time later than now (kept while the date was ahead) counts as now.
//!
//! The file is written whole, through a temporary one. One that can't be read is set
//! aside (`.bad`) and a new one started that holds when: every device counts as used up
//! from that time, the careful side, and not from each later start.

use candela_core::StillWear;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The file's name, in Candela's settings folder.
pub const STILL_FILE: &str = "still-writes.json";

/// Stored writes a device may take in quick succession.
pub(super) const STILL_BURST: u32 = 60;
/// One comes back this often for a device that may store each change. Flash may take
/// only some 10,000 rewrites: a scene that a script or a rule flips back and forth all
/// day long comes to 144 a day.
pub(super) const MAY_STORE_REFILL: Duration = Duration::from_secs(600);
/// The same for a device that stores every change for certain: 24 a day.
pub(super) const STORES_REFILL: Duration = Duration::from_secs(3600);

/// What one device has used.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Used {
    /// Stored writes of [`STILL_BURST`] that haven't come back yet.
    writes: u32,
    /// Since when they come back, in seconds since 1970.
    since: Option<u64>,
}

#[derive(Serialize, Deserialize)]
struct Stored {
    version: u32,
    devices: BTreeMap<String, Used>,
    /// The file before this one couldn't be read, at this time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    unknown_since: Option<u64>,
}

#[derive(Default)]
struct Inner {
    devices: BTreeMap<String, Used>,
    /// The file couldn't be read, at this time: every device not counted since starts
    /// used up from then.
    unknown: Option<u64>,
}

/// The record, shared by the device workers of one service.
#[derive(Default)]
pub struct StillRecord {
    inner: Mutex<Inner>,
    /// `None`: in memory only (tests).
    path: Option<PathBuf>,
}

fn seconds(t: SystemTime) -> u64 {
    t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn refill(wear: StillWear) -> u64 {
    if wear.stores { STORES_REFILL } else { MAY_STORE_REFILL }.as_secs()
}

/// What a change costs, as the record counts it.
fn cost(wear: StillWear) -> u32 {
    wear.writes.clamp(1, STILL_BURST)
}

impl Used {
    /// Gives back what came back by `now`. A time later than now (written while the
    /// date was ahead) counts as now, or nothing came back before that day.
    fn refilled(mut self, wear: StillWear, now: u64) -> Self {
        if let Some(since) = self.since.map(|since| since.min(now)) {
            let every = refill(wear);
            let back = now.saturating_sub(since) / every;
            self.writes = self.writes.saturating_sub(back.min(u64::from(u32::MAX)) as u32);
            self.since = (self.writes > 0).then(|| since + back * every);
        }
        self
    }

    /// When a change of `wear` may go out, if not now.
    fn free_at(&self, wear: StillWear) -> Option<u64> {
        let short = (self.writes + cost(wear)).checked_sub(STILL_BURST).filter(|&n| n > 0)?;
        Some(self.since.unwrap_or_default() + u64::from(short) * refill(wear))
    }
}

impl StillRecord {
    /// The record kept in `path` (`None`: in memory), as an earlier run left it.
    pub fn new(path: Option<PathBuf>) -> Self {
        Self::open(path, SystemTime::now())
    }

    fn open(path: Option<PathBuf>, now: SystemTime) -> Self {
        let now = seconds(now);
        let mut inner = Inner::default();
        let mut start_over = false;
        if let Some(path) = &path {
            match read(path) {
                Ok(stored) => {
                    // Times later than now (the date was ahead) count as now.
                    inner.devices = stored.devices;
                    for used in inner.devices.values_mut() {
                        used.since = used.since.map(|since| since.min(now));
                    }
                    // Once every device would have all of it back, the time says nothing more.
                    let all_back = u64::from(STILL_BURST) * STORES_REFILL.as_secs();
                    inner.unknown = stored
                        .unknown_since
                        .map(|at| at.min(now))
                        .filter(|&at| now < at.saturating_add(all_back));
                }
                Err(Unread { why, bytes }) => {
                    let aside = path.with_extension("json.bad");
                    let kept = bytes.is_some_and(|b| candela_games::files::write(&aside, &b).is_ok());
                    tracing::warn!(
                        "devices: {} can't be read ({why}); a new one is started, and devices that only take \
                         still lighting start with their allowance used up",
                        path.display()
                    );
                    if kept {
                        tracing::warn!("devices: what was in it is kept as {}", aside.display());
                    }
                    inner.unknown = Some(now);
                    start_over = true;
                }
            }
        }
        let record = Self { inner: Mutex::new(inner), path };
        if start_over {
            // At once, so that the next start counts from this time and not from its own.
            if let Err(e) = record.write(&record.lock()) {
                tracing::warn!("devices: {e}");
            }
        }
        record
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// What device `id` has used by `now`.
    fn used(inner: &mut Inner, id: &str, wear: StillWear, now: u64) -> Used {
        let unknown = inner.unknown.map(|at| Used { writes: STILL_BURST, since: Some(at) });
        let used = inner.devices.get(id).copied().or(unknown).unwrap_or_default().refilled(wear, now);
        inner.devices.insert(id.to_string(), used);
        used
    }

    /// Whether a change of device `id` that costs `wear` may go out at `now`.
    pub(super) fn allows(&self, id: &str, wear: StillWear, now: SystemTime) -> bool {
        self.free_at(id, wear, now).is_none()
    }

    /// When the next change of device `id` may go out, if not at `now`.
    pub(super) fn free_at(&self, id: &str, wear: StillWear, now: SystemTime) -> Option<SystemTime> {
        let mut inner = self.lock();
        let at = Self::used(&mut inner, id, wear, seconds(now)).free_at(wear)?;
        Some(UNIX_EPOCH + Duration::from_secs(at))
    }

    /// Counts a change of device `id` at `now` (also one that fails: the device may have
    /// it), and keeps the record. Whether the allowance is used up by it.
    pub(super) fn wrote(&self, id: &str, wear: StillWear, now: SystemTime) -> bool {
        let now = seconds(now);
        let mut inner = self.lock();
        let mut used = Self::used(&mut inner, id, wear, now);
        used.writes = (used.writes + cost(wear)).min(STILL_BURST);
        used.since.get_or_insert(now);
        inner.devices.insert(id.to_string(), used);
        if let Err(e) = self.write(&inner) {
            tracing::warn!("devices: {e}");
        }
        used.free_at(wear).is_some()
    }

    /// Writes the record.
    fn write(&self, inner: &Inner) -> Result<(), String> {
        let Some(path) = self.path.as_deref() else {
            return Ok(());
        };
        let devices = inner.devices.iter().filter(|(_, u)| u.writes > 0).map(|(id, u)| (id.clone(), *u)).collect();
        let stored = Stored { version: 1, devices, unknown_since: inner.unknown };
        let text = serde_json::to_vec_pretty(&stored).map_err(|e| e.to_string())?;
        candela_games::files::write(path, &text).map_err(|e| format!("writing {}: {e}", path.display()))
    }
}

/// A file that can't be read: why, and what is in it if that much could be read.
struct Unread {
    why: String,
    bytes: Option<Vec<u8>>,
}

/// What an earlier run left: nothing if there is no file yet.
fn read(path: &Path) -> Result<Stored, Unread> {
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Ok(Stored { version: 1, devices: BTreeMap::new(), unknown_since: None });
        }
        Err(e) => return Err(Unread { why: e.to_string(), bytes: None }),
    };
    let why = match serde_json::from_slice::<Stored>(&bytes) {
        Ok(stored) if stored.version == 1 => return Ok(stored),
        Ok(stored) => format!("version {} isn't known", stored.version),
        Err(e) => e.to_string(),
    };
    Err(Unread { why, bytes: Some(bytes) })
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAY: StillWear = StillWear::MAY_STORE;
    const STORES: StillWear = StillWear::STORES;

    fn at(s: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(1_800_000_000 + s)
    }

    /// Changes that go out one a second from `from` until the allowance stops them.
    fn burst(r: &StillRecord, id: &str, wear: StillWear, from: u64) -> u64 {
        let mut n = 0;
        while r.allows(id, wear, at(from + n)) {
            r.wrote(id, wear, at(from + n));
            n += 1;
            assert!(n <= 100);
        }
        n
    }

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("candela-still-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn sixty_at_once_then_one_every_ten_minutes() {
        let r = StillRecord::default();
        assert_eq!(burst(&r, "lamp", MAY, 0), 60);
        assert_eq!(r.free_at("lamp", MAY, at(60)), Some(at(600)));
        assert!(!r.allows("lamp", MAY, at(599)));
        assert_eq!(burst(&r, "lamp", MAY, 600), 1);
        assert_eq!(r.free_at("lamp", MAY, at(601)), Some(at(1200)));
        // Every other device has its own.
        assert_eq!(burst(&r, "other", MAY, 60), 60);
        // Ten hours later all have come back.
        assert_eq!(burst(&r, "lamp", MAY, 36_600), 60);
        // All day long, a change every two seconds: 144 a day, 24 for a device that
        // stores every change for certain.
        for (wear, a_day) in [(MAY, 144), (STORES, 24)] {
            let r = StillRecord::default();
            burst(&r, "x", wear, 0);
            let day = (100..100 + 86_400).step_by(2);
            let n = day
                .filter(|&t| {
                    let free = r.allows("x", wear, at(t));
                    if free {
                        r.wrote("x", wear, at(t));
                    }
                    free
                })
                .count();
            assert_eq!(n, a_day);
        }
    }

    #[test]
    fn a_device_that_stores_for_certain_gets_one_an_hour() {
        let r = StillRecord::default();
        assert_eq!(burst(&r, "g6", STORES, 0), 60);
        assert!(!r.allows("g6", STORES, at(600)), "not after ten minutes");
        assert_eq!(r.free_at("g6", STORES, at(600)), Some(at(3600)));
        assert_eq!(burst(&r, "g6", STORES, 3600), 1);
        assert_eq!(burst(&r, "g6", STORES, 3601), 0);
        assert_eq!(burst(&r, "g6", STORES, 3 * 3600), 2);
    }

    #[test]
    fn a_change_that_costs_three_uses_the_allowance_three_times_as_fast() {
        let r = StillRecord::default();
        let card = MAY.costing(3);
        assert_eq!(burst(&r, "card", card, 0), 20);
        // Three writes have to come back for the next.
        assert_eq!(r.free_at("card", card, at(20)), Some(at(1800)));
        assert!(!r.allows("card", card, at(1200)));
        assert_eq!(burst(&r, "card", card, 1800), 1);
        assert_eq!(StillWear::STORES.costing(0).writes, 1);
    }

    #[test]
    fn the_count_is_read_back_after_a_restart() {
        let path = dir("restart").join(STILL_FILE);
        let r = StillRecord::open(Some(path.clone()), at(0));
        assert_eq!(burst(&r, "yeelight:15243f", MAY, 0), 60);
        assert_eq!(burst(&r, "g6", STORES, 0), 60);
        drop(r);
        // The service starts again: no fresh allowance.
        let r = StillRecord::open(Some(path.clone()), at(100));
        assert!(!r.allows("yeelight:15243f", MAY, at(100)));
        assert_eq!(burst(&r, "yeelight:15243f", MAY, 600), 1);
        assert!(!r.allows("g6", STORES, at(1000)));
        assert!(r.allows("new", MAY, at(1000)));
        // Only time does: the PC was off for a day.
        let r = StillRecord::open(Some(path.clone()), at(86_400));
        assert_eq!(burst(&r, "g6", STORES, 86_400), 24);
        // A clock that went back gives nothing back.
        let r = StillRecord::open(Some(path), at(0));
        assert!(!r.allows("g6", STORES, at(0)));
    }

    #[test]
    fn a_date_that_was_ahead_holds_nothing_back_once_it_is_right_again() {
        const YEAR: u64 = 400 * 86_400;
        let r = StillRecord::default();
        assert_eq!(burst(&r, "lamp", MAY, YEAR), 60);
        // The clock is set back: ten minutes later one has come back, not in a year.
        assert_eq!(r.free_at("lamp", MAY, at(0)), Some(at(600)));
        assert_eq!(burst(&r, "lamp", MAY, 600), 1);
        // The same from the file, after a restart.
        let path = dir("ahead").join(STILL_FILE);
        let r = StillRecord::open(Some(path.clone()), at(YEAR));
        assert_eq!(burst(&r, "card", MAY, YEAR), 60);
        drop(r);
        let r = StillRecord::open(Some(path), at(0));
        assert!(!r.allows("card", MAY, at(599)));
        assert_eq!(burst(&r, "card", MAY, 600), 1);
    }

    #[test]
    fn a_broken_file_is_set_aside_and_counts_as_used_up_from_then() {
        const BROKEN: &[u8] = b"{\"version\":1,\"devices\":{\"lamp\":";
        let path = dir("broken").join(STILL_FILE);
        let aside = path.with_extension("json.bad");
        std::fs::write(&path, BROKEN).unwrap();
        let r = StillRecord::open(Some(path.clone()), at(0));
        assert!(!r.allows("lamp", MAY, at(0)) && !r.allows("other", STORES, at(0)));
        assert_eq!(std::fs::read(&aside).unwrap(), BROKEN, "kept for a look");
        // A start five minutes later counts from the first one, not from its own, and
        // sets nothing aside again.
        std::fs::remove_file(&aside).unwrap();
        let r = StillRecord::open(Some(path.clone()), at(300));
        assert!(!aside.exists());
        assert!(!r.allows("lamp", MAY, at(599)) && !r.allows("other", STORES, at(3599)));
        assert!(r.allows("lamp", MAY, at(600)), "time gives it back");
        r.wrote("lamp", MAY, at(600));
        assert!(!r.allows("lamp", MAY, at(601)));
        // The count of the device goes on from there, and one not seen yet still counts
        // from the first start.
        let r = StillRecord::open(Some(path.clone()), at(700));
        assert!(!r.allows("lamp", MAY, at(1199)) && r.allows("lamp", MAY, at(1200)));
        assert!(!r.allows("other", STORES, at(3599)) && r.allows("other", STORES, at(3600)));
        assert_eq!(burst(&r, "third", MAY, 6000), 10);
        // Sixty hours on every device would have all of it back: the time goes.
        let r = StillRecord::open(Some(path.clone()), at(60 * 3600));
        assert_eq!(burst(&r, "fourth", STORES, 60 * 3600), 60);
        assert!(!std::fs::read_to_string(&path).unwrap().contains("unknown_since"));
        // So is one of a version that isn't known.
        std::fs::write(&path, b"{\"version\":2,\"devices\":{}}").unwrap();
        let r = StillRecord::open(Some(path.clone()), at(0));
        assert!(!r.allows("lamp", MAY, at(0)));
        assert_eq!(std::fs::read(&aside).unwrap(), b"{\"version\":2,\"devices\":{}}");
        assert!(std::fs::read_to_string(&path).unwrap().contains("\"version\": 1"));
    }

    #[test]
    fn a_file_that_cant_be_opened_counts_as_used_up_too() {
        // A folder in the file's place: nothing to read, nothing to keep, and nothing
        // can be written over it.
        let path = dir("unread").join(STILL_FILE);
        std::fs::create_dir_all(path.join("x")).unwrap();
        let r = StillRecord::open(Some(path.clone()), at(0));
        assert!(!r.allows("lamp", MAY, at(0)) && r.allows("lamp", MAY, at(600)));
        r.wrote("lamp", MAY, at(600));
        assert!(path.is_dir() && !path.with_extension("json.bad").exists());
    }
}
