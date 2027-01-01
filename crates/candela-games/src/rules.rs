//! The mapping and rules engine: turns JSON documents into signal values, events
//! and status. Pure (time is passed in), so it is tested without any I/O.
//!
//! Semantics, as documented for adapter files:
//! - Signals read the number at `path` (numbers, booleans as 0/1, numeric strings)
//!   and publish `value * scale + offset`. A document without the value leaves
//!   the signal at its last value, but out of a match (`in_match` false) puts it
//!   at rest: 0, or the end of its range nearest to 0. A state without a value
//!   is off then.
//! - The first document after a start (or [`RuleEngine::reset`]) only sets the
//!   baseline of every event rule, so connecting mid-match fires nothing. The same
//!   happens per rule when its `when` condition starts to hold again and when the
//!   value at its `key` changes.
//! - A document without a value at a rule's `path` leaves the rule unchanged.
//! - An `above`, `below` or `match` rule describes a state as well as the moment
//!   it starts: the value is above (below) the threshold, the text matches. The
//!   engine publishes it as a signal of the event's own name, 1 while it lasts
//!   and 0 otherwise (also 0 while the rule's `when` doesn't hold), so a reaction
//!   can stay on while it lasts ([`EventDesc::state`]). Only for an event name
//!   one rule alone fires and no declared signal has; the first document sets it
//!   too (a state has no baseline). A declared signal of the event's name keeps
//!   its value. It is the event's state when it says the same: an `above` 0.5
//!   rule of the value the signal publishes as it is (Minecraft's `low_health`,
//!   sent as true or false), since a signal is on above 0.5; and for an event
//!   without a `path`, which the program sends itself (War Thunder's
//!   `wt.overspeed`).
//!
//! Lines of a log file (`file` adapters) are records rather than states: each
//! one is something that happened. There
//! - a `match` rule fires for every line that matches, with no baseline (two
//!   kills in a row are two kills);
//! - a `when` condition only picks the lines a rule looks at (it doesn't start a
//!   new baseline), and a `key` only counts in lines that have it;
//! - `in_match` and `detail` change only with lines that have them;
//! - the other triggers compare with the previous line that had the value.

use crate::def::{EventRule, Rules, SignalRule, Trigger, match_text};
use crate::json;
use candela_core::{Event, EventDesc, SignalDesc};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

/// Most signal names one adapter keeps from its line protocol (`{"signal": ...}`
/// from a script or a UDP sender): each is published again at every poll until
/// the adapter stops. The signals its definition declares (at most 512) are always
/// kept on top.
pub(crate) const MAX_SIGNALS_PER_ADAPTER: usize = 512;

/// A signal's value at rest: 0, or the end of its range nearest to it.
fn rest(range: [f32; 2]) -> f32 {
    let (lo, hi) = if range[0] <= range[1] { (range[0], range[1]) } else { (range[1], range[0]) };
    0f32.clamp(lo, hi)
}

/// What one event rule remembers between documents.
#[derive(Clone, Debug, Default)]
struct RuleState {
    /// A baseline exists (the rule has seen a document since it was last reset).
    ready: bool,
    /// The value at `key` in the previous document.
    key: Option<Value>,
    /// The last number seen (`increase`, `decrease`, `above`, `below`).
    number: Option<f64>,
    /// The last value seen (`change`).
    last: Option<Value>,
    /// Whether the last string matched (`match`).
    matching: bool,
    /// Repeats are ignored until then (`cooldown_ms`).
    quiet_until: Option<Instant>,
}

/// Applies an adapter's rules to its documents.
#[derive(Debug)]
pub(crate) struct RuleEngine {
    rules: Rules,
    states: Vec<RuleState>,
    values: BTreeMap<String, f32>,
    /// The signals the definition declares (full names).
    declared: BTreeSet<String>,
    /// How many names in `values` it doesn't declare.
    made_up: usize,
    in_match: Option<bool>,
    detail: Option<String>,
    /// Per event rule: whether the engine publishes its state (see the module
    /// documentation).
    publishes_state: Vec<bool>,
}

impl RuleEngine {
    pub(crate) fn new(rules: Rules) -> Self {
        let states = vec![RuleState::default(); rules.events.len()];
        let declared: BTreeSet<String> = rules.signals.iter().map(|s| s.name.clone()).collect();
        let publishes_state = rules
            .events
            .iter()
            .map(|r| {
                let alone = rules.events.iter().filter(|o| o.name == r.name).count() == 1;
                let level = matches!(r.on, Some(Trigger::Above(_) | Trigger::Below(_) | Trigger::Match(_)));
                alone && level && r.path.is_some() && !rules.records && !declared.contains(&r.name)
            })
            .collect();
        Self {
            rules,
            states,
            values: BTreeMap::new(),
            declared,
            made_up: 0,
            in_match: None,
            detail: None,
            publishes_state,
        }
    }

    /// The signal that lasts while event `rule`'s state does, if it has one.
    fn state_of(&self, i: usize) -> Option<String> {
        let rule = &self.rules.events[i];
        if self.publishes_state[i] {
            return Some(rule.name.clone());
        }
        let alone = self.rules.events.iter().filter(|o| o.name == rule.name).count() == 1;
        let signal = self.rules.signals.iter().find(|s| s.name == rule.name)?;
        (alone && (rule.path.is_none() || (!self.rules.records && says_the_same(rule, signal)))).then(|| rule.name.clone())
    }

    /// Forgets all values and baselines, as after a fresh start.
    pub(crate) fn reset(&mut self) {
        self.values.clear();
        self.made_up = 0;
        self.states.iter_mut().for_each(|s| *s = RuleState::default());
        self.in_match = None;
        self.detail = None;
    }

    /// Whether the rules have an `in_match` pointer.
    pub(crate) fn has_in_match(&self) -> bool {
        self.rules.in_match.is_some()
    }

    /// Whether the rules have a `detail` pointer.
    pub(crate) fn has_detail(&self) -> bool {
        self.rules.detail.is_some()
    }

    /// The `in_match` flag of the last document (`None` before the first one, or
    /// without an `in_match` pointer).
    pub(crate) fn in_match(&self) -> Option<bool> {
        self.in_match
    }

    /// The `detail` text of the last document.
    pub(crate) fn detail(&self) -> Option<&str> {
        self.detail.as_deref()
    }

    /// Sets a signal directly (from a script's `{"signal": ...}` line). Non-finite
    /// values are ignored. False when the name is refused: a new one that isn't
    /// declared, while [`MAX_SIGNALS_PER_ADAPTER`] other names are kept.
    pub(crate) fn set_value(&mut self, name: String, value: f64) -> bool {
        let v = value as f32;
        if !v.is_finite() {
            return true;
        }
        if !self.values.contains_key(&name) && !self.declared.contains(&name) {
            if self.made_up >= MAX_SIGNALS_PER_ADAPTER {
                return false;
            }
            self.made_up += 1;
        }
        self.values.insert(name, v);
        true
    }

    /// Current signal values, sorted by name.
    pub(crate) fn values(&self) -> Vec<(String, f32)> {
        self.values.iter().map(|(k, v)| (k.clone(), *v)).collect()
    }

    /// The value of one signal.
    #[cfg(test)]
    pub(crate) fn value(&self, name: &str) -> Option<f32> {
        self.values.get(name).copied()
    }

    /// Descriptions of the signals, for the binding picker.
    pub(crate) fn signal_descs(&self) -> Vec<SignalDesc> {
        self.rules.signals.iter().map(signal_desc).collect()
    }

    /// Descriptions of the events (each name once), for the reaction picker.
    pub(crate) fn event_descs(&self) -> Vec<EventDesc> {
        let mut out: Vec<EventDesc> = Vec::new();
        for (i, r) in self.rules.events.iter().enumerate() {
            match out.iter_mut().find(|d| d.name == r.name) {
                Some(d) if d.description.is_empty() => d.description = r.description.clone(),
                Some(_) => {}
                None => out.push(EventDesc {
                    name: r.name.clone(),
                    description: r.description.clone(),
                    state: self.state_of(i),
                    meaning: r.meaning.clone(),
                }),
            }
        }
        out
    }

    /// Applies the rules to one document and returns the events it fires.
    pub(crate) fn apply(&mut self, doc: &Value, now: Instant) -> Vec<Event> {
        // `decode`, `select` and `divide` first.
        let prepared = self.rules.prepare.apply(doc);
        let doc: &Value = &prepared;
        let mut set = vec![false; self.rules.signals.len()];
        for (s, set) in self.rules.signals.iter().zip(set.iter_mut()) {
            let Some(path) = &s.path else { continue };
            if s.when.as_ref().is_some_and(|c| !c.holds(doc)) {
                continue;
            }
            if let Some(v) = doc.pointer(path).and_then(json::number) {
                let out = (v * s.scale + s.offset) as f32;
                if out.is_finite() {
                    self.values.insert(s.name.clone(), out);
                    *set = true;
                }
            }
        }
        let records = self.rules.records;
        if let Some(p) = &self.rules.in_match {
            let v = doc.pointer(p);
            if !records || v.is_some() {
                self.in_match = Some(json::truthy(v));
            }
        }
        // Out of a match (a game's menu), what the document doesn't say is at rest:
        // a look "while health is low" or a gauge of the last match doesn't stay.
        let resting = !records && self.rules.in_match.is_some() && self.in_match == Some(false);
        if resting {
            for (s, _) in self.rules.signals.iter().zip(&set).filter(|(s, set)| !**set && s.path.is_some()) {
                if self.values.contains_key(&s.name) {
                    self.values.insert(s.name.clone(), rest(s.range));
                }
            }
        }
        if let Some(p) = &self.rules.detail {
            let v = doc.pointer(p);
            if !records || v.is_some() {
                self.detail = v.and_then(json::text);
            }
        }

        // States first: they hold whatever the rules' baselines and cooldowns are.
        for (rule, _) in self.rules.events.iter().zip(&self.publishes_state).filter(|(_, p)| **p) {
            let on = if rule.when.as_ref().is_some_and(|c| !c.holds(doc)) {
                Some(false)
            } else {
                rule.path.as_deref().and_then(|p| doc.pointer(p)).and_then(|v| level(rule.on.as_ref()?, v))
            };
            match on {
                Some(on) => {
                    self.values.insert(rule.name.clone(), f32::from(u8::from(on)));
                }
                // No value: off out of a match, else as it was (off until there is one).
                None if resting => {
                    self.values.insert(rule.name.clone(), 0.0);
                }
                None => {
                    self.values.entry(rule.name.clone()).or_insert(0.0);
                }
            }
        }

        let mut fired = Vec::new();
        for (rule, st) in self.rules.events.iter().zip(self.states.iter_mut()) {
            let (Some(path), Some(trigger)) = (&rule.path, &rule.on) else {
                continue;
            };
            if rule.when.as_ref().is_some_and(|c| !c.holds(doc)) {
                // Suspended: when the condition holds again, start from a new
                // baseline (records it doesn't hold for are just skipped).
                if !records {
                    st.ready = false;
                }
                continue;
            }
            if let Some(k) = &rule.key {
                let kv = doc.pointer(k);
                if (!records || kv.is_some()) && !json::same_opt(kv, st.key.as_ref()) {
                    st.key = kv.cloned();
                    st.ready = false;
                }
            }
            let value = doc.pointer(path);
            let event = match trigger {
                // Every matching record is an occurrence of its own.
                Trigger::Match(re) if records => {
                    let text = value.and_then(match_text);
                    if !text.as_deref().is_some_and(|t| re.is_match(t)) {
                        continue;
                    }
                    event(rule, value_of(rule, doc), text.map(|t| json::truncate(&t, 120)))
                }
                _ if !st.ready => {
                    baseline(st, trigger, value);
                    st.ready = true;
                    continue;
                }
                _ => match step(st, rule, trigger, value, doc) {
                    Some(event) => event,
                    None => continue,
                },
            };
            if st.quiet_until.is_some_and(|t| now < t) {
                continue;
            }
            if !rule.cooldown.is_zero() {
                st.quiet_until = Some(now + rule.cooldown);
            }
            fired.push(event);
        }
        fired
    }
}

fn signal_desc(s: &SignalRule) -> SignalDesc {
    SignalDesc {
        name: s.name.clone(),
        description: s.description.clone(),
        unit: s.unit.clone(),
        range: s.range,
    }
}

/// Whether `signal` is on (above 0.5) exactly while level rule `rule` is past its
/// threshold: it publishes the rule's value as it is, and the threshold is 0.5.
fn says_the_same(rule: &EventRule, signal: &SignalRule) -> bool {
    matches!(rule.on, Some(Trigger::Above(t)) if t == 0.5)
        && rule.path.is_some()
        && rule.path == signal.path
        && signal.scale == 1.0
        && signal.offset == 0.0
        && rule.when.is_none()
        && signal.when.is_none()
}

/// Whether the state of a level trigger holds for `v`: above (below) its
/// threshold, its pattern matching. `None` for other triggers and values that
/// can't be compared.
fn level(trigger: &Trigger, v: &Value) -> Option<bool> {
    match trigger {
        Trigger::Above(t) => json::number(v).map(|n| n > *t),
        Trigger::Below(t) => json::number(v).map(|n| n < *t),
        Trigger::Match(re) => Some(match_text(v).is_some_and(|s| re.is_match(&s))),
        _ => None,
    }
}

/// Records the current value as the rule's starting point, without firing.
fn baseline(st: &mut RuleState, trigger: &Trigger, value: Option<&Value>) {
    match trigger {
        Trigger::Increase | Trigger::Decrease | Trigger::Above(_) | Trigger::Below(_) => {
            st.number = value.and_then(json::number);
        }
        Trigger::Change => st.last = value.cloned(),
        Trigger::Match(re) => {
            st.matching = value
                .and_then(match_text)
                .is_some_and(|s| re.is_match(&s));
        }
    }
}

/// Compares a new value with the rule's state, updates the state and returns the
/// event if the rule fires.
fn step(st: &mut RuleState, rule: &EventRule, trigger: &Trigger, value: Option<&Value>, doc: &Value) -> Option<Event> {
    let v = value?;
    match trigger {
        Trigger::Increase | Trigger::Decrease | Trigger::Above(_) | Trigger::Below(_) => {
            let n = json::number(v)?;
            let prev = st.number.replace(n)?;
            let amount = match *trigger {
                Trigger::Increase if n > prev => n - prev,
                Trigger::Decrease if n < prev => prev - n,
                Trigger::Above(t) if prev <= t && n > t => n,
                Trigger::Below(t) if prev >= t && n < t => n,
                _ => return None,
            };
            Some(event(rule, Some(amount), None))
        }
        Trigger::Change => {
            let prev = st.last.replace(v.clone());
            if prev.as_ref().is_some_and(|p| json::same(p, v)) {
                return None;
            }
            let text = v.as_str().and_then(|_| json::text(v));
            Some(event(rule, json::number(v), text))
        }
        Trigger::Match(re) => {
            let text = match_text(v);
            let now_matching = text.as_deref().is_some_and(|s| re.is_match(s));
            let was = std::mem::replace(&mut st.matching, now_matching);
            (!was && now_matching).then(|| event(rule, value_of(rule, doc), text.map(|t| json::truncate(&t, 120))))
        }
    }
}

/// The number a `match` rule's event has, where its `value` points.
fn value_of(rule: &EventRule, doc: &Value) -> Option<f64> {
    doc.pointer(rule.value.as_deref()?).and_then(json::number)
}

fn event(rule: &EventRule, value: Option<f64>, text: Option<String>) -> Event {
    let mut ev = Event::new(rule.name.clone());
    if let Some(v) = value.map(|v| (v * rule.scale) as f32).filter(|v| v.is_finite()) {
        ev = ev.with_value(v);
    }
    if let Some(t) = text {
        ev = ev.with_text(t);
    }
    ev
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::def::parse;
    use serde_json::json;
    use std::time::Duration;

    /// An engine for an `http_push` adapter `t` with these signal and event rules.
    fn engine(signals: Value, events: Value) -> RuleEngine {
        engine_with(json!({ "signals": signals, "events": events }))
    }

    fn engine_with(extra: Value) -> RuleEngine {
        let mut def = json!({ "id": "t", "type": "http_push" });
        for (k, v) in extra.as_object().unwrap() {
            def[k] = v.clone();
        }
        RuleEngine::new(parse(&def, None).unwrap().rules)
    }

    /// Applies documents one after another (10 ms apart) and returns the names of
    /// the events each fired.
    fn run(e: &mut RuleEngine, docs: &[Value]) -> Vec<Vec<String>> {
        let t0 = Instant::now();
        docs.iter()
            .enumerate()
            .map(|(i, d)| {
                e.apply(d, t0 + Duration::from_millis(10 * i as u64))
                    .into_iter()
                    .map(|ev| ev.name)
                    .collect()
            })
            .collect()
    }

    fn fired(e: &mut RuleEngine, docs: &[Value]) -> Vec<String> {
        run(e, docs).into_iter().flatten().collect()
    }

    #[test]
    fn out_of_a_match_what_isnt_sent_is_at_rest() {
        let mut e = engine_with(json!({
            "in_match": "/round/phase",
            "signals": [
                { "name": "health", "path": "/player/health", "scale": 0.01, "range": [0, 1] },
                { "name": "tilt", "path": "/player/tilt", "range": [-1, 1] },
                { "name": "heat", "path": "/heat", "range": [20, 90] }
            ],
            "events": [ { "name": "low_health", "path": "/player/health", "on": "below", "threshold": 30 } ]
        }));
        let playing = json!({ "round": { "phase": "live" }, "player": { "health": 20, "tilt": 0.5 }, "heat": 60 });
        let t0 = Instant::now();
        e.apply(&playing, t0);
        assert_eq!((e.value("t.health"), e.value("t.low_health")), (Some(0.2), Some(1.0)));
        // A round's end without the player: in the match still, so as it was.
        e.apply(&json!({ "round": { "phase": "over" } }), t0);
        assert_eq!((e.value("t.health"), e.value("t.low_health")), (Some(0.2), Some(1.0)));
        // The menu: no round, no player.
        e.apply(&json!({ "heat": 40 }), t0);
        assert_eq!(e.in_match(), Some(false));
        assert_eq!((e.value("t.health"), e.value("t.low_health"), e.value("t.tilt")), (Some(0.0), Some(0.0), Some(0.0)));
        assert_eq!(e.value("t.heat"), Some(40.0), "what is sent counts");
        e.apply(&json!({}), t0);
        assert_eq!(e.value("t.heat"), Some(20.0), "the end of its range nearest to 0");
        // Without in_match, a missing value stays.
        let mut plain = engine(json!([{ "name": "health", "path": "/h" }]), json!([]));
        plain.apply(&json!({ "h": 5 }), t0);
        plain.apply(&json!({}), t0);
        assert_eq!(plain.value("t.health"), Some(5.0));
    }

    #[test]
    fn signals_read_pointers_with_scale_and_offset() {
        let mut e = engine(
            json!([
                { "name": "health", "path": "/player/state/health", "scale": 0.01 },
                { "name": "temp_f", "path": "/temp", "scale": 1.8, "offset": 32 },
                { "name": "alive", "path": "/alive" },
                { "name": "text_number", "path": "/s" },
                { "name": "t.escaped", "path": "/a~1b/c~0d" },
                { "name": "second", "path": "/list/1" }
            ]),
            json!([]),
        );
        e.apply(
            &json!({ "player": { "state": { "health": 75 } }, "temp": 100, "alive": true,
                     "s": "12.5", "a/b": { "c~d": 3 }, "list": [10, 20] }),
            Instant::now(),
        );
        assert_eq!(e.value("t.health"), Some(0.75));
        assert_eq!(e.value("t.temp_f"), Some(212.0));
        assert_eq!(e.value("t.alive"), Some(1.0));
        assert_eq!(e.value("t.text_number"), Some(12.5));
        assert_eq!(e.value("t.escaped"), Some(3.0));
        assert_eq!(e.value("t.second"), Some(20.0));
        // Missing or non-numeric values leave the last value in place.
        e.apply(&json!({ "player": { "state": {} }, "temp": "hot" }), Instant::now());
        assert_eq!(e.value("t.health"), Some(0.75));
        assert_eq!(e.value("t.temp_f"), Some(212.0));
        let names: Vec<String> = e.values().into_iter().map(|(n, _)| n).collect();
        assert!(names.windows(2).all(|w| w[0] <= w[1]), "values are sorted");
    }

    #[test]
    fn non_finite_results_are_dropped() {
        let mut e = engine(json!([{ "name": "big", "path": "/x", "scale": 1e300 }]), json!([]));
        e.apply(&json!({ "x": 1e10 }), Instant::now());
        assert_eq!(e.value("t.big"), None);
        e.set_value("t.nan".into(), f64::NAN);
        assert_eq!(e.value("t.nan"), None);
        e.set_value("t.ok".into(), 2.0);
        assert_eq!(e.value("t.ok"), Some(2.0));
    }

    #[test]
    fn made_up_signal_names_are_capped_and_declared_ones_always_kept() {
        // A script, which may declare signals it sends by name (`rpm`).
        let mut e = engine_with(json!({ "type": "script", "command": ["x"],
            "signals": [{ "name": "rpm" }, { "name": "gear", "path": "/gear" }] }));
        for i in 0..MAX_SIGNALS_PER_ADAPTER {
            assert!(e.set_value(format!("t.s{i}"), 1.0), "{i}");
        }
        assert!(!e.set_value("t.one_more".into(), 1.0), "a new name past the limit");
        assert_eq!(e.value("t.one_more"), None);
        // Names it has, and the declared ones, still change.
        assert!(e.set_value("t.s0".into(), 2.0));
        assert_eq!(e.value("t.s0"), Some(2.0));
        assert!(e.set_value("t.rpm".into(), 5400.0));
        e.apply(&json!({ "gear": 3 }), Instant::now());
        assert_eq!(e.value("t.gear"), Some(3.0));
        assert_eq!(e.values().len(), MAX_SIGNALS_PER_ADAPTER + 2);
        // A fresh start makes room again.
        e.reset();
        assert!(e.set_value("t.one_more".into(), 1.0));
    }

    #[test]
    fn the_first_document_only_sets_the_baseline() {
        let mut e = engine(
            json!([]),
            json!([
                { "name": "kill", "path": "/kills", "on": "increase" },
                { "name": "planted", "path": "/bomb", "on": "match", "pattern": "^planted$" },
                { "name": "map", "path": "/map", "on": "change" },
                { "name": "low", "path": "/hp", "on": "below", "threshold": 30 }
            ]),
        );
        // Connecting mid-match: everything is already "on".
        let first = json!({ "kills": 7, "bomb": "planted", "map": "de_dust2", "hp": 10 });
        assert!(fired(&mut e, &[first.clone(), first]).is_empty());
    }

    #[test]
    fn increase_and_decrease_report_the_amount() {
        let mut e = engine(
            json!([]),
            json!([
                { "name": "kill", "path": "/kills", "on": "increase" },
                { "name": "hurt", "path": "/hp", "on": "decrease", "scale": 0.01 }
            ]),
        );
        let t = Instant::now();
        assert!(e.apply(&json!({ "kills": 0, "hp": 100 }), t).is_empty());
        let evs = e.apply(&json!({ "kills": 2, "hp": 70 }), t);
        assert_eq!(evs.len(), 2);
        assert_eq!(evs[0].name, "t.kill");
        assert_eq!(evs[0].value, Some(2.0));
        assert_eq!(evs[1].name, "t.hurt");
        assert!((evs[1].value.unwrap() - 0.3).abs() < 1e-6);
        // Going the other way fires nothing.
        assert!(e.apply(&json!({ "kills": 0, "hp": 100 }), t).is_empty());
        // Equal values fire nothing.
        assert!(e.apply(&json!({ "kills": 0, "hp": 100 }), t).is_empty());
    }

    #[test]
    fn above_and_below_fire_on_crossings_only() {
        let mut e = engine(
            json!([]),
            json!([
                { "name": "hot", "path": "/t", "on": "above", "threshold": 90 },
                { "name": "low", "path": "/hp", "on": "below", "threshold": 30 }
            ]),
        );
        let docs = [
            json!({ "t": 50, "hp": 100 }),
            json!({ "t": 90, "hp": 30 }),  // touching the threshold is not crossing it
            json!({ "t": 95, "hp": 25 }),  // crossed
            json!({ "t": 99, "hp": 10 }),  // still beyond: no repeat
            json!({ "t": 80, "hp": 100 }), // back
            json!({ "t": 91, "hp": 29 }),  // crossed again
        ];
        let out = run(&mut e, &docs);
        assert_eq!(out[1], Vec::<String>::new());
        assert_eq!(out[2], vec!["t.hot", "t.low"]);
        assert!(out[3].is_empty() && out[4].is_empty());
        assert_eq!(out[5], vec!["t.hot", "t.low"]);
        let mut e2 = engine(json!([]), json!([{ "name": "low", "path": "/hp", "on": "below", "threshold": 30, "scale": 0.01 }]));
        let t = Instant::now();
        e2.apply(&json!({ "hp": 50 }), t);
        let evs = e2.apply(&json!({ "hp": 20 }), t);
        assert!((evs[0].value.unwrap() - 0.2).abs() < 1e-6, "the event value is the new value, scaled");
    }

    #[test]
    fn change_fires_for_any_json_type() {
        let mut e = engine(json!([]), json!([{ "name": "c", "path": "/v", "on": "change" }]));
        let docs = [
            json!({ "v": "a" }),
            json!({ "v": "a" }),
            json!({ "v": "b" }),
            json!({ "v": 1 }),
            json!({ "v": 1.0 }), // the same number
            json!({ "v": [1, 2] }),
            json!({ "v": { "x": true } }),
            json!({ "v": null }),
            json!({}), // missing: unchanged
            json!({ "v": null }),
        ];
        let counts: Vec<usize> = run(&mut e, &docs).iter().map(Vec::len).collect();
        assert_eq!(counts, vec![0, 0, 1, 1, 0, 1, 1, 1, 0, 0]);
        let mut e = engine(json!([]), json!([{ "name": "c", "path": "/v", "on": "change", "scale": 2 }]));
        let t = Instant::now();
        e.apply(&json!({ "v": "menu" }), t);
        let ev = e.apply(&json!({ "v": "de_dust2" }), t).remove(0);
        assert_eq!(ev.text.as_deref(), Some("de_dust2"));
        assert_eq!(ev.value, None);
        let ev = e.apply(&json!({ "v": 4 }), t).remove(0);
        assert_eq!(ev.value, Some(8.0));
    }

    #[test]
    fn a_value_appearing_after_the_baseline_is_a_change() {
        let mut e = engine(json!([]), json!([{ "name": "c", "path": "/map", "on": "change" }]));
        assert_eq!(run(&mut e, &[json!({}), json!({ "map": "de_inferno" })]), vec![vec![], vec!["t.c".to_string()]]);
    }

    #[test]
    fn match_fires_when_a_string_starts_matching() {
        let mut e = engine(
            json!([]),
            json!([{ "name": "planted", "path": "/round/bomb", "on": "match", "pattern": "^planted$" }]),
        );
        let docs = [
            json!({ "round": { "phase": "live" } }),
            json!({ "round": { "phase": "live", "bomb": "planted" } }),
            json!({ "round": { "phase": "live", "bomb": "planted" } }),
            json!({ "round": { "phase": "over", "bomb": "exploded" } }),
            json!({ "round": { "phase": "freezetime" } }),
            json!({ "round": { "phase": "live", "bomb": "planted" } }),
        ];
        let out = run(&mut e, &docs);
        assert_eq!(out.iter().map(Vec::len).collect::<Vec<_>>(), vec![0, 1, 0, 0, 0, 1]);
        let mut e = engine(json!([]), json!([{ "name": "m", "path": "/s", "on": "match", "pattern": "^win" }]));
        let t = Instant::now();
        e.apply(&json!({ "s": "running" }), t);
        let ev = e.apply(&json!({ "s": "winner" }), t).remove(0);
        assert_eq!(ev.text.as_deref(), Some("winner"));
        assert_eq!(ev.value, None);
    }

    #[test]
    fn cooldowns_ignore_repeats() {
        let mut e = engine(
            json!([]),
            json!([{ "name": "hurt", "path": "/hp", "on": "decrease", "cooldown_ms": 250 }]),
        );
        let t0 = Instant::now();
        let at = |ms: u64| t0 + Duration::from_millis(ms);
        assert!(e.apply(&json!({ "hp": 100 }), at(0)).is_empty());
        assert_eq!(e.apply(&json!({ "hp": 90 }), at(10)).len(), 1);
        assert!(e.apply(&json!({ "hp": 80 }), at(100)).is_empty(), "within the cooldown");
        assert!(e.apply(&json!({ "hp": 70 }), at(259)).is_empty(), "still within the cooldown");
        let evs = e.apply(&json!({ "hp": 60 }), at(260));
        assert_eq!(evs.len(), 1);
        assert_eq!(evs[0].value, Some(10.0), "the baseline kept moving during the cooldown");
    }

    #[test]
    fn missing_values_leave_rules_unchanged() {
        let mut e = engine(json!([]), json!([{ "name": "kill", "path": "/kills", "on": "increase" }]));
        let docs = [json!({ "kills": 1 }), json!({ "other": 1 }), json!({ "kills": 2 }), json!({ "kills": "x" }), json!({ "kills": 3 })];
        assert_eq!(fired(&mut e, &docs), vec!["t.kill", "t.kill"]);
    }

    #[test]
    fn numeric_rules_need_two_numbers() {
        let mut e = engine(json!([]), json!([{ "name": "kill", "path": "/kills", "on": "increase" }]));
        // The baseline document has no number; the first number is a new baseline.
        assert!(fired(&mut e, &[json!({}), json!({ "kills": 5 })]).is_empty());
        assert_eq!(fired(&mut e, &[json!({ "kills": 6 })]), vec!["t.kill"]);
    }

    #[test]
    fn when_suspends_rules_and_rebaselines() {
        // Counter-Strike 2 while dead: `player` is the spectated teammate.
        let mut e = engine(
            json!([{ "name": "health", "path": "/player/state/health",
                     "when": { "path": "/player/steamid", "equals_path": "/provider/steamid" } }]),
            json!([{ "name": "kill", "path": "/player/match_stats/kills", "on": "increase",
                     "when": { "path": "/player/steamid", "equals_path": "/provider/steamid" } }]),
        );
        let me = |kills: u32, hp: u32| json!({ "provider": { "steamid": "1" },
            "player": { "steamid": "1", "state": { "health": hp }, "match_stats": { "kills": kills } } });
        let mate = |kills: u32, hp: u32| json!({ "provider": { "steamid": "1" },
            "player": { "steamid": "2", "state": { "health": hp }, "match_stats": { "kills": kills } } });
        let docs = [me(3, 100), me(4, 0), mate(9, 100), mate(10, 80), me(4, 100), me(5, 100)];
        let out = run(&mut e, &docs);
        assert_eq!(out[1], vec!["t.kill"]);
        assert!(out[2].is_empty() && out[3].is_empty(), "the teammate's kills are not ours");
        assert!(out[4].is_empty(), "coming back re-baselines instead of comparing 10 with 4");
        assert_eq!(out[5], vec!["t.kill"]);
        assert_eq!(e.value("t.health"), Some(100.0));
        e.apply(&mate(10, 5), Instant::now());
        assert_eq!(e.value("t.health"), Some(100.0), "the signal ignores the teammate");
    }

    #[test]
    fn key_changes_rebaseline() {
        // Respawning in a tank with fewer crew members is not a crew loss.
        let mut e = engine(
            json!([]),
            json!([{ "name": "crew_lost", "path": "/crew", "on": "decrease", "key": "/vehicle" }]),
        );
        let doc = |v: &str, crew: u32| json!({ "vehicle": v, "crew": crew });
        let out = run(&mut e, &[doc("tiger", 5), doc("tiger", 4), doc("pz2", 3), doc("pz2", 2), doc("pz2", 2)]);
        assert_eq!(out.iter().map(Vec::len).collect::<Vec<_>>(), vec![0, 1, 0, 1, 0]);
    }

    #[test]
    fn in_match_and_detail_follow_the_last_document() {
        let mut e = engine_with(json!({ "in_match": "/round/phase", "detail": "/map/name" }));
        assert!(e.has_in_match() && e.has_detail());
        assert_eq!(e.in_match(), None);
        e.apply(&json!({ "round": { "phase": "live" }, "map": { "name": "de_dust2" } }), Instant::now());
        assert_eq!(e.in_match(), Some(true));
        assert_eq!(e.detail(), Some("de_dust2"));
        e.apply(&json!({ "player": {} }), Instant::now());
        assert_eq!(e.in_match(), Some(false), "a missing value is not truthy");
        assert_eq!(e.detail(), None);
        let plain = engine(json!([]), json!([]));
        assert!(!plain.has_in_match() && !plain.has_detail());
    }

    #[test]
    fn reset_forgets_values_and_baselines() {
        let mut e = engine(
            json!([{ "name": "k", "path": "/kills" }]),
            json!([{ "name": "kill", "path": "/kills", "on": "increase" }]),
        );
        fired(&mut e, &[json!({ "kills": 1 }), json!({ "kills": 2 })]);
        assert_eq!(e.value("t.k"), Some(2.0));
        e.reset();
        assert!(e.values().is_empty());
        // After a reset the next document is a baseline again.
        assert!(fired(&mut e, &[json!({ "kills": 9 })]).is_empty());
        assert_eq!(fired(&mut e, &[json!({ "kills": 10 })]), vec!["t.kill"]);
    }

    #[test]
    fn descriptions_for_the_ui() {
        let e = engine(
            json!([{ "name": "health", "path": "/h", "description": "Health", "unit": "%", "range": [0, 100] }]),
            json!([
                { "name": "hurt", "path": "/a", "on": "decrease" },
                { "name": "hurt", "path": "/b", "on": "decrease", "description": "You took damage" },
                { "name": "kill", "path": "/k", "on": "increase", "description": "A kill" }
            ]),
        );
        let s = e.signal_descs();
        assert_eq!(s[0].name, "t.health");
        assert_eq!(s[0].unit, "%");
        assert_eq!(s[0].range, [0.0, 100.0]);
        let ev = e.event_descs();
        assert_eq!(ev.len(), 2);
        assert_eq!(ev[0].name, "t.hurt");
        assert_eq!(ev[0].description, "You took damage");
        assert_eq!(ev[1].description, "A kill");
    }

    #[test]
    fn an_event_says_what_it_means_for_the_lights_and_an_unknown_meaning_is_refused() {
        let e = engine(json!([]), json!([{ "name": "shields_back", "path": "/s", "on": "increase", "meaning": "good" }, { "name": "x", "path": "/x", "on": "increase" }]));
        let ev = e.event_descs();
        assert_eq!((ev[0].meaning.as_deref(), ev[1].meaning.as_deref()), (Some("good"), None));
        let bad = json!({ "id": "t", "type": "http_push", "events": [{ "name": "x", "path": "/x", "on": "increase", "meaning": "great" }] });
        let why = parse(&bad, None).unwrap_err();
        assert!(why.contains("unknown meaning `great`"), "{why}");
    }

    #[test]
    fn level_rules_publish_their_state_for_reactions_that_last() {
        let mut e = engine(
            json!([{ "name": "health", "path": "/h" }]),
            json!([
                { "name": "low_health", "path": "/h", "on": "below", "threshold": 25, "when": { "path": "/alive" } },
                { "name": "boss", "path": "/area", "on": "match", "pattern": "^Boss" },
                { "name": "kill", "path": "/k", "on": "increase" },
                { "name": "hurt", "path": "/a", "on": "below", "threshold": 1 },
                { "name": "hurt", "path": "/b", "on": "below", "threshold": 1 },
                { "name": "health", "path": "/h", "on": "above", "threshold": 90 }
            ]),
        );
        let states: Vec<(String, Option<String>)> = e.event_descs().into_iter().map(|d| (d.name, d.state)).collect();
        assert_eq!(states, vec![
            ("t.low_health".into(), Some("t.low_health".into())),
            ("t.boss".into(), Some("t.boss".into())),
            ("t.kill".into(), None),
            ("t.hurt".into(), None),
            // A declared signal of the same name is the signal's, not a state.
            ("t.health".into(), None),
        ], "a moment, two rules of one name and a signal's name have none");
        let at = |e: &RuleEngine| (e.value("t.low_health"), e.value("t.boss"));
        // The first document sets the state at once, though no event fires.
        assert!(e.apply(&json!({ "h": 10, "alive": true, "area": "Boss room" }), Instant::now()).is_empty());
        assert_eq!(at(&e), (Some(1.0), Some(1.0)));
        e.apply(&json!({ "h": 60, "alive": true, "area": "Town" }), Instant::now());
        assert_eq!(at(&e), (Some(0.0), Some(0.0)));
        let fired = e.apply(&json!({ "h": 20, "alive": true }), Instant::now());
        assert_eq!(fired.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["t.low_health"]);
        assert_eq!(at(&e), (Some(1.0), Some(0.0)), "a missing value leaves its state as it was");
        // Its `when` no longer holds: off.
        e.apply(&json!({ "h": 20, "alive": false }), Instant::now());
        assert_eq!(at(&e).0, Some(0.0));
        assert_eq!(e.value("t.kill"), None);
    }

    #[test]
    fn a_declared_signal_that_says_the_same_is_the_events_state() {
        let signals = json!([
            { "name": "low", "path": "/low", "description": "1 while low" },
            { "name": "speed", "path": "/speed" },
            { "name": "wet", "path": "/wet", "scale": 0.1 },
            { "name": "rain", "path": "/rain" },
            { "name": "dry", "path": "/dry" },
            { "name": "hot", "path": "/hot" }
        ]);
        let events = json!([
            { "name": "low", "path": "/low", "on": "above", "threshold": 0.5 },
            { "name": "speed", "path": "/speed", "on": "above", "threshold": 100 },
            { "name": "wet", "path": "/wet", "on": "above", "threshold": 0.5 },
            { "name": "rain", "path": "/raining", "on": "above", "threshold": 0.5 },
            { "name": "dry", "path": "/dry", "on": "below", "threshold": 0.5 },
            { "name": "hot", "path": "/hot", "on": "above", "threshold": 0.5, "when": { "path": "/alive" } }
        ]);
        let mut e = engine(signals.clone(), events.clone());
        let with_state: Vec<String> = e.event_descs().into_iter().filter_map(|d| d.state).collect();
        assert_eq!(with_state, ["t.low"], "another threshold, scale, value, side or a condition is another thing");
        // The signal stays as declared, and is on while the state lasts.
        for (low, want) in [(json!(true), 1.0), (json!(false), 0.0), (json!(0.5), 0.5), (json!(3), 3.0)] {
            e.apply(&json!({ "low": low, "speed": 120, "rain": 0.2, "raining": true }), Instant::now());
            assert_eq!(e.value("t.low"), Some(want));
        }
        assert_eq!((e.value("t.speed"), e.value("t.rain")), (Some(120.0), Some(0.2)));
        assert_eq!(e.signal_descs()[0].description, "1 while low");
        // Lines of a log are records: nothing in them lasts.
        let log = engine_with(json!({ "type": "file", "path": "/var/log/game.log", "signals": signals, "events": events }));
        assert!(log.event_descs().iter().all(|d| d.state.is_none()));
    }

    #[test]
    fn log_lines_are_records() {
        let mut e = engine_with(json!({ "type": "file", "path": "/var/log/game.log", "detail": "/StarSystem",
            "signals": [ { "name": "hull", "path": "/Health", "when": { "path": "/event", "equals": "HullDamage" } } ],
            "events": [
                { "name": "kill", "path": "/event", "on": "match", "pattern": "^(Bounty|FactionKillBond)$" },
                { "name": "hull_lost", "path": "/Health", "on": "decrease",
                  "when": { "path": "/event", "equals": "HullDamage" } },
                { "name": "jumped", "path": "/StarSystem", "on": "change" },
                { "name": "round", "path": "/n", "on": "increase", "key": "/round" },
                { "name": "error", "path": "/line", "on": "match", "pattern": "(?i)error", "cooldown_ms": 15 }
            ] }));
        let docs = [
            json!({ "event": "Location", "StarSystem": "Sol" }),
            // The very first matching line fires, and so does the same line again.
            json!({ "event": "Bounty" }),
            json!({ "event": "Bounty" }),
            json!({ "event": "HullDamage", "Health": 0.9 }),
            // Lines a `when` leaves out change nothing (no new baseline).
            json!({ "event": "Music", "Health": 0.1 }),
            json!({ "event": "HullDamage", "Health": 0.6 }),
            json!({ "event": "FSDJump", "StarSystem": "Achenar" }),
            // A key only counts in lines that have it.
            json!({ "round": 1, "n": 1 }),
            json!({ "n": 2 }),
            json!({ "round": 2, "n": 1 }),
            json!({ "line": "Error: one" }),
            json!({ "line": "error: two (within the cooldown)" }),
            json!({ "line": "error: three" }),
        ];
        let each = run(&mut e, &docs);
        let want: Vec<Vec<&str>> = vec![
            vec![],
            vec!["t.kill"],
            vec!["t.kill"],
            vec![],
            vec![],
            vec!["t.hull_lost"],
            vec!["t.jumped"],
            vec![],
            vec!["t.round"],
            vec![],
            vec!["t.error"],
            vec![],
            vec!["t.error"],
        ];
        assert_eq!(each, want);
        assert_eq!(e.value("t.hull"), Some(0.6));
        // The detail stays through lines without it.
        assert_eq!(e.detail(), Some("Achenar"));
        e.apply(&json!({ "event": "Music" }), Instant::now());
        assert_eq!(e.detail(), Some("Achenar"));
        // The same rules on state documents keep their edges and baselines.
        let mut states = engine(json!([]), json!([{ "name": "kill", "path": "/event", "on": "match", "pattern": "^Bounty$" }]));
        assert_eq!(fired(&mut states, &[json!({ "event": "Bounty" }), json!({ "event": "Bounty" })]), Vec::<String>::new());
    }
}
