//! The mark a service leaves when it holds its beat for a cooler Silicon Labs' library
//! stopped reaching ([`super::rescue_wanted`]). The emergency service then ends the
//! service and tries to set the cooler to full speed; the next service, in the same
//! start of the PC, doesn't open that cooler through the library again: Corsair's
//! driver would most likely hang again, and each such round puts every recorded fan to
//! its rescue setting, until `candelaw` gives up after five quick ends. The cooler keeps
//! what the rescue gave it (full speed; when the rescue failed too, the speeds it had
//! from Candela), listed with a note ([`NOTE_HUNG`]), until the PC starts anew. No retry
//! inside the service: a call stuck there would block the library's one thread for
//! every device on it. A cooler on raw USB, and the rescue, never look at the mark.
//!
//! On disk in [`FILE`] next to the settings ([`set_place`]), written and removed through
//! Candela's own file helpers (a link put in the folder's place is refused while the
//! service runs elevated), with the start of the PC it was left in, as the service
//! tells one from the next ([`Start`]): one from an earlier start is removed when the
//! service starts. A mark this service left goes again only once the library reaches
//! the cooler: then its beat isn't held any more and the service isn't ended for it.
//! Nothing a close does removes it. Without a place (tests, the emergency service)
//! marks live in memory only.

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

/// The marks' file, next to the settings.
pub const FILE: &str = "asetek-left-alone.json";

/// The words [`NOTE_HUNG`] and [`NOTE_HUNG_SHORT`] begin with: one source for both.
macro_rules! hung {
    () => {
        "Corsair's driver stopped answering"
    };
}

/// What a cooler with a mark of this start of the PC is listed with (third fix round,
/// point 3: the service can't tell there whether the rescue went out).
pub(crate) const NOTE_HUNG: &str = concat!(
    hung!(),
    "; Candela leaves this cooler alone until the PC restarts. If its fans aren't at full speed, restart the PC."
);

/// What the This PC page says of such a cooler (fifth fix round, point 4: as little text
/// on a page as possible; its fix there is to restart the PC).
pub const NOTE_HUNG_SHORT: &str = hung!();

/// Writes a file atomically (`candela_games::files::write_private` in the service).
pub type WriteFile = crate::own_lighting::WriteFile;

/// This start of the PC as the service tells one from the next (its
/// `gpu::marker::Boot`, with the ids Windows keeps in memory, so a shutdown with Fast
/// Startup counts as a new start and no change of the clock does): the whole value in
/// the form the file keeps, and the service's own comparison. This crate needn't know
/// the type.
#[derive(Clone, Debug)]
pub struct Start {
    /// This start, as the file keeps it.
    pub now: serde_json::Value,
    /// Whether a start kept in the file (the first) is this one (the second); `None`
    /// when that can't be told.
    pub same: fn(&serde_json::Value, &serde_json::Value) -> Option<bool>,
}

impl Start {
    /// Whether `kept` is this start of the PC.
    fn is(&self, kept: &serde_json::Value) -> Option<bool> {
        (self.same)(kept, &self.now)
    }
}

#[derive(Serialize, Deserialize)]
struct MarkFile {
    boot: serde_json::Value,
    coolers: BTreeSet<String>,
}

/// The marks of this start of the PC, by device id.
#[derive(Default)]
pub(crate) struct Marks {
    /// The file and this start of the PC; `None`: memory only.
    place: Option<(PathBuf, Start, WriteFile)>,
    /// Marks an earlier service left in this start: those coolers aren't opened
    /// through the library.
    held_back: BTreeSet<String>,
    /// Marks this service left.
    left: BTreeSet<String>,
}

impl Marks {
    const NONE: Marks = Marks { place: None, held_back: BTreeSet::new(), left: BTreeSet::new() };

    /// The marks in `dir` that are of this start of the PC (`now`). A file from another
    /// start, or one whose start can't be told apart, is removed: its coolers are
    /// opened as usual.
    pub(crate) fn load(dir: &Path, now: Start, write: WriteFile) -> Self {
        let file = dir.join(FILE);
        let found = std::fs::read(&file).ok().map(|b| serde_json::from_slice::<MarkFile>(&b));
        let held_back = match found {
            None => BTreeSet::new(),
            Some(Ok(f)) if now.is(&f.boot) == Some(true) => f.coolers,
            Some(_) => {
                if let Err(e) = candela_core::files::remove(&file) {
                    tracing::warn!("{}: can't remove a mark of an earlier start of the PC ({e})", file.display());
                }
                BTreeSet::new()
            }
        };
        Self { place: Some((file, now, write)), held_back, left: BTreeSet::new() }
    }

    /// Whether an earlier service of this start of the PC left `id` a mark.
    pub(crate) fn held_back(&self, id: &str) -> bool {
        self.held_back.contains(id)
    }

    /// Whether this service left `id` a mark.
    #[cfg(test)]
    pub(crate) fn left_now(&self, id: &str) -> bool {
        self.left.contains(id)
    }

    /// Leaves `id` a mark, before the beat is held for it; written only when new.
    pub(crate) fn leave(&mut self, id: &str) {
        if !self.held_back.contains(id) && self.left.insert(id.to_string()) {
            tracing::warn!("{id}: marked; Candela leaves it alone until the PC restarts");
            self.save();
        }
    }

    /// The mark this service left `id` goes: the beat isn't held for it any more.
    pub(crate) fn forget(&mut self, id: &str) {
        if self.left.remove(id) {
            tracing::info!("{id}: its mark is removed");
            self.save();
        }
    }

    fn save(&self) {
        let Some((file, now, write)) = &self.place else {
            return;
        };
        let coolers: BTreeSet<String> = self.held_back.union(&self.left).cloned().collect();
        let done = if coolers.is_empty() {
            candela_core::files::remove(file)
                .or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) })
        } else {
            serde_json::to_vec_pretty(&MarkFile { boot: now.now.clone(), coolers })
                .map_err(std::io::Error::other)
                .and_then(|bytes| write(file, &bytes))
        };
        if let Err(e) = done {
            tracing::warn!("can't keep {} ({e}): the mark lives only as long as this service", file.display());
        }
    }
}

static MARKS: Mutex<Marks> = Mutex::new(Marks::NONE);

/// The service's marks.
pub(crate) fn marks() -> MutexGuard<'static, Marks> {
    MARKS.lock().unwrap_or_else(|e| e.into_inner())
}

/// Keeps the marks in `dir` from now on, `now` being this start of the PC. Called once
/// by the service, before any cooler is opened.
pub fn set_place(dir: &Path, now: Start, write: WriteFile) {
    *marks() = Marks::load(dir, now, write);
}
