//! The simulated cards: each one's curve, power, heat, memory and silicon
//! spread, from `docs/protocols/gpu-vf-curves.md`. Every number says where it
//! comes from: a section of the description, "calibrated" (chosen so the model
//! reproduces the description's data sets of 13 within their tolerances) or
//! "guess" (the description has nothing; a plausible value, never used outside
//! the simulation). Cards marked `estimated` have no real curve table: their
//! curve is built from operating points (questions 1 and 2).
//!
//! Section 11 of the description: none of these numbers is a default, a limit
//! or a starting value for a real card.

use super::{Maker, Settings};

/// A simulated card model.
#[derive(Debug)]
pub struct Preset {
    /// Short name for `CANDELA_DEMO_GPUS` and the card id (`demo:sim-<key>`).
    pub key: &'static str,
    pub name: &'static str,
    pub maker: Maker,
    /// The curve isn't a real card's table but derived from operating points.
    pub estimated: bool,
    pub power: Power,
    pub heat: Heat,
    pub memory: Memory,
    pub nvidia: Option<Nvidia>,
    pub amd: Option<Amd>,
    /// The PCI vendor and device id, where the repository already uses one.
    pub pci_id: Option<(u16, u16)>,
}

impl Preset {
    /// The idle clock and voltage.
    pub fn idle(&self) -> (f64, f64) {
        match (&self.nvidia, &self.amd) {
            (Some(nv), _) => (nv.idle_mhz, nv.idle_mv),
            (None, Some(a)) => (a.idle_mhz, a.idle_mv),
            (None, None) => (0.0, 0.0),
        }
    }
}

/// Board power: `static_w + a·k·f·V²` under load (7.2), `idle_w` at idle.
#[derive(Debug)]
pub struct Power {
    pub default_w: f64,
    pub min_w: f64,
    pub max_w: f64,
    pub idle_w: f64,
    /// S: memory, fans, board losses and leakage under load.
    pub static_w: f64,
    /// k, W per MHz·V² at full compute.
    pub k: f64,
    /// How hard the stability test's heavy step works, against the load `k` is
    /// fitted to: that step stays under most cards' power limit.
    pub heavy: f64,
}

impl Power {
    /// The power at `clock` MHz and `mv` with `activity` (busy share times
    /// how hard), W.
    pub fn at(&self, clock: f64, mv: f64, activity: f64) -> f64 {
        let v = mv / 1000.0;
        self.static_w + activity * self.k * clock * v * v
    }
}

/// How the card heats: it settles at `t0_c + c_per_w · power` with a time
/// constant of `tau_s`.
#[derive(Debug)]
pub struct Heat {
    pub t0_c: f64,
    pub c_per_w: f64,
    pub tau_s: f64,
    /// Where the heat budget starts (NVIDIA: the GPU temperature; AMD: the
    /// junction).
    pub slowdown_c: f64,
    /// AMD's junction above the edge: base °C plus °C per W.
    pub hotspot: Option<(f64, f64)>,
    /// The memory above the GPU: base °C plus °C per W (guess for every card:
    /// no source gives the gap; Linux reads no GDDR6X temperature, 8.1).
    pub mem: (f64, f64),
}

impl Heat {
    pub fn hotspot(&self, temp: f64, power: f64) -> Option<f64> {
        self.hotspot.map(|(base, per_w)| temp + base + per_w * power)
    }

    pub fn mem_above(&self, power: f64) -> f64 {
        self.mem.0 + self.mem.1 * power
    }

    /// The fan: off below 45 °C (zero RPM), full at 85 °C (guess; shown only).
    pub fn fan_pct(&self, temp: f64) -> f64 {
        if temp < 45.0 { 0.0 } else { (30.0 + 70.0 * (temp - 45.0) / 40.0).clamp(30.0, 100.0).round() }
    }
}

/// The memory.
#[derive(Debug)]
pub struct Memory {
    pub kind: &'static str,
    /// The memory clock under load and at idle as the driver reports it (AMD:
    /// the overdrive table's unit).
    pub load_mhz: f64,
    pub idle_mhz: f64,
    pub bus_bits: u32,
    pub vram_mb: f64,
    /// The memory check's speed at stock, GB/s (the bus width times the data
    /// rate).
    pub check_gbps: f64,
    /// The offset range the card offers, in its unit (NVIDIA: NVML's).
    pub offset_range: (f64, f64),
    /// Where the memory is fastest, a range the chip's own is drawn from.
    pub best: (f64, f64),
    /// How fast it loses speed past its best: the share of speed per share of
    /// clock beyond it.
    pub falloff: f64,
    /// Wrong results this far beyond the best (drawn from the range); `None`:
    /// it only gets slower (GDDR6 and GDDR6X, 10).
    pub fails_after: Option<(f64, f64)>,
}

/// An NVIDIA card's curve and limits.
#[derive(Debug)]
pub struct Nvidia {
    /// The voltage grid: from, to, step (mV).
    pub grid: (f64, f64, f64),
    /// The stock curve, (mV, MHz), points between filled in linearly.
    pub points: &'static [(f64, f64)],
    /// The clock bins, MHz (Ampere and Ada 15, Blackwell 7.5: 3).
    pub bin: f64,
    /// The card's maximum clock: caps every point (3).
    pub max_clock: f64,
    /// The lowest clock limit the driver takes at offset 0.
    pub span_low: f64,
    /// The default voltage limit under load (8.1).
    pub volt_limit_mv: f64,
    /// The load voltage floor (7.3).
    pub floor_mv: f64,
    pub idle_mhz: f64,
    pub idle_mv: f64,
    /// Where the first 15 MHz temperature bin starts (8.1; question 3).
    pub bins_from_c: f64,
    /// The target temperature the driver offers (Blackwell: none).
    pub temp_target: Option<f64>,
    /// The chip's headroom over the stock curve: (mV, low, high) MHz, the
    /// spread of real samples (6.1, 12.9).
    pub headroom: &'static [(f64, f64, f64)],
}

impl Nvidia {
    /// The stock table on the voltage grid: (mV, MHz on bins).
    pub fn table(&self) -> Vec<(f64, f64)> {
        let (from, to, step) = self.grid;
        let n = ((to - from) / step).round() as usize;
        (0..=n).map(|i| from + i as f64 * step).map(|mv| (mv, self.stock_at(mv))).collect()
    }

    /// The stock clock at `mv`, on bins.
    pub fn stock_at(&self, mv: f64) -> f64 {
        self.on_bin(interpolate(self.points, mv))
    }

    /// `clock` down to its bin.
    pub fn on_bin(&self, clock: f64) -> f64 {
        (clock / self.bin + 1e-9).floor() * self.bin
    }

    /// What the temperature bins take off every point at `temp`, MHz: 15 MHz
    /// for each 5 °C from where they start (8.1).
    pub fn bins_mhz(&self, temp: f64) -> f64 {
        if temp < self.bins_from_c { 0.0 } else { 15.0 * (((temp - self.bins_from_c) / 5.0).floor() + 1.0) }
    }

    /// A point's clock with an offset and the bins: points below 500 MHz are
    /// placeholders that neither move (`gpu-undervolt-interfaces.md` 4.2.5)
    /// nor take the bins.
    pub fn clock_at(&self, stock: f64, offset: f64, bins: f64) -> f64 {
        if stock < 500.0 { stock } else { (stock + offset - bins).max(0.0) }
    }
}

/// How an AMD card's top clock is set.
#[derive(Debug)]
pub enum AmdClock {
    /// RDNA 1 to 3: a highest core clock; `stock` and the range the kernel
    /// prints.
    Max { stock: f64, min: f64, max: f64 },
    /// RDNA 4: a clock offset within this range.
    Offset { min: f64, max: f64 },
}

/// An AMD card's firmware curve and settings.
#[derive(Debug)]
pub struct Amd {
    /// The firmware's voltage for a clock: (MHz, mV), between filled in
    /// linearly, beyond the ends extended.
    pub curve: &'static [(f64, f64)],
    /// The highest voltage the firmware uses.
    pub vmax_mv: f64,
    pub idle_mhz: f64,
    pub idle_mv: f64,
    pub clock: AmdClock,
    /// The lowest voltage offset the card offers, mV.
    pub volt_min: f64,
    /// The power limit's range in % of the card's own.
    pub power_pct: (f64, f64),
    /// The voltage below stock the chip still holds: the spread of samples, mV.
    pub margin: (f64, f64),
}

impl Amd {
    /// The firmware's stock voltage for `clock`.
    pub fn stock_mv(&self, clock: f64) -> f64 {
        interpolate_ext(self.curve, clock)
    }

    /// The voltage it applies for `clock` with `s`.
    pub fn mv_at(&self, clock: f64, s: &Settings) -> f64 {
        let sideways = match self.clock {
            AmdClock::Offset { .. } => s.core_offset,
            AmdClock::Max { .. } => 0.0,
        };
        self.stock_mv(clock - sideways) + s.volt_offset_mv.min(0.0)
    }

    /// The highest clock the card may run with `s`.
    pub fn top_clock(&self, s: &Settings) -> f64 {
        let curve_top = self.curve.last().map_or(0.0, |p| p.0);
        match self.clock {
            AmdClock::Max { stock, .. } => s.clock_limit.unwrap_or(stock),
            AmdClock::Offset { .. } => curve_top + s.core_offset,
        }
    }
}

/// Linear between the points of `pts` (sorted by x), flat beyond the ends.
pub fn interpolate(pts: &[(f64, f64)], x: f64) -> f64 {
    match pts.iter().position(|p| p.0 >= x) {
        None => pts.last().map_or(0.0, |p| p.1),
        Some(0) => pts[0].1,
        Some(i) => {
            let (a, b) = (pts[i - 1], pts[i]);
            if (b.0 - a.0).abs() < 1e-12 { b.1 } else { a.1 + (b.1 - a.1) * (x - a.0) / (b.0 - a.0) }
        }
    }
}

/// Like [`interpolate`], but beyond the ends along the end's slope.
fn interpolate_ext(pts: &[(f64, f64)], x: f64) -> f64 {
    let n = pts.len();
    if n >= 2 && x > pts[n - 1].0 {
        let (a, b) = (pts[n - 2], pts[n - 1]);
        return b.1 + (b.1 - a.1) / (b.0 - a.0) * (x - b.0);
    }
    if n >= 2 && x < pts[0].0 {
        let (a, b) = (pts[0], pts[1]);
        return a.1 - (b.1 - a.1) / (b.0 - a.0) * (a.0 - x);
    }
    interpolate(pts, x)
}

const AMPERE_GRID: (f64, f64, f64) = (450.0, 1243.75, 6.25);
const BLACKWELL_GRID: (f64, f64, f64) = (450.0, 1240.0, 5.0);

/// Every simulated card, in the order the demo lists them.
pub static PRESETS: [&Preset; 9] = [&RTX_3090, &RTX_3080, &RTX_4090, &RTX_5060_TI, &RTX_5070, &RTX_5090, &RX_6800_XT, &RX_7900_XTX, &RX_9070_XT];

/// The preset called `key`.
pub fn preset(key: &str) -> Option<&'static Preset> {
    PRESETS.iter().copied().find(|p| p.key == key)
}

/// RTX 3090, calibrated to this machine's Gigabyte card under Candela's tuning
/// load (5.2, data set D1), with the stock curve of a KFA2 board (4.1, [FT]).
pub static RTX_3090: Preset = Preset {
    key: "rtx3090",
    name: "NVIDIA GeForce RTX 3090",
    maker: Maker::Nvidia,
    estimated: false,
    power: Power {
        // 350 W (100–350) and idle 33–35 W [OWN].
        default_w: 350.0,
        min_w: 100.0,
        max_w: 350.0,
        idle_w: 34.0,
        // Calibrated to D1: 1965 MHz at 342–349 W at 75–79 °C, 1710 MHz at
        // 270–272 W, and 215 W at 30–94 % load at 1815 MHz. S is large: 24 GB of
        // GDDR6X at 9751 MHz and leakage at 80 °C.
        static_w: 150.0,
        k: 0.0890,
        // k is fitted to that very load.
        heavy: 1.0,
    },
    heat: Heat {
        // Fitted to D1: idle 61–64 °C at 34 W, holding 79 °C at 271 W; 75 → 79 °C
        // in 4 s at 342–349 W.
        t0_c: 59.6,
        c_per_w: 0.0717,
        tau_s: 9.0,
        // The software thermal slowdown from 79 °C, 4 °C below the 83 °C target
        // (5.2; why there is question 4).
        slowdown_c: 79.0,
        hotspot: None,
        mem: (4.0, 0.03),
    },
    memory: Memory {
        kind: "GDDR6X",
        // 9751 MHz under load, 405 at idle [OWN].
        load_mhz: 9751.0,
        idle_mhz: 405.0,
        bus_bits: 384,
        vram_mb: 24576.0,
        check_gbps: 936.0,
        // As Candela's fake NVIDIA card (10).
        offset_range: (-2000.0, 3000.0),
        // +500 to +1000 in Afterburner's unit, twice that in NVML's (10).
        best: (1000.0, 2000.0),
        falloff: 3.0,
        fails_after: None,
    },
    nvidia: Some(Nvidia {
        grid: AMPERE_GRID,
        // [FT], every 25 mV and the points between named in 4.1.
        points: &[
            (450.0, 225.0),
            (500.0, 225.0),
            (506.25, 240.0),
            (512.5, 300.0),
            (525.0, 390.0),
            (550.0, 555.0),
            (575.0, 720.0),
            (600.0, 855.0),
            (625.0, 975.0),
            (650.0, 1095.0),
            (675.0, 1185.0),
            (700.0, 1275.0),
            (725.0, 1350.0),
            (750.0, 1425.0),
            (775.0, 1500.0),
            (800.0, 1560.0),
            (825.0, 1620.0),
            (850.0, 1665.0),
            (875.0, 1725.0),
            (900.0, 1770.0),
            (925.0, 1815.0),
            (950.0, 1860.0),
            (975.0, 1890.0),
            (1000.0, 1920.0),
            (1025.0, 1950.0),
            (1050.0, 1980.0),
            (1075.0, 1995.0),
            (1100.0, 2010.0),
            (1125.0, 2025.0),
            (1143.75, 2040.0),
            (1243.75, 2040.0),
        ],
        bin: 15.0,
        // 2130 MHz, the clock limit's span 240..2130 at +0 [OWN] (as fake.rs).
        max_clock: 2130.0,
        span_low: 240.0,
        // Calibrated: 1075 mV (8.1: 1.03–1.07 V) gives 1995 MHz cold and 1965 at
        // 75–79 °C with the bins from 70 °C, as D1's 1965 at 72–79 °C.
        volt_limit_mv: 1075.0,
        // Guess from the Ampere floors of 7.3 (0.744–0.756 V).
        floor_mv: 750.0,
        idle_mhz: 210.0,
        idle_mv: 681.0,
        // Calibrated (question 3): the bins seen at 70, 75 and 80 °C on an RTX
        // 3080 (8.1).
        bins_from_c: 70.0,
        temp_target: Some(83.0),
        // 6.1 and 12.9: the KFA2 search (+90 to +135 at 850–925 mV, +75 to +90
        // above), the ASUS TUF's +210 at 812 mV; above 1050 mV a guess.
        headroom: &[(812.0, 120.0, 210.0), (850.0, 105.0, 150.0), (925.0, 90.0, 135.0), (1000.0, 60.0, 105.0), (1050.0, 60.0, 105.0), (1243.75, 30.0, 90.0)],
    }),
    amd: None,
    pci_id: Some((0x10DE, 0x2204)),
};

/// RTX 3080 with a partner board's stock curve (4.1, [CFG-NOR]).
pub static RTX_3080: Preset = Preset {
    key: "rtx3080",
    name: "NVIDIA GeForce RTX 3080",
    maker: Maker::Nvidia,
    estimated: false,
    power: Power {
        // 320 W, up to 370 on the FE (5.1); the lowest a guess.
        default_w: 320.0,
        min_w: 100.0,
        max_w: 370.0,
        // Guess.
        idle_w: 22.0,
        // Calibrated: power-limited at 320 W at 1935 MHz at 75 °C (the 1931 MHz
        // game average of 5.1), and 1800 MHz at 850 mV about 76 W less (6.1:
        // −42 to −66 W in the published rows, peak readings).
        static_w: 110.0,
        k: 0.1030,
        // Guess.
        heavy: 0.7,
    },
    heat: Heat {
        // Guess: 75 °C at 320 W (the bins of 8.1 were seen at 70–80 °C), 35 °C
        // idle.
        t0_c: 32.0,
        c_per_w: 0.134,
        tau_s: 9.0,
        slowdown_c: 83.0,
        hotspot: None,
        mem: (4.0, 0.03),
    },
    memory: Memory {
        kind: "GDDR6X",
        // Guess: 19 Gbps (the RTX 3090 log saw 9501 MHz as a step too).
        load_mhz: 9501.0,
        idle_mhz: 405.0,
        bus_bits: 320,
        vram_mb: 10240.0,
        check_gbps: 760.0,
        offset_range: (-2000.0, 3000.0),
        // TPU's sample +11 % (10): about +2000 in NVML's unit; others less.
        best: (1000.0, 2100.0),
        falloff: 3.0,
        fails_after: None,
    },
    nvidia: Some(Nvidia {
        grid: AMPERE_GRID,
        points: &[
            (450.0, 210.0),
            (525.0, 210.0),
            (550.0, 270.0),
            (575.0, 420.0),
            (600.0, 585.0),
            (625.0, 750.0),
            (650.0, 915.0),
            (675.0, 1065.0),
            (700.0, 1200.0),
            (725.0, 1275.0),
            (750.0, 1365.0),
            (775.0, 1440.0),
            (800.0, 1515.0),
            (825.0, 1575.0),
            (850.0, 1635.0),
            (875.0, 1695.0),
            (900.0, 1755.0),
            (925.0, 1800.0),
            (950.0, 1845.0),
            (975.0, 1890.0),
            (1000.0, 1935.0),
            (1025.0, 1965.0),
            (1050.0, 1995.0),
            (1075.0, 2010.0),
            (1100.0, 2040.0),
            (1125.0, 2055.0),
            (1187.5, 2055.0),
            (1193.75, 2070.0),
            (1243.75, 2070.0),
        ],
        bin: 15.0,
        // Guess: the other Ampere cards' 2100–2130 MHz (3).
        max_clock: 2100.0,
        span_low: 210.0,
        // 1.05 V under load (5.1, 8.1).
        volt_limit_mv: 1050.0,
        floor_mv: 750.0,
        idle_mhz: 210.0,
        idle_mv: 681.0,
        bins_from_c: 70.0,
        temp_target: Some(83.0),
        // 6.1: 1785–1800 at 850 mV, 1875 at 875, 1905–1935 at 900, 1800 at 806 on
        // one card, 825 mV failing at once on another; above 1000 mV a guess.
        headroom: &[(806.0, 150.0, 270.0), (850.0, 130.0, 180.0), (900.0, 130.0, 180.0), (1000.0, 75.0, 135.0), (1243.75, 45.0, 105.0)],
    }),
    amd: None,
    pci_id: None,
};

/// RTX 4090, **estimated**: no stock curve points of an Ada desktop card were
/// found (question 1). The curve is built from the operating points of 5.1 and
/// 7.4 (2725 MHz at 1050 mV in compute at 430–450 W; about 390 MHz less at
/// 850 mV than at 1000 mV, [HH-4090]) with Blackwell's shape below 900 mV, a
/// guess.
pub static RTX_4090: Preset = Preset {
    key: "rtx4090",
    name: "NVIDIA GeForce RTX 4090 (estimated curve)",
    maker: Maker::Nvidia,
    estimated: true,
    power: Power {
        // 450 W (5.1); 55 % was set in 7.4, so the lowest is below 250 (guess 150).
        default_w: 450.0,
        min_w: 150.0,
        max_w: 450.0,
        idle_w: 25.0,
        // Calibrated: 2725 MHz at 1050 mV at 440 W in compute (5.1); 2575 at
        // 925, 2500 at 900 and 2400 at 875 mV then give 339 / 316 / 292 W against
        // the published 340 / 300 / 270 W (6.1).
        static_w: 60.0,
        k: 0.1265,
        // Guess.
        heavy: 0.7,
    },
    heat: Heat {
        // 60–61 °C at 299 W (6.1); 68 °C at 440 W a guess.
        t0_c: 45.5,
        c_per_w: 0.0503,
        tau_s: 12.0,
        slowdown_c: 83.0,
        hotspot: None,
        mem: (4.0, 0.03),
    },
    memory: Memory {
        kind: "GDDR6X",
        // Guess (21 Gbps).
        load_mhz: 10501.0,
        idle_mhz: 405.0,
        bus_bits: 384,
        vram_mb: 24564.0,
        check_gbps: 1008.0,
        offset_range: (-2000.0, 3000.0),
        // +500 / +1000 in Afterburner's unit in undervolt profiles (10).
        best: (1000.0, 2000.0),
        falloff: 3.0,
        fails_after: None,
    },
    nvidia: Some(Nvidia {
        grid: (450.0, 1240.0, 5.0),
        points: &[
            (450.0, 210.0),
            (740.0, 210.0),
            (850.0, 2310.0),
            (875.0, 2420.0),
            (900.0, 2510.0),
            (925.0, 2580.0),
            (950.0, 2640.0),
            (1000.0, 2700.0),
            (1050.0, 2770.0),
            (1100.0, 2820.0),
            (1240.0, 2900.0),
        ],
        bin: 15.0,
        // Guess.
        max_clock: 3090.0,
        span_low: 210.0,
        // 1050 mV under load (5.1).
        volt_limit_mv: 1050.0,
        floor_mv: 750.0,
        idle_mhz: 210.0,
        idle_mv: 690.0,
        // Guess.
        bins_from_c: 60.0,
        temp_target: Some(83.0),
        // Against this curve the rows of 6.1 (2580 at 875 on two cards, 2800 at
        // 985, 2415 at 850) are about +100 to +160: estimated.
        headroom: &[(850.0, 60.0, 160.0), (875.0, 100.0, 200.0), (985.0, 60.0, 160.0), (1050.0, 40.0, 120.0), (1240.0, 20.0, 90.0)],
    }),
    amd: None,
    pci_id: None,
};

/// RTX 5060 Ti 16 GB (Zotac), its full stock curve and measured power per
/// clock: data set D3 ([HR], Headroom data set, CC BY 4.0).
pub static RTX_5060_TI: Preset = Preset {
    key: "rtx5060ti",
    name: "NVIDIA GeForce RTX 5060 Ti",
    maker: Maker::Nvidia,
    estimated: false,
    power: Power {
        // 180 W (to 200) (5.1); the lowest a guess.
        default_w: 180.0,
        min_w: 120.0,
        max_w: 200.0,
        // Guess.
        idle_w: 10.0,
        // The fit of 7.2 ([HR]).
        static_w: 12.0,
        k: 0.0621,
        // Guess.
        heavy: 0.7,
    },
    heat: Heat {
        // [HR]'s sweep: 41 °C at 51 W, 65–66 °C at 171–175 W.
        t0_c: 30.5,
        c_per_w: 0.205,
        tau_s: 9.0,
        // Blackwell states no target temperature; 90 °C is the RTX 5090's
        // maximum operating temperature (5.1), a guess for where it slows.
        slowdown_c: 90.0,
        hotspot: None,
        mem: (4.0, 0.03),
    },
    memory: Memory {
        kind: "GDDR7",
        // 13801 MHz as NVML reports it [HR].
        load_mhz: 13801.0,
        idle_mhz: 405.0,
        bus_bits: 128,
        vram_mb: 16311.0,
        check_gbps: 448.0,
        offset_range: (-2000.0, 3000.0),
        // +2000 / +2500 in Afterburner's unit [HR]: +4000 / +5000 in NVML's.
        best: (3000.0, 6000.0),
        falloff: 3.0,
        // Guess: GDDR7 corrects and retries before artifacts appear (10).
        fails_after: Some((1000.0, 2000.0)),
    },
    nvidia: Some(Nvidia {
        grid: BLACKWELL_GRID,
        // [HR], 4.2; Blackwell's values ending in 2 or 7 are the 7.5 MHz bins
        // cut down (3), so 1852 is 1852.5.
        points: &[
            (450.0, 180.0),
            (625.0, 180.0),
            (635.0, 292.5),
            (650.0, 817.5),
            (670.0, 1305.0),
            (700.0, 1447.5),
            (725.0, 1552.5),
            (750.0, 1672.5),
            (775.0, 1762.5),
            (800.0, 1852.5),
            (825.0, 1942.5),
            (840.0, 1987.5),
            (845.0, 2160.0),
            (875.0, 2280.0),
            (900.0, 2370.0),
            (925.0, 2460.0),
            (950.0, 2542.5),
            (995.0, 2692.5),
            (1000.0, 2730.0),
            (1050.0, 2827.5),
            (1100.0, 2925.0),
            (1150.0, 3007.5),
            (1200.0, 3082.5),
            (1240.0, 3135.0),
        ],
        bin: 7.5,
        // 3090 MHz [HR].
        max_clock: 3090.0,
        span_low: 600.0,
        // Guess within 1.03–1.07 V (8.1).
        volt_limit_mv: 1050.0,
        // 0.720 V up to 1537 MHz (7.3).
        floor_mv: 720.0,
        idle_mhz: 180.0,
        idle_mv: 680.0,
        // Calibrated to D3: at 65 °C four bins put 2590 MHz at about 980 mV, as
        // measured (question 3).
        bins_from_c: 50.0,
        temp_target: None,
        // [HR]'s hand-made curves: +450 to +570 MHz at 700–925 mV (stability not
        // their subject); higher up a guess.
        headroom: &[(700.0, 420.0, 600.0), (925.0, 420.0, 600.0), (1000.0, 300.0, 450.0), (1240.0, 150.0, 300.0)],
    }),
    amd: None,
    pci_id: None,
};

/// RTX 5070, the stock curve of two cards that agree (4.2, [GA] and [GRC]):
/// data set D5.
pub static RTX_5070: Preset = Preset {
    key: "rtx5070",
    name: "NVIDIA GeForce RTX 5070",
    maker: Maker::Nvidia,
    estimated: false,
    power: Power {
        // 250 W (6.1); the range a guess.
        default_w: 250.0,
        min_w: 150.0,
        max_w: 275.0,
        idle_w: 12.0,
        // Calibrated to the [TF] rows of 6.1: 2850 at 850, 3000 at 900, 3100 at
        // 950 and 3200 at 975 mV give 176 / 204 / 233 / 252 W against the
        // published 175 / 200 / 240 / 255 W.
        static_w: 16.0,
        k: 0.0775,
        // Guess.
        heavy: 0.7,
    },
    heat: Heat {
        // Guess: 70 °C at 250 W, 35 °C idle.
        t0_c: 33.2,
        c_per_w: 0.147,
        tau_s: 9.0,
        slowdown_c: 90.0,
        hotspot: None,
        mem: (4.0, 0.03),
    },
    memory: Memory {
        kind: "GDDR7",
        // Guess, as the RTX 5060 Ti.
        load_mhz: 13801.0,
        idle_mhz: 405.0,
        bus_bits: 192,
        vram_mb: 12227.0,
        check_gbps: 672.0,
        offset_range: (-2000.0, 3000.0),
        // +2000 in Afterburner's unit in all four [TF] rows: +4000 in NVML's.
        best: (3000.0, 6000.0),
        falloff: 3.0,
        fails_after: Some((1000.0, 2000.0)),
    },
    nvidia: Some(Nvidia {
        grid: BLACKWELL_GRID,
        // [GA] (4.2).
        points: &[
            (450.0, 180.0),
            (725.0, 180.0),
            (750.0, 465.0),
            (775.0, 810.0),
            (800.0, 1162.5),
            (810.0, 1245.0),
            (820.0, 1425.0),
            (825.0, 1507.5),
            (850.0, 1860.0),
            (875.0, 2205.0),
            (900.0, 2370.0),
            (920.0, 2445.0),
            (950.0, 2557.5),
            (975.0, 2640.0),
            (995.0, 2692.5),
            (1000.0, 2730.0),
            (1025.0, 2797.5),
            (1050.0, 2850.0),
            (1100.0, 2947.5),
            (1150.0, 3030.0),
            (1200.0, 3112.5),
            (1240.0, 3165.0),
        ],
        bin: 7.5,
        // Guess (the RTX 5060 Ti's and 5090's 3090 MHz).
        max_clock: 3090.0,
        span_low: 600.0,
        volt_limit_mv: 1050.0,
        // Guess, above its placeholders (725 mV).
        floor_mv: 750.0,
        idle_mhz: 180.0,
        idle_mv: 680.0,
        bins_from_c: 50.0,
        temp_target: None,
        // 6.1: 2850 at 850 (+990), 3000 at 900 (+630), 3100 at 950, 3200 at 975
        // mV; above a guess.
        headroom: &[(850.0, 800.0, 1000.0), (900.0, 550.0, 700.0), (950.0, 450.0, 600.0), (975.0, 450.0, 600.0), (1050.0, 250.0, 400.0), (1240.0, 100.0, 250.0)],
    }),
    amd: None,
    pci_id: None,
};

/// RTX 5090: [AG]'s load voltages per locked clock below 900 mV and [AIUP]'s
/// stored stock clocks from 900 mV (4.2): data set D6.
pub static RTX_5090: Preset = Preset {
    key: "rtx5090",
    name: "NVIDIA GeForce RTX 5090",
    maker: Maker::Nvidia,
    estimated: false,
    power: Power {
        // 575 W (400–575 on the FE, 600 on other boards) (5.1).
        default_w: 575.0,
        min_w: 400.0,
        max_w: 600.0,
        // 50.8 W idle in P3 (5.1).
        idle_w: 51.0,
        // Calibrated to D6: 2645 MHz at 575 W in heavy games at 77 °C; 450 W
        // then costs 15 % in the heaviest load, the stock clock at 900 mV saves
        // 77 W and 2572 MHz at 870 mV 119 W (published 135 W peak).
        static_w: 55.0,
        k: 0.2075,
        // Measured on an owner's card, 2026-12-25: 360 to 430 W of 600.
        heavy: 0.55,
    },
    heat: Heat {
        // The FE: 77 °C at 579 W, 68 °C at 444 W ([TF]).
        t0_c: 38.4,
        c_per_w: 0.0667,
        tau_s: 12.0,
        slowdown_c: 90.0,
        hotspot: None,
        mem: (4.0, 0.02),
    },
    memory: Memory {
        kind: "GDDR7",
        // As Candela's fake RTX 5090.
        load_mhz: 14001.0,
        idle_mhz: 405.0,
        bus_bits: 512,
        vram_mb: 32607.0,
        check_gbps: 1792.0,
        offset_range: (-2000.0, 3000.0),
        // +1500 / +2000 in Afterburner's unit ([TF]).
        best: (3000.0, 6000.0),
        falloff: 3.0,
        fails_after: Some((1000.0, 2000.0)),
    },
    nvidia: Some(Nvidia {
        grid: BLACKWELL_GRID,
        // The placeholders up to about 765 mV (3), [AG]'s 1642 MHz at 865 mV,
        // [AIUP] from 900 mV.
        points: &[
            (450.0, 180.0),
            (765.0, 180.0),
            (865.0, 1642.5),
            (900.0, 2045.0),
            (925.0, 2398.0),
            (950.0, 2646.0),
            (975.0, 2742.0),
            (1000.0, 2829.0),
            (1025.0, 2925.0),
            (1050.0, 2956.0),
            (1075.0, 3064.0),
            (1100.0, 3109.0),
            (1150.0, 3199.0),
            (1200.0, 3282.0),
            (1240.0, 3334.0),
        ],
        bin: 7.5,
        // 3090 MHz [AG], [OWN]; the owner's card at +30 read 255..3090 [OWN].
        max_clock: 3090.0,
        span_low: 225.0,
        // About 1.045 V (8.1).
        volt_limit_mv: 1045.0,
        // 0.800 V (7.3).
        floor_mv: 800.0,
        idle_mhz: 900.0,
        idle_mv: 750.0,
        // Calibrated with D6 (question 3): seven bins at the FE's 77 °C.
        bins_from_c: 45.0,
        temp_target: None,
        // 6.1 against this curve: 2805–2895 at 895–900 mV, 2572 at 870, 2902 at
        // 950, 3052 at 975; above a guess.
        headroom: &[(870.0, 760.0, 900.0), (900.0, 700.0, 850.0), (950.0, 250.0, 400.0), (975.0, 300.0, 400.0), (1045.0, 150.0, 300.0), (1240.0, 50.0, 200.0)],
    }),
    amd: None,
    pci_id: Some((0x10DE, 0x2B85)),
};

/// RX 6800 XT (Navi 21) through the Linux overdrive table: data set D8. Its
/// curve is **estimated** (question 2): 775 mV at 500 MHz (the RX 6900 XT's
/// idle reading), 1150 mV at the stock highest clock of 2314 MHz (4.5), a guess
/// between.
pub static RX_6800_XT: Preset = Preset {
    key: "rx6800xt",
    name: "AMD Radeon RX 6800 XT (estimated curve)",
    maker: Maker::Amd,
    estimated: true,
    power: Power {
        // The Navi 21 sample's cap: 289 W (the RX 6900 XT's, 4.5).
        default_w: 289.0,
        min_w: 260.0,
        max_w: 332.0,
        // The RX 6900 XT idles at 36 W with its memory at the top state (4.5).
        idle_w: 36.0,
        // Calibrated to D8: power-limited at 2150 MHz at stock; −125 mV then
        // runs 2314 MHz (the highest clock) at 12 W less.
        static_w: 45.0,
        k: 0.0956,
        // Guess.
        heavy: 0.7,
    },
    heat: Heat {
        // Guess: 72 °C at 289 W, 40 °C idle; the junction about 12 °C above
        // (8.2: 9 °C on an RX 7900 XTX).
        t0_c: 35.4,
        c_per_w: 0.1265,
        tau_s: 9.0,
        // The junction limit, 110 °C (8.2).
        slowdown_c: 110.0,
        hotspot: Some((4.0, 0.03)),
        mem: (4.0, 0.02),
    },
    memory: Memory {
        kind: "GDDR6",
        // 1000 in the table's unit, its top state at idle too (4.5).
        load_mhz: 1000.0,
        idle_mhz: 1000.0,
        bus_bits: 256,
        vram_mb: 16368.0,
        check_gbps: 512.0,
        // The kernel's range 674–1075 (4.5).
        offset_range: (-326.0, 75.0),
        // 2000 → 2100 MHz (8400 effective) held on an RX 6800, 8600 slower; an
        // RX 6800 XT to 8600 (10).
        best: (50.0, 75.0),
        falloff: 1.5,
        fails_after: None,
    },
    nvidia: None,
    amd: Some(Amd {
        curve: &[(500.0, 775.0), (1500.0, 850.0), (2314.0, 1150.0)],
        vmax_mv: 1150.0,
        idle_mhz: 500.0,
        idle_mv: 775.0,
        // 500 / 2314, range 500–2600 (4.5).
        clock: AmdClock::Max { stock: 2314.0, min: 500.0, max: 2600.0 },
        // RDNA 2 prints no range: Candela allows −100 mV (amd_od.rs).
        volt_min: -100.0,
        // ±% as the demo's AMD cards (7.4 and 6.2 name −10 % and +15 %).
        power_pct: (-10.0, 15.0),
        // RDNA 2: −105 to −125 mV held (12.11); the D8 card crashed below −125.
        margin: (100.0, 140.0),
    }),
    pci_id: None,
};

/// RX 7900 XTX (Navi 31) through the Linux overdrive table, **estimated**
/// curve (question 2): 1150 mV maximum (4.5) at 2900 MHz, the most one card was
/// seen at (5.1), the rest a guess.
pub static RX_7900_XTX: Preset = Preset {
    key: "rx7900xtx",
    name: "AMD Radeon RX 7900 XTX (estimated curve)",
    maker: Maker::Amd,
    estimated: true,
    power: Power {
        // 355 W rated (5.1; [LACT]'s sample says 290, question 7); the range
        // −10..+15 % (6.2).
        default_w: 355.0,
        min_w: 300.0,
        max_w: 410.0,
        // Guess (the RX 7900 XT idles at 68 W with its memory at the top state).
        idle_w: 60.0,
        // Guess: power-limited at about 2550 MHz in heavy loads.
        static_w: 70.0,
        k: 0.1047,
        // Guess.
        heavy: 0.7,
    },
    heat: Heat {
        // About 67 °C edge with an 80 °C hot spot (8.2); idle a guess.
        t0_c: 34.5,
        c_per_w: 0.0915,
        tau_s: 10.0,
        slowdown_c: 110.0,
        hotspot: Some((4.0, 0.025)),
        mem: (6.0, 0.02),
    },
    memory: Memory {
        kind: "GDDR6",
        // 1250 in the table's unit, range 97–1500 (4.5).
        load_mhz: 1250.0,
        idle_mhz: 1249.0,
        bus_bits: 384,
        vram_mb: 24560.0,
        check_gbps: 960.0,
        offset_range: (-1153.0, 250.0),
        // Guess: no source for RDNA 3's memory.
        best: (20.0, 100.0),
        falloff: 1.5,
        fails_after: None,
    },
    nvidia: None,
    amd: Some(Amd {
        curve: &[(500.0, 690.0), (1500.0, 760.0), (2000.0, 850.0), (2900.0, 1150.0)],
        vmax_mv: 1150.0,
        idle_mhz: 500.0,
        idle_mv: 690.0,
        // 500 / 3005, range 500–5000 (4.5).
        clock: AmdClock::Max { stock: 3005.0, min: 500.0, max: 5000.0 },
        volt_min: -450.0,
        power_pct: (-10.0, 15.0),
        // RDNA 3: −50 to −150 mV (12.11).
        margin: (50.0, 150.0),
    }),
    pci_id: Some((0x1002, 0x744C)),
};

/// RX 9070 XT (Navi 48, Sapphire Pulse) through the Linux overdrive table:
/// data set D7. Its curve is **estimated** (question 2): 1050 mV at 2800 MHz
/// and the slope near it are calibrated so the model reproduces D7.
pub static RX_9070_XT: Preset = Preset {
    key: "rx9070xt",
    name: "AMD Radeon RX 9070 XT (estimated curve)",
    maker: Maker::Amd,
    estimated: true,
    power: Power {
        // 304 W (4.5, 5.1); −30 % and +10 % were set (6.2).
        default_w: 304.0,
        min_w: 212.0,
        max_w: 340.0,
        // 19 W idle with the memory at its lowest state (4.5).
        idle_w: 19.0,
        // Calibrated to D7: 70.8 fps at 304 W, −30 % alone 63.4 fps.
        static_w: 75.0,
        k: 0.07418,
        // Guess.
        heavy: 0.7,
    },
    heat: Heat {
        // Hot spot 77–88 °C under load (8.2); the edge and idle a guess.
        t0_c: 36.2,
        c_per_w: 0.0947,
        tau_s: 10.0,
        slowdown_c: 110.0,
        hotspot: Some((4.0, 0.05)),
        mem: (6.0, 0.02),
    },
    memory: Memory {
        kind: "GDDR6",
        // 1259 in the table's unit, range 97–1500 (4.5).
        load_mhz: 1259.0,
        idle_mhz: 96.0,
        bus_bits: 256,
        vram_mb: 16304.0,
        check_gbps: 640.0,
        offset_range: (-1162.0, 241.0),
        // A raised memory lowered game performance (10): little room, a guess.
        best: (0.0, 40.0),
        falloff: 1.5,
        fails_after: None,
    },
    nvidia: None,
    amd: Some(Amd {
        // 696 mV idle (4.5); the rest calibrated or a guess.
        curve: &[(500.0, 690.0), (2000.0, 760.0), (2400.0, 800.0), (2800.0, 1050.0), (2954.0, 1150.0)],
        // Guess.
        vmax_mv: 1150.0,
        idle_mhz: 500.0,
        idle_mv: 696.0,
        // Offset −500..+1000, voltage −200..0 (4.5).
        clock: AmdClock::Offset { min: -500.0, max: 1000.0 },
        volt_min: -200.0,
        power_pct: (-30.0, 10.0),
        // RDNA 4: −35 to −125 mV typical, −170 on one card, failures from −40
        // on another (12.11).
        margin: (40.0, 170.0),
    }),
    pci_id: None,
};
