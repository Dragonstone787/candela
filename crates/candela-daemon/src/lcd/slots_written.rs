//! Flash slots whose writing didn't end well, kept on disk (`lcd-slots-written.json`
//! beside the settings): a slot is noted before its first erase message goes out and
//! taken off after the write or erase worked.
//!
//! What a noted slot holds is unknown, and a broken picture can crash the panel's
//! decoder. While a slot is noted the screen never shows it: it shows its built-in
//! wallpaper 1 instead, and the page asks to store a picture in it again or to erase
//! it. Being on disk, a note outlasts a panel that left USB half-way, sleep and a
//! power cut.

use crate::state::lock;
use candela_games::files;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// The largest file read.
const MAX_FILE: u64 = 64 << 10;

/// The noted slots, by screen id.
pub struct SlotsWritten {
    /// `None`: kept in memory only (tests).
    path: Option<PathBuf>,
    noted: Mutex<BTreeMap<String, BTreeSet<u8>>>,
}

impl SlotsWritten {
    /// The notes kept at `path`, read now.
    pub fn new(path: PathBuf) -> Self {
        let noted = files::read_text(&path, MAX_FILE)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        Self { path: Some(path), noted: Mutex::new(noted) }
    }

    /// Notes kept in memory only.
    #[cfg(test)]
    pub fn in_memory() -> Self {
        Self { path: None, noted: Mutex::default() }
    }

    /// The file for `config_path`'s notes: beside it.
    pub fn path_for(config_path: &Path) -> PathBuf {
        config_path.parent().unwrap_or(Path::new(".")).join("lcd-slots-written.json")
    }

    /// Notes that slot `slot` of screen `screen` is being written. An error when it
    /// can't be kept: then nothing may be written.
    pub fn begin(&self, screen: &str, slot: u8) -> std::io::Result<()> {
        let mut noted = lock(&self.noted);
        let before = noted.clone();
        noted.entry(screen.to_string()).or_default().insert(slot);
        let r = self.save(&noted);
        if r.is_err() {
            *noted = before;
        }
        r
    }

    /// The slot was written or erased: it holds what Candela put there.
    pub fn done(&self, screen: &str, slot: u8) {
        let mut noted = lock(&self.noted);
        let Some(slots) = noted.get_mut(screen) else { return };
        if !slots.remove(&slot) {
            return;
        }
        if slots.is_empty() {
            noted.remove(screen);
        }
        if let Err(e) = self.save(&noted) {
            // Then the slot stays hidden after a restart until it is written again.
            tracing::warn!("forgetting that slot {:?} was being written: {e}", u32::from(slot) + 1);
        }
    }

    /// The slots of `screen` whose content is unknown.
    pub fn of(&self, screen: &str) -> Vec<u8> {
        lock(&self.noted).get(screen).map(|s| s.iter().copied().collect()).unwrap_or_default()
    }

    fn save(&self, noted: &BTreeMap<String, BTreeSet<u8>>) -> std::io::Result<()> {
        let Some(path) = &self.path else { return Ok(()) };
        if noted.is_empty() {
            return match files::remove(path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            };
        }
        let text = serde_json::to_vec_pretty(noted).map_err(std::io::Error::other)?;
        files::write(path, &text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slot_being_written_is_remembered_by_the_next_start_until_it_worked() {
        let dir = std::env::temp_dir().join(format!("candela-slots-written-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = SlotsWritten::path_for(&dir.join("config.json"));
        let notes = SlotsWritten::new(path.clone());
        notes.begin("asus:panel", 0).unwrap();
        notes.begin("asus:panel", 2).unwrap();
        // As after a power cut: read afresh.
        let notes = SlotsWritten::new(path.clone());
        assert_eq!((notes.of("asus:panel"), notes.of("other")), (vec![0, 2], vec![]));
        notes.done("asus:panel", 0);
        notes.done("asus:panel", 2);
        assert!(notes.of("asus:panel").is_empty() && !path.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
