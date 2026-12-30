//! A simulated chip's hidden silicon quality: drawn once from a seed within the
//! spread real samples of its model show (description 6.1, 12.9, 12.11).

use super::Rng;
use super::cards::{Preset, interpolate};

/// One chip of a card model.
#[derive(Clone, Debug)]
pub struct Chip {
    pub preset: &'static Preset,
    /// Where in its model's spread the chip sits, 0 (weakest) to 1.
    pub quality: f64,
    /// NVIDIA: the stock table on the grid, (mV, MHz).
    pub table: Vec<(f64, f64)>,
    /// NVIDIA: the clock the chip holds above the stock curve, (mV, MHz).
    pub headroom: Vec<(f64, f64)>,
    /// AMD: the voltage below the firmware's curve the chip holds, mV.
    pub margin_mv: f64,
    /// How much earlier the chip fails under ray tracing, MHz (6.1: 15–30).
    pub rt_cut_mhz: f64,
    /// How much earlier it fails under the full-power load, MHz: 0, as no source
    /// has a number for it. A test sets it.
    pub full_cut_mhz: f64,
    /// Beyond this shortfall the driver resets or the card hangs instead of
    /// giving wrong results, MHz: 60–90, a guess (14) wide enough that a
    /// search's 30 MHz step past the edge mostly meets wrong results first.
    pub hang_from_mhz: f64,
    /// The memory offset where the memory is fastest.
    pub mem_best: f64,
    /// The memory offset beyond which it gives wrong results (`None`: never).
    pub mem_fails: Option<f64>,
}

impl Chip {
    /// A chip drawn from `seed`.
    pub fn draw(preset: &'static Preset, seed: u64) -> Chip {
        let mut rng = Rng::new(seed);
        let quality = rng.unit();
        Self::build(preset, quality, &mut rng)
    }

    /// A typical chip drawn from `seed`: quality within the middle 60 % of the
    /// model's spread, no golden sample and no dud. The demo's cards use these.
    pub fn typical(preset: &'static Preset, seed: u64) -> Chip {
        let mut rng = Rng::new(seed);
        let quality = 0.2 + 0.6 * rng.unit();
        Self::build(preset, quality, &mut rng)
    }

    /// A chip at `quality` (0 to 1) of its model's spread; the rest drawn from
    /// `seed`.
    pub fn at(preset: &'static Preset, quality: f64, seed: u64) -> Chip {
        let mut rng = Rng::new(seed);
        let _ = rng.unit();
        Self::build(preset, quality.clamp(0.0, 1.0), &mut rng)
    }

    fn build(preset: &'static Preset, quality: f64, rng: &mut Rng) -> Chip {
        let within = |lo: f64, hi: f64, q: f64| lo + (hi - lo) * q.clamp(0.0, 1.0);
        let (table, headroom) = match &preset.nvidia {
            Some(nv) => {
                // Each voltage a little apart from the chip's place in the
                // spread: real chips aren't the same distance above the curve
                // everywhere (6.1).
                let headroom = nv.headroom.iter().map(|&(mv, lo, hi)| (mv, within(lo, hi, quality + (rng.unit() - 0.5) * 0.2))).collect();
                (nv.table(), headroom)
            }
            None => (Vec::new(), Vec::new()),
        };
        let margin_mv = preset.amd.as_ref().map_or(0.0, |a| within(a.margin.0, a.margin.1, quality));
        let m = &preset.memory;
        let mem_best = within(m.best.0, m.best.1, rng.unit());
        let mem_fails = m.fails_after.map(|(lo, hi)| mem_best + within(lo, hi, rng.unit()));
        Chip {
            preset,
            quality,
            table,
            headroom,
            margin_mv,
            rt_cut_mhz: within(15.0, 30.0, rng.unit()),
            full_cut_mhz: 0.0,
            hang_from_mhz: within(60.0, 90.0, rng.unit()),
            mem_best,
            mem_fails,
        }
    }

    /// The headroom at `mv`, MHz (NVIDIA).
    pub fn headroom_at(&self, mv: f64) -> f64 {
        interpolate(&self.headroom, mv)
    }
}
