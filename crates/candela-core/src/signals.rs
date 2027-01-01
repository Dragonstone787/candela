//! Live values ("signals") and one-shot events from sensors, games and the API.
//!
//! Every value has a lifetime: one not updated within it is stale and reads as
//! missing everywhere (bindings take their fallback, dashboards show no value,
//! `GET /api/signals` leaves it out), so a sensor that stops reporting doesn't
//! show its last value forever. Stale values are dropped as new ones come in.
//!
//! The bus also watches thresholds ([`ThresholdRule`]): as a value comes in, the
//! rules on its signal fire their events, which the render loop collects with
//! [`SignalBus::take_events`]. Nothing polls.
//!
//! It can note when values of some names are read ([`SignalBus::watch_reads`]), so a
//! source can read what is costly to read less often while nobody uses it.

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

mod thresholds;

use thresholds::Thresholds;
pub use thresholds::{MAX_THRESHOLDS, SideState, ThresholdRule, ThresholdStatus};

/// Lifetime of values set with [`SignalBus::set`] and [`SignalBus::extend`]: sensor
/// readings. The hardware monitor, devices' own sensors (an AIO's coolant) and LCD
/// screens' readings all come every second, so this allows for a few slow or
/// failed reads.
pub const SENSOR_TTL: Duration = Duration::from_secs(10);
/// The shortest lifetime of a game's or adapter's values (see [`game_ttl`]).
pub const GAME_TTL: Duration = Duration::from_secs(30);
/// Lifetime of values pushed with `POST /api/signals` that don't give a `ttl`.
pub const PUSH_TTL: Duration = Duration::from_secs(30);
/// Stale values are dropped at most this often, as values come in.
const SWEEP_EVERY: Duration = Duration::from_secs(1);
/// Most values the bus takes from sources that name their own: pushes (`POST
/// /api/signals`) and game integrations ([`SignalBus::extend_within`]) add new
/// names only while it holds fewer, sensors and the rest included.
pub const MAX_SIGNALS: usize = 4096;

/// Lifetime of the values of a game or adapter that polls every `interval`.
///
/// A running integration publishes all its values at every poll and takes them
/// off the bus when it stops, so this only matters when a source hangs: at least
/// [`GAME_TTL`], and three polls for a source that polls slower than that.
pub fn game_ttl(interval: Duration) -> Duration {
    GAME_TTL.max(interval.saturating_mul(3))
}

#[derive(Debug, Clone, Copy)]
struct Entry {
    value: f32,
    at: Instant,
    ttl: Duration,
    /// Pushed by a script (`POST /api/signals`): it keeps its own lifetime.
    pushed: bool,
}

impl Entry {
    fn fresh(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.at) <= self.ttl
    }
}

/// Named numeric values, such as `cpu.temp`, `gpu.power` or `wt.throttle`.
///
/// A clone is a snapshot, and cheap: it shares the values until one side changes
/// (the render loop takes one every frame). Only a change while a snapshot is held
/// copies them, so hold one no longer than needed.
#[derive(Debug, Default, Clone)]
pub struct SignalBus {
    values: Arc<HashMap<String, Entry>>,
    thresholds: Thresholds,
    /// When stale values were last dropped.
    swept: Option<Instant>,
    /// Notes reads of some names ([`SignalBus::watch_reads`]); clones share it.
    watch: Option<ReadMark>,
}

/// When values of the names a [`SignalBus`] watches were last read: by anyone, the
/// bus's snapshots (the render loop's) included. Clones share it.
#[derive(Clone, Debug)]
pub struct ReadMark(Arc<Watch>);

#[derive(Debug)]
struct Watch {
    names: fn(&str) -> bool,
    since: Instant,
    /// Milliseconds after `since` of the last read, plus 1; 0 = none yet.
    last: AtomicU64,
}

impl ReadMark {
    /// Watches the names `names` picks (none read yet).
    pub fn new(names: fn(&str) -> bool) -> Self {
        Self(Arc::new(Watch { names, since: Instant::now(), last: AtomicU64::new(0) }))
    }

    /// Whether it watches `name`.
    pub fn watches(&self, name: &str) -> bool {
        (self.0.names)(name)
    }

    /// Notes a read now: for what reads them past the bus (a page's list of sensors).
    pub fn touch(&self) {
        let ms = u64::try_from(self.0.since.elapsed().as_millis()).unwrap_or(u64::MAX - 1);
        self.0.last.store(ms + 1, Ordering::Relaxed);
    }

    /// Whether one of its names was read within `window`.
    pub fn read_within(&self, window: Duration) -> bool {
        match self.0.last.load(Ordering::Relaxed) {
            0 => false,
            last => {
                let at = self.0.since + Duration::from_millis(last - 1);
                at.elapsed() <= window
            }
        }
    }
}

impl SignalBus {
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets a sensor reading, fresh for [`SENSOR_TTL`]. Values that aren't finite
    /// numbers are ignored.
    pub fn set(&mut self, name: impl Into<String>, value: f32) {
        self.set_for(name, value, SENSOR_TTL);
    }

    /// Sets a sensor reading that was read at `at` and given again unchanged: it is
    /// as old as that (no newer than now), and stale [`SENSOR_TTL`] after it.
    pub fn set_since(&mut self, name: impl Into<String>, value: f32, at: Instant) {
        let now = Instant::now();
        self.put(name.into(), value, SENSOR_TTL, at.min(now));
        self.sweep(now);
    }

    /// Notes from now on when values of the names `names` picks are read, and returns
    /// the mark that tells. Replaces an earlier watch.
    pub fn watch_reads(&mut self, names: fn(&str) -> bool) -> ReadMark {
        let mark = ReadMark::new(names);
        self.watch = Some(mark.clone());
        mark
    }

    /// Notes the read of `name` if it is watched.
    fn noted(&self, name: &str) {
        if let Some(w) = &self.watch
            && w.watches(name)
        {
            w.touch();
        }
    }

    /// Sets a value that goes stale `ttl` after this unless it is set again.
    pub fn set_for(&mut self, name: impl Into<String>, value: f32, ttl: Duration) {
        let now = Instant::now();
        self.put(name.into(), value, ttl, now);
        self.sweep(now);
    }

    /// Sets sensor readings, like [`SignalBus::set`].
    pub fn extend<I: IntoIterator<Item = (String, f32)>>(&mut self, items: I) {
        self.extend_for(items, SENSOR_TTL);
    }

    /// Sets values that go stale `ttl` after this, like [`SignalBus::set_for`].
    pub fn extend_for<I: IntoIterator<Item = (String, f32)>>(&mut self, items: I, ttl: Duration) {
        let now = Instant::now();
        for (name, value) in items {
            self.put(name, value, ttl, now);
        }
        self.sweep(now);
    }

    /// Like [`SignalBus::extend_for`], but adds a new name only while the bus
    /// holds fewer than `max` values (stale ones don't count); the names it holds
    /// always take their new value. Returns how many new names were left out.
    pub fn extend_within<I: IntoIterator<Item = (String, f32)>>(
        &mut self,
        items: I,
        ttl: Duration,
        max: usize,
    ) -> usize {
        let now = Instant::now();
        let mut swept = false;
        let mut left_out = 0;
        for (name, value) in items {
            if self.values.len() >= max && !self.values.contains_key(&name) {
                if !swept {
                    swept = true;
                    self.drop_stale();
                }
                if self.values.len() >= max {
                    left_out += 1;
                    continue;
                }
            }
            self.put(name, value, ttl, now);
        }
        self.sweep(now);
        left_out
    }

    fn put(&mut self, name: String, value: f32, ttl: Duration, now: Instant) {
        self.put_as(name, value, ttl, now, false);
    }

    /// Sets values pushed by a script (`POST /api/signals`), like
    /// [`SignalBus::extend_for`]; [`SignalBus::get_current`] judges them by `ttl`.
    pub fn extend_pushed<I: IntoIterator<Item = (String, f32)>>(&mut self, items: I, ttl: Duration) {
        let now = Instant::now();
        for (name, value) in items {
            self.put_as(name, value, ttl, now, true);
        }
        self.sweep(now);
    }

    fn put_as(&mut self, name: String, value: f32, ttl: Duration, now: Instant, pushed: bool) {
        if !value.is_finite() {
            return;
        }
        if self.thresholds.watches(&name) {
            // After a gap (no value, or a stale one) its thresholds start afresh.
            let continues = self.values.get(&name).is_some_and(|e| e.fresh(now));
            self.thresholds.update(&name, value, continues);
        }
        Arc::make_mut(&mut self.values).insert(
            name,
            Entry {
                value,
                at: now,
                ttl,
                pushed,
            },
        );
    }

    /// The value, unless it is missing or stale.
    pub fn get(&self, name: &str) -> Option<f32> {
        self.noted(name);
        let now = Instant::now();
        self.values
            .get(name)
            .filter(|e| e.fresh(now))
            .map(|e| e.value)
    }

    /// The value only if it was updated within `max_age` (and isn't stale).
    pub fn get_fresh(&self, name: &str, max_age: Duration) -> Option<f32> {
        self.noted(name);
        let now = Instant::now();
        self.values
            .get(name)
            .filter(|e| e.fresh(now) && now.saturating_duration_since(e.at) <= max_age)
            .map(|e| e.value)
    }

    /// Like [`SignalBus::get_fresh`], but a value a script pushed counts for its own
    /// lifetime: a room sensor that reports once a minute isn't lost in between.
    pub fn get_current(&self, name: &str, max_age: Duration) -> Option<f32> {
        self.noted(name);
        let now = Instant::now();
        self.values
            .get(name)
            .filter(|e| e.fresh(now) && (e.pushed || now.saturating_duration_since(e.at) <= max_age))
            .map(|e| e.value)
    }

    /// Removes every signal whose name starts with `prefix` (e.g. when a game exits).
    pub fn remove_prefix(&mut self, prefix: &str) {
        self.drop_where(|name, _| name.starts_with(prefix));
    }

    /// Drops values not updated within `max_age`, whatever their lifetime.
    pub fn expire(&mut self, max_age: Duration) {
        let now = Instant::now();
        self.drop_where(|_, e| now.saturating_duration_since(e.at) > max_age);
    }

    /// Drops the stale values. Reads already treat them as missing; this frees
    /// their room (pushes may not grow the bus past a limit). It runs by itself as
    /// values come in, at most once a second.
    pub fn drop_stale(&mut self) {
        let now = Instant::now();
        self.drop_where(|_, e| !e.fresh(now));
        self.swept = Some(now);
    }

    fn sweep(&mut self, now: Instant) {
        if self
            .swept
            .is_none_or(|t| now.saturating_duration_since(t) >= SWEEP_EVERY)
        {
            self.drop_where(|_, e| !e.fresh(now));
            self.swept = Some(now);
        }
    }

    /// Drops the values `gone` picks; thresholds on them start afresh.
    fn drop_where(&mut self, gone: impl Fn(&str, &Entry) -> bool) {
        if !self.values.iter().any(|(name, e)| gone(name, e)) {
            return;
        }
        let thresholds = &mut self.thresholds;
        Arc::make_mut(&mut self.values).retain(|name, e| {
            let drop = gone(name, e);
            if drop {
                thresholds.reset(name);
            }
            !drop
        });
    }

    /// Sorted copy of the current values; stale ones are left out. A read of every
    /// watched name it holds.
    pub fn snapshot(&self) -> BTreeMap<String, f32> {
        if let Some(w) = &self.watch
            && self.values.keys().any(|name| w.watches(name))
        {
            w.touch();
        }
        let now = Instant::now();
        self.values
            .iter()
            .filter(|(_, e)| e.fresh(now))
            .map(|(k, e)| (k.clone(), e.value))
            .collect()
    }

    /// How many values the bus holds, stale ones not dropped yet included.
    pub fn len(&self) -> usize {
        self.values.len()
    }

    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    /// Replaces the threshold rules. A rule that didn't change keeps its state (an
    /// edit of another rule doesn't fire it again); a new one starts from its
    /// signal's current value, without firing.
    pub fn set_thresholds(&mut self, rules: Vec<ThresholdRule>) {
        let now = Instant::now();
        let values = &self.values;
        let current = |name: &str| values.get(name).filter(|e| e.fresh(now)).map(|e| e.value);
        self.thresholds.set_rules(rules, current);
    }

    /// The threshold rules, as set.
    pub fn thresholds(&self) -> &[ThresholdRule] {
        self.thresholds.rules()
    }

    /// Each threshold rule's state, in rule order.
    pub fn threshold_status(&self) -> Vec<ThresholdStatus> {
        self.thresholds.status(|name| self.get(name))
    }

    /// Whether the state named `name` lasts, for a reaction that holds for it
    /// ([`crate::reactions::ReactionRule::hold`]): for the event of an enabled
    /// threshold rule, whether its reading is past the rule's value (a side that
    /// fired, or would have, and hasn't come back by the hysteresis yet), with a
    /// fresh value; for anything else, whether the signal of that name is on
    /// (above 0.5, not stale).
    pub fn holds(&self, name: &str) -> bool {
        match self.thresholds.state_of(name, |signal| self.get(signal)) {
            Some(on) => on,
            None => self.get(name).is_some_and(|v| v > 0.5),
        }
    }

    /// The events thresholds fired since the last call, oldest first.
    pub fn take_events(&mut self) -> Vec<Event> {
        self.thresholds.take_fired()
    }

    /// Whether thresholds fired events that [`SignalBus::take_events`] hasn't taken
    /// yet (the resting render loop looks, so they show at once).
    pub fn has_events(&self) -> bool {
        self.thresholds.has_fired()
    }
}

/// Longest event name, in characters.
pub const MAX_EVENT_NAME: usize = 128;
/// Longest event text, in characters (see [`Event::limited`]).
pub const MAX_EVENT_TEXT: usize = 256;

/// A one-shot occurrence such as `wt.kill` or `wt.hit_taken`, which can trigger reactions.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Event {
    pub name: String,
    /// Optional magnitude (damage amount, new value, ...).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<f32>,
    /// Optional detail for display (the HUD message, ...).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

impl Event {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            value: None,
            text: None,
        }
    }

    pub fn with_value(mut self, value: f32) -> Self {
        self.value = Some(value);
        self
    }

    pub fn with_text(mut self, text: impl Into<String>) -> Self {
        self.text = Some(text.into());
        self
    }

    /// The event within the limits that apply where events come in: the name cut
    /// to [`MAX_EVENT_NAME`] characters, the text to [`MAX_EVENT_TEXT`] (ending in
    /// "…" when cut), and a value that isn't a finite number dropped. The event
    /// log, the game log and every live page show the text, so a flood of long
    /// texts must not grow them without end.
    pub fn limited(mut self) -> Self {
        cut(&mut self.name, MAX_EVENT_NAME, "");
        if let Some(text) = &mut self.text {
            cut(text, MAX_EVENT_TEXT, "…");
        }
        self.value = self.value.filter(|v| v.is_finite());
        self
    }
}

/// Cuts `s` to `max` characters when it is longer, the last of them `tail`.
fn cut(s: &mut String, max: usize, tail: &str) {
    if s.char_indices().nth(max).is_none() {
        return;
    }
    let keep = max.saturating_sub(tail.chars().count());
    let at = s.char_indices().nth(keep).map_or(s.len(), |(i, _)| i);
    s.truncate(at);
    s.push_str(tail);
}

/// Matches an event name against a pattern: an exact name, `"*"`, or a prefix
/// ending in `".*"` (`"wt.*"` matches `"wt.kill"` but not `"wtf"`).
pub fn event_matches(pattern: &str, name: &str) -> bool {
    if pattern == "*" || pattern == name {
        return true;
    }
    match pattern.strip_suffix('*') {
        Some(prefix) if prefix.ends_with('.') => name.starts_with(prefix),
        _ => false,
    }
}

#[cfg(test)]
impl SignalBus {
    /// Sets `name` as if it had been set `age` ago, with lifetime `ttl`.
    pub(crate) fn set_aged(&mut self, name: &str, value: f32, ttl: Duration, age: Duration) {
        let at = Instant::now()
            .checked_sub(age)
            .expect("the clock goes back that far");
        Arc::make_mut(&mut self.values).insert(name.into(), Entry { value, at, ttl, pushed: false });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set_aged(bus: &mut SignalBus, name: &str, value: f32, ttl: Duration, age: Duration) {
        bus.set_aged(name, value, ttl, age);
    }

    #[test]
    fn a_pushed_value_counts_for_its_own_lifetime() {
        let mut bus = SignalBus::default();
        bus.extend_pushed([("room.temp".to_string(), 21.0)], Duration::from_secs(120));
        bus.set("cpu.temp", 50.0);
        // As if both were older than a curve takes.
        assert_eq!(bus.get_current("room.temp", Duration::ZERO), Some(21.0));
        assert_eq!(bus.get_fresh("room.temp", Duration::ZERO), None, "get_fresh stays as it was");
        assert_eq!(bus.get_current("cpu.temp", Duration::ZERO), None, "a reading keeps the short limit");
        // Past its own lifetime it is gone too.
        Arc::make_mut(&mut bus.values).get_mut("room.temp").unwrap().at -= Duration::from_secs(121);
        assert_eq!(bus.get_current("room.temp", Duration::from_secs(3600)), None);
    }

    #[test]
    fn matching() {
        assert!(event_matches("wt.kill", "wt.kill"));
        assert!(event_matches("wt.*", "wt.kill"));
        assert!(event_matches("*", "anything"));
        assert!(!event_matches("wt.*", "wtf"));
        assert!(!event_matches("wt.kill", "wt.killstreak"));
    }

    #[test]
    fn bus_basics() {
        let mut bus = SignalBus::new();
        bus.set("a.x", 1.0);
        bus.set("a.y", 2.0);
        bus.set("b", f32::NAN);
        assert_eq!(bus.get("a.x"), Some(1.0));
        assert_eq!(bus.get("b"), None);
        bus.remove_prefix("a.");
        assert!(bus.is_empty());
    }

    #[test]
    fn a_clone_is_a_snapshot_that_shares_the_values() {
        let mut bus = SignalBus::new();
        bus.set("cpu.temp", 50.0);
        let snapshot = bus.clone();
        assert!(Arc::ptr_eq(&bus.values, &snapshot.values), "nothing is copied");
        // Neither side sees what the other changes.
        bus.set("cpu.temp", 60.0);
        bus.set("gpu.temp", 70.0);
        assert_eq!((snapshot.get("cpu.temp"), snapshot.get("gpu.temp")), (Some(50.0), None));
        assert_eq!((bus.get("cpu.temp"), bus.get("gpu.temp")), (Some(60.0), Some(70.0)));
        // With no snapshot about, a change stays in place.
        drop(snapshot);
        let before = Arc::as_ptr(&bus.values);
        bus.set("cpu.temp", 61.0);
        bus.drop_stale();
        assert_eq!(Arc::as_ptr(&bus.values), before);
    }

    #[test]
    fn stale_values_read_as_missing() {
        let mut bus = SignalBus::new();
        bus.set("cpu.temp", 50.0);
        set_aged(
            &mut bus,
            "gpu.temp",
            70.0,
            SENSOR_TTL,
            Duration::from_secs(11),
        );
        set_aged(
            &mut bus,
            "wt.speed",
            300.0,
            GAME_TTL,
            Duration::from_secs(11),
        );
        assert_eq!(bus.get("cpu.temp"), Some(50.0));
        assert_eq!(
            bus.get("gpu.temp"),
            None,
            "a sensor is stale 10 s after its last reading"
        );
        assert_eq!(bus.get("wt.speed"), Some(300.0), "a game value lasts 30 s");
        assert_eq!(bus.get_fresh("wt.speed", Duration::from_secs(5)), None);
        assert_eq!(
            bus.get_fresh("cpu.temp", Duration::from_secs(5)),
            Some(50.0)
        );
        let snap = bus.snapshot();
        assert_eq!(snap.keys().collect::<Vec<_>>(), ["cpu.temp", "wt.speed"]);
        assert_eq!(bus.len(), 3, "held until dropped");
        bus.drop_stale();
        assert_eq!(bus.len(), 2);
        // Set again, it is fresh again.
        bus.set("gpu.temp", 71.0);
        assert_eq!(bus.get("gpu.temp"), Some(71.0));
    }

    #[test]
    fn stale_values_are_dropped_as_values_come_in() {
        let mut bus = SignalBus::new();
        set_aged(&mut bus, "old", 1.0, SENSOR_TTL, Duration::from_secs(60));
        bus.set("new", 1.0);
        assert_eq!(bus.len(), 1, "the first write sweeps");
        set_aged(&mut bus, "old", 1.0, SENSOR_TTL, Duration::from_secs(60));
        bus.set("new", 2.0);
        assert_eq!(bus.len(), 2, "but not more than once a second");
        bus.swept = Instant::now().checked_sub(SWEEP_EVERY);
        bus.extend([("new".to_string(), 3.0)]);
        assert_eq!(bus.len(), 1);
    }

    #[test]
    fn sources_that_name_their_own_values_stop_at_the_limit() {
        let mut bus = SignalBus::new();
        bus.set("cpu.temp", 50.0);
        let items = |from: usize, to: usize| (from..to).map(|i| (format!("game.s{i}"), 1.0));
        assert_eq!(bus.extend_within(items(0, 3), GAME_TTL, 4), 0);
        assert_eq!(bus.len(), 4);
        // Full: known names still change, new ones stay out.
        assert_eq!(bus.extend_within([("game.s0".into(), 2.0), ("game.s9".into(), 1.0)], GAME_TTL, 4), 1);
        assert_eq!(bus.get("game.s0"), Some(2.0));
        assert_eq!(bus.get("game.s9"), None);
        // Stale values make room.
        set_aged(&mut bus, "cpu.temp", 50.0, SENSOR_TTL, Duration::from_secs(60));
        assert_eq!(bus.extend_within(items(9, 11), GAME_TTL, 4), 1);
        assert_eq!(bus.get("game.s9"), Some(1.0));
        assert_eq!(bus.get("cpu.temp"), None);
        assert_eq!(bus.len(), 4);
    }

    #[test]
    fn values_live_as_long_as_they_ask() {
        let mut bus = SignalBus::new();
        bus.set_for("pushed", 1.0, Duration::from_millis(1));
        bus.extend_for([("game.x".to_string(), 2.0)], GAME_TTL);
        std::thread::sleep(Duration::from_millis(5));
        assert_eq!(bus.get("pushed"), None);
        assert_eq!(bus.get("game.x"), Some(2.0));
        bus.expire(Duration::from_millis(1));
        assert!(bus.is_empty(), "expire goes by age alone");
    }

    #[test]
    fn game_values_last_at_least_three_polls() {
        assert_eq!(game_ttl(Duration::from_millis(100)), GAME_TTL);
        assert_eq!(game_ttl(Duration::from_secs(20)), Duration::from_secs(60));
    }

    #[test]
    fn events_are_cut_to_the_limits() {
        let ev = Event::new("x".repeat(300))
            .with_text("é".repeat(1000))
            .with_value(f32::INFINITY)
            .limited();
        assert_eq!(ev.name.chars().count(), MAX_EVENT_NAME);
        let text = ev.text.unwrap();
        assert_eq!(text.chars().count(), MAX_EVENT_TEXT);
        assert!(text.ends_with("é…"), "cut on a character boundary, marked");
        assert_eq!(ev.value, None);

        let short = Event::new("wt.kill").with_text("Tiger II").with_value(1.0);
        assert_eq!(
            short.clone().limited(),
            short,
            "events within the limits stay as they are"
        );
        let exact = Event::new("n").with_text("t".repeat(MAX_EVENT_TEXT));
        assert_eq!(exact.clone().limited(), exact);
    }

    #[test]
    fn reads_of_watched_names_are_noted_by_every_clone() {
        let mut bus = SignalBus::new();
        let mark = bus.watch_reads(|name| name.starts_with("gpu.fan"));
        bus.set("gpu.fan", 40.0);
        bus.set("cpu.temp", 50.0);
        assert!(!mark.read_within(Duration::from_secs(60)), "setting is no read");
        assert_eq!(bus.get("cpu.temp"), Some(50.0));
        assert!(!mark.read_within(Duration::from_secs(60)), "another name");
        let frame = bus.clone();
        assert_eq!(frame.get_fresh("gpu.fan", Duration::from_secs(3)), Some(40.0));
        assert!(mark.read_within(Duration::from_secs(1)));
        let other = SignalBus::new().watch_reads(|name| name == "gpu.fan");
        let mut b2 = SignalBus::new();
        b2.watch = Some(other.clone());
        b2.set("gpu.fan", 1.0);
        assert!(!other.read_within(Duration::from_secs(60)));
        let _ = b2.snapshot();
        assert!(other.read_within(Duration::from_secs(1)), "a snapshot reads all");
        // A read long ago is no read within a short window.
        mark.0.last.store(1, Ordering::Relaxed);
        std::thread::sleep(Duration::from_millis(30));
        assert!(!mark.read_within(Duration::from_millis(10)));
    }

    #[test]
    fn a_value_given_again_is_as_old_as_its_read() {
        let mut bus = SignalBus::new();
        let read = Instant::now().checked_sub(Duration::from_secs(4)).expect("clock");
        bus.set_since("gpu.fan", 40.0, read);
        assert_eq!(bus.get("gpu.fan"), Some(40.0), "fresh for the sensor lifetime");
        assert_eq!(bus.get_fresh("gpu.fan", Duration::from_secs(3)), None, "not newer than it is");
        assert_eq!(bus.get_fresh("gpu.fan", Duration::from_secs(5)), Some(40.0));
        let long_ago = Instant::now().checked_sub(SENSOR_TTL + Duration::from_secs(1)).expect("clock");
        bus.set_since("gpu.fan", 40.0, long_ago);
        assert_eq!(bus.get("gpu.fan"), None, "stale as its read is");
        // A time to come counts as now.
        bus.set_since("gpu.fan", 41.0, Instant::now() + Duration::from_secs(60));
        assert_eq!(bus.get_fresh("gpu.fan", Duration::from_millis(500)), Some(41.0));
    }
}
