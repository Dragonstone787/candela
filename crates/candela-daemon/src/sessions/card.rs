//! What a record ran on: the graphics card's driver and how the card was tuned, so that
//! a difference to the last time can be told from an undervolt or a new driver.
//!
//! **No driver is asked** for it, none is opened or kept open, and nothing is written:
//!
//! - The driver's version is the one the system has installed (`system/driver.rs`), read
//!   once whenever a record begins or goes on ([`Driver`]): new ones are installed between
//!   games. Where the system doesn't tell, it is what a reading of the card said.
//! - The tuning comes from memory. While Candela has tuned values on a card, the card is
//!   read every second anyway (`gpu/watch.rs`), so its preset and its values are known.
//! - With nothing of Candela's on the card it counts as at its defaults. Another program's
//!   values aren't seen then; where a reading shows some (an open Performance page), the
//!   tuning is left out.
//!
//! Kept is nothing that names the card: no id, serial number or place in the PC.

use crate::state::{AppState, lock};
use crate::system::driver::{self, Wanted};
use candela_gpu::presets::GpuPreset;
use candela_gpu::{GpuReading, Range, Setting, Values, Vendor, is_no_limit};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

/// How old a reading may be: a tuned card is read every second.
const FRESH: Duration = Duration::from_secs(5);
/// Most drivers and tunings a record tells apart; more only come while someone tries.
const MOST: usize = 8;

/// The graphics card of a record: its driver, and its tuning for most of the time.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Card {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub driver: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tuning: Option<Tuning>,
}

/// How a card was tuned.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Tuning {
    pub kind: TuningKind,
    /// The preset's name then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<String>,
    /// The numbers that matter, each where it isn't the card's default.
    #[serde(flatten)]
    pub values: Numbers,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TuningKind {
    /// Nothing of Candela's on it, or every value at its default.
    Default,
    /// Every value of a saved preset, unchanged.
    Preset,
    /// Values of its own.
    Own,
}

/// A tuned card's values; one left out is at its default, or not offered.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Numbers {
    /// NVIDIA states it in watts, AMD in percent over or under the card's own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub power_limit_w: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub power_limit_pct: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub core_offset_mhz: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mem_offset_mhz: Option<f64>,
    /// AMD.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub voltage_mv: Option<f64>,
    /// NVIDIA's undervolt: a clock limit, with the core offset.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub core_clock_max_mhz: Option<f64>,
}

impl Tuning {
    const DEFAULT: Self = Self {
        kind: TuningKind::Default,
        preset: None,
        values: Numbers {
            power_limit_w: None,
            power_limit_pct: None,
            core_offset_mhz: None,
            mem_offset_mhz: None,
            voltage_mv: None,
            core_clock_max_mhz: None,
        },
    };

    /// `Quiet`, `Default` or `own settings`, for a file.
    pub fn name(&self) -> &str {
        match (self.kind, &self.preset) {
            (TuningKind::Preset, Some(name)) => name,
            (TuningKind::Default, _) => candela_gpu::presets::DEFAULT_NAME,
            _ => "own settings",
        }
    }
}

impl Card {
    /// What is known of it, as columns of a file: heading and value.
    pub fn columns(&self) -> Vec<(&'static str, String)> {
        let mut out = Vec::new();
        out.extend(self.driver.clone().map(|d| ("GPU driver", d)));
        let Some(tuning) = &self.tuning else { return out };
        out.push(("GPU tuning", tuning.name().to_string()));
        let v = &tuning.values;
        let numbers = [
            ("GPU power limit (W)", v.power_limit_w),
            ("GPU power limit (%)", v.power_limit_pct),
            ("GPU core offset (MHz)", v.core_offset_mhz),
            ("GPU memory offset (MHz)", v.mem_offset_mhz),
            ("GPU voltage (mV)", v.voltage_mv),
            ("GPU clock limit (MHz)", v.core_clock_max_mhz),
        ];
        out.extend(numbers.into_iter().filter_map(|(title, v)| Some((title, v?.to_string()))));
        out
    }
}

/// The card now, as far as Candela's memory has it.
pub fn look(state: &AppState) -> Card {
    let tuned = crate::gpu::watch::tuned_cards(state);
    let cards = state.gpu.last_read(FRESH).unwrap_or_default();
    let place = main_card(state).map(|(place, _)| place);
    let Some(card) = the_one(&cards, place.as_deref(), tuned.as_ref()) else {
        // It isn't read now: Candela has nothing on any card, or it can't be said.
        let none = tuned.is_some_and(|t| t.is_empty());
        return Card { driver: None, tuning: none.then_some(Tuning::DEFAULT) };
    };
    let tuning = tuned.and_then(|t| tuning_of(state, card, t.contains(&card.id)));
    Card { driver: stated_driver(card), tuning }
}

/// How card `g` is tuned now; `ours`: Candela has values on it. `None` when it can't be said.
pub fn tuning_of(state: &AppState, g: &GpuReading, ours: bool) -> Option<Tuning> {
    let presets = lock(&state.config).gpu.presets.get(&g.id).cloned().unwrap_or_default();
    tuning(g, &presets, ours)
}

/// The driver a reading of the card states, written as the system's is.
pub fn stated_driver(card: &GpuReading) -> Option<String> {
    let vendor = match card.vendor {
        Vendor::Nvidia => driver::NVIDIA,
        Vendor::Amd => driver::AMD,
    };
    driver::spelled(vendor, card.driver_version.as_deref()?)
}

/// The driver the system has installed for the card the `gpu.*` values are of.
pub fn installed_driver(state: &AppState) -> Option<String> {
    let wanted = main_card(state).map(|(place, vendor)| Wanted::by_key(&place, vendor));
    driver::installed(wanted.unwrap_or_default())
}

/// The installed driver, looked up once for each begin of a record.
#[derive(Default)]
pub struct Driver {
    /// The begins there were at the last look, and what it found.
    seen: Option<(u64, Option<String>)>,
}

impl Driver {
    /// `begins`: how often a record began or went on so far.
    pub fn at(&mut self, begins: u64, look: impl FnOnce() -> Option<String>) -> Option<&str> {
        if self.seen.as_ref().is_none_or(|(at, _)| *at != begins) {
            self.seen = Some((begins, look()));
        }
        self.seen.as_ref()?.1.as_deref()
    }
}

/// Where the card sits that the `gpu.*` values are of (`pci-1-0-0`), if its sensors say,
/// and its vendor where that is known.
fn main_card(state: &AppState) -> Option<(String, Option<u16>)> {
    let table = lock(&state.sensors);
    let readings = || table.entries.values().map(|(e, _)| &e.reading);
    let nvidia = candela_sensors::first_nvml_card(readings().map(|r| r.id.as_str())).map(|c| (c, Some(driver::NVIDIA)));
    let card = nvidia.or_else(|| Some((candela_sensors::primary_windows_gpu(readings())?, None)));
    card.map(|(place, vendor)| (place.to_string(), vendor))
}

/// The card at `place`. Without a place (AMD's interface states none) the only card, or
/// the only tuned one.
fn the_one<'a>(cards: &'a [GpuReading], place: Option<&str>, tuned: Option<&BTreeSet<String>>) -> Option<&'a GpuReading> {
    let at = |g: &GpuReading| g.pci.map(|p| format!("pci-{}-{}-{}", p.bus, p.device, p.function));
    if let Some(card) = place.and_then(|place| cards.iter().find(|&g| at(g).as_deref() == Some(place))) {
        return Some(card);
    }
    let only = |mut some: Vec<&'a GpuReading>| if some.len() == 1 { some.pop() } else { None };
    let maybe: Vec<&GpuReading> = cards.iter().filter(|&g| place.is_none() || g.pci.is_none()).collect();
    let on = |g: &&GpuReading| tuned.is_some_and(|t| t.contains(&g.id));
    only(maybe.clone()).or_else(|| only(maybe.into_iter().filter(on).collect()))
}

/// How `card` is tuned; `ours`: Candela put values on it.
fn tuning(card: &GpuReading, presets: &[GpuPreset], ours: bool) -> Option<Tuning> {
    let ranges = || Setting::ALL.into_iter().filter_map(|s| Some((s, card.control(s)?.range()?)));
    // No clock limit is NVIDIA's default, whatever number the driver states as one.
    let moved = |r: &Range| !is_no_limit(r.current) && r.default.is_none_or(|d| !same(d, r.current, r));
    if !ranges().any(|(_, r)| r.default.is_some() && moved(r)) {
        return Some(Tuning::DEFAULT);
    }
    if !ours {
        // Another program's: seen now, but not in the hours nobody reads the card.
        return None;
    }
    // As the Performance page says it: every value the preset has is the card's.
    let on = |values: &Values| {
        let mut asked = ranges().filter_map(|(s, r)| Some((values.get(card.field(s))?, r))).peekable();
        asked.peek().is_some() && asked.all(|(v, r)| same(v, r.current, r))
    };
    let preset = presets.iter().find(|p| on(&p.values)).map(|p| p.name.clone());
    let mut now = Values::default();
    for (s, r) in ranges().filter(|(_, r)| moved(r)) {
        now.set(card.field(s), Some(r.current));
    }
    Some(Tuning {
        kind: if preset.is_some() { TuningKind::Preset } else { TuningKind::Own },
        preset,
        values: Numbers {
            power_limit_w: now.power_limit_w,
            power_limit_pct: now.power_limit_pct,
            core_offset_mhz: now.core_offset_mhz,
            mem_offset_mhz: now.mem_offset_mhz,
            voltage_mv: now.voltage_mv,
            core_clock_max_mhz: now.core_clock_max_mhz,
        },
    })
}

/// Whether two values are one to the card: both "no limit", or within half a step.
fn same(a: f64, b: f64, range: &Range) -> bool {
    let step = if range.step > 0.0 { range.step } else { 1.0 };
    if is_no_limit(a) || is_no_limit(b) { is_no_limit(a) && is_no_limit(b) } else { (a - b).abs() < step / 2.0 }
}

/// What a record ran on so far: how long (ms) with each driver and each tuning.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Counted {
    drivers: BTreeMap<String, i64>,
    tunings: Vec<(Tuning, i64)>,
}

impl Counted {
    pub fn add(&mut self, ms: i64, card: &Card) {
        // The moment it begins was read before it did.
        if ms <= 0 {
            return;
        }
        if let Some(driver) = &card.driver
            && (self.drivers.len() < MOST || self.drivers.contains_key(driver))
        {
            *self.drivers.entry(driver.clone()).or_default() += ms;
        }
        let Some(tuning) = &card.tuning else { return };
        if let Some((_, had)) = self.tunings.iter_mut().find(|(t, _)| t == tuning) {
            *had += ms;
            return;
        }
        if self.tunings.len() >= MOST
            && let Some(least) = (0..self.tunings.len()).min_by_key(|&i| self.tunings[i].1)
        {
            self.tunings.swap_remove(least);
        }
        self.tunings.push((tuning.clone(), ms));
    }

    /// What it ran on the longest of `played` ms. The tuning is left out where it wasn't
    /// known for longer than that.
    pub fn most(&self, played: i64) -> Option<Card> {
        let driver = self.drivers.iter().max_by_key(|(_, ms)| **ms).map(|(d, _)| d.clone());
        let known: i64 = self.tunings.iter().map(|(_, ms)| ms).sum();
        let tuning = self.tunings.iter().max_by_key(|(_, ms)| *ms).filter(|(_, ms)| *ms >= played - known);
        let card = Card { driver, tuning: tuning.map(|(t, _)| t.clone()) };
        (card != Card::default()).then_some(card)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use candela_gpu::fake::FakeGpu;
    use serde_json::json;

    fn card() -> FakeGpu {
        FakeGpu::nvidia("nvml:GPU-1", "NVIDIA GeForce RTX 5090")
    }

    fn presets(values: serde_json::Value) -> Vec<GpuPreset> {
        vec![serde_json::from_value(json!({ "id": "quiet", "name": "Quiet", "values": values })).expect("a preset")]
    }

    #[test]
    fn a_preset_counts_while_the_card_has_all_its_values() {
        let quiet = presets(json!({ "power_limit_w": 450, "core_offset_mhz": 120 }));
        let mut g = card();
        assert_eq!(tuning(&g.reading(), &quiet, false), Some(Tuning::DEFAULT));
        g.power.current = 450.0;
        g.core.current = 120.0;
        let on = tuning(&g.reading(), &quiet, true).expect("known");
        assert_eq!((on.kind, on.name()), (TuningKind::Preset, "Quiet"));
        assert_eq!(on.values, Numbers { power_limit_w: Some(450.0), core_offset_mhz: Some(120.0), ..Numbers::default() }, "the rest is at its default");
        // One value moved by hand: the user's own.
        g.core.current = 90.0;
        let own = tuning(&g.reading(), &quiet, true).expect("known");
        assert_eq!((own.kind, own.name(), own.values.core_offset_mhz), (TuningKind::Own, "own settings", Some(90.0)));
        // Not Candela's: seen by chance, so not said.
        assert_eq!(tuning(&g.reading(), &quiet, false), None);
        // Back at the defaults, whoever put it there.
        assert_eq!(tuning(&card().reading(), &quiet, true), Some(Tuning::DEFAULT));
    }

    #[test]
    fn an_amd_card_and_a_clock_limit_have_their_own_numbers() {
        let mut g = FakeGpu::amd("adlx:1", "AMD Radeon RX 7900 XTX");
        assert_eq!(tuning(&g.reading(), &[], true), Some(Tuning::DEFAULT));
        g.power.current = -10.0;
        g.value_mut(Setting::Voltage).expect("offered").current = 1050.0;
        let own = tuning(&g.reading(), &[], true).expect("known");
        assert_eq!(own.values, Numbers { power_limit_pct: Some(-10.0), voltage_mv: Some(1050.0), ..Numbers::default() });
        let titles = Card { driver: None, tuning: Some(own) }.columns();
        assert_eq!(titles, [("GPU tuning", "own settings".to_string()), ("GPU power limit (%)", "-10".into()), ("GPU voltage (mV)", "1050".into())]);

        // NVIDIA: a limit is a number, none is the default.
        let mut g = card();
        g.value_mut(Setting::CoreClockMax).expect("offered").current = 2610.0;
        let own = tuning(&g.reading(), &presets(json!({ "core_clock_max_mhz": null })), true).expect("known");
        assert_eq!((own.kind, own.values.core_clock_max_mhz), (TuningKind::Own, Some(2610.0)));
    }

    #[test]
    fn the_card_the_values_are_of_is_the_one_told_of() {
        let at = |bus: u8, id: &str| {
            let mut g = FakeGpu::nvidia(id, "NVIDIA GeForce RTX 5090").reading();
            g.pci = Some(candela_gpu::Pci { bus, device: 0, function: 0, vendor: 0x10DE, device_id: 1, subsystem_vendor: 1, subsystem_device: 1 });
            g
        };
        let two = [at(1, "a"), at(10, "b")];
        let id = |cards: &[GpuReading], place: Option<&str>, tuned: &[&str]| {
            let tuned = tuned.iter().map(|t| t.to_string()).collect();
            the_one(cards, place, Some(&tuned)).map(|g| g.id.clone())
        };
        assert_eq!(id(&two, Some("pci-10-0-0"), &["a"]).as_deref(), Some("b"));
        assert_eq!(id(&two, Some("pci-5-0-0"), &[]), None, "the values are of a card that isn't listed");
        // Without a place: the only one, else the only tuned one.
        assert_eq!(id(&two[..1], None, &[]).as_deref(), Some("a"));
        assert_eq!(id(&two, None, &[]), None);
        assert_eq!(id(&two, None, &["b"]).as_deref(), Some("b"));
    }

    #[test]
    fn what_it_ran_on_the_longest_counts() {
        let own = |mhz: f64| Tuning { kind: TuningKind::Own, preset: None, values: Numbers { core_offset_mhz: Some(mhz), ..Numbers::default() } };
        let on = |driver: Option<&str>, tuning: Option<Tuning>| Card { driver: driver.map(str::to_string), tuning };
        let mut c = Counted::default();
        assert_eq!(c.most(0), None);
        c.add(20_000, &on(None, Some(Tuning::DEFAULT)));
        c.add(50_000, &on(Some("581.15"), Some(own(120.0))));
        assert_eq!(c.most(70_000), Some(on(Some("581.15"), Some(own(120.0)))));
        // Not known for longer than any that is: not said; the driver stays.
        assert_eq!(c.most(130_000), Some(on(Some("581.15"), None)));
        // Someone tries values for hours: a few are kept, the longest among them.
        for i in 0..100 {
            c.add(1_000, &on(None, Some(own(f64::from(i)))));
        }
        assert_eq!(c.tunings.len(), MOST);
        assert!(c.tunings.iter().any(|(t, ms)| *t == own(120.0) && *ms == 50_000));
    }

    #[test]
    fn the_installed_driver_is_looked_up_once_for_each_begin() {
        let mut driver = Driver::default();
        let mut looks = 0;
        let mut at = |begins, found: Option<&str>| {
            let look = || {
                looks += 1;
                found.map(str::to_string)
            };
            driver.at(begins, look).map(str::to_string)
        };
        assert_eq!(at(1, Some("576.02")).as_deref(), Some("576.02"));
        assert_eq!(at(1, Some("581.15")).as_deref(), Some("576.02"), "the one it began with");
        assert_eq!(at(2, Some("581.15")).as_deref(), Some("581.15"));
        assert_eq!((at(3, None), at(3, None)), (None, None), "what isn't found isn't looked for every second");
        assert_eq!(looks, 3);
    }

    #[test]
    fn a_reading_states_the_driver_as_the_system_does() {
        // One evening with values on the card and one without: no new driver.
        let states = |mut g: GpuReading, driver: &str| {
            g.driver_version = Some(driver.into());
            stated_driver(&g)
        };
        let nvidia = card().reading();
        assert_eq!(states(nvidia.clone(), "576.02"), driver::spelled(driver::NVIDIA, "32.0.15.7602"));
        assert_eq!(states(nvidia, "595.112.07"), driver::spelled(driver::NVIDIA, "595.112.07\n"));
        let amd = FakeGpu::amd("adlx:1", "AMD Radeon RX 7900 XTX").reading();
        assert_eq!(states(amd.clone(), "24.12.1"), driver::spelled(driver::AMD, "24.12.1"));
        assert_eq!(states(amd, "24.20.39.01-241209a-410345C"), None);
    }

    #[test]
    fn it_reads_back_as_it_was_kept() {
        let quiet = presets(json!({ "power_limit_w": 450 }));
        let mut g = card();
        g.power.current = 450.0;
        let c = Card { driver: Some("581.15".into()), tuning: tuning(&g.reading(), &quiet, true) };
        let v = json!(c);
        assert_eq!(v, json!({ "driver": "581.15", "tuning": { "kind": "preset", "preset": "Quiet", "power_limit_w": 450.0 } }));
        assert_eq!(serde_json::from_value::<Card>(v).expect("its own"), c);
        assert_eq!(json!(Tuning::DEFAULT), json!({ "kind": "default" }));
    }
}
