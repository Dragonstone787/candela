//! The interface every GPU backend (NVML, ADLX, the demo) implements.

use crate::model::{GpuReading, Setting};
use std::fmt;

/// Why a driver didn't take a value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WriteError {
    /// The card or driver doesn't offer this change.
    Unsupported(String),
    /// The driver wants administrator rights (root on Linux).
    NoPermission(String),
    /// The GPU is gone (unplugged, driver reset).
    NotFound(String),
    /// Anything else the driver reported.
    Failed(String),
}

impl WriteError {
    /// Whether the setting should be greyed out for the rest of the session:
    /// trying again can't help.
    pub fn blocks(&self) -> bool {
        matches!(
            self,
            WriteError::Unsupported(_) | WriteError::NoPermission(_)
        )
    }
}

impl fmt::Display for WriteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WriteError::Unsupported(m)
            | WriteError::NoPermission(m)
            | WriteError::NotFound(m)
            | WriteError::Failed(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for WriteError {}

/// A source of GPUs. Implementations do blocking driver calls; the caller runs
/// them off async threads and never calls two methods at once.
pub trait GpuBackend: Send {
    /// Short name for logs and notes: `NVML`, `ADLX`, `Demo`.
    fn name(&self) -> &'static str;

    /// Every GPU this backend sees, read now. Must never change anything.
    fn read(&mut self) -> Vec<GpuReading>;

    /// The same without the calls that cost a game most, where a backend has
    /// such calls (NVIDIA: no NVAPI, and on Linux no card that sleeps).
    fn read_light(&mut self) -> Vec<GpuReading> {
        self.read()
    }

    /// The GPUs this backend sees, by id, with the driver's version: as little
    /// as can be asked (NVIDIA: nothing of a card that sleeps on Linux, which
    /// counts as there with the version it had).
    fn presence(&mut self) -> Vec<(String, Option<String>)> {
        self.read().into_iter().map(|g| (g.id, g.driver_version)).collect()
    }

    /// Sets one value on GPU `id`, in the unit the reading states for it. The
    /// caller checked it against the card's own minimum and maximum from a fresh
    /// reading, and reads the GPU again afterwards to report what it took.
    fn write(&mut self, id: &str, setting: Setting, value: f64) -> Result<(), WriteError>;

    /// The vendor's own reset of all its tuning (AMD's `ResetToFactory`, which
    /// also resets fan and voltage tuning). Only for GPUs whose reading has
    /// `factory_reset`.
    fn factory_reset(&mut self, id: &str) -> Result<(), WriteError> {
        Err(WriteError::Unsupported(format!(
            "{}: the driver has no reset of its own for {id}",
            self.name()
        )))
    }

    /// The fans of every GPU this backend sees that has any, read now. Must never
    /// change anything. The default: none (AMD's fans aren't controlled yet).
    fn read_fans(&mut self) -> Vec<crate::fans::GpuFans> {
        Vec::new()
    }

    /// Sets fan `index` of GPU `id` to a fixed speed (the caller kept it within
    /// the card's range), or hands it back to the card's own control.
    fn set_fan(
        &mut self,
        id: &str,
        index: u32,
        speed: crate::fans::FanSpeed,
    ) -> Result<(), WriteError> {
        let _ = (index, speed);
        Err(WriteError::Unsupported(format!(
            "{}: Candela can't control the fans of {id} yet",
            self.name()
        )))
    }

    /// The stock values of one of this backend's GPUs as another Candela
    /// record knows them (the automatic tuning's, put back by a restore), for
    /// a backend whose driver doesn't state them all (the AMD overdrive table's
    /// top clocks). Changes nothing on the card. The default: ignored.
    fn known_stock(&mut self, stock: &crate::guard::Stock) {
        let _ = stock;
    }
}

/// The backends found on this PC, and notes about the ones that weren't.
#[derive(Default)]
pub struct Opened {
    pub backends: Vec<Box<dyn GpuBackend>>,
    /// Why a backend isn't there ("no NVIDIA driver"), for the website.
    pub notes: Vec<String>,
}
