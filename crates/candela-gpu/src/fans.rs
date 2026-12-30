//! Graphics card fans, for the daemon's fan control: each fan read as a speed in
//! percent (and rpm where the driver reports it), set to a fixed speed, and handed
//! back to the card's own control.
//!
//! - NVIDIA (NVML, Maxwell and newer): `nvmlDeviceGetNumFans`, `GetFanSpeed_v2`
//!   (the speed the card aims for), `GetFanSpeedRPM`, `GetFanControlPolicy_v2` and
//!   `GetMinMaxFanSpeed` (the range a program may set) to read.
//!   `SetFanSpeed_v2` sets a fixed speed and switches the fan to manual control;
//!   `SetDefaultFanSpeed_v2` plus `SetFanControlPolicy` (automatic) hand it back.
//!   Setting needs administrator rights (root on Linux). A fixed speed stays after
//!   the program that set it exits, until something hands the fan back or the
//!   driver starts again, so the service hands back every fan it set whenever it
//!   lets go of the drivers, and the daemon whenever it stops managing a fan. See
//!   `docs/research/gpu-fan-control.md`.
//! - AMD (ADLX): not yet. [`crate::GpuBackend::fans`] and
//!   [`crate::GpuBackend::set_fan`] default to "no fans", so AMD fan control is a
//!   matter of implementing those two in the ADLX backend.

use crate::model::{Context, Pci, Vendor};
use crate::tuning::{Refusal, needs_admin_text};
use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// The fans' readings (percent, RPM) for anything but fan control are read anew at
/// every reading of a card only while something uses them ([`want_readings`]), else
/// this often: one fan reading costs NVIDIA's driver 0.6-0.8 ms of a processor (it
/// spins; measured on an RTX 3090), every other reading a few µs. Fan control reads
/// the fans itself ([`crate::GpuBackend::fans`]) whenever it needs them.
pub const READINGS_EVERY: Duration = Duration::from_secs(5);

/// What [`want_readings`] said last.
static WANTED: AtomicBool = AtomicBool::new(true);

/// Says whether something uses the cards' fan readings now (fan control by a curve on
/// one, an alert, a page, the OSD or a screen that shows them, ...): then the sensors
/// and the cards' listing read them every time, else every [`READINGS_EVERY`]. Until
/// it is first said, they are wanted.
pub fn want_readings(wanted: bool) {
    WANTED.store(wanted, Ordering::Relaxed);
}

/// What [`want_readings`] said last.
pub fn readings_wanted() -> bool {
    WANTED.load(Ordering::Relaxed)
}

/// Whether fans last read at `last` are read anew at `now`: when `wanted`, at the first
/// time and every [`READINGS_EVERY`], half a second early so that reads a second apart
/// read every fifth time, not every sixth.
pub fn reading_due(last: Option<Instant>, wanted: bool, now: Instant) -> bool {
    wanted
        || last.is_none_or(|at| {
            now.saturating_duration_since(at) + Duration::from_millis(500) >= READINGS_EVERY
        })
}

/// One fan of a graphics card, as read.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct GpuFan {
    /// The driver's fan number, from 0.
    pub index: u32,
    /// The card maker's name for this fan, or group of fans, on cards Candela
    /// knows ("Sides" on an ASUS ROG Astral); drivers name none.
    pub name: Option<String>,
    /// The speed the card aims for, in percent of the fan's maximum.
    pub percent: Option<f64>,
    pub rpm: Option<u32>,
    /// The card's own control runs it; `false`: a fixed speed a program set
    /// (Candela or another one); `None`: the driver doesn't say.
    pub auto: Option<bool>,
}

/// A graphics card's fans.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct GpuFans {
    /// The GPU's id, as in [`crate::GpuReading::id`].
    pub id: String,
    pub name: String,
    pub vendor: Vendor,
    pub backend: &'static str,
    /// See [`crate::GpuReading::experimental`].
    pub experimental: bool,
    /// Setting a speed needs administrator rights (root on Linux).
    pub writes_need_admin: bool,
    /// The lowest and highest speed a program may set, in percent.
    pub min_percent: f64,
    pub max_percent: f64,
    /// Why speeds can't be set on this card (`None`: they can).
    pub unsupported: Option<String>,
    pub fans: Vec<GpuFan>,
    /// Where the card is on the PCI bus, where the driver says: what its lighting
    /// is found by (`asus_ene_gpu:pci-01:00.0`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pci: Option<Pci>,
}

impl GpuFans {
    /// Whether Candela may set this card's fans now: as for its other values,
    /// experimental backends need experimental drivers on, and most drivers want
    /// administrator rights.
    pub fn access(&self, ctx: Context) -> Result<(), Refusal> {
        if let Some(why) = &self.unsupported {
            return Err(Refusal::Unavailable(why.clone()));
        }
        if self.experimental && !ctx.experimental {
            let vendor = match self.vendor {
                Vendor::Nvidia => "NVIDIA",
                Vendor::Amd => "AMD",
            };
            return Err(Refusal::Unavailable(format!(
                "{vendor} fan control is experimental: turn on experimental drivers on the Modules page to use it"
            )));
        }
        if self.writes_need_admin && ctx.elevated == Some(false) {
            return Err(Refusal::NeedsAdmin(needs_admin_text().to_string()));
        }
        Ok(())
    }

    /// `percent` within the range a program may set.
    pub fn clamp(&self, percent: f64) -> f64 {
        let high = self.max_percent.clamp(0.0, 100.0);
        let low = self.min_percent.clamp(0.0, high);
        if percent.is_nan() {
            return high;
        }
        percent.clamp(low, high)
    }
}

/// What to set a fan to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FanSpeed {
    /// A fixed speed, in percent of the fan's maximum.
    Percent(f64),
    /// Back to the card's own control.
    Auto,
}

/// Whether `id` is a GPU's id in the form the backends give them (`nvml:GPU-…`,
/// `adlx:…`, `demo:gpu0`), as opposed to a device's.
pub fn is_gpu_id(id: &str) -> bool {
    id.starts_with("nvml:") || id.starts_with("adlx:") || id.starts_with("demo:gpu")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card() -> GpuFans {
        GpuFans {
            id: "nvml:GPU-1".into(),
            name: "NVIDIA GeForce RTX 3090".into(),
            vendor: Vendor::Nvidia,
            backend: "nvml",
            experimental: false,
            writes_need_admin: true,
            min_percent: 30.0,
            max_percent: 100.0,
            unsupported: None,
            fans: Vec::new(),
            pci: None,
        }
    }

    #[test]
    fn access_follows_the_tuning_rules() {
        let admin = Context {
            elevated: Some(true),
            ..Context::default()
        };
        let user = Context {
            elevated: Some(false),
            ..Context::default()
        };
        assert_eq!(card().access(admin), Ok(()));
        // Can't tell: the driver decides.
        assert_eq!(card().access(Context::default()), Ok(()));
        assert!(matches!(card().access(user), Err(Refusal::NeedsAdmin(_))));
        let amd = GpuFans {
            vendor: Vendor::Amd,
            experimental: true,
            ..card()
        };
        assert!(
            matches!(amd.access(admin), Err(Refusal::Unavailable(m)) if m.contains("experimental"))
        );
        let old = GpuFans {
            unsupported: Some("This card doesn't allow it".into()),
            ..card()
        };
        assert!(matches!(old.access(admin), Err(Refusal::Unavailable(_))));
    }

    #[test]
    fn speeds_stay_in_the_cards_range() {
        let c = card();
        assert_eq!(c.clamp(0.0), 30.0);
        assert_eq!(c.clamp(55.0), 55.0);
        assert_eq!(c.clamp(120.0), 100.0);
        assert_eq!(c.clamp(f64::NAN), 100.0);
    }

    #[test]
    fn gpu_ids_are_told_from_device_ids() {
        for id in ["nvml:GPU-a1b2c3d4", "adlx:0000000000000001", "demo:gpu0"] {
            assert!(is_gpu_id(id), "{id}");
        }
        for id in [
            "virtual:hub",
            "corsair-commander-pro:1b1c:0c10",
            "demo:keyboard",
        ] {
            assert!(!is_gpu_id(id), "{id}");
        }
    }
}
