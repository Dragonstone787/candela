//! The start guard of "Apply at start" (docs/protocols/gpu-tuning-safety-survey.md,
//! candidates 2, 3 and 7; description gpu-undervolt-interfaces 7.5):
//!
//! - **A wait before applying** ([`DELAY`], 20 s after the service starts): the
//!   driver settles after sign-in, a reboot or a driver install before Candela
//!   writes. The survey's tools wait 3 to 10 s after an event and its reader
//!   suggests 10 to 30 s; how long NVML, NVAPI and ADLX need isn't known
//!   (survey 11.5), so the middle of that range. Profiles' presets wait for it
//!   too.
//! - **A watch window after the apply** ([`WINDOW`], 60 s, as GPU Curve Lab's):
//!   before the values go out the crash marker notes the cards and that the
//!   window is open ([`super::marker::write_start`]); a driver reset, a lost
//!   card or a driver install within it, or the PC going down within it (the
//!   marker found at the next start with the window still open), switches
//!   "Apply at start" off at once ([`lock_out`]), not just for one start.
//! - **A lock-out after repeated unclean ends**: every unclean end (a crash, a
//!   freeze, a power cut) of a boot whose "Apply at start" wrote a card counts
//!   for that card ([`FILE`]); at the second ([`LOCK_AFTER`]) "Apply at start"
//!   is switched off, so values that crash every boot can't alternate between
//!   a skipped start and a crash. A clean end of a boot that applied them
//!   starts the count again. A power cut counts like a crash (the marker can't
//!   tell them apart, survey 11.9).
//! - Switched off, it stays off until the user turns it on again; the GPU page
//!   says why ([`view`]). Turning it on clears the counts.
//! - **"Apply again after sleep"** (`super::after_wake`) writes the same saved
//!   values by itself, so it runs under the same guard: its apply opens the
//!   same watch window and marker, counts toward the same lock-out, and a
//!   lock-out switches it off too.
//! - **The start switch** ([`switch`]): `candela --no-gpu-apply`, or a file
//!   named `no-gpu-apply` (or `no-gpu-apply.txt`) next to the configuration
//!   (`%APPDATA%\candela\` on Windows, `~/.config/candela/` on Linux), which
//!   can be made without Candela's pages, from Windows' Safe Mode or a recovery
//!   shell: while it is there Candela applies no GPU values at start, neither
//!   "Apply at start" nor profiles' presets. The setting itself isn't changed;
//!   deleting the file (or starting without the option) brings it back.

use super::marker::StartApply;
use crate::state::{AppState, lock};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// The counts and the lock-out, in the configuration's folder.
pub const FILE: &str = "gpu-start-guard.json";
/// The start switch's file names, in the configuration's folder.
pub const SWITCH_FILES: [&str; 2] = ["no-gpu-apply", "no-gpu-apply.txt"];
/// Unclean ends after an apply at start, per card, before "Apply at start" goes off.
pub const LOCK_AFTER: u32 = 2;

/// The wait between the service's start and "Apply at start".
#[cfg(not(test))]
pub const DELAY: Duration = Duration::from_secs(20);
#[cfg(test)]
pub const DELAY: Duration = Duration::ZERO;

/// The watch window after "Apply at start" wrote.
#[cfg(not(test))]
pub const WINDOW: Duration = Duration::from_secs(60);
#[cfg(test)]
pub const WINDOW: Duration = Duration::from_secs(1);

/// Why "Apply at start" was switched off.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Off {
    pub reason: String,
    pub at_ms: i64,
    #[serde(default)]
    pub cards: Vec<String>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Kept {
    /// Unclean ends after an apply at start, by GPU id.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    unclean: BTreeMap<String, u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    off: Option<Off>,
}

fn path(st: &AppState) -> PathBuf {
    st.config_path.with_file_name(FILE)
}

fn load(st: &AppState) -> Kept {
    std::fs::read(path(st)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn save(st: &AppState, kept: &Kept) {
    let p = path(st);
    let result = if kept.unclean.is_empty() && kept.off.is_none() {
        match candela_games::files::remove(&p) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        }
    } else {
        serde_json::to_vec_pretty(kept)
            .map_err(|e| e.to_string())
            .and_then(|b| candela_games::files::write(&p, &b).map_err(|e| e.to_string()))
    };
    if let Err(e) = result {
        tracing::warn!("GPU: can't keep the start guard in {}: {e}", p.display());
    }
}

/// The unclean ends counted, by GPU id, for `GET /api/gpu` (`start_unclean`).
pub fn unclean(st: &AppState) -> BTreeMap<String, u32> {
    load(st).unclean
}

/// Whether [`lock_out`] switched them off and the user hasn't turned "Apply at start" on
/// again since.
pub fn locked_out(st: &AppState) -> bool {
    load(st).off.is_some()
}

/// Switches "Apply at start" and "Apply again after sleep" off for `reason`,
/// until the user turns them on again.
pub fn lock_out(st: &AppState, reason: String, cards: Vec<String>) {
    let was_on = {
        let mut cfg = lock(&st.config);
        // "Apply again after sleep" applies the same values by itself: off too.
        let after_sleep = std::mem::replace(&mut cfg.gpu.apply_after_sleep, false);
        std::mem::replace(&mut cfg.gpu.apply_at_start, false) || after_sleep
    };
    st.save_config();
    let mut kept = load(st);
    kept.off = Some(Off { reason: reason.clone(), at_ms: crate::history::now_ms(), cards });
    save(st, &kept);
    tracing::warn!("GPU apply at start switched off: {reason}");
    if was_on {
        st.history.event(
            crate::history::EventKind::Gpu,
            "start_off",
            format!("Apply at start switched off: {reason}"),
            None,
        );
    }
}

/// At start, after the crash marker of an earlier boot was found: what its
/// "Apply at start" wrote (`start`) is counted, and "Apply at start" goes off
/// when the PC went down within the watch window or a card's count reached
/// [`LOCK_AFTER`]. Whether it went off.
pub fn after_unclean_end(st: &AppState, start: Option<&StartApply>) -> bool {
    let Some(start) = start.filter(|s| !s.cards.is_empty()) else { return false };
    if start.window_open {
        lock_out(
            st,
            format!(
                "the PC went down (a crash, a freeze or a power cut) within {} s after Candela applied your GPU values at start",
                WINDOW.as_secs()
            ),
            start.cards.clone(),
        );
        return true;
    }
    let mut kept = load(st);
    let mut over = Vec::new();
    for id in &start.cards {
        let n = kept.unclean.entry(id.clone()).or_default();
        *n += 1;
        if *n >= LOCK_AFTER {
            over.push(id.clone());
        }
    }
    save(st, &kept);
    if over.is_empty() {
        return false;
    }
    lock_out(
        st,
        format!(
            "the PC went down without a clean end {LOCK_AFTER} times after Candela applied your GPU values at start (a crash, a freeze or a power cut each time)"
        ),
        over,
    );
    true
}

/// A clean end of a boot (or of the service) in which "Apply at start" wrote
/// `start`: those cards' counts start again.
pub fn clean_end(st: &AppState, start: Option<&StartApply>) {
    let Some(start) = start else { return };
    let mut kept = load(st);
    let before = kept.unclean.len();
    for id in &start.cards {
        kept.unclean.remove(id);
    }
    if kept.unclean.len() != before {
        save(st, &kept);
    }
}

/// The user turned "Apply at start" on: the lock-out and the counts go.
pub fn turned_on(st: &AppState) {
    save(st, &Kept::default());
    *lock(&st.gpu_tuning.start_window) = None;
}

/// Why "Apply at start" is off, for `GET /api/gpu` (`start_off`).
pub fn view(st: &AppState) -> Value {
    match load(st).off {
        Some(off) => json!(off),
        None => Value::Null,
    }
}

/// "Apply at start" is about to write `cards`: the window opens.
pub fn window_opens(st: &AppState, cards: Vec<String>) {
    *lock(&st.gpu_tuning.start_window) = Some((Instant::now(), cards));
}

/// The window passed (or nothing was written, `forget`): the marker says so.
pub fn window_closes(st: &AppState, forget: bool) {
    *lock(&st.gpu_tuning.start_window) = None;
    super::marker::close_window(&super::marker_dir(st), forget);
}

/// The cards "Apply at start" wrote, while its window is open.
pub fn in_window(st: &AppState) -> Option<Vec<String>> {
    lock(&st.gpu_tuning.start_window)
        .as_ref()
        .filter(|(at, _)| at.elapsed() < WINDOW)
        .map(|(_, cards)| cards.clone())
}

/// A driver event (`after`, in words) on `card` (`None`: any): within the
/// window after "Apply at start" wrote that card, "Apply at start" goes off.
pub fn event(st: &AppState, card: Option<&str>, after: &str) {
    let Some(cards) = in_window(st) else { return };
    if card.is_some_and(|c| !cards.iter().any(|x| x == c)) {
        return;
    }
    *lock(&st.gpu_tuning.start_window) = None;
    lock_out(
        st,
        format!(
            "{after} within {} s after Candela applied your GPU values {}",
            WINDOW.as_secs(),
            if st.gpu_tuning.window_after_sleep.load(std::sync::atomic::Ordering::SeqCst) { "again after sleep" } else { "at start" }
        ),
        cards,
    );
}

/// The start switch, if on: why no GPU values are applied at this start.
pub fn switch(st: &AppState) -> Option<String> {
    if st.overrides.no_gpu_apply {
        return Some("Candela was started with --no-gpu-apply".into());
    }
    let dir = super::marker_dir(st);
    SWITCH_FILES
        .iter()
        .map(|f| dir.join(f))
        .find(|p| p.exists())
        .map(|p| format!("the file {} is there (delete it to apply GPU values at start again)", p.display()))
}

/// Where the start switch's file goes, for the pages.
pub fn switch_file(st: &AppState) -> PathBuf {
    super::marker_dir(st).join(SWITCH_FILES[0])
}
