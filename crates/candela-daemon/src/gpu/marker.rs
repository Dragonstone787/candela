//! The crash marker of GPU tuning, so "Apply at start" can't put the PC in a crash
//! loop with values that aren't stable.
//!
//! Whenever tuned values are on a card (applied from the GPU page, or by "Apply at
//! start"), a small file next to the configuration ([`FILE`]) records this boot of
//! the PC. A clean end of the service, and the end of the Windows session (log
//! off, restart, shut down), remove it. So a marker left from an earlier boot means
//! that boot ended while the values were on the card without Candela seeing it end:
//! a crash, a freeze, a power cut. "Apply at start" then doesn't apply them this
//! once and says why; the next start applies them again, unless the PC goes down
//! that way once more. A marker from this same boot only means the service itself
//! stopped (and `candelaw` started it again): the card still has the values, and
//! applying them is safe, except the tuned clocks and voltage: either way those go
//! back to stock and the GPU page asks whether to apply them again
//! ([`super::stock_back`]), since a clock limit may be gone while an offset stays.
//!
//! "Apply at start" also notes which cards it is about to write, before it
//! writes ([`write_start`]), and that it is within its first minute
//! ([`StartApply::window_open`], cleared by [`close_window`]): a marker from an
//! earlier boot that still says so means the PC went down within that minute,
//! and the start guard turns "Apply at start" off ([`super::start_guard`]).
//!
//! Which boot: Linux's boot id; on Windows ids Candela keeps in memory for the
//! sign-in and the system's start, which no change of the clock touches, and a
//! Fast Startup shutdown counts as a new boot ([`Boot`], `candela_gpu::boot`).
//! A marker written before those ids were kept is compared by when the PC
//! started, from the clock and the time since start, as before.

use serde::{Deserialize, Serialize};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

/// The marker's file, in the configuration's folder.
pub const FILE: &str = "gpu-applied.json";

/// One boot of the PC (shared with what the GPU crate keeps for the boot).
pub use candela_gpu::boot::Boot;

#[derive(Debug, Serialize, Deserialize)]
struct Marker {
    boot: Boot,
    /// When the values were applied, in seconds since 1970.
    applied_at: u64,
    /// What "Apply at start" wrote in this boot, if it did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    start: Option<StartApply>,
}

/// What "Apply at start" wrote in the marker's boot.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartApply {
    /// The cards it wrote (or was about to write) values to.
    pub cards: Vec<String>,
    /// Noted before the values went out, until the watch window after them
    /// passed without trouble ([`close_window`]).
    #[serde(default)]
    pub window_open: bool,
}

fn now_s() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn read(dir: &Path) -> Option<Marker> {
    serde_json::from_str(&std::fs::read_to_string(dir.join(FILE)).ok()?).ok()
}

fn put(dir: &Path, marker: &Marker) -> std::io::Result<()> {
    let text = serde_json::to_string(marker).map_err(std::io::Error::other)?;
    // Whole or not at all: a power cut mid-write must not leave half a marker
    // (unreadable, it would count as an earlier boot's).
    candela_games::files::write(&dir.join(FILE), text.as_bytes())
}

/// What the marker says at start.
#[derive(Debug, PartialEq, Eq)]
pub enum Found {
    /// None: the last boot that had tuned values ended cleanly, or there was none.
    Nothing,
    /// From this boot: the service stopped without a clean end, the PC didn't.
    ThisBoot,
    /// From an earlier boot, which ended while the values were on the card; or a
    /// marker whose boot can't be compared (counted the same, to be safe). With when
    /// they were applied (seconds since 1970), if known.
    EarlierBoot { applied_at: Option<u64> },
}

/// Notes that tuned values are on a card in boot `boot`. What "Apply at start"
/// noted in the same boot stays.
pub fn write(dir: &Path, boot: &Boot) -> std::io::Result<()> {
    let start = read(dir).filter(|m| m.boot.same(boot) == Some(true)).and_then(|m| m.start);
    put(dir, &Marker { boot: boot.clone(), applied_at: now_s(), start })
}

/// Before "Apply at start" writes values to `cards` in boot `boot`: notes them,
/// with the watch window open.
pub fn write_start(dir: &Path, boot: &Boot, cards: &[String]) -> std::io::Result<()> {
    let start = StartApply { cards: cards.to_vec(), window_open: true };
    put(dir, &Marker { boot: boot.clone(), applied_at: now_s(), start: Some(start) })
}

/// The watch window after "Apply at start" passed without trouble; with
/// `forget`, nothing was written after all and the note of it goes.
pub fn close_window(dir: &Path, forget: bool) {
    let Some(mut m) = read(dir) else { return };
    let Some(start) = &mut m.start else { return };
    if forget {
        m.start = None;
    } else if start.window_open {
        start.window_open = false;
    } else {
        return;
    }
    if let Err(e) = put(dir, &m) {
        tracing::warn!("GPU: can't update {}: {e}", dir.join(FILE).display());
    }
}

/// What "Apply at start" wrote in the marker's boot, if the marker says.
pub fn start_of(dir: &Path) -> Option<StartApply> {
    read(dir)?.start
}

/// The values are no longer to be watched: the service ends cleanly, or none are
/// on a card.
pub fn clear(dir: &Path) {
    match candela_games::files::remove(&dir.join(FILE)) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => tracing::warn!("GPU: can't remove {}: {e}", dir.join(FILE).display()),
    }
}

/// What the marker in `dir` says, this being boot `now`.
pub fn check(dir: &Path, now: &Boot) -> Found {
    let text = match std::fs::read_to_string(dir.join(FILE)) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Found::Nothing,
        Err(_) => return Found::EarlierBoot { applied_at: None },
    };
    let Ok(marker) = serde_json::from_str::<Marker>(&text) else {
        return Found::EarlierBoot { applied_at: None };
    };
    match marker.boot.same(now) {
        Some(true) => Found::ThisBoot,
        _ => Found::EarlierBoot {
            applied_at: Some(marker.applied_at).filter(|t| *t > 0),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn boot(id: Option<&str>, started_ms: Option<u64>) -> Boot {
        Boot {
            id: id.map(str::to_string),
            started_ms,
            ..Boot::default()
        }
    }

    #[test]
    fn a_marker_from_an_earlier_boot_is_found_and_a_cleared_one_isnt() {
        let dir = std::env::temp_dir().join(format!("candela-gpu-marker-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let now = boot(Some("this"), None);
        assert_eq!(check(&dir, &now), Found::Nothing);
        write(&dir, &now).unwrap();
        assert_eq!(check(&dir, &now), Found::ThisBoot);
        let later = boot(Some("next"), None);
        assert!(matches!(check(&dir, &later), Found::EarlierBoot { applied_at: Some(t) } if t > 0));
        clear(&dir);
        assert_eq!(check(&dir, &later), Found::Nothing);
        clear(&dir); // Twice is fine.
        // A marker that can't be read counts as an earlier boot's.
        std::fs::write(dir.join(FILE), "{").unwrap();
        assert_eq!(check(&dir, &now), Found::EarlierBoot { applied_at: None });
        // One whose boot can't be compared, too.
        write(&dir, &boot(None, None)).unwrap();
        assert!(matches!(check(&dir, &now), Found::EarlierBoot { .. }));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn apply_at_start_notes_its_cards_and_window_before_writing() {
        let dir = std::env::temp_dir().join(format!("candela-gpu-marker-start-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let now = boot(Some("this"), None);
        write_start(&dir, &now, &["nvml:GPU-1".into()]).unwrap();
        assert_eq!(check(&dir, &now), Found::ThisBoot);
        assert_eq!(start_of(&dir), Some(StartApply { cards: vec!["nvml:GPU-1".into()], window_open: true }));
        // A change on the page in the same boot keeps the note.
        write(&dir, &now).unwrap();
        assert!(start_of(&dir).unwrap().window_open);
        close_window(&dir, false);
        assert_eq!(start_of(&dir), Some(StartApply { cards: vec!["nvml:GPU-1".into()], window_open: false }));
        // Another boot's marker doesn't carry it over.
        write(&dir, &boot(Some("next"), None)).unwrap();
        assert_eq!(start_of(&dir), None);
        write_start(&dir, &now, &["a".into()]).unwrap();
        close_window(&dir, true);
        assert_eq!(start_of(&dir), None);
        assert_eq!(check(&dir, &now), Found::ThisBoot);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
