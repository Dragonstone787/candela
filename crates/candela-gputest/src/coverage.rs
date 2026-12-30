//! Where the card actually was while the test ran (description 10.3): the time
//! spent in each clock × voltage bin, and the errors that happened there.
//!
//! A sample counts for the time since the one before (at most [`MAX_GAP_S`], so a
//! stall doesn't paint one bin), in the bin of its core clock and, where the card
//! reports it, its core voltage. Errors go to the bin of the latest sample: with
//! readings once or twice a second that is where the card was within a second of
//! the error, not to the millisecond.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Clock bins, MHz: NVIDIA's curve steps by 15 MHz (description 7.2, A).
pub const CLOCK_BIN_MHZ: f64 = 15.0;
/// Voltage bins, mV.
pub const VOLT_BIN_MV: f64 = 12.5;
/// The longest time one sample stands for, seconds.
pub const MAX_GAP_S: f64 = 2.0;

/// One reading of the card.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Sample {
    /// Milliseconds since 1970.
    pub at_ms: i64,
    pub clock_mhz: Option<f64>,
    pub mem_clock_mhz: Option<f64>,
    pub voltage_mv: Option<f64>,
    pub power_w: Option<f64>,
    pub temp_c: Option<f64>,
    pub hotspot_c: Option<f64>,
    pub mem_temp_c: Option<f64>,
    pub load_pct: Option<f64>,
    /// The power limit set on the card, W, where the driver states one in watts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub power_limit_w: Option<f64>,
    /// Whether the power limit holds the clock down now, as the driver says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub power_capped: Option<bool>,
    /// The current of the power plug's busiest pin, A, where something measures it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pin_a: Option<f64>,
}

/// Power this close to the limit is at it, where the driver doesn't say what
/// holds the clock down.
const AT_LIMIT: f64 = 0.97;

impl Sample {
    /// Whether the card runs at its power limit: as the driver says, else by its
    /// power. `None`: neither is known.
    pub fn limited(&self) -> Option<bool> {
        self.power_capped.or_else(|| Some(self.power_w? >= AT_LIMIT * self.power_limit_w.filter(|l| *l > 0.0)?))
    }

    /// A temperature of 0 just after a driver reset is a missing reading, not a
    /// cold card (description 7.3, A).
    pub fn cleaned(mut self) -> Self {
        for t in [&mut self.temp_c, &mut self.hotspot_c, &mut self.mem_temp_c] {
            if t.is_some_and(|v| v <= 0.0 || !v.is_finite()) {
                *t = None;
            }
        }
        for v in [
            &mut self.clock_mhz,
            &mut self.mem_clock_mhz,
            &mut self.voltage_mv,
            &mut self.power_w,
            &mut self.load_pct,
            &mut self.power_limit_w,
            &mut self.pin_a,
        ] {
            if v.is_some_and(|x| x < 0.0 || !x.is_finite()) {
                *v = None;
            }
        }
        self
    }
}

/// A bin: its lower edges.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Bin {
    pub clock: i32,
    /// None: the voltage wasn't readable.
    pub volt: Option<i32>,
}

impl Bin {
    pub fn of(s: &Sample) -> Option<Bin> {
        let clock = s.clock_mhz?;
        Some(Bin {
            clock: (clock / CLOCK_BIN_MHZ).floor() as i32,
            volt: s.voltage_mv.map(|v| (v / VOLT_BIN_MV).floor() as i32),
        })
    }

    pub fn clock_mhz(&self) -> f64 {
        f64::from(self.clock) * CLOCK_BIN_MHZ
    }

    pub fn volt_mv(&self) -> Option<f64> {
        self.volt.map(|v| f64::from(v) * VOLT_BIN_MV)
    }
}

/// What a bin holds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cell {
    pub seconds: f64,
    pub samples: u64,
    pub errors: u64,
    /// Seconds there while the card was busy (at least half load).
    pub busy_seconds: f64,
    pub max_temp_c: Option<f64>,
}

/// The time spent per bin.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Coverage {
    pub cells: BTreeMap<Bin, Cell>,
    last: Option<(i64, Bin)>,
    /// Samples without a clock (counted, not binned).
    pub unbinned: u64,
}

impl Coverage {
    /// Adds a sample.
    pub fn add(&mut self, s: &Sample) {
        let s = s.cleaned();
        let Some(bin) = Bin::of(&s) else {
            self.unbinned += 1;
            return;
        };
        let dt = match self.last {
            Some((at, _)) if s.at_ms > at => ((s.at_ms - at) as f64 / 1000.0).min(MAX_GAP_S),
            Some(_) => 0.0,
            // The first sample stands for one second.
            None => 1.0,
        };
        let c = self.cells.entry(bin).or_default();
        c.seconds += dt;
        c.samples += 1;
        if s.load_pct.is_some_and(|l| l >= 50.0) {
            c.busy_seconds += dt;
        }
        if let Some(t) = s.temp_c {
            c.max_temp_c = Some(c.max_temp_c.map_or(t, |m: f64| m.max(t)));
        }
        self.last = Some((s.at_ms, bin));
    }

    /// Counts `n` errors in the bin of the latest sample. False when there is no
    /// sample yet (the caller keeps them unplaced).
    pub fn add_errors(&mut self, n: u64) -> bool {
        match self.last {
            Some((_, bin)) => {
                self.cells.entry(bin).or_default().errors += n;
                true
            }
            None => false,
        }
    }

    /// Adds another coverage's bins (a step's into the run's).
    pub fn merge(&mut self, other: &Coverage) {
        for (bin, c) in &other.cells {
            let m = self.cells.entry(*bin).or_default();
            m.seconds += c.seconds;
            m.samples += c.samples;
            m.errors += c.errors;
            m.busy_seconds += c.busy_seconds;
            m.max_temp_c = match (m.max_temp_c, c.max_temp_c) {
                (Some(a), Some(b)) => Some(a.max(b)),
                (a, b) => a.or(b),
            };
        }
        self.unbinned += other.unbinned;
    }

    pub fn seconds(&self) -> f64 {
        self.cells.values().map(|c| c.seconds).sum()
    }

    pub fn errors(&self) -> u64 {
        self.cells.values().map(|c| c.errors).sum()
    }

    /// Whether any bin has a voltage.
    pub fn has_voltage(&self) -> bool {
        self.cells.keys().any(|b| b.volt.is_some())
    }

    /// The lowest and highest clock visited, MHz (bin edges).
    pub fn clock_span(&self) -> Option<(f64, f64)> {
        let lo = self.cells.keys().map(|b| b.clock).min()?;
        let hi = self.cells.keys().map(|b| b.clock).max()?;
        Some((f64::from(lo) * CLOCK_BIN_MHZ, f64::from(hi + 1) * CLOCK_BIN_MHZ))
    }

    /// The highest clock bin where the card spent at least `min_s` seconds, MHz.
    pub fn top_clock(&self, min_s: f64) -> Option<f64> {
        self.cells.iter().filter(|(_, c)| c.seconds >= min_s).map(|(b, _)| b.clock_mhz()).reduce(f64::max)
    }

    /// The bins as a list, for the API.
    pub fn to_list(&self) -> Vec<CellView> {
        self.cells
            .iter()
            .map(|(b, c)| CellView {
                clock_mhz: b.clock_mhz(),
                volt_mv: b.volt_mv(),
                seconds: (c.seconds * 10.0).round() / 10.0,
                busy_seconds: (c.busy_seconds * 10.0).round() / 10.0,
                samples: c.samples,
                errors: c.errors,
                max_temp_c: c.max_temp_c,
            })
            .collect()
    }

    /// From a saved list (bins come back by their edges).
    pub fn from_list(list: &[CellView]) -> Self {
        let mut out = Coverage::default();
        for v in list {
            let bin = Bin {
                clock: (v.clock_mhz / CLOCK_BIN_MHZ).round() as i32,
                volt: v.volt_mv.map(|m| (m / VOLT_BIN_MV).round() as i32),
            };
            out.cells.insert(
                bin,
                Cell {
                    seconds: v.seconds,
                    samples: v.samples,
                    errors: v.errors,
                    busy_seconds: v.busy_seconds,
                    max_temp_c: v.max_temp_c,
                },
            );
        }
        out
    }
}

/// A bin as the API and the saved runs have it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CellView {
    /// The bin's lower edge.
    pub clock_mhz: f64,
    pub volt_mv: Option<f64>,
    pub seconds: f64,
    #[serde(default)]
    pub busy_seconds: f64,
    pub samples: u64,
    pub errors: u64,
    #[serde(default)]
    pub max_temp_c: Option<f64>,
}

impl Serialize for Coverage {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.to_list().serialize(s)
    }
}

impl<'de> Deserialize<'de> for Coverage {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(Coverage::from_list(&Vec::<CellView>::deserialize(d)?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(ms: i64, mhz: f64, mv: Option<f64>, load: f64) -> Sample {
        Sample { at_ms: ms, clock_mhz: Some(mhz), voltage_mv: mv, load_pct: Some(load), temp_c: Some(60.0), ..Sample::default() }
    }

    #[test]
    fn time_goes_to_the_bin_the_card_was_in() {
        let mut c = Coverage::default();
        c.add(&at(0, 1845.0, Some(875.0), 99.0));
        c.add(&at(500, 1846.0, Some(880.0), 99.0));
        c.add(&at(1500, 1860.0, Some(881.0), 20.0));
        c.add(&at(2000, 210.0, None, 0.0));
        // 1845 and 1846 MHz share the 1845 bin, 875 and 880 mV the 875 one.
        let b = Bin::of(&at(0, 1845.0, Some(875.0), 0.0)).unwrap();
        assert_eq!((b.clock_mhz(), b.volt_mv()), (1845.0, Some(875.0)));
        assert_eq!(c.cells[&b].seconds, 1.5);
        assert_eq!(c.cells[&b].samples, 2);
        assert_eq!(c.cells[&b].busy_seconds, 1.5);
        let up = Bin::of(&at(0, 1860.0, Some(881.0), 0.0)).unwrap();
        assert_eq!((c.cells[&up].seconds, c.cells[&up].busy_seconds), (1.0, 0.0));
        assert_eq!(c.seconds(), 3.0);
        assert!(c.has_voltage());
        assert_eq!(c.clock_span(), Some((210.0, 1875.0)));
        assert_eq!(c.top_clock(1.0), Some(1860.0));
    }

    #[test]
    fn a_gap_counts_at_most_two_seconds_and_bad_values_are_dropped() {
        let mut c = Coverage::default();
        c.add(&at(0, 1500.0, None, 100.0));
        c.add(&at(60_000, 1500.0, None, 100.0));
        assert_eq!(c.seconds(), 1.0 + MAX_GAP_S);
        // A temperature of 0 right after a reset is missing, not cold.
        let s = Sample { temp_c: Some(0.0), clock_mhz: Some(f64::NAN), ..Sample::default() }.cleaned();
        assert_eq!((s.temp_c, s.clock_mhz), (None, None));
        c.add(&s);
        assert_eq!(c.unbinned, 1);
    }

    #[test]
    fn errors_land_in_the_bin_of_the_latest_sample() {
        let mut c = Coverage::default();
        assert!(!c.add_errors(1), "nowhere to put it yet");
        c.add(&at(0, 1995.0, Some(950.0), 60.0));
        c.add(&at(1000, 1845.0, Some(875.0), 99.0));
        assert!(c.add_errors(3));
        let b = Bin::of(&at(0, 1845.0, Some(875.0), 0.0)).unwrap();
        assert_eq!(c.cells[&b].errors, 3);
        assert_eq!(c.errors(), 3);
    }

    #[test]
    fn steps_merge_into_the_run_and_survive_a_round_trip() {
        let mut a = Coverage::default();
        a.add(&at(0, 1500.0, None, 99.0));
        let mut b = Coverage::default();
        b.add(&at(0, 1500.0, None, 99.0));
        b.add(&at(1000, 1515.0, None, 99.0));
        b.add_errors(2);
        let mut run = Coverage::default();
        run.merge(&a);
        run.merge(&b);
        assert_eq!(run.cells.len(), 2);
        assert_eq!(run.seconds(), 3.0);
        assert_eq!(run.errors(), 2);
        assert!(!run.has_voltage());
        let json = serde_json::to_string(&run).unwrap();
        let back: Coverage = serde_json::from_str(&json).unwrap();
        assert_eq!(back.cells, run.cells);
        assert!(json.contains("\"clock_mhz\":1515.0"));
    }
}
