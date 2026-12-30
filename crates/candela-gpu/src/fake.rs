//! GPUs that exist only in memory: the backend of the tests, and of demo mode
//! (`--demo`), so the GPU page can be tried, changes included, on any PC without
//! touching a real card.

use crate::backend::{GpuBackend, WriteError};
use crate::memory::MemoryFacts;
use crate::model::{
    CardBases, Control, FanLive, GpuReading, Live, Pci, PcieLink, Range, Setting, Unit, Vendor, VramSensor,
};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

mod fans;
#[cfg(all(test, target_os = "linux"))]
pub(crate) mod amd_sysfs;
pub use fans::FakeFans;

/// One value of a fake GPU.
#[derive(Clone, Debug, PartialEq)]
pub struct FakeValue {
    pub current: f64,
    pub default: f64,
    pub min: f64,
    pub max: f64,
    pub step: f64,
    /// Set when the card doesn't offer it: what its driver answers.
    pub unsupported: Option<String>,
    /// The driver doesn't state its default (NVIDIA's target temperature).
    pub no_default: bool,
    /// The driver can't report it (NVIDIA's clock limit): see [`Range::unreported`].
    pub unreported: bool,
    /// The driver states no default, and the backend states the value it
    /// first read instead, as the NVML backend does for the target
    /// temperature ([`crate::boot`]); `seen` holds it once read.
    pub first_seen: bool,
    pub seen: Option<f64>,
}

impl FakeValue {
    pub fn new(default: f64, min: f64, max: f64, step: f64) -> Self {
        Self {
            current: default,
            default,
            min,
            max,
            step,
            unsupported: None,
            no_default: false,
            unreported: false,
            first_seen: false,
            seen: None,
        }
    }

    pub fn unsupported(reason: &str) -> Self {
        Self {
            unsupported: Some(reason.to_string()),
            ..Self::new(0.0, 0.0, 0.0, 0.0)
        }
    }

    fn control(&self, unit: Unit) -> Control {
        match &self.unsupported {
            Some(reason) => Control::unsupported(unit, reason.clone()),
            None => Control::Supported {
                unit,
                range: Range {
                    current: self.current,
                    default: if self.no_default {
                        self.seen.filter(|_| self.first_seen)
                    } else {
                        Some(self.default)
                    },
                    min: self.min,
                    max: self.max,
                    step: self.step,
                    unreported: self.unreported,
                },
            },
        }
    }
}

/// A fake GPU. Its fields are public so tests can set the card up as they need.
#[derive(Clone, Debug)]
pub struct FakeGpu {
    pub id: String,
    pub vendor: Vendor,
    pub backend: &'static str,
    pub name: String,
    pub power_unit: Unit,
    pub power: FakeValue,
    pub core: FakeValue,
    pub mem: FakeValue,
    /// The other settings, in [`Setting::ALL`] order.
    pub extra: Vec<(Setting, Unit, FakeValue)>,
    pub writes_need_admin: bool,
    pub experimental: bool,
    pub factory_reset: bool,
    /// The card takes core offsets in bins of this many MHz and rounds to them.
    pub core_bins: Option<f64>,
    /// The driver refuses changes of this setting with this error.
    pub refuse: Option<(Setting, WriteError)>,
    /// Like NVIDIA's driver, the core clock limit's span (its min and, unless
    /// `bases` say the top stays, its max and default) moves with the core
    /// offset on the card: the limit's value
    /// holds the span at offset 0 and the limit set, [`crate::NO_LIMIT`] for
    /// none ([`FakeGpu::NO_LIMIT`]). Writes take the limit as the NVML
    /// backend does: [`crate::NO_LIMIT`] removes it, a number is a limit at
    /// that clock within the span the card states now (else refused, never
    /// clamped), and a reading states a limit as set, also one the offset's
    /// span moved past since.
    pub span_follows_offset: bool,
    /// How far down a negative offset moves the span at most, MHz: an RTX
    /// 3090's lowest clock stopped 30 MHz below stock at -100 (Windows, driver
    /// 621.47). `None`: all the way.
    pub span_drop: Option<f64>,
    /// The clock limit the reading states while the card has lost it: NVML
    /// can't read the locked clocks, so the backend states the one it set
    /// ([`WriteLog::lose_lock`]). `None`: the reading states the card's own.
    pub reported_limit: Option<f64>,
    pub live: Live,
    pub notes: Vec<String>,
    /// PCI address and ids (`None`: the driver doesn't say).
    pub pci: Option<Pci>,
    /// What the driver states about the memory.
    pub memory: MemoryFacts,
    /// The hardware id and AMD's offset bases, as the backend states them.
    pub bases: CardBases,
}

impl FakeGpu {
    /// The clock limit of a card whose span follows the offset, when none is set.
    pub const NO_LIMIT: f64 = crate::NO_LIMIT;

    /// Like an RTX 5090 through NVML: 400-600 W (575 W default), core offsets of
    /// ±1000 MHz, memory offsets from -2000 to +3000 MHz, a core clock limit of
    /// 600-3090 MHz (3090: none) whose lowest clock moves with the core offset
    /// while its top stays, as the Windows driver states it (600-3090 at +0,
    /// 630-3090 at +30, 570-3090 at -100; [`CardBases::top_stays`]), and a target
    /// temperature of 65-88 °C (83 now; NVIDIA states no default, the
    /// backend the value first read); changes need admin mode.
    pub fn nvidia(id: &str, name: &str) -> Self {
        Self {
            id: id.to_string(),
            vendor: Vendor::Nvidia,
            backend: "fake",
            name: name.to_string(),
            power_unit: Unit::Watt,
            power: FakeValue::new(575.0, 400.0, 600.0, 1.0),
            core: FakeValue::new(0.0, -1000.0, 1000.0, 1.0),
            mem: FakeValue::new(0.0, -2000.0, 3000.0, 1.0),
            extra: vec![
                (
                    Setting::CoreClockMax,
                    Unit::Mhz,
                    FakeValue {
                        unreported: true,
                        current: Self::NO_LIMIT,
                        ..FakeValue::new(3090.0, 600.0, 3090.0, 1.0)
                    },
                ),
                (
                    Setting::TempTarget,
                    Unit::Celsius,
                    FakeValue {
                        no_default: true,
                        first_seen: true,
                        ..FakeValue::new(83.0, 65.0, 88.0, 1.0)
                    },
                ),
            ],
            writes_need_admin: true,
            experimental: false,
            factory_reset: false,
            core_bins: None,
            refuse: None,
            span_follows_offset: true,
            span_drop: Some(30.0),
            reported_limit: None,
            live: Live {
                core_clock_mhz: Some(2407.0),
                mem_clock_mhz: Some(14001.0),
                sm_clock_mhz: Some(2407.0),
                video_clock_mhz: Some(1455.0),
                power_w: Some(96.5),
                temp_c: Some(41.0),
                hotspot_c: None,
                vram_temp_c: None,
                fan_percent: Some(30.0),
                fan_rpm: Some(1100.0),
                fans: vec![
                    FanLive {
                        percent: Some(30.0),
                        rpm: Some(1100.0),
                    },
                    FanLive {
                        percent: Some(30.0),
                        rpm: Some(1240.0),
                    },
                ],
                load_pct: Some(3.0),
                mem_load_pct: Some(1.0),
                vram_used_mb: Some(2150.0),
                vram_total_mb: Some(32607.0),
                encoder_pct: Some(0.0),
                decoder_pct: Some(0.0),
                pcie: Some(PcieLink {
                    generation: 1,
                    width: 16,
                    max_generation: Some(5),
                    max_width: Some(16),
                }),
                // As HWMonitor showed them on an Astral RTX 5090: nine link
                // recoveries since the driver loaded, no errors.
                pcie_errors: crate::nvml_fields::PCIE_FIELDS.iter().map(|f| crate::nvml_fields::PcieCount { id: f.id, count: if f.id == "recovery" { 9 } else { 0 } }).collect(),
                ..Live::default()
            },
            notes: Vec::new(),
            pci: None,
            // As NVML states an RTX 5090's: 512 bits, 32,607 MiB.
            memory: MemoryFacts {
                bus_width_bits: Some(512),
                vram_mb: Some(32607.0),
                ..MemoryFacts::default()
            },
            bases: CardBases { top_stays: true, ..CardBases::default() },
        }
    }

    /// Like the RTX 3090 of Candela's first hardware test of the automatic
    /// tuning (Linux, driver 595.112.07, 2026-12-17), as [`FakeGpu::nvidia`]
    /// otherwise: a core clock limit of 240..2130 MHz at +0 MHz, which the driver
    /// moved to 255..2145 at +15.
    pub fn nvidia_3090(id: &str, name: &str) -> Self {
        let mut g = Self::nvidia(id, name);
        if let Some(v) = g.value_mut(Setting::CoreClockMax) {
            *v = FakeValue {
                unreported: true,
                current: Self::NO_LIMIT,
                ..FakeValue::new(2130.0, 240.0, 2130.0, 1.0)
            };
        }
        // The Linux driver moves the top too.
        g.bases.top_stays = false;
        g.span_drop = None;
        g
    }

    /// Like a Radeon through ADLX: a power limit of -10..+15 %, a core clock
    /// offset of ±500 MHz in steps of 2, no memory offset; like an RX 7900 XTX in
    /// AMD Software, a core voltage of 700-1150 mV (1150 stock) in steps of 5, a
    /// minimum core clock of 500-3000 MHz (500 stock), zero RPM (on), and no
    /// current limit or fan speeds; experimental, with AMD's own full reset.
    pub fn amd(id: &str, name: &str) -> Self {
        Self {
            id: id.to_string(),
            vendor: Vendor::Amd,
            backend: "fake",
            name: name.to_string(),
            power_unit: Unit::Percent,
            power: FakeValue::new(0.0, -10.0, 15.0, 1.0),
            core: FakeValue::new(0.0, -500.0, 500.0, 2.0),
            mem: FakeValue::unsupported(
                "This card doesn't offer it (the driver has no VRAM tuning for it)",
            ),
            extra: vec![
                (
                    Setting::TdcLimit,
                    Unit::Percent,
                    FakeValue::unsupported("This card doesn't offer it"),
                ),
                (
                    Setting::Voltage,
                    Unit::Millivolt,
                    FakeValue::new(1150.0, 700.0, 1150.0, 5.0),
                ),
                (
                    Setting::CoreClockMin,
                    Unit::Mhz,
                    FakeValue::new(500.0, 500.0, 3000.0, 1.0),
                ),
                (
                    Setting::ZeroRpm,
                    Unit::Toggle,
                    FakeValue::new(1.0, 0.0, 1.0, 1.0),
                ),
                (
                    Setting::FanMin,
                    Unit::Rpm,
                    FakeValue::unsupported("This card doesn't offer it"),
                ),
                (
                    Setting::FanTarget,
                    Unit::Rpm,
                    FakeValue::unsupported("This card doesn't offer it"),
                ),
            ],
            writes_need_admin: false,
            experimental: true,
            factory_reset: true,
            core_bins: None,
            refuse: None,
            span_follows_offset: false,
            span_drop: None,
            reported_limit: None,
            live: Live {
                core_clock_mhz: Some(2970.0),
                mem_clock_mhz: Some(2518.0),
                power_w: Some(64.0),
                temp_c: Some(38.0),
                hotspot_c: Some(47.0),
                vram_temp_c: Some(52.0),
                mcd_hotspot_c: Some(44.0),
                vr_core_c: Some(43.0),
                vr_soc_c: Some(40.0),
                vr_mem_c: Some(41.0),
                fan_percent: None,
                fan_rpm: Some(0.0),
                load_pct: Some(2.0),
                vram_used_mb: Some(1800.0),
                core_voltage_mv: Some(680.0),
                ..Live::default()
            },
            notes: Vec::new(),
            pci: None,
            // As ADLX states an RX 7900 XTX's (PCI 1002:744C): 24 GB of GDDR6.
            memory: MemoryFacts {
                vram_mb: Some(24560.0),
                memory_type: Some("GDDR6".into()),
                pci_id: Some((0x1002, 0x744C)),
                ..MemoryFacts::default()
            },
            bases: CardBases::default(),
        }
    }

    pub fn reading(&self) -> GpuReading {
        GpuReading {
            id: self.id.clone(),
            vendor: self.vendor,
            backend: self.backend,
            name: self.name.clone(),
            driver_version: Some("fake 1.0".into()),
            experimental: self.experimental,
            live: self.live_now(),
            power_limit: self.power.control(self.power_unit),
            core_offset: self.core.control(Unit::Mhz),
            mem_offset: self.mem.control(Unit::Mhz),
            extra: self
                .extra
                .iter()
                .map(|(s, unit, v)| {
                    // A lost lock reads as the limit set last.
                    let mut v = v.clone();
                    if *s == Setting::CoreClockMax
                        && let Some(r) = self.reported_limit
                    {
                        v.current = r;
                    }
                    match self.span_now() {
                        Some((low, top)) if *s == Setting::CoreClockMax => {
                            (*s, self.moved_limit(&v, *unit, low, top))
                        }
                        _ => (*s, v.control(*unit)),
                    }
                })
                .collect(),
            writes_need_admin: self.writes_need_admin,
            factory_reset: self.factory_reset,
            notes: self.notes.clone(),
            pci: self.pci,
            memory: self.memory.clone(),
            bases: self.bases.clone(),
        }
    }

    /// How far the core offset on the card moves the clock limit's span.
    fn offset_now(&self) -> f64 {
        if self.core.unsupported.is_some() {
            return 0.0;
        }
        self.core.current - self.core.default
    }

    /// The clock limit's span now (P0's lowest clock, the card's top), on a card
    /// whose span follows the offset; `None` on others.
    pub fn span_now(&self) -> Option<(f64, f64)> {
        if !self.span_follows_offset {
            return None;
        }
        let (_, _, v) = self.extra.iter().find(|(s, _, _)| *s == Setting::CoreClockMax)?;
        if v.unsupported.is_some() {
            return None;
        }
        let low = self.offset_now().max(self.span_drop.map_or(f64::NEG_INFINITY, |d| -d));
        Some((v.min + low, v.max + self.top_moved()))
    }

    /// How far the core offset on the card moves the span's top.
    fn top_moved(&self) -> f64 {
        if self.bases.top_stays { 0.0 } else { self.offset_now() }
    }

    /// The clock limit as NVML's backend states it: the span and the default
    /// (the top) as the offset moves them, and the limit as set (no limit:
    /// [`crate::NO_LIMIT`]).
    fn moved_limit(&self, v: &FakeValue, unit: Unit, low: f64, top: f64) -> Control {
        let by = self.top_moved();
        Control::Supported {
            unit,
            range: Range {
                current: v.current,
                default: (!v.no_default).then_some(v.default + by),
                min: low,
                max: top,
                step: v.step,
                unreported: v.unreported,
            },
        }
    }

    /// The live values, with the boost clock moved by the core offset, as
    /// NVAPI states it.
    fn live_now(&self) -> Live {
        let mut live = self.live.clone();
        if self.power_unit == Unit::Watt {
            live.power_limit_w = Some(self.power.current);
        }
        if let Some(boost) = live.boost_clock_mhz.as_mut() {
            *boost += self.core.current;
        }
        live
    }

    /// The setting; `None` when this card's driver doesn't have it at all.
    pub fn value_mut(&mut self, setting: Setting) -> Option<&mut FakeValue> {
        match setting {
            Setting::PowerLimit => Some(&mut self.power),
            Setting::CoreOffset => Some(&mut self.core),
            Setting::MemOffset => Some(&mut self.mem),
            other => self
                .extra
                .iter_mut()
                .find(|(s, _, _)| *s == other)
                .map(|(_, _, v)| v),
        }
    }
}

/// Everything the fake drivers were asked to do, shared with the test that made them.
#[derive(Clone, Default)]
pub struct WriteLog(Arc<Mutex<LogEntries>>);

#[derive(Default)]
struct LogEntries {
    writes: Vec<(String, Setting, f64)>,
    factory_resets: Vec<String>,
    reads: usize,
    /// Writes of this value of this setting are refused (a driver that won't go
    /// back, say), until cleared.
    refuse_value: Option<(Setting, f64)>,
    /// Fans: what was set, and the troubles a test causes ([`fans`]).
    fan_sets: Vec<(String, u32, crate::fans::FanSpeed)>,
    fan_refusal: Option<WriteError>,
    gone: std::collections::BTreeSet<String>,
    fan_resets: Vec<String>,
    /// GPUs whose clock limit goes at the next call ([`WriteLog::lose_lock`]).
    lose_lock: std::collections::BTreeSet<String>,
    /// GPUs without the clock limit the reading states (lost, not written since).
    lock_lost: std::collections::BTreeSet<String>,
    /// Driver versions the readings state instead of the GPU's own ([`WriteLog::set_driver`]).
    drivers: std::collections::BTreeMap<String, String>,
    /// GPUs missing from the readings ([`WriteLog::hide_gpu`]).
    hidden: std::collections::BTreeSet<String>,
}

impl WriteLog {
    fn lock(&self) -> MutexGuard<'_, LogEntries> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The values written, in order: (GPU id, setting, value).
    pub fn writes(&self) -> Vec<(String, Setting, f64)> {
        self.lock().writes.clone()
    }

    pub fn factory_resets(&self) -> Vec<String> {
        self.lock().factory_resets.clone()
    }

    /// From now on the drivers refuse to write `value` to `setting` (`None`: they
    /// take everything again).
    pub fn refuse_value(&self, refuse: Option<(Setting, f64)>) {
        self.lock().refuse_value = refuse;
    }

    /// How often the GPUs were read.
    pub fn reads(&self) -> usize {
        self.lock().reads
    }

    /// From now on GPU `id`'s readings state driver `version` (a driver install).
    pub fn set_driver(&self, id: &str, version: &str) {
        self.lock().drivers.insert(id.to_string(), version.to_string());
    }

    /// GPU `id` is missing from the readings (`true`) or back (a device restart).
    pub fn hide_gpu(&self, id: &str, hidden: bool) {
        let mut l = self.lock();
        if hidden {
            l.hidden.insert(id.to_string());
        } else {
            l.hidden.remove(id);
        }
    }

    /// The fan speeds set, in order: (GPU id, fan, speed).
    pub fn fan_sets(&self) -> Vec<(String, u32, crate::fans::FanSpeed)> {
        self.lock().fan_sets.clone()
    }

    /// From now on the drivers refuse every fan change with `error` (`None`: they
    /// take them again).
    pub fn refuse_fans(&self, error: Option<WriteError>) {
        self.lock().fan_refusal = error;
    }

    /// GPU `id` falls off the bus (`true`) or is back: while gone its fans aren't
    /// listed and every change fails.
    pub fn lose_gpu(&self, id: &str, gone: bool) {
        let mut l = self.lock();
        if gone {
            l.gone.insert(id.to_string());
        } else {
            l.gone.remove(id);
        }
    }

    /// The driver of GPU `id` resets, or the PC wakes: the card's clock limit
    /// is gone while its offsets stay, as on NVIDIA's cards, and its reading
    /// still states the limit set last (NVML can't read the locked clocks).
    pub fn lose_lock(&self, id: &str) {
        self.lock().lose_lock.insert(id.to_string());
    }

    /// Whether GPU `id` has lost its clock limit and none was written since.
    pub fn lock_lost(&self, id: &str) -> bool {
        self.lock().lock_lost.contains(id)
    }

    /// The driver of GPU `id` starts again: its fans go back to the card's control.
    pub fn reset_fans(&self, id: &str) {
        self.lock().fan_resets.push(id.to_string());
    }
}

/// A backend of fake GPUs.
pub struct FakeBackend {
    name: &'static str,
    gpus: Vec<FakeGpu>,
    log: WriteLog,
    /// Demo mode: the live values move, so the page shows updates.
    animate_since: Option<Instant>,
    /// The GPUs' fans, for fan control.
    fans: Vec<FakeFans>,
}

impl FakeBackend {
    pub fn new(gpus: Vec<FakeGpu>) -> Self {
        Self {
            name: "Fake",
            gpus,
            log: WriteLog::default(),
            animate_since: None,
            fans: Vec::new(),
        }
    }

    /// Gives one of the GPUs fans that fan control can set.
    pub fn with_fans(mut self, fans: FakeFans) -> Self {
        self.fans.retain(|f| f.gpu != fans.gpu);
        self.fans.push(fans);
        self
    }

    /// Demo mode's GPUs: an NVIDIA-like card that can be changed without admin
    /// mode, and an AMD-like one that is experimental and needs admin mode, so
    /// both the usable and the greyed-out page can be seen; and an AMD card with
    /// a Linux overdrive table that can be changed, for the automatic tuning's
    /// AMD side ([`FakeBackend::demo_overdrive`]).
    pub fn demo() -> Self {
        let mut nvidia = FakeGpu::nvidia("demo:gpu0", "Demo NVIDIA GPU");
        nvidia.backend = "demo";
        nvidia.writes_need_admin = false;
        nvidia.notes =
            vec!["A demo GPU: changes stay in Candela's memory and touch no card.".into()];
        // Like an ASUS ROG Astral RTX 5090 OC on Windows, so the card's modes and
        // NVAPI's values show.
        nvidia.pci = Some(Pci {
            bus: 1,
            device: 0,
            function: 0,
            vendor: 0x10DE,
            device_id: 0x2B85,
            subsystem_vendor: 0x1043,
            subsystem_device: 0x89E3,
        });
        nvidia.live.boost_clock_mhz = Some(2580.0);
        nvidia.live.base_clock_mhz = Some(2017.0);
        nvidia.live.core_voltage_mv = Some(890.0);
        nvidia.live.hotspot_c = Some(49.0);
        // Every memory sensor PawnIO's module reads on it, the hottest at 46 °C.
        nvidia.live.vram_temp_c = Some(46.0);
        nvidia.live.vram_sensors = Some([42.0, 44.0, 46.0, 45.0, 43.0, 41.0, 42.0, 40.0].iter().zip(0..).map(|(c, id)| VramSensor { id, c: *c }).collect());
        let mut amd = FakeGpu::amd("demo:gpu1", "Demo AMD GPU");
        amd.backend = "demo";
        amd.writes_need_admin = true;
        amd.notes = vec!["A demo GPU: changes stay in Candela's memory and touch no card.".into()];
        Self {
            name: "Demo",
            gpus: vec![nvidia, amd, Self::demo_overdrive()],
            log: WriteLog::default(),
            animate_since: Some(Instant::now()),
            // Two fans like an RTX card's; AMD's fans aren't controlled yet.
            fans: vec![FakeFans::new("demo:gpu0", 2, 30.0)],
        }
    }

    /// Demo mode's second card of the first one's model ("Demo NVIDIA GPU"), in
    /// the next slot (PCI 02:00.0), in a backend of its own: two cards that
    /// share a name, told apart by where they sit.
    pub fn demo_twin() -> Self {
        let mut demo = Self::demo();
        let mut twin = demo.gpus.remove(0);
        twin.id = "demo:gpu3".into();
        if let Some(p) = twin.pci.as_mut() {
            p.bus = 2;
        }
        Self {
            name: "Demo (second card)",
            gpus: vec![twin],
            fans: Vec::new(),
            ..demo
        }
    }

    /// Demo mode's third card: an AMD card the automatic tuning can change
    /// without admin mode, like an RDNA 3 card through the Linux overdrive
    /// table: a voltage offset of -450..0 mV, a highest core clock of 2430 MHz
    /// within the kernel's 500..3000, a memory clock offset of -1122..+281 MHz,
    /// and its voltage read (hwmon `in0_input`).
    fn demo_overdrive() -> FakeGpu {
        let mut g = FakeGpu::amd("demo:gpu2", "Demo AMD GPU (overdrive)");
        g.backend = "demo";
        g.experimental = false;
        g.factory_reset = false;
        g.core = FakeValue::unsupported("This card sets a highest core clock instead (core clock limit)");
        g.mem = FakeValue::new(0.0, -1122.0, 281.0, 1.0);
        for (s, _, v) in &mut g.extra {
            if *s == Setting::Voltage {
                *v = FakeValue::new(0.0, -450.0, 0.0, 1.0);
            }
        }
        // In `Setting::ALL` order: after the minimum core clock.
        let at = g.extra.iter().position(|(s, _, _)| *s == Setting::CoreClockMin).map_or(g.extra.len(), |i| i + 1);
        g.extra.insert(at, (Setting::CoreClockMax, Unit::Mhz, FakeValue::new(2430.0, 500.0, 3000.0, 1.0)));
        g.live.core_clock_mhz = Some(500.0);
        g.live.core_voltage_mv = Some(700.0);
        g.pci = Some(Pci {
            bus: 3,
            device: 0,
            function: 0,
            vendor: 0x1002,
            device_id: 0x744C,
            subsystem_vendor: 0x1002,
            subsystem_device: 0x0E3B,
        });
        g.notes = vec!["A demo GPU: changes stay in Candela's memory and touch no card.".into()];
        g
    }

    /// The log of this backend's calls (shared: it stays readable after the
    /// backend has been handed over).
    pub fn log(&self) -> WriteLog {
        self.log.clone()
    }

    fn gpu_mut(&mut self, id: &str) -> Result<&mut FakeGpu, WriteError> {
        self.gpus
            .iter_mut()
            .find(|g| g.id == id)
            .ok_or_else(|| WriteError::NotFound(format!("no GPU {id}")))
    }

    /// Clock limits lost since the last call go now ([`WriteLog::lose_lock`]).
    fn lose_locks(&mut self) {
        let ids = std::mem::take(&mut self.log.lock().lose_lock);
        for g in self.gpus.iter_mut().filter(|g| ids.contains(&g.id)) {
            let follows = g.span_follows_offset;
            let Some(v) = g.value_mut(Setting::CoreClockMax) else { continue };
            let set = v.current;
            v.current = if follows { FakeGpu::NO_LIMIT } else { v.default };
            g.reported_limit = Some(set);
            self.log.lock().lock_lost.insert(g.id.clone());
        }
    }
}

impl GpuBackend for FakeBackend {
    fn name(&self) -> &'static str {
        self.name
    }

    fn read(&mut self) -> Vec<GpuReading> {
        self.lose_locks();
        self.log.lock().reads += 1;
        let t = self.animate_since.map(|s| s.elapsed().as_secs_f64());
        let (drivers, hidden) = {
            let l = self.log.lock();
            (l.drivers.clone(), l.hidden.clone())
        };
        self.gpus
            .iter_mut()
            .filter(|g| !hidden.contains(&g.id))
            .map(|g| {
                // As the NVML backend notes the target temperature it first reads.
                for (_, _, v) in &mut g.extra {
                    if v.first_seen && v.seen.is_none() {
                        v.seen = Some(v.current);
                    }
                }
                let mut r = g.reading();
                if let Some(t) = t {
                    animate(&mut r.live, t);
                }
                if let Some(d) = drivers.get(&r.id) {
                    r.driver_version = Some(d.clone());
                }
                r
            })
            .collect()
    }

    /// The ids and driver versions alone, as NVML's: not a reading ([`WriteLog::reads`]).
    fn presence(&mut self) -> Vec<(String, Option<String>)> {
        let l = self.log.lock();
        self.gpus
            .iter()
            .filter(|g| !l.hidden.contains(&g.id))
            .map(|g| {
                let driver = l.drivers.get(&g.id).cloned().or_else(|| g.reading().driver_version);
                (g.id.clone(), driver)
            })
            .collect()
    }

    fn write(&mut self, id: &str, setting: Setting, value: f64) -> Result<(), WriteError> {
        self.lose_locks();
        let log = self.log.clone();
        if log
            .lock()
            .refuse_value
            .is_some_and(|(s, v)| s == setting && (v - value).abs() < 1e-9)
        {
            return Err(WriteError::Failed("the driver refused the value".into()));
        }
        let gpu = self.gpu_mut(id)?;
        if let Some((s, e)) = &gpu.refuse
            && *s == setting
        {
            return Err(e.clone());
        }
        let bins = (setting == Setting::CoreOffset)
            .then_some(gpu.core_bins)
            .flatten();
        // NVIDIA's clock limit, as the NVML backend writes it: no limit is
        // a reset of the locked clocks, a number a limit within the span the
        // card states now (read first), refused outside it.
        if setting == Setting::CoreClockMax
            && let Some((low, top)) = gpu.span_now()
        {
            let v = gpu.value_mut(setting).ok_or_else(|| {
                WriteError::Unsupported(format!("the driver has no {}", setting.label()))
            })?;
            if !crate::is_no_limit(value) && !(value.is_finite() && value >= low && value <= top) {
                return Err(WriteError::Failed(format!("{value} is out of range")));
            }
            v.current = value;
            gpu.reported_limit = None;
            let mut l = log.lock();
            l.lock_lost.remove(id);
            l.writes.push((id.to_string(), setting, value));
            return Ok(());
        }
        let v = gpu.value_mut(setting).ok_or_else(|| {
            WriteError::Unsupported(format!("the driver has no {}", setting.label()))
        })?;
        if let Some(reason) = &v.unsupported {
            return Err(WriteError::Unsupported(reason.clone()));
        }
        // Drivers check the range themselves too.
        if !(v.min..=v.max).contains(&value) {
            return Err(WriteError::Failed(format!("{value} is out of range")));
        }
        v.current = match bins {
            Some(b) => (value / b).round() * b,
            None => value,
        };
        if setting == Setting::CoreClockMax {
            gpu.reported_limit = None;
            log.lock().lock_lost.remove(id);
        }
        log.lock().writes.push((id.to_string(), setting, value));
        Ok(())
    }

    fn factory_reset(&mut self, id: &str) -> Result<(), WriteError> {
        let log = self.log.clone();
        let gpu = self.gpu_mut(id)?;
        if !gpu.factory_reset {
            return Err(WriteError::Unsupported("no factory reset".into()));
        }
        let follows = gpu.span_follows_offset;
        for v in [&mut gpu.power, &mut gpu.core, &mut gpu.mem] {
            v.current = v.default;
        }
        for (s, _, v) in &mut gpu.extra {
            v.current = if follows && *s == Setting::CoreClockMax { FakeGpu::NO_LIMIT } else { v.default };
        }
        gpu.reported_limit = None;
        log.lock().lock_lost.remove(id);
        log.lock().factory_resets.push(id.to_string());
        Ok(())
    }

    fn read_fans(&mut self) -> Vec<crate::fans::GpuFans> {
        let (gone, resets) = {
            let mut l = self.log.lock();
            (l.gone.clone(), std::mem::take(&mut l.fan_resets))
        };
        for f in self.fans.iter_mut().filter(|f| resets.contains(&f.gpu)) {
            f.fixed.iter_mut().for_each(|p| *p = None);
        }
        let t = self.animate_since.map(|s| s.elapsed().as_secs_f64());
        self.fans
            .iter()
            .filter(|f| !gone.contains(&f.gpu))
            .filter_map(|f| {
                let mut gpu = self.gpus.iter().find(|g| g.id == f.gpu)?.reading();
                if let Some(t) = t {
                    animate(&mut gpu.live, t);
                }
                Some(f.read(&gpu))
            })
            .collect()
    }

    fn set_fan(
        &mut self,
        id: &str,
        index: u32,
        speed: crate::fans::FanSpeed,
    ) -> Result<(), WriteError> {
        let log = self.log.clone();
        {
            let l = log.lock();
            if l.gone.contains(id) {
                return Err(WriteError::NotFound("the GPU isn't there any more".into()));
            }
            if let Some(e) = &l.fan_refusal {
                return Err(e.clone());
            }
        }
        if take_reset(&log, id) {
            for f in self.fans.iter_mut().filter(|f| f.gpu == id) {
                f.fixed.iter_mut().for_each(|p| *p = None);
            }
        }
        self.fans
            .iter_mut()
            .find(|f| f.gpu == id)
            .ok_or_else(|| WriteError::NotFound(format!("no fans on {id}")))?
            .set(index, speed)?;
        log.lock().fan_sets.push((id.to_string(), index, speed));
        Ok(())
    }
}

/// Takes a pending driver reset of GPU `id` (see [`WriteLog::reset_fans`]).
fn take_reset(log: &WriteLog, id: &str) -> bool {
    let mut l = log.lock();
    let before = l.fan_resets.len();
    l.fan_resets.retain(|g| g != id);
    l.fan_resets.len() != before
}

/// Moves demo live values gently, `t` seconds after the demo started.
fn animate(live: &mut Live, t: f64) {
    let wave = |period: f64| (t * std::f64::consts::TAU / period).sin();
    let shift = |v: &mut Option<f64>, by: f64| {
        if let Some(x) = v {
            *x = ((*x + by) * 10.0).round() / 10.0;
        }
    };
    shift(&mut live.temp_c, 4.0 * wave(40.0));
    shift(&mut live.hotspot_c, 6.0 * wave(40.0));
    shift(&mut live.vram_temp_c, 2.0 * wave(60.0));
    for m in live.vram_sensors.iter_mut().flatten() {
        m.c = ((m.c + 2.0 * wave(60.0)) * 10.0).round() / 10.0;
    }
    shift(&mut live.power_w, 12.0 * wave(17.0));
    shift(&mut live.core_clock_mhz, (30.0 * wave(23.0)).round());
    shift(&mut live.fan_percent, (3.0 * wave(40.0)).round());
    shift(&mut live.load_pct, (2.0 * wave(11.0)).round());
    for (i, fan) in live.fans.iter_mut().enumerate() {
        shift(&mut fan.percent, (3.0 * wave(40.0)).round());
        shift(&mut fan.rpm, (40.0 * wave(40.0 + i as f64)).round());
    }
    if let Some(first) = live.fans.first() {
        live.fan_percent = first.percent;
        live.fan_rpm = first.rpm;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn demo_gpus_read_and_change_in_memory() {
        let mut demo = FakeBackend::demo();
        let gpus = demo.read();
        assert_eq!(gpus.len(), 3);
        assert!(gpus.iter().all(|g| g.backend == "demo"));
        demo.write("demo:gpu0", Setting::PowerLimit, 500.0).unwrap();
        let after = demo.read();
        assert_eq!(after[0].power_limit.range().unwrap().current, 500.0);
        assert!(matches!(
            demo.write("demo:gpu1", Setting::MemOffset, 100.0),
            Err(WriteError::Unsupported(_))
        ));
        assert!(matches!(
            demo.write("demo:gpu9", Setting::PowerLimit, 1.0),
            Err(WriteError::NotFound(_))
        ));
        demo.write("demo:gpu1", Setting::CoreOffset, 100.0).unwrap();
        demo.factory_reset("demo:gpu1").unwrap();
        assert_eq!(demo.read()[1].core_offset.range().unwrap().current, 0.0);
        assert_eq!(demo.log().factory_resets(), ["demo:gpu1"]);
        assert!(demo.factory_reset("demo:gpu0").is_err());
    }

    fn limit(b: &mut FakeBackend) -> (f64, f64, Option<f64>, f64) {
        let r = b.read().remove(0);
        let r = r.control(Setting::CoreClockMax).and_then(Control::range).unwrap().clone();
        (r.min, r.max, r.default, r.current)
    }

    /// As Candela's hardware test read an RTX 3090 (2026-12-17): the span moves
    /// with the offset, a limit stays the clock it was set to, and a write is
    /// taken as the NVML backend takes it: no limit explicitly, a number as a
    /// limit within the span the card states now.
    #[test]
    fn the_nvidia_clock_limit_moves_with_the_offset_like_the_driver() {
        let mut b = FakeBackend::new(vec![FakeGpu::nvidia_3090("nvml:GPU-1", "RTX 3090")]);
        let id = "nvml:GPU-1";
        let none = crate::NO_LIMIT;
        assert_eq!(limit(&mut b), (240.0, 2130.0, Some(2130.0), none));
        b.write(id, Setting::CoreOffset, 15.0).unwrap();
        assert_eq!(limit(&mut b), (255.0, 2145.0, Some(2145.0), none));
        b.write(id, Setting::CoreClockMax, 2000.0).unwrap();
        assert_eq!(limit(&mut b), (255.0, 2145.0, Some(2145.0), 2000.0));
        // The reset of the hardware test: the offset to 0, then no limit.
        b.write(id, Setting::CoreOffset, 0.0).unwrap();
        b.write(id, Setting::CoreClockMax, none).unwrap();
        assert_eq!(limit(&mut b), (240.0, 2130.0, Some(2130.0), none));
        b.write(id, Setting::CoreOffset, 60.0).unwrap();
        assert_eq!(limit(&mut b).3, none, "no limit left");
        // The stock top while +60 is on is a limit below the top.
        b.write(id, Setting::CoreClockMax, 2130.0).unwrap();
        assert_eq!(limit(&mut b), (300.0, 2190.0, Some(2190.0), 2130.0));
        // The top of the span is a limit too, not none: back at +0 it caps
        // the card at 2190 still.
        b.write(id, Setting::CoreClockMax, 2190.0).unwrap();
        b.write(id, Setting::CoreOffset, 0.0).unwrap();
        assert_eq!(limit(&mut b), (240.0, 2130.0, Some(2130.0), 2190.0));
        // Outside the span now: refused, never clamped.
        assert!(b.write(id, Setting::CoreClockMax, 200.0).is_err());
        assert!(b.write(id, Setting::CoreClockMax, 2131.0).is_err());
        assert!(b.write(id, Setting::CoreClockMax, f64::NAN).is_err());
        // A limit near the bottom stays as set when +60 moves the span past it.
        b.write(id, Setting::CoreClockMax, 250.0).unwrap();
        b.write(id, Setting::CoreOffset, 60.0).unwrap();
        assert_eq!(limit(&mut b), (300.0, 2190.0, Some(2190.0), 250.0));
        // The demo's NVIDIA card moves the lowest clock only.
        let mut demo = FakeBackend::demo();
        demo.write("demo:gpu0", Setting::CoreOffset, 100.0).unwrap();
        assert_eq!(limit(&mut demo), (700.0, 3090.0, Some(3090.0), none), "as on Windows: the top stays");
        demo.write("demo:gpu0", Setting::CoreOffset, -100.0).unwrap();
        assert_eq!(limit(&mut demo), (570.0, 3090.0, Some(3090.0), none), "the lowest clock drops so far only");
    }

    /// The target temperature's default is the value first read, as the NVML
    /// backend states it; a fresh card read directly has none.
    #[test]
    fn the_first_target_temperature_read_is_its_default() {
        let mut b = FakeBackend::new(vec![FakeGpu::nvidia("nvml:GPU-1", "RTX 5090")]);
        let temp = |b: &mut FakeBackend| b.read()[0].control(Setting::TempTarget).and_then(Control::range).cloned().unwrap();
        assert_eq!(temp(&mut b).default, Some(83.0));
        b.write("nvml:GPU-1", Setting::TempTarget, 87.0).unwrap();
        let r = temp(&mut b);
        assert_eq!((r.current, r.default), (87.0, Some(83.0)));
        let fresh = FakeGpu::nvidia("nvml:GPU-1", "RTX 5090").reading();
        assert_eq!(fresh.control(Setting::TempTarget).and_then(Control::range).unwrap().default, None);
    }
}
