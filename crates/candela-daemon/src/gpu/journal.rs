//! The journal of values to write back: what a card had before a change on
//! trial, and before a profile's preset, noted on disk *before* the change is
//! written (description gpu-undervolt-interfaces 7.5). Trials and profiles'
//! presets otherwise live in memory only, so a crash or a kill of Candela
//! during a trial's countdown would leave the values tried on the card, and a
//! profile starting again would take its own leftover preset values for the
//! values from before.
//!
//! - **What**: by GPU id, the values a trial's undo writes back, and the values
//!   from before a profile's first preset ([`FILE`], next to the
//!   configuration), with the boot they belong to.
//! - **When it goes**: an entry goes when the trial is kept, undone or reset
//!   (a reset that failed keeps it), when the profile's values went back,
//!   when stock was put back over it (`super::stock_back`), and with a
//!   reboot (the driver starts from stock: nothing to write back).
//! - **At start** in the same boot ([`recover`]): the values go back on each
//!   card through the usual checks (a limit before a raised offset, no limit
//!   after the offset: 7.1), before "Apply at start", stock-back and the
//!   profiles; the page says so. A write-back that fails is left for the page
//!   to try again (`revert_failed`), and the entry stays until it takes.

use super::marker_dir;
use crate::state::{AppState, lock};
use candela_gpu::Values;
use candela_gpu::boot::Boot;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// The journal's file, in the configuration's folder.
pub const FILE: &str = "gpu-journal.json";

/// The journal, as on disk.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Journal {
    pub boot: Boot,
    /// What each card's trial writes back, by GPU id.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub trials: BTreeMap<String, Values>,
    /// What each card had before a profile's first preset, by GPU id.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub profiles: BTreeMap<String, Values>,
}

impl Journal {
    fn is_empty(&self) -> bool {
        self.trials.is_empty() && self.profiles.is_empty()
    }
}

fn path(st: &AppState) -> PathBuf {
    marker_dir(st).join(FILE)
}

/// Writes the journal as it is in memory (removes the file when empty).
fn save(st: &AppState, j: &Journal) -> std::io::Result<()> {
    let p = path(st);
    if j.is_empty() {
        return match candela_games::files::remove(&p) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    }
    let text = serde_json::to_vec_pretty(j).map_err(std::io::Error::other)?;
    // Written whole, flushed to the disk and then renamed, so a crash or a
    // power cut mid-write leaves the old one.
    candela_games::files::write(&p, &text)
}

fn change(st: &AppState, f: impl FnOnce(&mut Journal)) -> std::io::Result<()> {
    let mut j = lock(&st.gpu_tuning.journal);
    if j.boot == Boot::default() {
        j.boot = Boot::current();
    }
    f(&mut j);
    save(st, &j)
}

/// Notes what card `id`'s trial writes back, before it is written. An error
/// means the note isn't on disk: the caller doesn't start the trial.
pub fn note_trial(st: &AppState, id: &str, previous: &Values) -> std::io::Result<()> {
    change(st, |j| {
        j.trials.insert(id.to_string(), previous.clone());
    })
}

/// Card `id`'s trial is kept, undone or reset: nothing left to write back.
pub fn forget_trial(st: &AppState, id: &str) {
    if !lock(&st.gpu_tuning.journal).trials.contains_key(id) {
        return;
    }
    if let Err(e) = change(st, |j| {
        j.trials.remove(id);
    }) {
        tracing::warn!("GPU {id}: can't update the journal of values to write back: {e}");
    }
}

/// Notes what card `id` had before a profile's first preset (`None`: no
/// profile's values on it any more), before the preset is written.
pub fn note_profile(st: &AppState, id: &str, previous: Option<&Values>) -> std::io::Result<()> {
    let same = lock(&st.gpu_tuning.journal).profiles.get(id) == previous;
    if same {
        return Ok(());
    }
    change(st, |j| match previous {
        Some(v) if !v.is_empty() => {
            j.profiles.insert(id.to_string(), v.clone());
        }
        _ => {
            j.profiles.remove(id);
        }
    })
}

/// Reads the journal Candela left: `None` without one, or when it is from
/// another boot (dropped then: the cards started from stock).
fn take(st: &AppState) -> Option<Journal> {
    let p = path(st);
    let bytes = std::fs::read(&p).ok()?;
    let j: Option<Journal> = serde_json::from_slice(&bytes).ok();
    let same = j.as_ref().is_some_and(|j| j.boot.same(&Boot::current()) == Some(true));
    if !same {
        if let Err(e) = candela_games::files::remove(&p) {
            tracing::warn!("GPU: can't remove {}: {e}", p.display());
        }
        if j.is_some() {
            tracing::info!("GPU: the journal of values to write back is from another boot: dropped");
        }
        return None;
    }
    j
}

/// At start: writes back what the journal of this boot holds (a trial or a
/// profile's preset left on a card when Candela stopped without a clean end).
/// Returns what happened in words, for the page; `None` when nothing was left.
pub fn recover(st: &std::sync::Arc<AppState>) -> Option<String> {
    let found = take(st)?;
    let mut cards: BTreeMap<String, Values> = found.trials.clone();
    // A profile's values from before go over a trial's: they are older.
    for (id, v) in &found.profiles {
        let e = cards.entry(id.clone()).or_default();
        for f in Values::FIELDS {
            if let Some(x) = v.get(f) {
                e.set(f, Some(x));
            }
        }
    }
    cards.retain(|_, v| !v.is_empty());
    // One entry per card from here: what still has to go back.
    *lock(&st.gpu_tuning.journal) = Journal { boot: found.boot, trials: cards.clone(), profiles: BTreeMap::new() };
    if let Err(e) = save(st, &lock(&st.gpu_tuning.journal)) {
        tracing::warn!("GPU: can't update the journal of values to write back: {e}");
    }
    let mut lines = Vec::new();
    for (id, previous) in cards {
        if previous.is_empty() {
            continue;
        }
        let outcome = super::with_card(st, &id, || super::undo(st, &id, previous, 0));
        match outcome {
            Ok(done) => {
                let name = done.after.as_ref().map_or_else(|| id.clone(), |g| g.name.clone());
                lines.push(format!("{name}: the values from before a change Candela didn't see to its end are back"));
                super::record(st, &id, "undone", "Candela stopped during a change on trial or a profile's preset: the values from before are back", Some(&done), false);
            }
            Err(e) => {
                lines.push(format!("{id}: the values from before a change Candela didn't see to its end couldn't be written back: {e}"));
            }
        }
    }
    (!lines.is_empty()).then(|| lines.join("; "))
}
