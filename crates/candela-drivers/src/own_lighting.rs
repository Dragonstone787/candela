//! The own lighting of devices that can only be asked for what they show now.
//!
//! Some drivers read a device's own lighting at start and put it back at stop. After
//! a crash or a kill the device may still show Candela's colours, and that read would
//! take them for its own. So such a driver keeps here, just before its first change,
//! what the device had, and removes it once a stop has put it back. A record found at
//! start means the last session ended without that.
//!
//! On disk in [`FILE`] in the folder [`set_state_dir`] names (next to the
//! configuration), written only when a record changes: about once per session, not
//! per frame. Without a folder the records live as long as Candela runs.
//!
//! A record this run keeps for a device it runs ([`OwnLighting::runs`]) is told from one
//! a run before left, or a stop left owed ([`OwnLighting::leave`]): a handle of the same
//! device opened again (a Reconnect, a device lost and found) goes on with it.

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

/// The records' file, in the state folder.
pub const FILE: &str = "own-lighting.json";

/// Writes a file atomically (`candela_games::files::write_private` in the service).
pub type WriteFile = fn(&Path, &[u8]) -> io::Result<()>;

/// The records, by a key of the driver's choice. A clone shares them.
#[derive(Clone, Default)]
pub(crate) struct OwnLighting(Arc<Mutex<Records>>);

#[derive(Default)]
struct Records {
    disk: Option<(PathBuf, WriteFile)>,
    by_key: BTreeMap<String, Value>,
    /// The keys this run keeps for devices it runs (not on disk).
    running: BTreeSet<String>,
}

/// Keeps the records in `dir` from now on, starting from those already there. Called
/// once, before any device is opened.
pub fn set_state_dir(dir: &Path, write: WriteFile) {
    *OwnLighting::service().lock() = Records::load(dir, write);
}

impl Records {
    fn load(dir: &Path, write: WriteFile) -> Self {
        let file = dir.join(FILE);
        let by_key = match std::fs::read(&file) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|e| {
                tracing::warn!("{}: not readable ({e}); starting without it", file.display());
                BTreeMap::new()
            }),
            Err(_) => BTreeMap::new(),
        };
        Self { disk: Some((file, write)), by_key, running: BTreeSet::new() }
    }

    fn save(&self) {
        let Some((file, write)) = &self.disk else { return };
        let done = serde_json::to_vec(&self.by_key)
            .map_err(io::Error::other)
            .and_then(|bytes| write(file, &bytes));
        if let Err(e) = done {
            tracing::warn!(
                "can't write {} ({e}): devices' own lighting is kept only while Candela runs",
                file.display()
            );
        }
    }
}

impl OwnLighting {
    /// The service's records. Drivers built in tests use a `default()` of their own.
    pub(crate) fn service() -> Self {
        static SERVICE: OnceLock<OwnLighting> = OnceLock::new();
        SERVICE.get_or_init(Self::default).clone()
    }

    fn lock(&self) -> MutexGuard<'_, Records> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The record of `key`, if there is one.
    pub(crate) fn kept<T: DeserializeOwned>(&self, key: &str) -> Option<T> {
        let value = self.lock().by_key.get(key).cloned()?;
        serde_json::from_value(value).ok()
    }

    /// Keeps `own` for `key`, of a device this run runs; the file is written only when
    /// that changes something.
    pub(crate) fn keep<T: Serialize>(&self, key: &str, own: &T) {
        let Ok(value) = serde_json::to_value(own) else { return };
        let mut records = self.lock();
        records.running.insert(key.to_string());
        if records.by_key.get(key) != Some(&value) {
            records.by_key.insert(key.to_string(), value);
            records.save();
        }
    }

    /// Removes the record of `key`: the device shows its own lighting again.
    pub(crate) fn put_back(&self, key: &str) {
        let mut records = self.lock();
        records.running.remove(key);
        if records.by_key.remove(key).is_some() {
            records.save();
        }
    }

    /// The record of `key` stays for the next opening: a stop couldn't put the lighting
    /// back.
    pub(crate) fn leave(&self, key: &str) {
        self.lock().running.remove(key);
    }

    /// Whether this run keeps the record of `key` for a device it runs: one of its handles
    /// was lost or opened again without a stop.
    pub(crate) fn runs(&self, key: &str) -> bool {
        self.lock().running.contains(key)
    }

    /// The same records as a run after this one finds them (a crash, a restart).
    #[cfg(test)]
    pub(crate) fn restarted(&self) -> Self {
        let by_key = self.lock().by_key.clone();
        Self(Arc::new(Mutex::new(Records { by_key, ..Records::default() })))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn a_record_outlives_a_restart_until_the_lighting_was_put_back() {
        static WRITES: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("candela-own-lighting-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let open = || {
            OwnLighting(Arc::new(Mutex::new(Records::load(&dir, |p, b| {
                WRITES.fetch_add(1, Ordering::Relaxed);
                std::fs::write(p, b)
            }))))
        };
        let own = open();
        assert_eq!(own.kept::<[u8; 3]>("mouse"), None);
        own.keep("mouse", &[1u8, 2, 3]);
        own.keep("mouse", &[1u8, 2, 3]);
        assert_eq!(WRITES.load(Ordering::Relaxed), 1, "unchanged: not written again");
        // The service was killed: the next one finds it.
        let own = open();
        assert_eq!(own.kept("mouse"), Some([1u8, 2, 3]));
        own.put_back("mouse");
        own.put_back("mouse");
        assert_eq!(WRITES.load(Ordering::Relaxed), 2);
        assert_eq!(open().kept::<[u8; 3]>("mouse"), None);
        // A damaged file is no reason to fail.
        std::fs::write(dir.join(FILE), "{").unwrap();
        assert_eq!(open().kept::<[u8; 3]>("mouse"), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
