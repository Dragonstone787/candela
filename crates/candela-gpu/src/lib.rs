//! GPU tuning for Candela: the power limit, the core and memory clock offsets and
//! the other values the NVIDIA and AMD drivers offer (NVIDIA's core clock limit
//! and target temperature; AMD's current limit, voltage, minimum clock and fan
//! settings), within each card's own limits.
//!
//! | backend | GPUs | platform | changes |
//! |---|---|---|---|
//! | NVML | NVIDIA | Windows, Linux | need administrator rights (root on Linux) |
//! | ADLX | AMD | Windows | experimental: only with experimental drivers on |
//! | amdgpu overdrive (`amd_od`) | AMD | Linux | experimental; root; the kernel's overdrive bit |
//! | demo | two virtual GPUs | `--demo` | in memory only |
//! | simulated ([`sim`]) | cards that behave like real models | `--demo` | in memory only |
//!
//! Candela never overwrites what is on a card by itself: it reads, and writes
//! only when the user changes a value, or at start when the user turned on "Apply
//! at start" for the values they saved. The cards' fans are read and set for the
//! daemon's fan control through [`fans`] (NVIDIA only so far). Values another program set (MSI
//! Afterburner, AMD Software) are shown as they are. See [`tuning`] for the rules
//! and [`Service`] for how the daemon uses them. The automatic tuning of the GPU
//! stability module writes only through [`Service::guarded_set`], under the rules
//! of [`guard`].

// The table's parsing builds everywhere (its tests run anywhere); the files are Linux only.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
mod amd_od;
mod backend;
pub mod boot;
pub mod card_modes;
pub mod fake;
pub mod fans;
pub mod guard;
pub mod import;
pub mod made;
pub mod memory;
mod model;
mod nvml;
pub mod nvml_fields;
mod nvml_live;
mod platform;
pub mod presets;
mod service;
pub mod sim;
pub mod tuning;

// The layouts and the pure parts build everywhere (their tests run on Linux too);
// the calls are Windows only.
mod adlx;

pub use backend::{GpuBackend, Opened, WriteError};
pub use made::MadeWith;
pub use memory::{MemoryFacts, MemoryLayout};
pub use model::{
    CardBases, Context, Control, ControlView, FanLive, GpuReading, GpuView, Live, NO_LIMIT, Pci,
    PcieLink, Range, Setting, TempsNote, Unit, Values, Vendor, VramSensor, field, is_no_limit,
    takes_no_limit,
};
pub use platform::is_root;
pub use service::{
    CACHE_FOR, Done, Error, FanError, GuardStop, Hold, IDLE_AFTER, Listing, OpenFor, Opener,
    Service, StartReport,
};
pub use tuning::{Blocked, Refusal, WriteResult};

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The GPU settings in `config.json` (`"gpu"`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct GpuConfig {
    /// Write the saved values again when Candela starts. Off (the default),
    /// Candela only reads the cards at start.
    #[serde(default)]
    pub apply_at_start: bool,
    /// After the PC woke from sleep and stock clocks went back on a card,
    /// write its saved values again, through the same guarded steps as at
    /// start. Off (the default), the GPU page asks instead.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub apply_after_sleep: bool,
    /// The values the user last set in Candela, by GPU id.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub saved: BTreeMap<String, Values>,
    /// The user's presets (named sets of values), by GPU id; see [`presets`].
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub presets: BTreeMap<String, Vec<presets::GpuPreset>>,
    /// NVIDIA's "no limit" is stored explicitly ([`NO_LIMIT`], `null`) in
    /// `saved` and `presets`. Unset: an older configuration, whose presets
    /// may hold no limit as the number at the top of the span (see
    /// [`presets::migrate_no_limit`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_limit_explicit: bool,
    /// The driver and card the saved values of each card were made with, by
    /// GPU id ([`made`]): "Apply at start" doesn't put them on another.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub made: BTreeMap<String, MadeWith>,
}

/// The folder for what Candela keeps about the cards between its own restarts
/// (the AMD overdrive's stock clocks for this boot of the PC); see
/// [`set_state_dir`].
static STATE_DIR: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

/// Names the folder (the configuration's) where the GPU backends keep what must
/// outlive a restart of Candela: on Linux the AMD cards' stock clocks and
/// performance level for this boot. Call once, before the first GPU is opened;
/// without it that stays in memory, for as long as Candela runs.
pub fn set_state_dir(dir: &std::path::Path) {
    let _ = STATE_DIR.set(dir.to_path_buf());
}

/// Opens the backends that need no experimental drivers: NVML, the AMD
/// overdrive on Linux, and the demo GPUs in demo mode (never ADLX; see
/// [`open_for`]). Opening only reads.
pub fn open(demo: bool) -> Opened {
    open_for(OpenFor {
        demo,
        experimental: false,
    })
}

/// The note in place of ADLX while experimental drivers are off.
pub const ADLX_OFF: &str = "AMD (ADLX): experimental and not opened: turn on experimental drivers on the Modules page to use it";

/// Opens experimental backend `open` only with experimental drivers on: off,
/// it isn't called at all (its driver library isn't loaded), and a note says
/// why when this PC has a card for it (`wanted`).
#[cfg_attr(not(windows), allow(dead_code))]
fn open_experimental<B: GpuBackend + 'static>(
    how: OpenFor,
    off_note: &str,
    wanted: bool,
    open: impl FnOnce() -> Result<B, String>,
    opened: &mut Opened,
) {
    if !how.experimental {
        if wanted {
            opened.notes.push(off_note.to_string());
        }
        return;
    }
    match open() {
        Ok(b) => opened.backends.push(Box::new(b)),
        Err(note) => opened.notes.push(note),
    }
}

/// Opens every backend this PC has for `how`: NVML, ADLX on Windows (only with
/// experimental drivers on: AMD support is experimental, so its driver isn't
/// even loaded otherwise) and the AMD overdrive on Linux. In demo mode only the
/// demo GPUs: no real card is opened, so nothing in a demo can tune one.
/// Opening only reads.
pub fn open_for(how: OpenFor) -> Opened {
    open_with(how, &|| true)
}

/// Like [`open_for`]; `amd_card` tells whether this PC has an AMD graphics card
/// (not a processor's), so the note about ADLX being off is only shown where it
/// would find one. Notes that only say a maker's driver isn't there are left out
/// when a card was found.
pub fn open_with(how: OpenFor, amd_card: &dyn Fn() -> bool) -> Opened {
    let mut opened = Opened::default();
    if how.demo {
        // The simulated cards first: the demo's own stay the last backend.
        opened.backends.push(Box::new(sim::SimBackend::demo()));
        opened.backends.push(Box::new(fake::FakeBackend::demo_twin()));
        opened.backends.push(Box::new(fake::FakeBackend::demo()));
        return opened;
    }
    match nvml::NvmlBackend::open() {
        Ok(b) => opened.backends.push(Box::new(b)),
        Err(note) => opened.notes.push(note),
    }
    #[cfg(windows)]
    open_experimental(how, ADLX_OFF, how.experimental || amd_card(), adlx::AdlxBackend::open, &mut opened);
    #[cfg(not(windows))]
    let _ = amd_card;
    #[cfg(target_os = "linux")]
    match amd_od::AmdOdBackend::open() {
        Ok(b) => opened.backends.push(Box::new(b)),
        Err(note) => opened.notes.push(note),
    }
    drop_absent_notes(&mut opened);
    opened
}

/// The notes that only say a maker's driver or card isn't on this PC.
const ABSENT: [&str; 4] = [
    nvml::NO_DRIVER,
    nvml::NO_GPU,
    "AMD: no AMD driver found",
    "No AMD card with the amdgpu driver",
];

/// With a card found, the notes that only say another maker's isn't there
/// are left out: nothing is missing.
fn drop_absent_notes(opened: &mut Opened) {
    if !opened.backends.is_empty() {
        opened.notes.retain(|n| !ABSENT.contains(&n.as_str()));
    }
}

/// The website's view of every GPU in `listing`, with the values saved for each.
pub fn views(listing: &Listing, ctx: Context, saved: &BTreeMap<String, Values>) -> Vec<GpuView> {
    listing
        .gpus
        .iter()
        .map(|g| tuning::view(g, ctx, &listing.blocked, saved.get(&g.id)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_defaults_to_reading_only() {
        let cfg: GpuConfig = serde_json::from_str("{}").unwrap();
        assert_eq!(cfg, GpuConfig::default());
        assert!(!cfg.apply_at_start && !cfg.apply_after_sleep && cfg.saved.is_empty());
        assert_eq!(
            serde_json::to_string(&cfg).unwrap(),
            r#"{"apply_at_start":false}"#
        );
        let cfg: GpuConfig = serde_json::from_str(
            r#"{"apply_at_start": true, "saved": {"nvml:GPU-1": {"power_limit_w": 600, "future_field": 1}}}"#,
        )
        .unwrap();
        assert_eq!(cfg.saved["nvml:GPU-1"].power_limit_w, Some(600.0));
    }

    /// Opening on this machine never fails, whatever it has.
    #[test]
    fn opens_whatever_this_machine_has() {
        let opened = open(false);
        assert!(opened.backends.iter().all(|b| b.name() != "Demo"));
    }

    /// Demo mode opens its three made-up GPUs and no real backend, whatever
    /// this machine has: no note of a driver tried, nothing a demo could tune.
    #[test]
    fn the_demo_opens_no_real_card() {
        let mut opened = open(true);
        assert_eq!(opened.backends.len(), 3);
        assert!(opened.notes.is_empty(), "{:?}", opened.notes);
        let demo = opened.backends.last_mut().expect("the demo backend");
        assert_eq!(demo.name(), "Demo");
        assert_eq!(demo.read().len(), 3);
    }

    /// With a card found, "no … driver found" notes are left out; a driver
    /// that is there and fails is still said.
    #[test]
    fn with_a_card_found_no_note_says_a_driver_is_missing() {
        let failed = "NVIDIA: the NVIDIA driver isn't running".to_string();
        let notes = || vec!["AMD: no AMD driver found".to_string(), nvml::NO_DRIVER.to_string(), failed.clone()];
        let mut none = Opened { backends: Vec::new(), notes: notes() };
        drop_absent_notes(&mut none);
        assert_eq!(none.notes.len(), 3, "without a card each says why");
        let mut one = Opened { backends: vec![Box::new(fake::FakeBackend::demo())], notes: notes() };
        drop_absent_notes(&mut one);
        assert_eq!(one.notes, [failed]);
    }

    /// Demo mode's second card of the first one's model, in the next slot.
    #[test]
    fn the_demo_has_two_cards_of_one_model() {
        let mut twin = fake::FakeBackend::demo_twin();
        let first = fake::FakeBackend::demo().read().remove(0);
        let second = twin.read().remove(0);
        assert_eq!((first.name.as_str(), second.name.as_str()), ("Demo NVIDIA GPU", "Demo NVIDIA GPU"));
        assert_eq!((first.pci.unwrap().bus, second.pci.unwrap().bus), (1, 2));
        assert_ne!(first.id, second.id);
    }

    /// An experimental backend (ADLX) is not even opened with experimental
    /// drivers off: a note says why. On, it opens.
    #[test]
    fn experimental_backends_open_only_with_experimental_drivers() {
        let tried = std::cell::Cell::new(0);
        let fake = || {
            tried.set(tried.get() + 1);
            Ok(fake::FakeBackend::new(Vec::new()))
        };
        let mut off = Opened::default();
        open_experimental(OpenFor::default(), ADLX_OFF, true, fake, &mut off);
        assert_eq!(tried.get(), 0, "not called with experimental drivers off");
        assert!(off.backends.is_empty());
        assert_eq!(off.notes, [ADLX_OFF]);
        // Without an AMD card, nothing to say.
        let mut no_card = Opened::default();
        open_experimental(OpenFor::default(), ADLX_OFF, false, fake, &mut no_card);
        assert_eq!(tried.get(), 0);
        assert!(no_card.notes.is_empty());
        let mut on = Opened::default();
        let how = OpenFor {
            demo: false,
            experimental: true,
        };
        open_experimental(how, ADLX_OFF, true, fake, &mut on);
        assert_eq!(tried.get(), 1);
        assert_eq!(on.backends.len(), 1);
        assert!(on.notes.is_empty());
    }
}
