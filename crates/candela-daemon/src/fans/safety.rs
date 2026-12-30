//! The critical-temperature override: when the CPU's or graphics card's temperature,
//! or a coolant temperature that the managed channels' curves follow (or that one of
//! Candela's own coolers measures), reaches its
//! critical level, every managed fan and pump runs at full speed until that temperature is back below the level by the
//! hysteresis. A curve tuned for quiet can then never keep the fans slow while the
//! hardware it watches overheats (a fan or pump failing, a blocked filter, a curve
//! set too low).
//!
//! `cpu.temp` and `gpu.temp` count while any channel is managed, whatever its curve
//! follows; other temperatures only when a curve follows them, but for the coolant of
//! Candela's own coolers ([`OwnCoolant`]): that one counts too, once it has read
//! plausible and steady for [`OWN_COOLANT_STEADY`] rounds in a row.
//!
//! Which part a curve's sensor belongs to: `cpu.temp` the CPU; `gpu.temp`,
//! `gpu.hotspot` and `gpu.vram_temp` the graphics card; `aio.coolant_temp` and any
//! device or monitor sensor named coolant, liquid or water the coolant; other raw
//! sensors (`sensor:<id>`) by their hardware and id (a CPU or a graphics card's).
//! A part is then judged by its main temperature where there is one (`cpu.temp`,
//! `gpu.temp`), whose critical level means the same on every model, so a curve
//! that follows a GPU's hot spot (which runs 10-20 °C above the core) doesn't trip
//! the graphics card's 90 °C; otherwise by the hottest of its sensors the curves use.
//! `gpu.temp` is the first card's only: another card's core temperature that a
//! curve follows (`sensor:nvml/<card>/temp`, ...) is a main temperature too, and
//! the graphics cards are judged by the hottest of them.
//!
//! A part whose temperature disappears while it holds the override (the sensor
//! stopped answering, its driver crashed) keeps holding it: full speed stays on
//! until a fresh value is below the level by the hysteresis, or the curves no
//! longer follow that part. A sensor that vanishes from the hardware monitor is
//! still known as the part it was ([`Override::parts_in_use`]).

use candela_core::{SensorKind, SensorReading};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};

/// The override's settings (`fan_safety` in the configuration).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FanSafety {
    /// On unless turned off.
    pub enabled: bool,
    /// Critical levels, °C.
    pub cpu_critical: f64,
    pub gpu_critical: f64,
    pub coolant_critical: f64,
    /// How far below its critical level a part must be before the fans may slow
    /// down again, °C.
    pub hysteresis: f64,
    /// The CPU temperature curves assume while a game's auto-profile rule keeps
    /// Candela off PawnIO (and so off the CPU temperature), °C: the curves follow
    /// a typical temperature under load instead of running at their fallback speed
    /// for the whole game.
    pub game_cpu_temp: f64,
    /// They came with a file, are less careful than the defaults and nobody kept them at
    /// this PC yet: the more careful of the two counts ([`FanSafety::in_force`]).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub unkept: bool,
}

impl Default for FanSafety {
    fn default() -> Self {
        Self {
            enabled: true,
            cpu_critical: 95.0,
            gpu_critical: 90.0,
            coolant_critical: 60.0,
            hysteresis: 5.0,
            game_cpu_temp: 80.0,
            unkept: false,
        }
    }
}

/// The fields a request may set.
pub const FIELDS: [&str; 6] = [
    "enabled",
    "cpu_critical",
    "gpu_critical",
    "coolant_critical",
    "hysteresis",
    "game_cpu_temp",
];
/// The range a critical level may be set in, °C.
pub const CRITICAL_RANGE: [f64; 2] = [30.0, 120.0];
/// The range of the hysteresis, °C.
pub const HYSTERESIS_RANGE: [f64; 2] = [1.0, 30.0];
/// The range of the CPU temperature assumed during a game, °C.
pub const GAME_CPU_RANGE: [f64; 2] = [50.0, 100.0];

impl FanSafety {
    /// The critical level of `part`.
    pub fn critical(&self, part: Part) -> f64 {
        match part {
            Part::Cpu => self.cpu_critical,
            Part::Gpu => self.gpu_critical,
            Part::Coolant => self.coolant_critical,
        }
    }

    /// These settings with `patch` merged in (`null` restores a default), checked.
    pub fn patched(&self, patch: &Map<String, Value>) -> Result<Self, String> {
        if let Some(key) = patch.keys().find(|k| !FIELDS.contains(&k.as_str())) {
            return Err(format!("unknown field {key:?}"));
        }
        let mut value = serde_json::to_value(self).map_err(|e| e.to_string())?;
        let defaults = serde_json::to_value(Self::default()).map_err(|e| e.to_string())?;
        if let Value::Object(fields) = &mut value {
            for (key, v) in patch {
                let v = if v.is_null() {
                    defaults[key].clone()
                } else {
                    v.clone()
                };
                fields.insert(key.clone(), v);
            }
        }
        serde_json::from_value::<Self>(value).map_err(|e| e.to_string())?.checked()
    }

    /// These settings when each is within its range, else why not.
    pub fn checked(self) -> Result<Self, String> {
        let next = self;
        for (name, v) in [
            ("cpu_critical", next.cpu_critical),
            ("gpu_critical", next.gpu_critical),
            ("coolant_critical", next.coolant_critical),
        ] {
            if !v.is_finite() || !(CRITICAL_RANGE[0]..=CRITICAL_RANGE[1]).contains(&v) {
                return Err(format!(
                    "{name} must be {} to {} (°C)",
                    CRITICAL_RANGE[0], CRITICAL_RANGE[1]
                ));
            }
        }
        if !next.hysteresis.is_finite()
            || !(HYSTERESIS_RANGE[0]..=HYSTERESIS_RANGE[1]).contains(&next.hysteresis)
        {
            return Err(format!(
                "hysteresis must be {} to {} (°C)",
                HYSTERESIS_RANGE[0], HYSTERESIS_RANGE[1]
            ));
        }
        if !next.game_cpu_temp.is_finite()
            || !(GAME_CPU_RANGE[0]..=GAME_CPU_RANGE[1]).contains(&next.game_cpu_temp)
        {
            return Err(format!(
                "game_cpu_temp must be {} to {} (°C)",
                GAME_CPU_RANGE[0], GAME_CPU_RANGE[1]
            ));
        }
        Ok(next)
    }
}

/// What a temperature belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Part {
    Cpu,
    Gpu,
    Coolant,
}

impl Part {
    pub fn name(self) -> &'static str {
        match self {
            Part::Cpu => "CPU",
            Part::Gpu => "GPU",
            Part::Coolant => "Coolant",
        }
    }

    /// The temperature the part is judged by when there is one.
    fn main_signal(self) -> Option<&'static str> {
        match self {
            Part::Cpu => Some("cpu.temp"),
            Part::Gpu => Some("gpu.temp"),
            Part::Coolant => None,
        }
    }
}

fn has_any(text: &str, words: &[&str]) -> bool {
    let text = text.to_ascii_lowercase();
    words.iter().any(|w| text.contains(w))
}

/// The part signal `name` (as a curve names it) measures, if any. `reading` is the
/// sensor a `sensor:<id>` signal names, when it is known.
pub fn part_of(name: &str, reading: Option<&SensorReading>) -> Option<Part> {
    match name {
        "cpu.temp" => return Some(Part::Cpu),
        "gpu.temp" | "gpu.hotspot" | "gpu.vram_temp" => return Some(Part::Gpu),
        "aio.coolant_temp" => return Some(Part::Coolant),
        _ => {}
    }
    let id = name.strip_prefix("sensor:")?;
    let r = reading.filter(|r| r.kind == SensorKind::Temperature)?;
    if has_any(&r.label, &["coolant", "liquid", "water"])
        || has_any(&r.hardware, &["coolant", "liquid"])
    {
        return Some(Part::Coolant);
    }
    let what = format!("{} {}", r.hardware, id);
    if has_any(
        &what,
        &[
            "cpu",
            "k10temp",
            "coretemp",
            "zenpower",
            "ryzen",
            "intel core",
        ],
    ) {
        return Some(Part::Cpu);
    }
    if has_any(
        &what,
        &[
            "gpu", "nvml", "amdgpu", "nouveau", "geforce", "radeon", "nvidia",
        ],
    ) {
        return Some(Part::Gpu);
    }
    None
}

/// Whether a raw sensor is a graphics card's core temperature: what `gpu.temp` is
/// of the first card (NVML's and Windows' own readings by their ids, the other
/// sources by their labels). Hot spots and memory temperatures are not.
fn gpu_core(id: &str, r: &SensorReading) -> bool {
    let native = ["nvml/", "d3dkmt/"]
        .iter()
        .any(|p| id.strip_prefix(p).is_some_and(|rest| rest.ends_with("/temp")));
    native
        || ["gpu core", "gpu temperature", "edge"]
            .iter()
            .any(|l| r.label.eq_ignore_ascii_case(l))
}

/// The temperature each part in use is judged by now, from the signals the curves
/// follow (`used`) and the fresh values (`value`): its main temperature if fresh
/// (for graphics cards the hottest of that and the other cards' core temperatures
/// in use), else the hottest of its signals in use. A value no part can have
/// (the curves' [`super::input::plausible`]: 0 °C from a sensor not ready, 255
/// from one unplugged) is no reading here either, so it neither sets the override
/// off nor ends it.
pub fn temperatures(
    used: &[String],
    reading: &dyn Fn(&str) -> Option<SensorReading>,
    value: &dyn Fn(&str) -> Option<f64>,
) -> BTreeMap<Part, f64> {
    // Per part: every value in use, and those that are main temperatures.
    let mut parts: BTreeMap<Part, (Vec<f64>, Vec<f64>)> = BTreeMap::new();
    for name in used {
        let id = name.strip_prefix("sensor:");
        let r = id.and_then(reading);
        if let Some(part) = part_of(name, r.as_ref()) {
            let (all, main) = parts.entry(part).or_default();
            let v = value(name).filter(|v| super::input::plausible(*v));
            all.extend(v);
            if part == Part::Gpu
                && let (Some(id), Some(r)) = (id, &r)
                && gpu_core(id, r)
            {
                main.extend(v);
            }
        }
    }
    parts
        .into_iter()
        .filter_map(|(part, (all, mut main))| {
            main.extend(part.main_signal().and_then(value).filter(|v| super::input::plausible(*v)));
            let hottest = |v: Vec<f64>| v.into_iter().reduce(f64::max);
            hottest(main).or_else(|| hottest(all)).map(|v| (part, v))
        })
        .collect()
}

/// Which parts hold the override on, with the temperature that set it off.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Override {
    hot: BTreeMap<Part, f64>,
    /// Parts holding it whose temperature is gone.
    blind: BTreeSet<Part>,
    /// The part each signal the curves follow was last seen to measure, so one
    /// whose sensor vanished from the monitor still counts as that part.
    known: BTreeMap<String, Part>,
}

/// What an [`Override::update`] changed, for the log.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Changes {
    /// Parts that started holding the override, with their temperature.
    pub started: Vec<(Part, f64)>,
    /// Parts that let go of it.
    pub ended: Vec<Part>,
    /// Parts holding it whose temperature just disappeared (it stays on).
    pub lost: Vec<Part>,
}

impl Override {
    /// The parts the curves' signals (`used`) measure. A signal whose sensor is
    /// gone from the monitor (`reading` knows it no more) counts as the part it was
    /// last seen to be.
    pub fn parts_in_use(
        &mut self,
        used: &[String],
        reading: &dyn Fn(&str) -> Option<SensorReading>,
    ) -> BTreeSet<Part> {
        self.known.retain(|name, _| used.contains(name));
        let mut parts = BTreeSet::new();
        for name in used {
            let r = name.strip_prefix("sensor:").and_then(reading);
            if let Some(part) = part_of(name, r.as_ref()) {
                self.known.insert(name.clone(), part);
            }
            parts.extend(self.known.get(name));
        }
        parts
    }

    /// The part signal `name` was last seen to measure, if the curves follow it.
    pub fn part_known(&self, name: &str) -> Option<Part> {
        self.known.get(name).copied()
    }

    /// Takes this tick's temperatures and the parts the curves follow: a part at or
    /// above its critical level holds the override on, and lets go once a fresh
    /// temperature is below it by the hysteresis, or once the curves no longer
    /// follow it. A part whose temperature is gone keeps holding it.
    pub fn update(
        &mut self,
        s: &FanSafety,
        temps: &BTreeMap<Part, f64>,
        in_use: &BTreeSet<Part>,
    ) -> Changes {
        let mut changes = Changes::default();
        if !s.enabled {
            self.blind.clear();
            changes.ended = std::mem::take(&mut self.hot).into_keys().collect();
            return changes;
        }
        for (&part, &t) in temps {
            let critical = s.critical(part);
            if let Some(held) = self.hot.get_mut(&part) {
                *held = held.max(t);
            } else if t >= critical {
                self.hot.insert(part, t);
                changes.started.push((part, t));
            }
        }
        let blind = &mut self.blind;
        self.hot.retain(|part, _| {
            let keep = match temps.get(part) {
                Some(t) => *t > s.critical(*part) - s.hysteresis,
                None => in_use.contains(part),
            };
            let seen = temps.contains_key(part);
            if !keep {
                changes.ended.push(*part);
                blind.remove(part);
            } else if !seen && blind.insert(*part) {
                changes.lost.push(*part);
            } else if seen {
                blind.remove(part);
            }
            keep
        });
        changes
    }

    /// The override is on.
    pub fn active(&self) -> bool {
        !self.hot.is_empty()
    }

    /// The parts that hold it on, with the highest temperature each reached.
    pub fn hot(&self) -> Vec<(Part, f64)> {
        self.hot.iter().map(|(p, t)| (*p, *t)).collect()
    }

    /// Why it is on: `"CPU 96.5 °C"`, the highest temperature each part reached.
    pub fn reason(&self) -> Option<String> {
        if self.hot.is_empty() {
            return None;
        }
        let parts: Vec<String> = self
            .hot
            .iter()
            .map(|(p, t)| format!("{} {:.1} °C", p.name(), t))
            .collect();
        Some(parts.join(", "))
    }
}

/// How many rounds in a row the coolant of one of Candela's own coolers must read
/// plausible and steady before the override judges it ([`OwnCoolant`]).
pub const OWN_COOLANT_STEADY: u32 = 3;

/// The coolant temperatures Candela's own coolers measure (a screen's
/// `aio.coolant_temp`, a device's coolant sensor), judged by the override whether or
/// not a curve follows them. Only a reading that has been plausible
/// ([`super::input::plausible`]) and within [`super::input::JUMP_C`] of the one before
/// for [`OWN_COOLANT_STEADY`] rounds in a row counts, so one false value can't run the
/// fans at full speed. As no curve needs it, the override lets go of it as soon as it
/// is gone (unlike a part the curves follow).
#[derive(Debug, Default)]
pub struct OwnCoolant {
    /// Per reading: its last value and for how many rounds in a row it has read steady.
    tracks: BTreeMap<String, (f64, u32)>,
}

impl OwnCoolant {
    /// Takes this round's readings (an id each, and its value) and gives the hottest of
    /// those that count. A reading missing this round starts afresh.
    pub fn take(&mut self, readings: &[(String, f64)]) -> Option<f64> {
        let mut next = BTreeMap::new();
        for (id, v) in readings {
            if !super::input::plausible(*v) {
                continue;
            }
            let rounds = match self.tracks.get(id) {
                Some((last, n)) if (v - last).abs() <= super::input::JUMP_C => n + 1,
                _ => 1,
            };
            next.insert(id.clone(), (*v, rounds));
        }
        self.tracks = next;
        self.tracks
            .values()
            .filter(|(_, n)| *n >= OWN_COOLANT_STEADY)
            .map(|(v, _)| *v)
            .reduce(f64::max)
    }
}

/// The signals the alert "A part gets critically hot" always judges, besides those
/// the curves follow: the processor, the graphics card and the coolant.
pub const ALERT_SIGNALS: [&str; 3] = ["cpu.temp", "gpu.temp", "aio.coolant_temp"];

/// The alert's own copy of the override ("A part gets critically hot"): the same
/// levels and hysteresis, but every part counts, whether Candela runs a fan or not
/// and also while the override is turned off. A part whose temperature disappears
/// while it is too hot keeps it on, as the override does.
#[derive(Clone, Debug, Default)]
pub struct AlertHeat {
    o: Override,
    /// The parts that had a temperature in the last round.
    seen: BTreeSet<Part>,
    /// The override ran the fans at full speed while this was last too hot.
    with_fans: bool,
}

impl AlertHeat {
    /// Takes this round's temperatures (of [`ALERT_SIGNALS`] and what the curves
    /// follow, by [`temperatures`]), and whether the override is on (`fans`).
    pub fn update(&mut self, s: &FanSafety, temps: &BTreeMap<Part, f64>, fans: bool) {
        let was = self.o.active();
        let on = FanSafety { enabled: true, ..s.clone() };
        let every = BTreeSet::from([Part::Cpu, Part::Gpu, Part::Coolant]);
        self.o.update(&on, temps, &every);
        self.seen = temps.keys().copied().collect();
        if self.o.active() {
            self.with_fans = fans || (was && self.with_fans);
        }
    }

    /// Whether the override ran the fans at full speed while this was last too hot.
    pub fn with_fans(&self) -> bool {
        self.with_fans
    }

    /// The parts too hot now, with the highest temperature each reached.
    pub fn hot(&self) -> Vec<(Part, f64)> {
        self.o.hot()
    }

    /// The parts that had a temperature in the last round.
    pub fn watched(&self) -> Vec<Part> {
        self.seen.iter().copied().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn reading(id: &str, hardware: &str, label: &str) -> SensorReading {
        SensorReading::new(id, hardware, SensorKind::Temperature, label, 40.0)
    }

    #[test]
    fn sensors_are_told_apart_by_what_they_measure() {
        assert_eq!(part_of("cpu.temp", None), Some(Part::Cpu));
        assert_eq!(part_of("gpu.hotspot", None), Some(Part::Gpu));
        assert_eq!(part_of("aio.coolant_temp", None), Some(Part::Coolant));
        assert_eq!(part_of("cpu.load", None), None);
        assert_eq!(part_of("wireview.temp", None), None);
        let aio = reading(
            "lianli_aio:0416:7391:x/coolant",
            "Galahad II LCD",
            "Coolant",
        );
        assert_eq!(
            part_of("sensor:lianli_aio:0416:7391:x/coolant", Some(&aio)),
            Some(Part::Coolant)
        );
        let tctl = reading("hwmon/k10temp-pci-00c3/temp1", "k10temp", "Tctl");
        assert_eq!(
            part_of("sensor:hwmon/k10temp-pci-00c3/temp1", Some(&tctl)),
            Some(Part::Cpu)
        );
        let core = reading("nvml/gpu0/temp", "NVIDIA GeForce RTX 4090", "GPU");
        assert_eq!(
            part_of("sensor:nvml/gpu0/temp", Some(&core)),
            Some(Part::Gpu)
        );
        let nvme = reading("hwmon/nvme-pci-0100/temp1", "nvme", "Composite");
        assert_eq!(
            part_of("sensor:hwmon/nvme-pci-0100/temp1", Some(&nvme)),
            None
        );
        // Unknown or not a temperature: nothing.
        assert_eq!(part_of("sensor:gone", None), None);
        let load = SensorReading::new("system/cpu/load", "CPU", SensorKind::Load, "Load", 3.0);
        assert_eq!(part_of("sensor:system/cpu/load", Some(&load)), None);
    }

    #[test]
    fn a_part_is_judged_by_its_main_temperature_where_there_is_one() {
        let values: BTreeMap<&str, f64> = [
            ("cpu.temp", 70.0),
            ("gpu.temp", 75.0),
            ("gpu.hotspot", 92.0),
            ("sensor:aio/coolant", 41.0),
            ("sensor:k10/tccd1", 80.0),
        ]
        .into();
        let value = |n: &str| values.get(n).copied();
        let reading = |id: &str| match id {
            "aio/coolant" => Some(reading(id, "AIO", "Coolant")),
            "k10/tccd1" => Some(reading(id, "k10temp", "Tccd1")),
            _ => None,
        };
        let used = |names: &[&str]| names.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        // A curve on the hot spot: the GPU's core temperature counts.
        let t = temperatures(&used(&["gpu.hotspot"]), &reading, &value);
        assert_eq!(t, BTreeMap::from([(Part::Gpu, 75.0)]));
        // A CCD sensor: cpu.temp counts while there is one.
        let t = temperatures(
            &used(&["sensor:k10/tccd1", "sensor:aio/coolant", "cpu.load"]),
            &reading,
            &value,
        );
        assert_eq!(
            t,
            BTreeMap::from([(Part::Cpu, 70.0), (Part::Coolant, 41.0)])
        );
        // Without cpu.temp, the hottest of the CPU sensors in use.
        let no_main = |n: &str| if n == "cpu.temp" { None } else { value(n) };
        let t = temperatures(&used(&["sensor:k10/tccd1"]), &reading, &no_main);
        assert_eq!(t, BTreeMap::from([(Part::Cpu, 80.0)]));
        // Nothing the curves follow: nothing judged.
        assert!(temperatures(&used(&["cpu.load"]), &reading, &value).is_empty());
    }

    /// Two graphics cards: `gpu.temp` is the first one's. The second at 95 °C,
    /// followed by a curve, trips the override all the same; its hot spot doesn't.
    #[test]
    fn a_second_graphics_cards_core_temperature_counts_beside_gpu_temp() {
        let values: BTreeMap<&str, f64> = [
            ("gpu.temp", 60.0),
            ("sensor:nvml/pci-2-0-0/temp", 95.0),
            ("sensor:nvml/pci-2-0-0/hotspot", 108.0),
            ("sensor:lhm/gpu-amd/1/temperature/0", 93.0),
        ]
        .into();
        let value = |n: &str| values.get(n).copied();
        let reading = |id: &str| {
            let label = match id {
                "nvml/pci-2-0-0/temp" => "GPU core",
                "nvml/pci-2-0-0/hotspot" => "GPU hot spot",
                "lhm/gpu-amd/1/temperature/0" => "GPU Core",
                _ => return None,
            };
            Some(reading(id, "NVIDIA GeForce RTX 3090", label))
        };
        let used = |names: &[&str]| names.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let t = temperatures(&used(&["gpu.temp", "sensor:nvml/pci-2-0-0/temp"]), &reading, &value);
        assert_eq!(t, BTreeMap::from([(Part::Gpu, 95.0)]));
        let mut o = Override::default();
        o.update(&FanSafety::default(), &t, &BTreeSet::from([Part::Gpu]));
        assert!(o.active());
        // Only the second card's hot spot followed: the first card's core counts.
        let t = temperatures(&used(&["sensor:nvml/pci-2-0-0/hotspot"]), &reading, &value);
        assert_eq!(t, BTreeMap::from([(Part::Gpu, 60.0)]));
        // Another program's core reading, by its label.
        let t = temperatures(&used(&["sensor:lhm/gpu-amd/1/temperature/0"]), &reading, &value);
        assert_eq!(t, BTreeMap::from([(Part::Gpu, 93.0)]));
    }

    #[test]
    fn the_override_holds_until_the_part_has_cooled_by_the_hysteresis() {
        let s = FanSafety::default();
        let mut o = Override::default();
        let temps = |pairs: &[(Part, f64)]| pairs.iter().copied().collect::<BTreeMap<_, _>>();
        let all = BTreeSet::from([Part::Cpu, Part::Gpu, Part::Coolant]);
        assert_eq!(
            o.update(&s, &temps(&[(Part::Cpu, 94.9)]), &all),
            Changes::default()
        );
        assert!(!o.active());
        assert_eq!(
            o.update(&s, &temps(&[(Part::Cpu, 95.0)]), &all).started,
            vec![(Part::Cpu, 95.0)]
        );
        assert!(o.active());
        // Cooling, but not by 5 °C yet: still on; the highest value is kept.
        o.update(&s, &temps(&[(Part::Cpu, 97.5)]), &all);
        o.update(&s, &temps(&[(Part::Cpu, 90.5)]), &all);
        assert!(o.active());
        assert_eq!(o.reason().as_deref(), Some("CPU 97.5 °C"));
        // 90 °C is 5 below: off.
        assert_eq!(
            o.update(&s, &temps(&[(Part::Cpu, 90.0)]), &all).ended,
            vec![Part::Cpu]
        );
        assert!(!o.active() && o.reason().is_none());
        // Two parts: on while either holds it; a part the curves no longer follow
        // lets go.
        o.update(
            &s,
            &temps(&[(Part::Gpu, 91.0), (Part::Coolant, 61.0)]),
            &all,
        );
        o.update(
            &s,
            &temps(&[(Part::Gpu, 80.0), (Part::Coolant, 60.0)]),
            &all,
        );
        assert!(o.active());
        let gpu_only = BTreeSet::from([Part::Gpu]);
        assert_eq!(
            o.update(&s, &temps(&[]), &gpu_only).ended,
            vec![Part::Coolant]
        );
        assert!(!o.active());
        // Turned off: lets go at once, and nothing starts it.
        o.update(&s, &temps(&[(Part::Cpu, 99.0)]), &all);
        let off = FanSafety {
            enabled: false,
            ..s
        };
        assert_eq!(
            o.update(&off, &temps(&[(Part::Cpu, 99.0)]), &all).ended,
            vec![Part::Cpu]
        );
        assert!(!o.active());
    }

    /// A sensor that stops answering while its part is too hot can't turn the
    /// override off: only a fresh, cool value (or the curves leaving it) can.
    #[test]
    fn the_override_stays_on_when_its_temperature_disappears() {
        let s = FanSafety::default();
        let mut o = Override::default();
        let cpu = BTreeSet::from([Part::Cpu]);
        let hot = BTreeMap::from([(Part::Cpu, 96.0)]);
        o.update(&s, &hot, &cpu);
        let c = o.update(&s, &BTreeMap::new(), &cpu);
        assert_eq!((c.ended, c.lost), (vec![], vec![Part::Cpu]));
        // Said once.
        assert_eq!(o.update(&s, &BTreeMap::new(), &cpu), Changes::default());
        assert!(o.active());
        // Back, still hot, then gone again: said again.
        o.update(&s, &hot, &cpu);
        assert_eq!(o.update(&s, &BTreeMap::new(), &cpu).lost, vec![Part::Cpu]);
        // Back and cool: off.
        let c = o.update(&s, &BTreeMap::from([(Part::Cpu, 80.0)]), &cpu);
        assert_eq!(c.ended, vec![Part::Cpu]);
        assert!(!o.active());
    }

    /// The alert judges each part by itself: with the override turned off, and for
    /// a part no curve follows. Gone while too hot, it stays on.
    #[test]
    fn the_alerts_copy_judges_every_part_whatever_the_fans_do() {
        let off = FanSafety { enabled: false, ..FanSafety::default() };
        let mut heat = AlertHeat::default();
        heat.update(&off, &BTreeMap::from([(Part::Gpu, 89.0), (Part::Coolant, 40.0)]), false);
        assert!(heat.hot().is_empty());
        assert_eq!(heat.watched(), [Part::Gpu, Part::Coolant]);
        heat.update(&off, &BTreeMap::from([(Part::Gpu, 90.0)]), false);
        assert_eq!(heat.hot(), [(Part::Gpu, 90.0)]);
        heat.update(&off, &BTreeMap::new(), false);
        assert_eq!(heat.hot(), [(Part::Gpu, 90.0)], "gone while too hot");
        assert!(heat.watched().is_empty());
        heat.update(&off, &BTreeMap::from([(Part::Gpu, 85.0)]), false);
        assert!(heat.hot().is_empty(), "back by the hysteresis");
        assert!(!heat.with_fans());
        // The fans at full speed for a moment while it is hot: said when it ends.
        heat.update(&FanSafety::default(), &BTreeMap::from([(Part::Cpu, 96.0)]), true);
        heat.update(&FanSafety::default(), &BTreeMap::from([(Part::Cpu, 92.0)]), false);
        heat.update(&FanSafety::default(), &BTreeMap::from([(Part::Cpu, 80.0)]), false);
        assert!(heat.hot().is_empty() && heat.with_fans());
    }

    /// An own cooler's coolant counts only once it has read plausible and steady for a
    /// few rounds: a single false value, a jump or a gap starts afresh.
    #[test]
    fn an_own_coolant_counts_only_once_it_has_read_steady() {
        let mut own = OwnCoolant::default();
        let one = |v: f64| vec![("aio".to_string(), v)];
        assert_eq!(own.take(&one(65.0)), None);
        assert_eq!(own.take(&one(66.0)), None);
        assert_eq!(own.take(&one(66.5)), Some(66.5));
        // A jump starts afresh, so does a value out of range or a missing round.
        assert_eq!(own.take(&one(99.0)), None);
        assert_eq!(own.take(&one(99.0)), None);
        assert_eq!(own.take(&one(255.0)), None);
        for _ in 0..OWN_COOLANT_STEADY - 1 {
            assert_eq!(own.take(&one(40.0)), None);
        }
        assert_eq!(own.take(&[]), None);
        assert_eq!(own.take(&one(40.0)), None);
        // Two coolers: the hottest that counts.
        let two = |a: f64, b: f64| vec![("a".to_string(), a), ("b".to_string(), b)];
        let mut own = OwnCoolant::default();
        for _ in 0..OWN_COOLANT_STEADY {
            own.take(&two(35.0, 41.0));
        }
        assert_eq!(own.take(&two(35.0, 42.0)), Some(42.0));
    }

    #[test]
    fn a_sensor_that_vanished_still_counts_as_its_part() {
        let mut o = Override::default();
        let used = vec!["sensor:k10/tctl".to_string(), "cpu.load".to_string()];
        let there = |id: &str| (id == "k10/tctl").then(|| reading(id, "k10temp", "Tctl"));
        assert_eq!(o.parts_in_use(&used, &there), BTreeSet::from([Part::Cpu]));
        let gone = |_: &str| None;
        assert_eq!(o.parts_in_use(&used, &gone), BTreeSet::from([Part::Cpu]));
        // No longer followed: forgotten.
        assert!(o.parts_in_use(&["cpu.load".to_string()], &gone).is_empty());
        assert!(o.parts_in_use(&used, &gone).is_empty());
    }

    #[test]
    fn settings_are_checked_and_null_restores_a_default() {
        let s = FanSafety::default();
        let obj = |v: Value| v.as_object().unwrap().clone();
        let p = s
            .patched(&obj(json!({ "cpu_critical": 90, "hysteresis": 3 })))
            .unwrap();
        assert_eq!(
            (p.cpu_critical, p.hysteresis, p.gpu_critical),
            (90.0, 3.0, 90.0)
        );
        assert_eq!(
            p.patched(&obj(json!({ "cpu_critical": null })))
                .unwrap()
                .cpu_critical,
            95.0
        );
        for bad in [
            json!({ "cpu_critical": 20 }),
            json!({ "gpu_critical": 150 }),
            json!({ "hysteresis": 0 }),
            json!({ "game_cpu_temp": 40 }),
            json!({ "game_cpu_temp": 101 }),
            json!({ "enabled": "yes" }),
            json!({ "limit": 1 }),
        ] {
            assert!(s.patched(&obj(bad.clone())).is_err(), "{bad}");
        }
        // Old configuration files have none: the defaults, on.
        let old: FanSafety = serde_json::from_str("{}").unwrap();
        assert_eq!(old, FanSafety::default());
        assert!(old.enabled);
    }
}
