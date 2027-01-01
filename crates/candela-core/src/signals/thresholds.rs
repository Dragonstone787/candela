//! Thresholds: events fired when a signal crosses a value, such as `gpu_hot` when
//! `gpu.temp` rises above 80. They are checked as values come into the
//! [`SignalBus`](super::SignalBus), so a rule costs one lookup per value of its
//! signal and nothing while the signal is quiet.

use super::{Event, MAX_EVENT_NAME};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;

/// Most threshold rules the API takes.
pub const MAX_THRESHOLDS: usize = 64;
/// Longest signal name a rule takes, in characters (as `POST /api/signals`).
const MAX_SIGNAL_NAME: usize = 128;
/// Most fired events kept until the render loop takes them (it does every frame).
const MAX_FIRED: usize = 256;
/// A rule on a sound value (`audio.*`, a beat say) fires at most once in this
/// long: three times a second, so a reaction on the beat never flashes faster.
const AUDIO_GAP: std::time::Duration = std::time::Duration::from_millis(333);

fn d_true() -> bool {
    true
}

/// "When `signal` rises above `above` (or falls below `below`), fire `event`."
///
/// With `above`, the rule fires when the value goes from `above` or less to more
/// than `above` (rising); with `below`, when it goes from `below` or more to less
/// than `below` (falling); with both, on either. After firing, a side can fire
/// again once the value has come back by `hysteresis`: below `above - hysteresis`,
/// or above `below + hysteresis`. So a value hovering around the threshold fires
/// once.
///
/// Rules fire on crossings they see, never on a level: not on the first value of
/// their signal, nor on the first after the signal was missing or stale. A value
/// already past the threshold then waits to come back first.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "RuleDef")]
pub struct ThresholdRule {
    pub enabled: bool,
    /// The signal watched, such as `gpu.temp`.
    pub signal: String,
    /// Fire when the value rises above this.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub above: Option<f32>,
    /// Fire when the value falls below this.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub below: Option<f32>,
    /// How far (in the signal's units) the value must come back before a side
    /// fires again; 0 = as soon as it is back on its side.
    pub hysteresis: f32,
    /// The event fired, which reactions use like any other event. It carries the
    /// signal's value and a text such as "gpu.temp rose above 80".
    pub event: String,
}

/// [`ThresholdRule`] as written, before it is checked.
#[derive(Deserialize)]
struct RuleDef {
    #[serde(default = "d_true")]
    enabled: bool,
    signal: String,
    #[serde(default)]
    above: Option<f32>,
    #[serde(default)]
    below: Option<f32>,
    #[serde(default)]
    hysteresis: Option<f32>,
    event: String,
}

impl TryFrom<RuleDef> for ThresholdRule {
    type Error = String;

    fn try_from(d: RuleDef) -> Result<Self, String> {
        let rule = ThresholdRule {
            enabled: d.enabled,
            signal: d.signal,
            above: d.above,
            below: d.below,
            hysteresis: d.hysteresis.unwrap_or(0.0),
            event: d.event,
        };
        rule.check()?;
        Ok(rule)
    }
}

impl ThresholdRule {
    /// Checks the rule; the error says what is wrong, in words.
    pub fn check(&self) -> Result<(), String> {
        let named = |s: &str, max: usize| !s.trim().is_empty() && s.chars().count() <= max;
        if !named(&self.signal, MAX_SIGNAL_NAME) {
            return Err(format!(
                "a threshold needs the name of a signal (1 to {MAX_SIGNAL_NAME} characters)"
            ));
        }
        let fail = |what: String| Err(format!("threshold on {}: {what}", self.signal));
        if self.above.is_none() && self.below.is_none() {
            return fail(
                "give `above` (fire when the value rises above it), `below`, or both".into(),
            );
        }
        for (key, v) in [
            ("above", self.above),
            ("below", self.below),
            ("hysteresis", Some(self.hysteresis)),
        ] {
            if v.is_some_and(|v| !v.is_finite()) {
                return fail(format!("{key} must be a finite number"));
            }
        }
        if self.hysteresis < 0.0 {
            return fail("hysteresis can't be negative".into());
        }
        if !named(&self.event, MAX_EVENT_NAME) {
            return fail(format!(
                "the event needs a name (1 to {MAX_EVENT_NAME} characters)"
            ));
        }
        Ok(())
    }
}

/// Whether one side of a rule can fire.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SideState {
    /// The value is on the near side of the threshold: crossing it fires.
    Armed,
    /// The side fired (or the value was past the threshold when first seen); it
    /// waits for the value to come back by the hysteresis.
    Tripped,
}

/// A rule's state, for `GET /api/thresholds`.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct ThresholdStatus {
    /// The signal's current value; `None` while it is missing or stale.
    pub value: Option<f32>,
    /// The `above` side; `None` without one, without a value, or with the rule off.
    pub above: Option<SideState>,
    /// The `below` side, likewise.
    pub below: Option<SideState>,
}

/// The state of a rule's two sides (`None`: no value seen since the last gap).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Sides {
    above: Option<SideState>,
    below: Option<SideState>,
    /// When it last fired, for a rule on a sound value (see [`AUDIO_GAP`]).
    fired_at: Option<std::time::Instant>,
}

/// The rules with their state, kept by the signal bus.
#[derive(Clone, Debug, Default)]
pub(super) struct Thresholds {
    /// Shared, so the render loop's copy of the bus each frame stays cheap.
    rules: Arc<Vec<ThresholdRule>>,
    /// For each signal, the enabled rules on it.
    by_signal: Arc<HashMap<String, Vec<usize>>>,
    /// Per rule, in rule order.
    state: Vec<Sides>,
    fired: Vec<Event>,
}

/// Moves one side on a new value; `true` when it fires. `beyond`: the value is
/// past the threshold; `back`: it has come back by the hysteresis.
fn step(side: &mut Option<SideState>, beyond: bool, back: bool) -> bool {
    match *side {
        None => {
            *side = Some(if beyond {
                SideState::Tripped
            } else {
                SideState::Armed
            });
            false
        }
        Some(SideState::Armed) if beyond => {
            *side = Some(SideState::Tripped);
            true
        }
        Some(SideState::Tripped) if back => {
            *side = Some(SideState::Armed);
            false
        }
        _ => false,
    }
}

/// Moves both sides of `rule` on value `v`; returns what fired, as
/// `("rose above", 80.0)`.
fn observe(rule: &ThresholdRule, st: &mut Sides, v: f32) -> [Option<(&'static str, f32)>; 2] {
    let h = rule.hysteresis;
    let mut fired = [None, None];
    if let Some(x) = rule.above
        && step(&mut st.above, v > x, v < x - h)
    {
        fired[0] = Some(("rose above", x));
    }
    if let Some(y) = rule.below
        && step(&mut st.below, v < y, v > y + h)
    {
        fired[1] = Some(("fell below", y));
    }
    fired
}

impl Thresholds {
    pub(super) fn rules(&self) -> &[ThresholdRule] {
        &self.rules
    }

    /// Whether an enabled rule watches `signal`.
    pub(super) fn watches(&self, signal: &str) -> bool {
        !self.by_signal.is_empty() && self.by_signal.contains_key(signal)
    }

    /// Takes a new value of `signal`. `continues`: the signal had a fresh value
    /// before this one; otherwise its rules start afresh.
    pub(super) fn update(&mut self, signal: &str, v: f32, continues: bool) {
        let Some(ids) = self.by_signal.get(signal) else {
            return;
        };
        for &i in ids {
            let rule = &self.rules[i];
            let st = &mut self.state[i];
            if !continues {
                *st = Sides { fired_at: st.fired_at, ..Sides::default() };
            }
            let sound = rule.signal.starts_with(crate::audio::AUDIO_PREFIX);
            for (how, level) in observe(rule, st, v).into_iter().flatten() {
                if sound {
                    let now = std::time::Instant::now();
                    if st.fired_at.is_some_and(|at| now.duration_since(at) < AUDIO_GAP) {
                        continue;
                    }
                    st.fired_at = Some(now);
                }
                if self.fired.len() < MAX_FIRED {
                    let text = format!("{} {how} {level}", rule.signal);
                    self.fired
                        .push(Event::new(rule.event.clone()).with_value(v).with_text(text));
                }
            }
        }
    }

    /// `signal` has gone (removed or stale): its rules start afresh.
    pub(super) fn reset(&mut self, signal: &str) {
        if let Some(ids) = self.by_signal.get(signal) {
            for &i in ids {
                self.state[i] = Sides::default();
            }
        }
    }

    /// Replaces the rules. A rule equal to an old one takes over its state; any
    /// other starts from `current(signal)` (its value now, if any) without firing.
    pub(super) fn set_rules(
        &mut self,
        rules: Vec<ThresholdRule>,
        current: impl Fn(&str) -> Option<f32>,
    ) {
        let mut claimed = vec![false; self.rules.len()];
        let mut state = Vec::with_capacity(rules.len());
        for rule in &rules {
            let same = (0..self.rules.len()).find(|&j| !claimed[j] && self.rules[j] == *rule);
            let st = match same {
                Some(j) => {
                    claimed[j] = true;
                    self.state[j]
                }
                None => {
                    let mut st = Sides::default();
                    if rule.enabled
                        && let Some(v) = current(&rule.signal)
                    {
                        // A first value only sets the sides: nothing fires.
                        observe(rule, &mut st, v);
                    }
                    st
                }
            };
            state.push(st);
        }
        let mut by_signal: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, rule) in rules.iter().enumerate().filter(|(_, r)| r.enabled) {
            by_signal.entry(rule.signal.clone()).or_default().push(i);
        }
        self.rules = Arc::new(rules);
        self.by_signal = Arc::new(by_signal);
        self.state = state;
    }

    /// Each rule's state; `current(signal)` gives a signal's value now.
    pub(super) fn status(&self, current: impl Fn(&str) -> Option<f32>) -> Vec<ThresholdStatus> {
        self.rules
            .iter()
            .zip(&self.state)
            .map(|(rule, st)| {
                let value = current(&rule.signal);
                let live = rule.enabled && value.is_some();
                ThresholdStatus {
                    value,
                    above: st.above.filter(|_| live),
                    below: st.below.filter(|_| live),
                }
            })
            .collect()
    }

    /// Whether the state of event `event` lasts: `None` when no enabled rule
    /// fires it, else whether any that does has a fresh value (`current`) past
    /// its value, on a side that hasn't come back by the hysteresis.
    pub(super) fn state_of(&self, event: &str, current: impl Fn(&str) -> Option<f32>) -> Option<bool> {
        let mut found = false;
        for (rule, st) in self.rules.iter().zip(&self.state) {
            if !rule.enabled || rule.event != event {
                continue;
            }
            found = true;
            let tripped = st.above == Some(SideState::Tripped) || st.below == Some(SideState::Tripped);
            if tripped && current(&rule.signal).is_some() {
                return Some(true);
            }
        }
        found.then_some(false)
    }

    pub(super) fn take_fired(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.fired)
    }

    /// Whether fired events wait to be taken.
    pub(super) fn has_fired(&self) -> bool {
        !self.fired.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::super::{SENSOR_TTL, SignalBus};
    use super::*;
    use std::time::Duration;

    fn rule(json: &str) -> ThresholdRule {
        serde_json::from_str(json).unwrap()
    }

    fn bus_with(rules: &[&str]) -> SignalBus {
        let mut bus = SignalBus::new();
        bus.set_thresholds(rules.iter().map(|r| rule(r)).collect());
        bus
    }

    /// Sets each value in turn and returns the events fired, as (name, value).
    fn feed(bus: &mut SignalBus, signal: &str, values: &[f32]) -> Vec<(String, f32)> {
        for &v in values {
            bus.set(signal, v);
        }
        bus.take_events()
            .into_iter()
            .map(|e| (e.name, e.value.unwrap()))
            .collect()
    }

    fn hot(v: f32) -> (String, f32) {
        ("gpu_hot".to_string(), v)
    }

    #[test]
    fn a_rule_on_the_beat_fires_at_most_three_times_a_second() {
        let mut bus = bus_with(&[
            r#"{"signal":"audio.beat","above":0.5,"hysteresis":0.3,"event":"on_beat"}"#,
            r#"{"signal":"gpu.temp","above":0.5,"hysteresis":0.3,"event":"gpu_hot"}"#,
        ]);
        let beats = [0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0];
        assert_eq!(feed(&mut bus, "audio.beat", &beats).len(), 1, "fast beats fire once");
        // Other values fire on every crossing, as they always did.
        assert_eq!(feed(&mut bus, "gpu.temp", &beats).len(), 4);
        std::thread::sleep(Duration::from_millis(350));
        assert_eq!(feed(&mut bus, "audio.beat", &[0.0, 1.0]).len(), 1, "a third of a second later it fires again");
    }

    #[test]
    fn rising_fires_once_while_the_value_hovers() {
        let mut bus = bus_with(&[
            r#"{"signal": "gpu.temp", "above": 80, "hysteresis": 3, "event": "gpu_hot"}"#,
        ]);
        // Noise around 80 fires once; it fires again only after dropping below 77.
        let fired = feed(
            &mut bus,
            "gpu.temp",
            &[75.0, 80.0, 80.5, 79.0, 80.4, 78.0, 81.0, 76.9, 80.1],
        );
        assert_eq!(fired, [hot(80.5), hot(80.1)]);
        let ev = {
            bus.set("gpu.temp", 70.0);
            bus.set("gpu.temp", 85.0);
            bus.take_events().remove(0)
        };
        assert_eq!(ev.text.as_deref(), Some("gpu.temp rose above 80"));
    }

    #[test]
    fn a_signal_event_holds_while_its_reading_is_past_its_value() {
        let mut bus = bus_with(&[
            r#"{"signal": "gpu.temp", "above": 80, "hysteresis": 3, "event": "gpu_hot"}"#,
            r#"{"enabled": false, "signal": "cpu.temp", "above": 1, "event": "cpu_hot"}"#,
        ]);
        assert!(!bus.holds("gpu_hot"), "no value yet");
        feed(&mut bus, "gpu.temp", &[75.0]);
        assert!(!bus.holds("gpu_hot"));
        feed(&mut bus, "gpu.temp", &[82.0]);
        assert!(bus.holds("gpu_hot"), "it rose above 80");
        feed(&mut bus, "gpu.temp", &[78.0]);
        assert!(bus.holds("gpu_hot"), "within the hysteresis it lasts");
        feed(&mut bus, "gpu.temp", &[76.0]);
        assert!(!bus.holds("gpu_hot"), "back below 77 it ends");
        // Already past it when first seen: the state lasts (nothing fired).
        let mut late = bus_with(&[r#"{"signal": "gpu.temp", "above": 80, "event": "gpu_hot"}"#]);
        assert!(feed(&mut late, "gpu.temp", &[90.0]).is_empty());
        assert!(late.holds("gpu_hot"));
        // A reading gone stale ends it.
        late.set_aged("gpu.temp", 90.0, SENSOR_TTL, Duration::from_secs(20));
        assert!(!late.holds("gpu_hot"));
        // An event no enabled rule fires is a signal's state: on above 0.5.
        assert!(!bus.holds("cpu_hot"));
        bus.set("cpu_hot", 1.0);
        assert!(bus.holds("cpu_hot"));
        bus.set("wt.overspeed", 0.4);
        assert!(!bus.holds("wt.overspeed") && !bus.holds("nothing"));
    }

    #[test]
    fn falling_and_both() {
        let mut bus =
            bus_with(&[r#"{"signal": "battery", "below": 20, "hysteresis": 2, "event": "low"}"#]);
        let fired = feed(&mut bus, "battery", &[50.0, 19.0, 21.0, 19.5, 23.0, 10.0]);
        assert_eq!(
            fired,
            [("low".to_string(), 19.0), ("low".to_string(), 10.0)]
        );

        // Both sides: out of the range 20..95 either way.
        let mut bus = bus_with(&[r#"{"signal": "b", "above": 95, "below": 20, "event": "edge"}"#]);
        let fired = feed(
            &mut bus,
            "b",
            &[50.0, 96.0, 50.0, 97.0, 10.0, 15.0, 30.0, 5.0],
        );
        let values: Vec<f32> = fired.iter().map(|(_, v)| *v).collect();
        assert_eq!(values, [96.0, 97.0, 10.0, 5.0]);
        let text: Vec<String> = {
            bus.set("b", 50.0);
            bus.set("b", 99.0);
            bus.set("b", 1.0);
            bus.take_events()
                .into_iter()
                .map(|e| e.text.unwrap())
                .collect()
        };
        assert_eq!(text, ["b rose above 95", "b fell below 20"]);
    }

    #[test]
    fn levels_never_fire_only_crossings() {
        let mut bus = bus_with(&[r#"{"signal": "gpu.temp", "above": 80, "event": "gpu_hot"}"#]);
        assert!(
            feed(&mut bus, "gpu.temp", &[90.0, 95.0]).is_empty(),
            "already hot when first seen"
        );
        assert_eq!(feed(&mut bus, "gpu.temp", &[70.0, 81.0]), [hot(81.0)]);

        // After a gap (the sensor went stale) the next value starts afresh.
        bus.set("gpu.temp", 70.0);
        bus.set_aged("gpu.temp", 70.0, SENSOR_TTL, Duration::from_secs(20));
        assert!(feed(&mut bus, "gpu.temp", &[90.0]).is_empty());
        // Taken off the bus (a game ending), likewise.
        bus.set("gpu.temp", 70.0);
        bus.remove_prefix("gpu.");
        assert!(feed(&mut bus, "gpu.temp", &[90.0]).is_empty());
    }

    #[test]
    fn editing_rules_keeps_the_state_of_the_others() {
        let a = r#"{"signal": "gpu.temp", "above": 80, "hysteresis": 5, "event": "gpu_hot"}"#;
        let mut bus = bus_with(&[a]);
        assert_eq!(feed(&mut bus, "gpu.temp", &[70.0, 85.0, 78.0]), [hot(85.0)]);
        // Another rule is added: the first stays tripped (78 is not below 75) ...
        bus.set_thresholds(vec![
            rule(r#"{"signal": "cpu.temp", "above": 90, "event": "cpu_hot"}"#),
            rule(a),
        ]);
        assert!(feed(&mut bus, "gpu.temp", &[81.0]).is_empty());
        // ... and a new rule starts from the current value, so it can fire at once.
        bus.set("cpu.temp", 85.0);
        bus.set_thresholds(vec![
            rule(r#"{"signal": "cpu.temp", "above": 86, "event": "cpu_hot"}"#),
            rule(a),
        ]);
        assert_eq!(
            feed(&mut bus, "cpu.temp", &[87.0]),
            [("cpu_hot".to_string(), 87.0)]
        );
        // A rule turned off fires nothing and shows no state.
        bus.set_thresholds(vec![rule(
            r#"{"signal": "gpu.temp", "above": 80, "event": "gpu_hot", "enabled": false}"#,
        )]);
        assert!(feed(&mut bus, "gpu.temp", &[60.0, 90.0]).is_empty());
        assert_eq!(
            bus.threshold_status(),
            [ThresholdStatus {
                value: Some(90.0),
                above: None,
                below: None
            }]
        );
    }

    #[test]
    fn status_shows_each_side() {
        let mut bus = bus_with(&[r#"{"signal": "t", "above": 30, "below": 10, "event": "e"}"#]);
        assert_eq!(
            bus.threshold_status(),
            [ThresholdStatus::default()],
            "no value yet"
        );
        bus.set("t", 35.0);
        assert_eq!(
            bus.threshold_status(),
            [ThresholdStatus {
                value: Some(35.0),
                above: Some(SideState::Tripped),
                below: Some(SideState::Armed)
            }]
        );
        assert_eq!(
            serde_json::to_value(&bus.threshold_status()[0]).unwrap(),
            serde_json::json!({ "value": 35.0, "above": "tripped", "below": "armed" })
        );
    }

    #[test]
    fn rules_round_trip_and_bad_ones_say_why() {
        let r = rule(r#"{"signal": "gpu.temp", "above": 80, "event": "gpu_hot"}"#);
        assert!(r.enabled && r.below.is_none() && r.hysteresis == 0.0);
        let json = serde_json::to_value(&r).unwrap();
        assert_eq!(
            json,
            serde_json::json!({ "enabled": true, "signal": "gpu.temp", "above": 80.0, "hysteresis": 0.0, "event": "gpu_hot" })
        );
        assert_eq!(serde_json::from_value::<ThresholdRule>(json).unwrap(), r);

        let long = "x".repeat(129);
        for (bad, says) in [
            (
                r#"{"signal": "gpu.temp", "event": "e"}"#.to_string(),
                "give `above`",
            ),
            (
                r#"{"signal": " ", "above": 1, "event": "e"}"#.into(),
                "name of a signal",
            ),
            (
                format!(r#"{{"signal": "{long}", "above": 1, "event": "e"}}"#),
                "name of a signal",
            ),
            (
                r#"{"signal": "t", "above": 1, "event": ""}"#.into(),
                "threshold on t: the event needs a name",
            ),
            (
                format!(r#"{{"signal": "t", "above": 1, "event": "{long}"}}"#),
                "the event needs a name",
            ),
            (
                r#"{"signal": "t", "below": 1e39, "event": "e"}"#.into(),
                "below must be a finite number",
            ),
            (
                r#"{"signal": "t", "above": 1, "hysteresis": -2, "event": "e"}"#.into(),
                "can't be negative",
            ),
            (
                r#"{"signal": "t", "above": 1}"#.into(),
                "missing field `event`",
            ),
        ] {
            let err = serde_json::from_str::<ThresholdRule>(&bad)
                .unwrap_err()
                .to_string();
            assert!(err.contains(says), "{bad}: {err}");
        }
    }

    #[test]
    fn fired_events_are_bounded() {
        let mut bus = bus_with(&[r#"{"signal": "x", "above": 0, "event": "e"}"#]);
        for i in 0..1000 {
            bus.set("x", if i % 2 == 0 { -1.0 } else { 1.0 });
        }
        assert_eq!(bus.take_events().len(), MAX_FIRED);
        assert!(bus.take_events().is_empty(), "taken once");
    }
}
