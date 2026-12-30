//! What Candela knows about a graphics card: the values it can change (the power
//! limit and the core and memory clock offsets on every card, and what else the
//! vendor's interface has), each with the limits the card and driver state, and
//! the live values shown next to them.
//!
//! A backend fills a [`GpuReading`] by reading only. [`GpuView`] is what the
//! website gets: the reading plus, for each value, whether Candela may change it
//! now and why not.

use serde::{Deserialize, Serialize};

/// Who made the GPU.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Vendor {
    Nvidia,
    Amd,
}

/// The values Candela can change. The first three exist for every GPU (greyed
/// out where the card doesn't offer them); the others only where the vendor's
/// interface has them at all (see [`GpuReading::extra`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Setting {
    PowerLimit,
    /// AMD: the current limit (TDC), in percent of the card's own.
    TdcLimit,
    /// AMD: the core voltage in mV (an absolute maximum on RDNA 3 and older, an
    /// offset from RDNA 4 on). Lower is an undervolt.
    Voltage,
    /// AMD: the lowest core clock the card may run at.
    CoreClockMin,
    CoreOffset,
    /// NVIDIA: the highest core clock the card may boost to (NVML's locked
    /// clocks), an absolute clock; "no limit" is the explicit [`NO_LIMIT`],
    /// never a number. AMD: the highest core clock of the overdrive table.
    CoreClockMax,
    MemOffset,
    /// NVIDIA: the temperature the card's boost and fans aim for (NVML's
    /// acoustic threshold, "GPU target temperature").
    TempTarget,
    /// AMD: the fans stop while the card is cool (1) or always turn (0).
    ZeroRpm,
    /// AMD: the lowest fan speed, in rpm.
    FanMin,
    /// AMD: the fan speed the card aims for under load, in rpm.
    FanTarget,
    /// AMD: the minimum acoustic limit, in MHz (ADLX states no more about it).
    AcousticLimit,
}

impl Setting {
    /// In the order changes are written: the power limits before the clocks that
    /// need them.
    pub const ALL: [Setting; 12] = [
        Setting::PowerLimit,
        Setting::TdcLimit,
        Setting::Voltage,
        Setting::CoreClockMin,
        Setting::CoreOffset,
        Setting::CoreClockMax,
        Setting::MemOffset,
        Setting::TempTarget,
        Setting::ZeroRpm,
        Setting::FanMin,
        Setting::FanTarget,
        Setting::AcousticLimit,
    ];

    /// The settings every GPU lists, supported or not.
    pub const BASE: [Setting; 3] = [Setting::PowerLimit, Setting::CoreOffset, Setting::MemOffset];

    /// How people call it, for messages.
    pub fn label(self) -> &'static str {
        match self {
            Setting::PowerLimit => "power limit",
            Setting::TdcLimit => "current limit (TDC)",
            Setting::Voltage => "core voltage",
            Setting::CoreClockMin => "minimum core clock",
            Setting::CoreOffset => "core clock offset",
            Setting::CoreClockMax => "core clock limit",
            Setting::MemOffset => "memory clock offset",
            Setting::TempTarget => "target temperature",
            Setting::ZeroRpm => "zero RPM",
            Setting::FanMin => "minimum fan speed",
            Setting::FanTarget => "target fan speed",
            Setting::AcousticLimit => "fan acoustic limit",
        }
    }

    /// The key of the setting in `GET /api/gpu` (`power_limit`, `core_clock_max`).
    pub fn key(self) -> &'static str {
        match self {
            Setting::PowerLimit => "power_limit",
            Setting::TdcLimit => "tdc_limit",
            Setting::Voltage => "voltage",
            Setting::CoreClockMin => "core_clock_min",
            Setting::CoreOffset => "core_offset",
            Setting::CoreClockMax => "core_clock_max",
            Setting::MemOffset => "mem_offset",
            Setting::TempTarget => "temp_target",
            Setting::ZeroRpm => "zero_rpm",
            Setting::FanMin => "fan_min",
            Setting::FanTarget => "fan_target",
            Setting::AcousticLimit => "acoustic_limit",
        }
    }

    /// The unit a setting comes in when no reading says otherwise (only the power
    /// limit differs between vendors).
    pub fn unit(self) -> Unit {
        match self {
            Setting::PowerLimit => Unit::Watt,
            Setting::TdcLimit => Unit::Percent,
            Setting::Voltage => Unit::Millivolt,
            Setting::TempTarget => Unit::Celsius,
            Setting::ZeroRpm => Unit::Toggle,
            Setting::FanMin | Setting::FanTarget => Unit::Rpm,
            Setting::CoreClockMin
            | Setting::CoreOffset
            | Setting::CoreClockMax
            | Setting::MemOffset
            | Setting::AcousticLimit => Unit::Mhz,
        }
    }
}

/// The unit a GPU states a value in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Unit {
    /// NVIDIA's power limit.
    #[serde(rename = "W")]
    Watt,
    /// AMD's power and current limits: percent above or below the card's own (0
    /// is stock).
    #[serde(rename = "%")]
    Percent,
    #[serde(rename = "MHz")]
    Mhz,
    #[serde(rename = "mV")]
    Millivolt,
    #[serde(rename = "°C")]
    Celsius,
    #[serde(rename = "rpm")]
    Rpm,
    /// On (1) or off (0).
    #[serde(rename = "toggle")]
    Toggle,
}

impl Unit {
    pub fn symbol(self) -> &'static str {
        match self {
            Unit::Watt => "W",
            Unit::Percent => "%",
            Unit::Mhz => "MHz",
            Unit::Millivolt => "mV",
            Unit::Celsius => "°C",
            Unit::Rpm => "rpm",
            Unit::Toggle => "",
        }
    }

    /// Whether the driver takes whole numbers only (MHz, percent). Watts become
    /// NVIDIA's milliwatts, so they may have decimals.
    pub fn whole(self) -> bool {
        !matches!(self, Unit::Watt)
    }
}

/// A value the card lets software change, as card and driver state it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Range {
    /// What the card runs with now: the driver default, Candela's value, or
    /// whatever another program (MSI Afterburner, AMD Software) set. NVIDIA's
    /// clock limit: [`NO_LIMIT`] while none is set, else the limit (which may
    /// lie outside the span once the core offset moved it).
    pub current: f64,
    /// What it runs with when nothing changed it; 0 for offsets. `None` when the
    /// driver doesn't say.
    pub default: Option<f64>,
    pub min: f64,
    pub max: f64,
    /// The steps the driver works in (a hint for sliders; 0: any value).
    pub step: f64,
    /// The driver can't report the value (NVIDIA's clock limit): `current` is
    /// what Candela last set since it started, else the default. Such a value is
    /// always written, even when it seems to be there already.
    pub unreported: bool,
}

/// One setting of one GPU as read.
#[derive(Clone, Debug, PartialEq)]
pub enum Control {
    Supported {
        unit: Unit,
        range: Range,
    },
    /// The card or driver doesn't offer it; `reason` says what the driver answered.
    Unsupported {
        unit: Unit,
        reason: String,
    },
}

impl Control {
    pub fn unit(&self) -> Unit {
        match self {
            Control::Supported { unit, .. } | Control::Unsupported { unit, .. } => *unit,
        }
    }

    pub fn range(&self) -> Option<&Range> {
        match self {
            Control::Supported { range, .. } => Some(range),
            Control::Unsupported { .. } => None,
        }
    }

    pub fn unsupported(unit: Unit, reason: impl Into<String>) -> Self {
        Control::Unsupported {
            unit,
            reason: reason.into(),
        }
    }
}

/// One of a card's memory sensors.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct VramSensor {
    /// The number of the place the card reports it at. Which memory chip that is
    /// isn't known.
    pub id: u8,
    pub c: f64,
}

/// Why the hot spot or the memory temperature is missing though the card has it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TempsNote {
    /// `pawnio_missing`, `pawnio_old`, `no_rights`, `paused` or `failed`.
    pub code: &'static str,
    pub message: String,
}

/// Live values shown next to the settings; `None` where the GPU doesn't report one.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Live {
    pub core_clock_mhz: Option<f64>,
    pub mem_clock_mhz: Option<f64>,
    /// NVIDIA: the streaming multiprocessors' clock and the video engines' clock
    /// (NVML's `NVML_CLOCK_SM` and `NVML_CLOCK_VIDEO`).
    pub sm_clock_mhz: Option<f64>,
    pub video_clock_mhz: Option<f64>,
    /// Board power draw.
    pub power_w: Option<f64>,
    /// The power limit the card keeps to now, W, where the driver says it in watts.
    pub power_limit_w: Option<f64>,
    /// The power limit holds the clock down now (NVIDIA: NVML's software power
    /// cap among the reasons for the clock).
    pub power_capped: Option<bool>,
    /// NVIDIA: the power of NVML's module scope (GPU and memory) and of the
    /// memory alone, where the card reports them (data-centre cards mostly).
    pub power_module_w: Option<f64>,
    pub power_memory_w: Option<f64>,
    /// The GPU temperature (the edge of the die on AMD cards).
    pub temp_c: Option<f64>,
    /// The hottest point of the die (AMD's junction temperature).
    pub hotspot_c: Option<f64>,
    /// The memory (VRAM): NVIDIA's memory junction or hottest memory sensor, AMD's
    /// memory temperature.
    pub vram_temp_c: Option<f64>,
    /// Each memory sensor of an RTX 30, 40 or 50 card (Windows, through PawnIO;
    /// docs/protocols/nvapi-thermal-sensors.md, section 10).
    pub vram_sensors: Option<Vec<VramSensor>>,
    pub temps_note: Option<TempsNote>,
    /// The hottest memory cache die of a chiplet GPU (AMD Navi 31 and 32).
    pub mcd_hotspot_c: Option<f64>,
    /// The voltage regulators: the core's, the SoC's and the memory's (AMD, from
    /// ADL's PMLog; the hotter of two memory regulators).
    pub vr_core_c: Option<f64>,
    pub vr_soc_c: Option<f64>,
    pub vr_mem_c: Option<f64>,
    /// The first fan, in percent of its maximum.
    pub fan_percent: Option<f64>,
    /// The first fan.
    pub fan_rpm: Option<f64>,
    /// Every fan the driver reports, in its order (NVML's fan index); the first
    /// is the one above. Empty where the driver has no per-fan values.
    pub fans: Vec<FanLive>,
    /// The boost clock the driver runs the card at now, the current core clock
    /// offset included: what ASUS GPU Tweak III calls "GPU Boost Clock" (NVIDIA,
    /// through NVAPI on Windows).
    pub boost_clock_mhz: Option<f64>,
    /// The base clock, likewise.
    pub base_clock_mhz: Option<f64>,
    /// The core voltage (NVIDIA through NVAPI on Windows).
    pub core_voltage_mv: Option<f64>,
    /// GPU load.
    pub load_pct: Option<f64>,
    /// Memory controller load.
    pub mem_load_pct: Option<f64>,
    /// Video memory in use and in all, in MiB.
    pub vram_used_mb: Option<f64>,
    pub vram_total_mb: Option<f64>,
    /// Video encoder and decoder load.
    pub encoder_pct: Option<f64>,
    pub decoder_pct: Option<f64>,
    /// The PCI Express link.
    pub pcie: Option<PcieLink>,
    /// NVIDIA: the PCI Express error counters the driver gives, each counted
    /// since it loaded ([`crate::nvml_fields::PCIE_FIELDS`]); empty without them.
    pub pcie_errors: Vec<crate::nvml_fields::PcieCount>,
}

/// One fan as the driver reports it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct FanLive {
    /// In percent of its maximum (NVIDIA: the speed the driver sets it to).
    pub percent: Option<f64>,
    pub rpm: Option<f64>,
}

/// The PCI Express link now (cards drop to a slower link while idle) and the
/// fastest the card and board can do.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct PcieLink {
    pub generation: u32,
    pub width: u32,
    pub max_generation: Option<u32>,
    pub max_width: Option<u32>,
}

/// Where a card sits on the PCI bus and its ids: the card maker's subsystem ids
/// tell models apart (`1043:89E3` is ASUS's ROG Astral RTX 5090 OC).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pci {
    pub bus: u8,
    pub device: u8,
    pub function: u8,
    pub vendor: u16,
    pub device_id: u16,
    pub subsystem_vendor: u16,
    pub subsystem_device: u16,
}

impl Serialize for Pci {
    /// `{"address": "01:00.0", "id": "10DE:2B85", "subsystem": "1043:89E3"}`
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut out = s.serialize_struct("Pci", 3)?;
        out.serialize_field(
            "address",
            &format!("{:02x}:{:02x}.{}", self.bus, self.device, self.function),
        )?;
        out.serialize_field("id", &format!("{:04X}:{:04X}", self.vendor, self.device_id))?;
        out.serialize_field(
            "subsystem",
            &format!("{:04X}:{:04X}", self.subsystem_vendor, self.subsystem_device),
        )?;
        out.end()
    }
}

/// Everything a backend reads from one GPU. Reading never changes anything.
#[derive(Clone, Debug, PartialEq)]
pub struct GpuReading {
    /// Stable across restarts: the GPU's UUID (NVIDIA) or its PCI instance (AMD).
    pub id: String,
    pub vendor: Vendor,
    /// `nvml`, `adlx` or `demo`.
    pub backend: &'static str,
    pub name: String,
    pub driver_version: Option<String>,
    /// The backend was written from documentation and never ran on real hardware:
    /// its changes are only allowed while experimental drivers are on.
    pub experimental: bool,
    pub live: Live,
    pub power_limit: Control,
    pub core_offset: Control,
    pub mem_offset: Control,
    /// The other settings this vendor's interface has, in [`Setting::ALL`] order:
    /// the clock limit and target temperature (NVIDIA), the current limit,
    /// voltage, minimum clock and fan tuning (AMD). Unsupported ones are listed
    /// too, with the driver's reason.
    pub extra: Vec<(Setting, Control)>,
    /// Changing values needs administrator rights (root on Linux).
    pub writes_need_admin: bool,
    /// The vendor's own "reset all tuning" exists (AMD's `ResetToFactory`).
    pub factory_reset: bool,
    /// What the website should know about this GPU's values (how AMD's clock
    /// offsets are counted, for example).
    pub notes: Vec<String>,
    /// Where the card is and its PCI ids, where the driver reports them.
    pub pci: Option<Pci>,
    /// What the driver states about the memory (bus width, size, type), for
    /// the thermal map's chips; see [`crate::memory`].
    pub memory: crate::memory::MemoryFacts,
    /// What other programs' saved profiles are matched to and counted from
    /// ([`crate::import`]), where the backend states it.
    pub bases: CardBases,
}

/// The card's hardware id, the clocks its AMD offsets count from (what an
/// import of another program's profile needs beyond the settings,
/// [`crate::import`]) and what NVIDIA's offset moves. Empty where the backend
/// doesn't state them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CardBases {
    /// The Windows hardware id (`PCI\VEN_1002&DEV_747E&SUBSYS_...`), for
    /// cards whose reading has no PCI address (ADLX).
    pub hardware_id: Option<String>,
    /// AMD: the driver's default maximum core clock, which the core clock
    /// offset moves.
    pub core_max_mhz: Option<f64>,
    /// AMD: the driver's default maximum memory clock, likewise.
    pub mem_max_mhz: Option<f64>,
    /// NVIDIA: the card's maximum core clock (the top of the clock limit's
    /// span) reads the same whatever the core offset, as with the Windows
    /// driver; `false`: it moves with the offset, as with the Linux driver
    /// ([`crate::guard::span_shift`]).
    pub top_stays: bool,
}

impl GpuReading {
    /// The setting as read; `None` when this GPU's interface doesn't have it.
    pub fn control(&self, setting: Setting) -> Option<&Control> {
        match setting {
            Setting::PowerLimit => Some(&self.power_limit),
            Setting::CoreOffset => Some(&self.core_offset),
            Setting::MemOffset => Some(&self.mem_offset),
            other => self
                .extra
                .iter()
                .find(|(s, _)| *s == other)
                .map(|(_, c)| c),
        }
    }

    /// Whether `setting` of this GPU takes [`NO_LIMIT`].
    pub fn takes_no_limit(&self, setting: Setting) -> bool {
        takes_no_limit(self.vendor, setting)
    }

    /// The unit this GPU states `setting` in.
    pub fn unit(&self, setting: Setting) -> Unit {
        self.control(setting)
            .map_or_else(|| setting.unit(), Control::unit)
    }

    /// The field of `PUT /api/gpu/{id}` (and of saved values) that sets `setting`.
    pub fn field(&self, setting: Setting) -> &'static str {
        field(setting, self.unit(setting))
    }
}

/// The API field for a setting in a unit.
pub fn field(setting: Setting, unit: Unit) -> &'static str {
    match (setting, unit) {
        (Setting::PowerLimit, Unit::Percent) => "power_limit_pct",
        (Setting::PowerLimit, _) => "power_limit_w",
        (Setting::TdcLimit, _) => "tdc_limit_pct",
        (Setting::Voltage, _) => "voltage_mv",
        (Setting::CoreClockMin, _) => "core_clock_min_mhz",
        (Setting::CoreOffset, _) => "core_offset_mhz",
        (Setting::CoreClockMax, _) => "core_clock_max_mhz",
        (Setting::MemOffset, _) => "mem_offset_mhz",
        (Setting::TempTarget, _) => "temp_target_c",
        (Setting::ZeroRpm, _) => "zero_rpm",
        (Setting::FanMin, _) => "fan_min_rpm",
        (Setting::FanTarget, _) => "fan_target_rpm",
        (Setting::AcousticLimit, _) => "fan_acoustic_limit_mhz",
    }
}

/// Declares [`Values`]: one optional number per API field, with the list of
/// fields and access by name.
macro_rules! values {
    ($($(#[$doc:meta])* $name:ident),+ $(,)?) => {
        /// Values the user set for one GPU: what `PUT /api/gpu/{id}` takes, and
        /// what is saved for "Apply at start". Every field is optional.
        #[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
        pub struct Values {
            $(
                $(#[$doc])*
                #[serde(default, skip_serializing_if = "Option::is_none")]
                pub $name: Option<f64>,
            )+
        }

        impl Values {
            /// The field names, for refusing unknown ones in requests.
            pub const FIELDS: &'static [&'static str] = &[$(stringify!($name)),+];

            pub fn is_empty(&self) -> bool {
                true $(&& self.$name.is_none())+
            }

            /// The value of an API field.
            pub fn get(&self, field: &str) -> Option<f64> {
                match field {
                    $(stringify!($name) => self.$name,)+
                    _ => None,
                }
            }

            /// Sets an API field (unknown fields are ignored).
            pub fn set(&mut self, field: &str, value: Option<f64>) {
                match field {
                    $(stringify!($name) => self.$name = value,)+
                    _ => {}
                }
            }
        }
    };
}

values! {
    /// NVIDIA: the power limit in watts.
    power_limit_w,
    /// AMD: the power limit in percent above or below the card's own.
    power_limit_pct,
    /// AMD: the current limit (TDC) in percent above or below the card's own.
    tdc_limit_pct,
    /// AMD: the core voltage in mV.
    voltage_mv,
    /// AMD: the lowest core clock.
    core_clock_min_mhz,
    core_offset_mhz,
    /// The highest core clock. NVIDIA: a number is always a lock at that
    /// clock; JSON `null` is no limit ([`NO_LIMIT`] here), the field left out
    /// leaves the limit as it is.
    #[serde(serialize_with = "no_limit_out", deserialize_with = "no_limit_in")]
    core_clock_max_mhz,
    mem_offset_mhz,
    /// NVIDIA: the target temperature.
    temp_target_c,
    /// AMD: 1 lets the fans stop while the card is cool, 0 keeps them turning.
    zero_rpm,
    /// AMD: the lowest fan speed.
    fan_min_rpm,
    /// AMD: the fan speed aimed for under load.
    fan_target_rpm,
    /// AMD: the minimum acoustic limit in MHz.
    fan_acoustic_limit_mhz,
}

/// What the website gets for one setting.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ControlView {
    /// The `PUT /api/gpu/{id}` field that changes it.
    pub field: &'static str,
    /// Whether the card and driver offer it at all.
    pub supported: bool,
    pub unit: Unit,
    pub current: Option<f64>,
    pub default: Option<f64>,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub step: Option<f64>,
    /// The current value differs from the default (by Candela or another program).
    pub changed: bool,
    /// The driver can't report the value: `current` is what Candela set since it
    /// started (or the default), not necessarily what the card has.
    pub unreported: bool,
    /// NVIDIA's clock limit: the top of its range is "no limit", which
    /// `PUT /api/gpu/{id}` takes as `null` ([`NO_LIMIT`]); a number there is
    /// a limit at that clock.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub takes_no_limit: bool,
    /// No limit is set now: `current` states the top of the range then.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub no_limit: bool,
    /// The value Candela last set (what "Apply at start" applies); `null`
    /// with `saved_no_limit` when that is no limit.
    pub saved: Option<f64>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub saved_no_limit: bool,
    /// Whether Candela may change it now. When not, `reason` says why.
    pub writable: bool,
    /// Changing it needs admin mode (administrator rights; root on Linux), which
    /// Candela doesn't have now.
    pub needs_admin: bool,
    pub reason: Option<String>,
}

/// What the website gets for one GPU.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct GpuView {
    pub id: String,
    pub vendor: Vendor,
    pub backend: &'static str,
    pub name: String,
    pub driver_version: Option<String>,
    pub experimental: bool,
    pub live: Live,
    pub power_limit: ControlView,
    pub core_offset: ControlView,
    pub mem_offset: ControlView,
    /// The other settings this GPU has, by key (`core_clock_max`, `voltage`, ...;
    /// see [`Setting::key`]), next to the three above in the JSON.
    #[serde(flatten)]
    pub extra: std::collections::BTreeMap<&'static str, ControlView>,
    /// `POST /api/gpu/{id}/reset` takes `{"factory": true}` (AMD's own full reset).
    pub factory_reset: bool,
    pub notes: Vec<String>,
    pub pci: Option<Pci>,
    /// The card maker's own modes for this card (ASUS's Default and OC modes),
    /// where Candela knows their values; see [`crate::card_modes`].
    pub card_modes: Vec<crate::card_modes::CardMode>,
    /// The memory chips: how many, on which sides of the board and where around
    /// the GPU (see [`crate::memory`]); `None` when nothing is known.
    pub memory: Option<crate::memory::MemoryLayout>,
}

/// Facts about the service that decide what may be changed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Context {
    /// Candela runs with administrator rights (root on Linux); `None` where it
    /// can't tell, in which case changes are tried and the driver decides.
    pub elevated: Option<bool>,
    /// Experimental drivers are on: changes through experimental backends (AMD)
    /// are allowed.
    pub experimental: bool,
    /// Demo mode: a demo backend with virtual GPUs is added.
    pub demo: bool,
}

/// Whether `a` and `b` are the same value as a driver sees it ([`NO_LIMIT`]
/// is the same as itself).
pub(crate) fn same(a: f64, b: f64) -> bool {
    a == b || (a - b).abs() < 1e-6
}

/// NVIDIA's core clock limit removed: what [`Values::core_clock_max_mhz`]
/// holds for "no limit" (JSON `null`), what a reading states while no limit is
/// set ([`Range::current`]), and what a backend is handed to remove the limit
/// (NVML's reset of the locked clocks). Any number is a real limit at that
/// absolute clock, also one at the top of the span the driver states: that top
/// moves with the core offset on Linux (crate::guard::span_shift), so a
/// number at it under one offset is a limit below the top under another
/// (docs/protocols/gpu-undervolt-interfaces.md 4.1 and 14.17).
pub const NO_LIMIT: f64 = f64::INFINITY;

/// Whether `v` is [`NO_LIMIT`].
pub fn is_no_limit(v: f64) -> bool {
    v == NO_LIMIT
}

/// Whether `setting` of a `vendor` card takes [`NO_LIMIT`]: NVIDIA's core
/// clock limit only (AMD's highest clock is a value of its table, never none).
pub fn takes_no_limit(vendor: Vendor, setting: Setting) -> bool {
    vendor == Vendor::Nvidia && setting == Setting::CoreClockMax
}

/// [`Values::core_clock_max_mhz`] in JSON: [`NO_LIMIT`] as `null`.
fn no_limit_out<S: serde::Serializer>(v: &Option<f64>, s: S) -> Result<S::Ok, S::Error> {
    match v {
        Some(x) if is_no_limit(*x) => s.serialize_none(),
        Some(x) => s.serialize_some(x),
        None => s.serialize_none(),
    }
}

/// [`Values::core_clock_max_mhz`] from JSON: `null` is [`NO_LIMIT`] (a field
/// left out stays `None` through `#[serde(default)]`).
fn no_limit_in<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<f64>, D::Error> {
    Ok(Some(Option::<f64>::deserialize(d)?.unwrap_or(NO_LIMIT)))
}
