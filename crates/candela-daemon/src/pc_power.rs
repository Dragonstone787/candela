//! What the whole PC draws, as one friendly signal: `pc.power` (W), with
//! `pc.power_measured` (1 when a power supply reports its output, else 0).
//!
//! By the rules of the Monitor page's Power panel: a power supply that reports its
//! output (a part of kind power that isn't a WireView, with a power figure) gives
//! the total, two or more their sum; else the processor's power and each graphics
//! card's headline power, one figure per card. Integrated GPUs and parts not placed
//! don't count. Which readings count is worked out from the parts every few
//! seconds; their sum each second.

use crate::state::AppState;
use candela_core::{SensorReading, SignalDesc};
use serde_json::Value;
use std::time::{Duration, Instant};

pub const PC_POWER: &str = "pc.power";
pub const PC_POWER_MEASURED: &str = "pc.power_measured";

/// How often the readings that count are worked out anew.
const PLAN_EVERY: Duration = Duration::from_secs(10);
/// The same while nothing that reports power is known, and in the first seconds: the
/// sources come one after the other when Candela starts.
const PLAN_SOON: Duration = Duration::from_secs(2);
const FIRST: Duration = Duration::from_secs(30);

/// The two signals, for pickers.
pub fn signal_catalog() -> Vec<SignalDesc> {
    vec![
        SignalDesc {
            name: PC_POWER.into(),
            description: "Whole PC power".into(),
            unit: "W".into(),
            range: [0.0, 1000.0],
        },
        SignalDesc {
            name: PC_POWER_MEASURED.into(),
            description: "Whole PC power measured by the power supply".into(),
            unit: String::new(),
            range: [0.0, 1.0],
        },
    ]
}

/// The readings that make up the total.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    /// The power supplies' output.
    pub psu: Vec<String>,
    /// The graphics cards' and the processor's power.
    pub parts: Vec<String>,
}

impl Plan {
    /// From the parts as `GET /api/sensors` lists them.
    pub fn of(parts: &[Value]) -> Self {
        let power_of = |p: &Value| {
            p["figures"].as_array().and_then(|f| {
                f.iter()
                    .find(|x| x["role"] == "power")
                    .and_then(|x| x["id"].as_str())
                    .map(str::to_string)
            })
        };
        let wireview = |p: &Value| {
            p["sources"].as_array().is_some_and(|s| s.iter().any(|x| x == "WireView"))
                || p["groups"].as_array().is_some_and(|g| g.iter().any(|x| x["source"] == "WireView"))
        };
        let mut plan = Plan::default();
        for p in parts {
            if p["integrated"] == true || p["unplaced"] == true {
                continue;
            }
            let Some(id) = power_of(p) else { continue };
            match p["kind"].as_str() {
                Some("power") if !wireview(p) => plan.psu.push(id),
                Some("graphics_card" | "processor") => plan.parts.push(id),
                _ => {}
            }
        }
        plan
    }

    /// Whether nothing in the PC was found to report power.
    fn is_empty(&self) -> bool {
        self.psu.is_empty() && self.parts.is_empty()
    }

    /// The total and whether a power supply measured it; none when nothing
    /// reports power now.
    pub fn total(&self, readings: &[SensorReading]) -> Option<(f64, bool)> {
        let sum = |ids: &[String]| {
            ids.iter()
                .filter_map(|id| readings.iter().find(|r| r.id == *id).map(|r| r.value).filter(|v| v.is_finite()))
                .fold(None, |a: Option<f64>, v| Some(a.unwrap_or(0.0) + v))
        };
        match sum(&self.psu) {
            Some(t) => Some((t, true)),
            None => sum(&self.parts).map(|t| (t, false)),
        }
    }
}

/// Keeps the plan between rounds of the sensor thread.
#[derive(Default)]
pub struct PcPower {
    plan: Plan,
    made: Option<Instant>,
    /// When the first plan was made.
    first: Option<Instant>,
}

impl PcPower {
    /// Whether the plan is to be made again.
    fn due(&self, now: Instant) -> bool {
        let settled = self.first.is_some_and(|t| now.duration_since(t) >= FIRST) && !self.plan.is_empty();
        let every = if settled { PLAN_EVERY } else { PLAN_SOON };
        self.made.is_none_or(|t| now.duration_since(t) >= every)
    }

    /// The total from this round's readings. Takes the sensor table and the
    /// settings' locks now and then: call it holding none.
    pub fn tick(&mut self, state: &AppState, readings: &[SensorReading]) -> Option<(f64, bool)> {
        let now = Instant::now();
        if self.due(now) {
            self.made = Some(now);
            self.first.get_or_insert(now);
            let view = crate::sensor_parts::View::now(state);
            self.plan = Plan::of(&view.parts_json());
        }
        self.plan.total(readings)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use candela_core::SensorKind;
    use serde_json::json;

    fn r(id: &str, v: f64) -> SensorReading {
        SensorReading::new(id, "x", SensorKind::Power, "Power", v)
    }

    fn parts() -> Vec<Value> {
        vec![
            json!({ "kind": "processor", "figures": [{ "role": "temp", "id": "t" }, { "role": "power", "id": "cpu" }] }),
            json!({ "kind": "graphics_card", "figures": [{ "role": "power", "id": "gpu0" }] }),
            json!({ "kind": "graphics_card", "figures": [{ "role": "power", "id": "gpu1" }] }),
            json!({ "kind": "graphics_card", "integrated": true, "figures": [{ "role": "power", "id": "igpu" }] }),
            json!({ "kind": "power", "sources": ["WireView"], "figures": [{ "role": "power", "id": "wv" }] }),
        ]
    }

    /// Without a power supply that measures: the processor and every card, once
    /// each; neither the integrated GPU nor the WireView on top.
    #[test]
    fn the_parts_count_without_a_power_supply() {
        let plan = Plan::of(&parts());
        assert_eq!(plan.parts, ["cpu", "gpu0", "gpu1"]);
        assert!(plan.psu.is_empty());
        let readings = [r("cpu", 72.0), r("gpu0", 473.0), r("gpu1", 200.0), r("igpu", 9.0), r("wv", 470.0)];
        assert_eq!(plan.total(&readings), Some((745.0, false)));
        assert_eq!(plan.total(&[r("cpu", 72.0)]), Some((72.0, false)), "one card without a value");
        assert_eq!(plan.total(&[]), None);
    }

    /// Made again soon while the sources are still coming, and while none reports power.
    #[test]
    fn the_plan_is_made_again_soon_until_the_sources_are_there() {
        let t = Instant::now();
        let at = |s: u64| t + Duration::from_secs(s);
        assert!(PcPower::default().due(t));
        let known = Plan::of(&parts());
        let new = PcPower { plan: known.clone(), made: Some(t), first: Some(t) };
        assert_eq!((new.due(at(1)), new.due(at(2))), (false, true), "the card may come after the processor");
        let old = PcPower { plan: known, made: Some(at(40)), first: Some(t) };
        assert_eq!((old.due(at(42)), old.due(at(50))), (false, true));
        let none = PcPower { plan: Plan::default(), made: Some(at(40)), first: Some(t) };
        assert!(none.due(at(42)), "nothing found yet");
    }

    /// A power supply that reports its output gives the total.
    #[test]
    fn a_power_supply_measures_the_whole_pc() {
        let mut list = parts();
        list.push(json!({ "kind": "power", "sources": ["Corsair Link"], "figures": [{ "role": "power", "id": "psu" }] }));
        let plan = Plan::of(&list);
        assert_eq!(plan.psu, ["psu"]);
        assert_eq!(plan.total(&[r("cpu", 72.0), r("gpu0", 473.0), r("psu", 640.0)]), Some((640.0, true)));
        // While it has no value: the parts.
        assert_eq!(plan.total(&[r("cpu", 72.0), r("gpu0", 473.0)]), Some((545.0, false)));
    }
}
