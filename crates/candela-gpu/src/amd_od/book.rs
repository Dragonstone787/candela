//! What Candela keeps about each AMD card for one boot of the PC: the stock
//! highest core and memory clocks (the kernel states none), whether Candela set
//! the performance level to `manual`, and the values to stage again after a
//! commit that failed. The kernel keeps written overdrive values and the level
//! until reboot, so these must outlive the backend (the service closes idle
//! drivers and opens them again) and Candela itself (a restart in the same
//! boot), and must not outlive the boot.
//!
//! On disk in [`FILE`] in the folder [`crate::set_state_dir`] names (next to
//! the configuration), with the boot it belongs to (Linux's boot id): a file of
//! another boot is ignored and replaced. Without a folder or a boot id the book
//! lives in memory only, as long as Candela runs.

use super::OdCommand;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

/// The book's file, in the state folder.
pub const FILE: &str = "gpu-amd-boot.json";

/// Where a stock value came from, weakest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub(crate) enum Source {
    /// The value read first in this boot, before Candela wrote anything.
    FirstRead,
    /// Another Candela record (the automatic tuning's journal): wins over the
    /// first reading.
    Record,
    /// The table read right after AMD's reset (`r`, `c`): the kernel's own
    /// stock (description 10); nothing replaces it in this boot.
    Reset,
}

/// What the book knows of one card, by its id (`amdgpu:` and its PCI slot).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct CardRecord {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub core: Option<(f64, Source)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory: Option<(f64, Source)>,
    /// Candela set the performance level to `manual` (description 3.3).
    #[serde(default)]
    pub manual: bool,
    /// A commit failed: the values to stage again with the next command (the
    /// card's values as read before the failed one).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restage: Option<Vec<OdCommand>>,
}

/// Which stock clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Clock {
    Core,
    Memory,
}

#[derive(Default, Serialize, Deserialize)]
struct BookFile {
    boot: String,
    #[serde(default)]
    cards: BTreeMap<String, CardRecord>,
}

/// The book of every card, shared by every backend this process opens.
pub(crate) struct Book {
    /// The file and this boot's id; `None`: memory only.
    disk: Option<(PathBuf, String)>,
    cards: Mutex<BTreeMap<String, CardRecord>>,
    /// A memory stock offered by a record, as the offset range's low end
    /// (the table's range is needed to turn it into a clock): by card.
    memory_hints: Mutex<BTreeMap<String, (f64, f64)>>,
    /// The file couldn't be written once already (said once).
    warned: Mutex<bool>,
}

impl Book {
    /// A book kept in `file` for boot `boot`, or in memory only.
    pub(crate) fn at(file: Option<PathBuf>, boot: Option<String>) -> Self {
        let disk = file.zip(boot);
        let cards = disk
            .as_ref()
            .and_then(|(f, boot)| {
                let text = std::fs::read_to_string(f).ok()?;
                let saved: BookFile = serde_json::from_str(&text)
                    .map_err(|e| tracing::warn!("GPU: {} isn't readable ({e}); starting it again", f.display()))
                    .ok()?;
                (saved.boot == *boot).then_some(saved.cards)
            })
            .unwrap_or_default();
        Self { disk, cards: Mutex::new(cards), memory_hints: Mutex::new(BTreeMap::new()), warned: Mutex::new(false) }
    }

    fn lock(&self) -> MutexGuard<'_, BTreeMap<String, CardRecord>> {
        self.cards.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Writes the book to its file, whole.
    fn save(&self, cards: &BTreeMap<String, CardRecord>) {
        let Some((file, boot)) = &self.disk else { return };
        let book = BookFile { boot: boot.clone(), cards: cards.clone() };
        let done = serde_json::to_string(&book)
            .map_err(std::io::Error::other)
            .and_then(|text| candela_core::files::write(file, text.as_bytes()));
        if let Err(e) = done {
            let mut warned = self.warned.lock().unwrap_or_else(|e| e.into_inner());
            if !*warned {
                *warned = true;
                tracing::warn!(
                    "GPU: can't write {} ({e}): AMD stock clocks are kept only while Candela runs",
                    file.display()
                );
            }
        }
    }

    /// Changes card `id`'s record and saves the book if it changed.
    fn change(&self, id: &str, f: impl FnOnce(&mut CardRecord)) {
        let mut cards = self.lock();
        let before = cards.get(id).cloned();
        f(cards.entry(id.to_string()).or_default());
        if cards.get(id) != before.as_ref() {
            self.save(&cards);
        }
    }

    /// The stock `clock` of card `id`: the one recorded in this boot, else
    /// `now` (the value read now), which is recorded as the first reading.
    pub(crate) fn stock(&self, id: &str, clock: Clock, now: Option<f64>) -> Option<f64> {
        if let Some(v) = self.lock().get(id).and_then(|r| slot(r, clock).map(|(v, _)| v)) {
            return Some(v);
        }
        let v = now?;
        self.offer(id, clock, v, Source::FirstRead);
        Some(v)
    }

    /// A stock `clock` of `v` from `source`: taken unless the book has one
    /// from a stronger source (a record from the same source replaces it).
    pub(crate) fn offer(&self, id: &str, clock: Clock, v: f64, source: Source) {
        if !v.is_finite() || v <= 0.0 {
            return;
        }
        self.change(id, |r| {
            let s = slot_mut(r, clock);
            if s.is_none_or(|(_, had)| had <= source) {
                if let Some((old, _)) = *s
                    && old != v
                {
                    tracing::info!("GPU {id}: stock {clock:?} clock {old} MHz replaced by {v} MHz ({source:?})");
                }
                *s = Some((v, source));
            }
        });
    }

    /// A memory stock a record knows, as the range of the memory offset it was
    /// stated with: taken once the table's range is read ([`Book::take_memory_hint`]).
    pub(crate) fn hint_memory(&self, id: &str, offset_range: (f64, f64)) {
        self.memory_hints.lock().unwrap_or_else(|e| e.into_inner()).insert(id.to_string(), offset_range);
    }

    pub(crate) fn take_memory_hint(&self, id: &str) -> Option<(f64, f64)> {
        self.memory_hints.lock().unwrap_or_else(|e| e.into_inner()).remove(id)
    }

    /// Whether Candela set card `id`'s performance level to `manual`.
    pub(crate) fn manual(&self, id: &str) -> bool {
        self.lock().get(id).is_some_and(|r| r.manual)
    }

    pub(crate) fn set_manual(&self, id: &str, on: bool) {
        self.change(id, |r| r.manual = on);
    }

    /// The values to stage again with the next command, after a failed commit.
    pub(crate) fn restage(&self, id: &str) -> Option<Vec<OdCommand>> {
        self.lock().get(id).and_then(|r| r.restage.clone())
    }

    pub(crate) fn set_restage(&self, id: &str, values: Option<Vec<OdCommand>>) {
        self.change(id, |r| r.restage = values);
    }

    #[cfg(test)]
    pub(crate) fn record(&self, id: &str) -> Option<CardRecord> {
        self.lock().get(id).cloned()
    }
}

fn slot(r: &CardRecord, clock: Clock) -> Option<(f64, Source)> {
    match clock {
        Clock::Core => r.core,
        Clock::Memory => r.memory,
    }
}

fn slot_mut(r: &mut CardRecord, clock: Clock) -> &mut Option<(f64, Source)> {
    match clock {
        Clock::Core => &mut r.core,
        Clock::Memory => &mut r.memory,
    }
}

/// This boot's id.
fn boot_id() -> Option<String> {
    std::fs::read_to_string("/proc/sys/kernel/random/boot_id")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// The process's book: in the state folder if one was set before the first
/// AMD card was opened.
pub(crate) fn global() -> Arc<Book> {
    static BOOK: OnceLock<Arc<Book>> = OnceLock::new();
    BOOK.get_or_init(|| {
        let file = crate::STATE_DIR.get().map(|d| d.join(FILE));
        if file.is_none() {
            tracing::debug!("GPU: no state folder: AMD stock clocks are kept only while Candela runs");
        }
        Arc::new(Book::at(file, boot_id()))
    })
    .clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("candela-gpu-book-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn kept_for_the_boot_and_only_for_it() {
        let d = dir("boot");
        let file = d.join(FILE);
        let a = Book::at(Some(file.clone()), Some("boot-a".into()));
        assert_eq!(a.stock("amdgpu:x", Clock::Core, Some(2430.0)), Some(2430.0));
        // Read again later (Candela wrote 2600 since): the first one stays.
        assert_eq!(a.stock("amdgpu:x", Clock::Core, Some(2600.0)), Some(2430.0));
        a.set_manual("amdgpu:x", true);
        // A restart in the same boot finds both.
        let again = Book::at(Some(file.clone()), Some("boot-a".into()));
        assert_eq!(again.stock("amdgpu:x", Clock::Core, Some(2600.0)), Some(2430.0));
        assert!(again.manual("amdgpu:x"));
        // Another boot starts over.
        let next = Book::at(Some(file.clone()), Some("boot-b".into()));
        assert_eq!(next.stock("amdgpu:x", Clock::Core, Some(2500.0)), Some(2500.0));
        assert!(!next.manual("amdgpu:x"));
        // No boot id: memory only, the file isn't read.
        let blind = Book::at(Some(file), None);
        assert_eq!(blind.stock("amdgpu:x", Clock::Core, Some(2300.0)), Some(2300.0));
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn stronger_sources_win() {
        let b = Book::at(None, None);
        let id = "amdgpu:y";
        assert_eq!(b.stock(id, Clock::Core, Some(2600.0)), Some(2600.0));
        b.offer(id, Clock::Core, 2430.0, Source::Record);
        assert_eq!(b.stock(id, Clock::Core, None), Some(2430.0));
        b.offer(id, Clock::Core, 2600.0, Source::FirstRead);
        assert_eq!(b.stock(id, Clock::Core, None), Some(2430.0));
        b.offer(id, Clock::Core, 2440.0, Source::Reset);
        b.offer(id, Clock::Core, 2430.0, Source::Record);
        assert_eq!(b.stock(id, Clock::Core, None), Some(2440.0));
        b.offer(id, Clock::Core, f64::NAN, Source::Reset);
        assert_eq!(b.record(id).unwrap().core, Some((2440.0, Source::Reset)));
    }
}
