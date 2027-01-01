//! The alerts' logic, on a clock and readings the caller passes: when an alert
//! starts and ends, and the countdown before it shuts down or suspends the PC.
//!
//! - A condition must hold for the rule's `for_s` before the alert starts. A value
//!   that is missing (no fresh reading, or one the plausibility check refuses)
//!   doesn't count as holding: the wait starts again.
//! - An alert on a value ends once the value is back past the limit by the
//!   hysteresis (below `limit - hysteresis` for "above"). While the value is
//!   missing it stays on: a sensor that stops answering while too hot isn't good
//!   news.
//! - An alert on fans and pumps that is on says so again ([`Event::Started`]) when
//!   another one has been in the same trouble for its `for_s`: a pump that fails
//!   after a fan is news. One that was fine for less than [`FORGET`] isn't.
//! - One countdown at a time, for the first alert on (in the rules' order) that
//!   shuts down or suspends the PC, and only once the service has run
//!   [`POWER_GRACE`]. The alert must still be on when it runs out; if it ends, or
//!   its rule changes, the countdown stops. Cancelled, carried out or stopped, the
//!   action isn't taken again until the alert ends and starts anew.
//! - "A part gets critically hot" never shuts down or suspends for the processor
//!   alone: a processor holds itself at its limit under full load, and protects
//!   itself beyond. Its countdown runs while the graphics card or the coolant is
//!   too hot, starting when one of them joins, and stops when only the processor
//!   is left ([`Event::Stopped`] `cpu`).
//! - After the PC woke up ([`Engine::woke`]) a countdown that was running stops,
//!   and none starts for an alert that was on before until it has been judged
//!   afresh: on a fresh value for alerts on a value (the readings from before the
//!   sleep are too old, and the time asleep must not count as the countdown), a
//!   moment later for the others ([`WAKE_SETTLE`], [`LOST_GRACE`] for a lost
//!   sensor and for fans Candela can't control). The countdown then starts from its
//!   full time. A condition that waited for its `for_s` waits it anew: the time
//!   asleep isn't time it held.

use super::{AlertRule, Condition, PowerAction};
use crate::fans::Part;
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// "A sensor is lost" counts only once the service has run this long: sensor
/// sources take a while to start (LibreHardwareMonitor, PawnIO).
pub const LOST_GRACE: Duration = Duration::from_secs(60);
/// No shutdown or suspend countdown starts before the service has run this long,
/// so a rule that trips at every start can't keep the PC from staying up.
pub const POWER_GRACE: Duration = Duration::from_secs(120);

/// After a wake, alerts on stalled fans and on the too-hot override count for a
/// countdown again once fan control has had this long to see the fans turn and
/// the temperatures come back.
pub const WAKE_SETTLE: Duration = Duration::from_secs(15);

/// A fan or pump an alert named that gets into trouble again this soon is the same
/// trouble going on (as the tray app's notifications take an alert: `AGAIN_S`).
const FORGET: Duration = Duration::from_secs(120);

/// What one round sees.
pub struct World<'a> {
    pub now: Instant,
    /// How long the service has run.
    pub uptime: Duration,
    /// A signal's fresh value, unchecked.
    pub value: &'a dyn Fn(&str) -> Option<f64>,
    /// Whether a signal is a temperature, so its values are checked for
    /// plausibility as the fan curves' are (`fans/input.rs`).
    pub temperature: &'a dyn Fn(&str) -> bool,
    /// The fan and pump channels stalled now: device id, channel id, name.
    pub stalled: &'a [(String, String, String)],
    /// Those clearly slower than measured, the same.
    pub slower: &'a [(String, String, String)],
    /// The fan and pump channels Candela can't control now though it should.
    pub faults: &'a [Fault],
    /// What is too hot, and how hot it got, while the too-hot override is on.
    pub critical: &'a [(Part, f64)],
    /// The devices that warn of danger now.
    pub dangers: &'a [Danger],
    /// Whether a signal's device is handed back (`crate::handback`), or was taken
    /// back a moment ago: its sensors aren't lost, just not Candela's meanwhile.
    pub quiet: &'a dyn Fn(&str) -> bool,
}

/// A fan or pump channel whose speed Candela can't set (`fans::ChannelStatus::fault`).
#[derive(Clone, Debug, PartialEq)]
pub struct Fault {
    /// The device's and the channel's ids.
    pub device: String,
    pub channel: String,
    /// Their names.
    pub name: String,
    pub device_name: String,
    pub why: String,
}

/// A device whose warning tells of danger (`candela_core::Weight`).
#[derive(Clone, Debug, PartialEq)]
pub struct Danger {
    pub device: String,
    pub device_name: String,
    /// The driver's sentence.
    pub text: String,
}

/// What an alert saw when it started, for its message.
#[derive(Clone, Debug, PartialEq)]
pub enum Seen {
    /// The value (above, below).
    Value(f64),
    /// No value (lost).
    Missing,
    /// The channels that stalled or are slower than measured, by name.
    Channels(Vec<String>),
    /// The channels Candela can't control.
    Faults(Vec<Fault>),
    /// What was too hot for the override, and how hot it got.
    TooHot(Vec<(Part, f64)>),
    /// The devices that warn of danger.
    Dangers(Vec<Danger>),
}

impl Seen {
    /// The fans and pumps in it, each by a key of its own.
    fn channels(&self) -> Vec<String> {
        match self {
            Seen::Channels(names) => names.clone(),
            Seen::Faults(faults) => faults.iter().map(|f| format!("{}/{}", f.device, f.channel)).collect(),
            Seen::Dangers(dangers) => dangers.iter().map(|d| d.device.clone()).collect(),
            _ => Vec::new(),
        }
    }
}

/// What happened in a round, for the log and the actions.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// It started, or another fan or pump joined those an alert that is on named.
    Started { rule: AlertRule, seen: Seen },
    /// It ended: `changed` when its rule was changed, turned off or removed.
    Ended { rule: AlertRule, last: Option<f64>, changed: bool },
    Countdown { rule: AlertRule, seconds: f64 },
    /// The countdown stopped because the alert ended or its rule changed, or
    /// (`woke`) because the PC woke up: it starts again if the alert is still on;
    /// or (`cpu`) because only the processor is still too hot: it starts again if
    /// the graphics card or the coolant is again.
    Stopped { rule: AlertRule, woke: bool, cpu: bool },
    /// The countdown ran out: carry the action out now.
    Power { rule: AlertRule, action: PowerAction },
}

/// One rule's state.
#[derive(Clone, Debug)]
struct Track {
    /// The rule as it was when the track began; a changed rule starts afresh.
    rule: AlertRule,
    /// Since when the condition holds, while waiting for `for_s`.
    pending: Option<Instant>,
    /// Since when the alert is on.
    active: Option<Instant>,
    /// What it saw when it started, and the latest value while on.
    seen: Option<Seen>,
    last: Option<f64>,
    /// No shutdown or suspend for this time on: done, cancelled or stopped.
    power_done: bool,
    /// The PC woke up while the alert was on and it hasn't been judged afresh
    /// since: no countdown for it yet.
    stale: bool,
    /// The fans and pumps in trouble now or a moment ago, for an alert on them.
    channels: HashMap<String, Trouble>,
    /// When the last one joined those it had named, while on.
    joined: Option<Instant>,
}

/// A fan or pump of an alert that watches several.
#[derive(Clone, Copy, Debug)]
struct Trouble {
    /// Since when it is in trouble without a break (None: fine now).
    since: Option<Instant>,
    /// When it was last seen in trouble.
    last: Instant,
    /// The alert has named it.
    told: bool,
}

impl Track {
    /// Follows the fans and pumps in `seen`. True when one the alert hasn't named
    /// has been in trouble for `hold`.
    fn follow(&mut self, seen: &Seen, now: Instant, hold: Duration) -> bool {
        let keys = seen.channels();
        for (_, c) in self.channels.iter_mut().filter(|(key, _)| !keys.contains(key)) {
            c.since = None;
        }
        for key in keys {
            let c = self.channels.entry(key).or_insert(Trouble {
                since: None,
                last: now,
                told: false,
            });
            c.since.get_or_insert(now);
            c.last = now;
        }
        self.channels.retain(|_, c| now.saturating_duration_since(c.last) <= FORGET);
        let held = |c: &Trouble| c.since.is_some_and(|t| now.saturating_duration_since(t) >= hold);
        self.channels.values().any(|c| !c.told && held(c))
    }

    /// Whether its alert may shut down or suspend the PC for what it sees now: one
    /// on a critical temperature not for the processor alone.
    fn may_act(&self) -> bool {
        match &self.seen {
            Some(Seen::TooHot(parts)) if self.rule.when == Condition::Critical => parts.iter().any(|(p, _)| *p != Part::Cpu),
            _ => true,
        }
    }

    /// The alert names every fan and pump in trouble now.
    fn tell(&mut self) {
        for c in self.channels.values_mut().filter(|c| c.since.is_some()) {
            c.told = true;
        }
    }
}

/// A shutdown or suspend counting down.
#[derive(Clone, Debug, PartialEq)]
pub struct Countdown {
    pub rule: AlertRule,
    pub action: PowerAction,
    pub started: Instant,
    pub deadline: Instant,
}

/// An alert on now, as views show it.
#[derive(Clone, Debug, PartialEq)]
pub struct Active {
    pub rule: AlertRule,
    pub since: Instant,
    /// When the last fan or pump joined those it had named.
    pub joined: Option<Instant>,
    pub seen: Option<Seen>,
    /// The latest value, for alerts on a value.
    pub last: Option<f64>,
}

/// The alerts' state from one round to the next.
#[derive(Debug, Default)]
pub struct Engine {
    /// Temperatures, checked as the fan curves check theirs.
    filter: crate::fans::Inputs,
    tracks: HashMap<String, Track>,
    countdown: Option<Countdown>,
    /// The PC woke up since the last round.
    woke: bool,
    /// The first round after the last wake.
    woke_at: Option<Instant>,
}

/// A condition now: whether it holds (None: can't tell, a value is missing),
/// whether it is over (an alert on it ends), and what was seen.
struct Now {
    holds: Option<bool>,
    over: bool,
    seen: Seen,
    value: Option<f64>,
}

impl Engine {
    /// One round: every enabled rule of `rules` judged on `w`.
    pub fn step(&mut self, rules: &[AlertRule], w: &World) -> Vec<Event> {
        let mut events = Vec::new();
        if std::mem::take(&mut self.woke) {
            self.woke_at = Some(w.now);
            for t in self.tracks.values_mut() {
                t.stale = t.active.is_some();
                t.pending = None;
                t.channels.values_mut().for_each(|c| c.since = None);
            }
            if let Some(c) = self.countdown.take() {
                events.push(Event::Stopped { rule: c.rule, woke: true, cpu: false });
            }
        }
        let since_wake = self
            .woke_at
            .map(|t| w.now.saturating_duration_since(t));
        // Rules removed, turned off or changed: their alerts end.
        self.tracks.retain(|id, t| {
            let keep = rules
                .iter()
                .any(|r| r.id == *id && r.enabled && *r == t.rule);
            if !keep && t.active.is_some() {
                events.push(Event::Ended {
                    rule: t.rule.clone(),
                    last: t.last,
                    changed: true,
                });
            }
            keep
        });
        let mut checked: HashMap<String, Option<f64>> = HashMap::new();
        for r in rules.iter().filter(|r| r.enabled && r.check().is_ok()) {
            let now = self.judge(r, w, &mut checked);
            let t = self.tracks.entry(r.id.clone()).or_insert_with(|| Track {
                rule: r.clone(),
                pending: None,
                active: None,
                seen: None,
                last: None,
                power_done: false,
                stale: false,
                channels: HashMap::new(),
                joined: None,
            });
            if now.value.is_some() {
                t.last = now.value;
            }
            if t.stale {
                // Judged afresh since the wake: a fresh value, or time enough for
                // the fans and the sensors to be back.
                let settled = |d: Duration| since_wake.is_none_or(|s| s >= d);
                t.stale = match r.when {
                    Condition::Above | Condition::Below => now.value.is_none(),
                    Condition::Lost => now.value.is_none() && !settled(LOST_GRACE),
                    // A controller may take that long to be back too.
                    Condition::NoControl | Condition::Slower => !settled(LOST_GRACE),
                    Condition::Stalled | Condition::Critical | Condition::Danger => !settled(WAKE_SETTLE),
                };
            }
            let another = t.follow(&now.seen, w.now, secs(r.for_s));
            match (t.active, now.holds) {
                (None, Some(true)) => {
                    let since = *t.pending.get_or_insert(w.now);
                    if w.now.saturating_duration_since(since) >= secs(r.for_s) {
                        t.pending = None;
                        t.active = Some(w.now);
                        t.power_done = false;
                        t.seen = Some(now.seen.clone());
                        t.joined = None;
                        t.tell();
                        events.push(Event::Started {
                            rule: r.clone(),
                            seen: now.seen,
                        });
                    }
                }
                (None, _) => t.pending = None,
                (Some(_), _) if now.over => {
                    t.active = None;
                    t.stale = false;
                    t.seen = None;
                    events.push(Event::Ended {
                        rule: r.clone(),
                        last: t.last,
                        changed: false,
                    });
                }
                // Still on (also while its value is missing); what it sees now.
                (Some(_), _) => {
                    if matches!(now.seen, Seen::Channels(_) | Seen::Faults(_) | Seen::TooHot(_) | Seen::Dangers(_))
                        && now.holds == Some(true)
                    {
                        t.seen = Some(now.seen.clone());
                    }
                    if another {
                        t.joined = Some(w.now);
                        t.tell();
                        events.push(Event::Started {
                            rule: r.clone(),
                            seen: now.seen,
                        });
                    }
                }
            }
        }
        self.filter.retain(&|name| checked.contains_key(name));
        self.count_down(rules, w, &mut events);
        events
    }

    /// The condition of rule `r` now.
    fn judge(&mut self, r: &AlertRule, w: &World, checked: &mut HashMap<String, Option<f64>>) -> Now {
        let mut value = |s: &str| {
            let filter = &mut self.filter;
            *checked
                .entry(s.to_string())
                .or_insert_with(|| filter.take(s, (w.value)(s), (w.temperature)(s), w.now))
        };
        match r.when {
            Condition::Above | Condition::Below => {
                let v = value(&r.signal);
                let (holds, over) = match (v, r.when) {
                    (Some(v), Condition::Above) => (Some(v > r.limit), v <= r.limit - r.hysteresis),
                    (Some(v), _) => (Some(v < r.limit), v >= r.limit + r.hysteresis),
                    (None, _) => (None, false),
                };
                Now {
                    holds,
                    over,
                    seen: v.map_or(Seen::Missing, Seen::Value),
                    value: v,
                }
            }
            Condition::Lost => {
                let v = value(&r.signal);
                // Handed back: not lost (one that was ends, saying why).
                let quiet = v.is_none() && (w.quiet)(&r.signal);
                Now {
                    // Right after the start every sensor is "lost" for a moment.
                    holds: if quiet {
                        Some(false)
                    } else {
                        (w.uptime >= LOST_GRACE || v.is_some()).then_some(v.is_none())
                    },
                    over: v.is_some() || quiet,
                    seen: Seen::Missing,
                    value: v,
                }
            }
            Condition::Stalled | Condition::Slower => {
                let names: Vec<String> = if r.when == Condition::Slower { w.slower } else { w.stalled }
                    .iter()
                    .filter(|(d, c, _)| r.watches(d, c))
                    .map(|(_, _, name)| name.clone())
                    .collect();
                Now {
                    holds: Some(!names.is_empty()),
                    over: names.is_empty(),
                    seen: Seen::Channels(names),
                    value: None,
                }
            }
            Condition::NoControl => {
                let faults: Vec<Fault> =
                    w.faults.iter().filter(|f| r.watches(&f.device, &f.channel)).cloned().collect();
                Now {
                    holds: Some(!faults.is_empty()),
                    over: faults.is_empty(),
                    seen: Seen::Faults(faults),
                    value: None,
                }
            }
            Condition::Critical => Now {
                holds: Some(!w.critical.is_empty()),
                over: w.critical.is_empty(),
                seen: Seen::TooHot(w.critical.to_vec()),
                value: None,
            },
            Condition::Danger => Now {
                holds: Some(!w.dangers.is_empty()),
                over: w.dangers.is_empty(),
                seen: Seen::Dangers(w.dangers.to_vec()),
                value: None,
            },
        }
    }

    /// Starts, stops or ends the countdown.
    fn count_down(&mut self, rules: &[AlertRule], w: &World, events: &mut Vec<Event>) {
        if let Some(c) = self.countdown.clone() {
            let track = self.tracks.get(&c.rule.id).filter(|t| t.active.is_some() && t.rule == c.rule);
            if track.is_none_or(|t| !t.may_act()) {
                self.countdown = None;
                events.push(Event::Stopped { rule: c.rule, woke: false, cpu: track.is_some() });
            } else if w.now >= c.deadline {
                self.countdown = None;
                if let Some(t) = self.tracks.get_mut(&c.rule.id) {
                    t.power_done = true;
                }
                events.push(Event::Power {
                    action: c.action,
                    rule: c.rule,
                });
                return;
            } else {
                return;
            }
        }
        if w.uptime < POWER_GRACE {
            return;
        }
        let next = rules.iter().find(|r| {
            r.power != PowerAction::None
                && self
                    .tracks
                    .get(&r.id)
                    .is_some_and(|t| t.active.is_some() && !t.power_done && !t.stale && t.rule == **r && t.may_act())
        });
        if let Some(r) = next {
            self.countdown = Some(Countdown {
                rule: r.clone(),
                action: r.power,
                started: w.now,
                deadline: w.now + secs(r.countdown_s),
            });
            events.push(Event::Countdown {
                rule: r.clone(),
                seconds: r.countdown_s,
            });
        }
    }

    /// Cancels the countdown, if one runs: no alert on now shuts down or suspends
    /// the PC until it ends and starts again. Returns the countdown cancelled.
    pub fn cancel(&mut self) -> Option<Countdown> {
        let c = self.countdown.take()?;
        for t in self.tracks.values_mut().filter(|t| t.active.is_some()) {
            t.power_done = true;
        }
        Some(c)
    }

    /// The PC woke up: with the next round a running countdown stops, and the
    /// alerts on wait to be judged afresh before one starts (see the module's notes).
    pub fn woke(&mut self) {
        self.woke = true;
    }

    pub fn countdown(&self) -> Option<&Countdown> {
        self.countdown.as_ref()
    }

    /// The alerts on now, in the order of `rules`.
    pub fn active(&self, rules: &[AlertRule]) -> Vec<Active> {
        rules
            .iter()
            .filter_map(|r| {
                let t = self.tracks.get(&r.id)?;
                Some(Active {
                    rule: t.rule.clone(),
                    since: t.active?,
                    joined: t.joined,
                    seen: t.seen.clone(),
                    last: t.last,
                })
            })
            .collect()
    }

    /// Since when each rule's condition holds, while it waits for its `for_s`.
    pub fn pending(&self) -> HashMap<String, Instant> {
        self.tracks
            .iter()
            .filter_map(|(id, t)| Some((id.clone(), t.pending?)))
            .collect()
    }

    /// The profile the first alert on that switches profiles asks for, with the
    /// alert's name.
    pub fn profile(&self, rules: &[AlertRule]) -> Option<(String, String)> {
        self.active(rules).into_iter().find_map(|a| {
            let p = a.rule.profile.as_deref().map(str::trim).filter(|p| !p.is_empty())?;
            Some((a.rule.name.clone(), p.to_string()))
        })
    }

    /// Profile `from` is now called `to`: the rules it keeps follow, as the
    /// saved rules do, so they don't count as changed.
    pub fn rename_profile(&mut self, from: &str, to: &str) {
        let rules = self.tracks.values_mut().map(|t| &mut t.rule).chain(self.countdown.as_mut().map(|c| &mut c.rule));
        for r in rules.filter(|r| r.profile.as_deref() == Some(from)) {
            r.profile = Some(to.to_string());
        }
    }

    /// Profile `name` was deleted: the rules it keeps switch to none, as the saved
    /// rules do, so they don't count as changed.
    pub fn forget_profile(&mut self, name: &str) {
        let rules = self.tracks.values_mut().map(|t| &mut t.rule).chain(self.countdown.as_mut().map(|c| &mut c.rule));
        for r in rules.filter(|r| r.profile.as_deref() == Some(name)) {
            r.profile = None;
        }
    }

    /// Rule ids it keeps state for (tests).
    #[cfg(test)]
    fn tracked(&self) -> std::collections::HashSet<String> {
        self.tracks.keys().cloned().collect()
    }
}

fn secs(s: f64) -> Duration {
    Duration::from_secs_f64(s.max(0.0))
}

#[cfg(test)]
mod tests {
    use super::super::{ChannelRef, PowerAction};
    use super::*;

    fn rule(id: &str, when: Condition) -> AlertRule {
        AlertRule {
            id: id.into(),
            name: format!("Rule {id}"),
            enabled: true,
            when,
            signal: "cpu.temp".into(),
            limit: 90.0,
            for_s: 5.0,
            hysteresis: 3.0,
            channels: Vec::new(),
            notify: true,
            sound: "ariel".into(),
            sound_volume: 70,
            profile: None,
            power: PowerAction::None,
            countdown_s: 30.0,
        }
    }

    /// A test world: a clock in seconds from a start, a CPU temperature, stalled
    /// channels and the override.
    struct Rig {
        t0: Instant,
        /// The service started this long before `t0`.
        up: Duration,
        cpu: Option<f64>,
        stalled: Vec<(String, String, String)>,
        slower: Vec<(String, String, String)>,
        faults: Vec<Fault>,
        critical: Vec<(Part, f64)>,
        dangers: Vec<Danger>,
        /// The CPU temperature's device is handed back.
        handed_back: bool,
    }

    impl Rig {
        fn new() -> Self {
            Self {
                t0: Instant::now(),
                up: Duration::from_secs(600),
                cpu: Some(50.0),
                stalled: Vec::new(),
                slower: Vec::new(),
                faults: Vec::new(),
                critical: Vec::new(),
                dangers: Vec::new(),
                handed_back: false,
            }
        }

        fn at(&self, e: &mut Engine, rules: &[AlertRule], s: f64) -> Vec<Event> {
            let cpu = self.cpu;
            let value = move |name: &str| (name == "cpu.temp").then_some(cpu).flatten();
            let temperature = |name: &str| name.ends_with(".temp");
            let handed_back = self.handed_back;
            let quiet = move |name: &str| handed_back && name == "cpu.temp";
            let w = World {
                now: self.t0 + Duration::from_secs_f64(s),
                uptime: self.up + Duration::from_secs_f64(s),
                value: &value,
                temperature: &temperature,
                stalled: &self.stalled,
                slower: &self.slower,
                faults: &self.faults,
                critical: &self.critical,
                dangers: &self.dangers,
                quiet: &quiet,
            };
            e.step(rules, &w)
        }
    }

    fn kinds(events: &[Event]) -> Vec<&'static str> {
        events
            .iter()
            .map(|e| match e {
                Event::Started { .. } => "started",
                Event::Ended { .. } => "ended",
                Event::Countdown { .. } => "countdown",
                Event::Stopped { .. } => "stopped",
                Event::Power { .. } => "power",
            })
            .collect()
    }

    #[test]
    fn an_alert_starts_after_its_time_and_ends_past_the_hysteresis() {
        let rules = [rule("a1", Condition::Above)];
        let mut e = Engine::default();
        let mut rig = Rig::new();
        rig.cpu = Some(85.0);
        assert!(rig.at(&mut e, &rules, 0.0).is_empty());
        rig.cpu = Some(92.0);
        for s in 1..6 {
            assert!(rig.at(&mut e, &rules, s as f64).is_empty(), "waiting at {s} s");
        }
        let ev = rig.at(&mut e, &rules, 6.0);
        assert_eq!(kinds(&ev), ["started"]);
        assert!(matches!(&ev[0], Event::Started { seen: Seen::Value(v), .. } if *v == 92.0));
        // Below the limit but within the hysteresis: still on.
        rig.cpu = Some(88.0);
        assert!(rig.at(&mut e, &rules, 7.0).is_empty());
        assert_eq!(e.active(&rules).len(), 1);
        rig.cpu = Some(86.5);
        let ev = rig.at(&mut e, &rules, 8.0);
        assert_eq!(kinds(&ev), ["ended"]);
        assert!(matches!(&ev[0], Event::Ended { last: Some(v), changed: false, .. } if *v == 86.5));
        assert!(e.active(&rules).is_empty());
    }

    #[test]
    fn a_dip_or_a_missing_value_starts_the_wait_again() {
        let rules = [rule("a1", Condition::Above)];
        let mut e = Engine::default();
        let mut rig = Rig::new();
        rig.cpu = Some(91.0);
        rig.at(&mut e, &rules, 0.0);
        rig.at(&mut e, &rules, 3.0);
        rig.cpu = Some(89.0);
        rig.at(&mut e, &rules, 4.0);
        rig.cpu = Some(91.0);
        assert!(rig.at(&mut e, &rules, 5.0).is_empty(), "the dip reset the wait");
        rig.cpu = None;
        rig.at(&mut e, &rules, 9.0);
        rig.cpu = Some(91.0);
        assert!(rig.at(&mut e, &rules, 10.0).is_empty(), "so did the missing value");
        assert!(rig.at(&mut e, &rules, 14.0).is_empty());
        assert_eq!(kinds(&rig.at(&mut e, &rules, 15.0)), ["started"]);
        // On, the value goes missing: it stays on.
        rig.cpu = None;
        assert!(rig.at(&mut e, &rules, 16.0).is_empty());
        assert_eq!(e.active(&rules).len(), 1);
    }

    #[test]
    fn a_single_bad_reading_never_counts() {
        let mut r = rule("a1", Condition::Above);
        r.for_s = 0.0;
        let rules = [r];
        let mut e = Engine::default();
        let mut rig = Rig::new();
        rig.at(&mut e, &rules, 0.0);
        // Out of range: no reading at all.
        rig.cpu = Some(255.0);
        assert!(rig.at(&mut e, &rules, 1.0).is_empty());
        // A jump from 50 to 120 °C: held at the old value until it lasts 2 s.
        rig.cpu = Some(120.0);
        assert!(rig.at(&mut e, &rules, 2.0).is_empty());
        rig.cpu = Some(50.0);
        assert!(rig.at(&mut e, &rules, 3.0).is_empty());
        rig.cpu = Some(120.0);
        assert!(rig.at(&mut e, &rules, 4.0).is_empty());
        assert!(rig.at(&mut e, &rules, 5.0).is_empty());
        assert_eq!(kinds(&rig.at(&mut e, &rules, 6.0)), ["started"], "a jump that lasts is believed");
    }

    #[test]
    fn below_lost_stalled_and_critical() {
        let mut below = rule("low", Condition::Below);
        below.limit = 30.0;
        let mut lost = rule("lost", Condition::Lost);
        lost.for_s = 10.0;
        let mut stalled = rule("pump", Condition::Stalled);
        stalled.channels = vec![ChannelRef { device: "aio".into(), channel: "pump".into() }];
        stalled.for_s = 0.0;
        let mut critical = rule("hot", Condition::Critical);
        critical.for_s = 0.0;
        let rules = [below, lost, stalled, critical];
        let mut e = Engine::default();
        let mut rig = Rig::new();
        rig.cpu = Some(25.0);
        rig.at(&mut e, &rules, 0.0);
        assert_eq!(kinds(&rig.at(&mut e, &rules, 5.0)), ["started"]);
        rig.cpu = Some(32.0);
        assert!(rig.at(&mut e, &rules, 6.0).is_empty(), "within the hysteresis");
        rig.cpu = Some(33.0);
        assert_eq!(kinds(&rig.at(&mut e, &rules, 7.0)), ["ended"]);
        // The sensor is lost for 10 s.
        rig.cpu = None;
        rig.at(&mut e, &rules, 8.0);
        assert!(rig.at(&mut e, &rules, 17.0).is_empty());
        let ev = rig.at(&mut e, &rules, 18.0);
        assert!(matches!(&ev[..], [Event::Started { rule, seen: Seen::Missing }] if rule.id == "lost"), "{ev:?}");
        rig.cpu = Some(50.0);
        assert_eq!(kinds(&rig.at(&mut e, &rules, 19.0)), ["ended"]);
        // Another channel stalls: not this rule's.
        rig.stalled = vec![("hub".into(), "fan1".into(), "Fan 1".into())];
        assert!(rig.at(&mut e, &rules, 20.0).is_empty());
        rig.stalled.push(("aio".into(), "pump".into(), "Pump".into()));
        let ev = rig.at(&mut e, &rules, 21.0);
        assert!(matches!(&ev[..], [Event::Started { seen: Seen::Channels(n), .. }] if n == &["Pump".to_string()]), "{ev:?}");
        rig.stalled.clear();
        assert_eq!(kinds(&rig.at(&mut e, &rules, 22.0)), ["ended"]);
        rig.critical = vec![(Part::Cpu, 96.0)];
        let ev = rig.at(&mut e, &rules, 23.0);
        assert!(matches!(&ev[..], [Event::Started { seen: Seen::TooHot(hot), .. }] if hot[..] == [(Part::Cpu, 96.0)]), "{ev:?}");
        rig.critical.clear();
        assert_eq!(kinds(&rig.at(&mut e, &rules, 24.0)), ["ended"]);
    }

    #[test]
    fn a_fan_slower_than_measured_is_named_until_it_isnt() {
        let mut one = rule("one", Condition::Slower);
        one.channels = vec![ChannelRef { device: "hub".into(), channel: "fan1".into() }];
        let mut rules = [rule("any", Condition::Slower), one];
        rules.iter_mut().for_each(|r| r.for_s = 0.0);
        let mut rig = Rig::new();
        let mut e = Engine::default();
        assert!(rig.at(&mut e, &rules, 0.0).is_empty());
        // (That it is slow for a while is found out before: `fans::measured::Watch`.)
        rig.slower = vec![("hub".into(), "fan2".into(), "Fan 2".into())];
        let ev = rig.at(&mut e, &rules, 1.0);
        assert!(matches!(&ev[..], [Event::Started { rule, seen: Seen::Channels(n), .. }] if rule.id == "any" && n == &["Fan 2".to_string()]), "{ev:?}");
        rig.slower.push(("hub".into(), "fan1".into(), "Fan 1".into()));
        let ev = rig.at(&mut e, &rules, 2.0);
        assert!(ev.iter().any(|e| matches!(e, Event::Started { rule, .. } if rule.id == "one")), "{ev:?}");
        rig.slower.clear();
        let ev = rig.at(&mut e, &rules, 3.0);
        assert_eq!(kinds(&ev), ["ended", "ended"], "{ev:?}");
        // A stalled fan isn't this rule's.
        rig.stalled = vec![("hub".into(), "fan1".into(), "Fan 1".into())];
        assert!(rig.at(&mut e, &rules, 4.0).is_empty());
    }

    fn fault(device: &str, channel: &str, why: &str) -> Fault {
        Fault {
            device: device.into(),
            channel: channel.into(),
            name: channel.to_uppercase(),
            device_name: format!("The {device}"),
            why: why.into(),
        }
    }

    #[test]
    fn a_fan_controller_gone_for_a_moment_is_no_alert() {
        let mut any = rule("any", Condition::NoControl);
        any.for_s = 45.0;
        let mut pump = any.clone();
        pump.id = "pump".into();
        pump.channels = vec![ChannelRef { device: "aio".into(), channel: "pump".into() }];
        let rules = [any, pump];
        let mut e = Engine::default();
        let mut rig = Rig::new();
        // Opened again after 31 s.
        rig.faults = vec![fault("hub", "fan1", "gone")];
        assert!(rig.at(&mut e, &rules, 0.0).is_empty());
        assert!(rig.at(&mut e, &rules, 30.0).is_empty());
        rig.faults.clear();
        assert!(rig.at(&mut e, &rules, 31.0).is_empty());
        // Gone for good: only the rule on every fan, not the pump's.
        rig.faults = vec![fault("hub", "fan1", "gone")];
        assert!(rig.at(&mut e, &rules, 40.0).is_empty());
        assert!(rig.at(&mut e, &rules, 84.0).is_empty());
        let ev = rig.at(&mut e, &rules, 85.0);
        assert!(matches!(&ev[..], [Event::Started { rule, seen: Seen::Faults(f) }] if rule.id == "any" && *f == rig.faults), "{ev:?}");
        // The pump too, later: the alert on shows both at once, and after the same
        // time says so again as the pump's own rule starts.
        rig.faults.push(fault("aio", "pump", "silent"));
        assert!(rig.at(&mut e, &rules, 90.0).is_empty());
        assert_eq!(e.active(&rules)[0].seen, Some(Seen::Faults(rig.faults.clone())));
        let ev = rig.at(&mut e, &rules, 135.0);
        let [Event::Started { rule: r1, seen: Seen::Faults(f1) }, Event::Started { rule: r2, seen: Seen::Faults(f2) }] = &ev[..] else {
            panic!("{ev:?}");
        };
        assert_eq!((r1.id.as_str(), r2.id.as_str()), ("any", "pump"));
        assert_eq!((&f1[..], &f2[..]), (&rig.faults[..], &rig.faults[1..]));
        rig.faults.clear();
        assert_eq!(kinds(&rig.at(&mut e, &rules, 136.0)), ["ended", "ended"]);
    }

    /// The pump's controller fails while a fan hub's alert is on: news of its own.
    #[test]
    fn another_fan_or_pump_in_trouble_is_said_too() {
        let mut lost = rule("lost", Condition::NoControl);
        lost.for_s = 45.0;
        let rules = [lost];
        let mut e = Engine::default();
        let mut rig = Rig::new();
        let named = |ev: &[Event]| -> Vec<Vec<String>> {
            ev.iter()
                .filter_map(|e| match e {
                    Event::Started { seen: Seen::Faults(f), .. } => Some(f.iter().map(|f| f.channel.clone()).collect()),
                    _ => None,
                })
                .collect()
        };
        let (fan1, fan2) = (fault("hub", "fan1", "gone"), fault("hub", "fan2", "gone"));
        let pump = fault("aio", "pump", "no answer");
        rig.faults = vec![fan1.clone()];
        rig.at(&mut e, &rules, 0.0);
        // In trouble too when the alert starts: named with it, so no news later.
        rig.faults.push(fan2.clone());
        rig.at(&mut e, &rules, 40.0);
        assert_eq!(named(&rig.at(&mut e, &rules, 45.0)), [["fan1", "fan2"]]);
        assert!(rig.at(&mut e, &rules, 90.0).is_empty());
        assert_eq!(e.active(&rules)[0].joined, None);
        // The pump is gone for a moment: nothing. Then for good.
        rig.faults.push(pump.clone());
        rig.at(&mut e, &rules, 100.0);
        rig.at(&mut e, &rules, 130.0);
        rig.faults.pop();
        assert!(rig.at(&mut e, &rules, 140.0).is_empty());
        rig.faults.push(pump);
        rig.at(&mut e, &rules, 150.0);
        assert!(rig.at(&mut e, &rules, 194.0).is_empty());
        assert_eq!(named(&rig.at(&mut e, &rules, 195.0)), [["fan1", "fan2", "pump"]]);
        let on = e.active(&rules).remove(0);
        let at = |s: u64| rig.t0 + Duration::from_secs(s);
        assert_eq!((on.since, on.joined), (at(45), Some(at(195))));
        // Back for a minute and gone again: the same trouble. For three minutes: news.
        let all = std::mem::replace(&mut rig.faults, vec![fan1.clone()]);
        rig.at(&mut e, &rules, 200.0);
        rig.faults.clone_from(&all);
        rig.at(&mut e, &rules, 260.0);
        assert!(rig.at(&mut e, &rules, 310.0).is_empty());
        rig.faults = vec![fan1];
        rig.at(&mut e, &rules, 320.0);
        rig.at(&mut e, &rules, 440.0);
        rig.faults = all;
        rig.at(&mut e, &rules, 500.0);
        assert_eq!(kinds(&rig.at(&mut e, &rules, 545.0)), ["started"]);
        // The alert ends with the last of them, and starts without having been joined.
        let all = std::mem::take(&mut rig.faults);
        assert_eq!(kinds(&rig.at(&mut e, &rules, 600.0)), ["ended"]);
        rig.faults = all;
        rig.at(&mut e, &rules, 601.0);
        assert_eq!(kinds(&rig.at(&mut e, &rules, 646.0)), ["started"]);
        assert_eq!(e.active(&rules)[0].joined, None);
    }

    /// The controllers come back a while after a wake: the time asleep doesn't count
    /// for an alert that waited, nor for the countdown of one that was on.
    #[test]
    fn a_fan_controller_gets_time_to_come_back_after_a_wake() {
        let mut r = rule("a1", Condition::NoControl);
        r.for_s = 45.0;
        let rules = [r.clone()];
        let mut e = Engine::default();
        let mut rig = Rig::new();
        rig.faults = vec![fault("hub", "fan1", "gone")];
        rig.at(&mut e, &rules, 0.0);
        e.woke();
        assert!(rig.at(&mut e, &rules, 3600.0).is_empty(), "asleep for an hour, not gone for one");
        assert!(rig.at(&mut e, &rules, 3644.0).is_empty());
        assert_eq!(kinds(&rig.at(&mut e, &rules, 3645.0)), ["started"]);

        r.power = PowerAction::Shutdown;
        let rules = [r];
        let mut e = Engine::default();
        rig.at(&mut e, &rules, 0.0);
        assert_eq!(kinds(&rig.at(&mut e, &rules, 45.0)), ["started", "countdown"]);
        e.woke();
        assert_eq!(kinds(&rig.at(&mut e, &rules, 3600.0)), ["stopped"]);
        assert!(rig.at(&mut e, &rules, 3659.0).is_empty());
        assert_eq!(kinds(&rig.at(&mut e, &rules, 3660.0)), ["countdown"]);
    }

    #[test]
    fn a_sensor_of_a_device_handed_back_isnt_lost() {
        let mut lost = rule("lost", Condition::Lost);
        lost.for_s = 0.0;
        let rules = [lost];
        let mut e = Engine::default();
        let mut rig = Rig::new();
        rig.at(&mut e, &rules, 0.0);
        // Handed back: its sensor is gone, and that is no alert.
        rig.cpu = None;
        rig.handed_back = true;
        assert!(rig.at(&mut e, &rules, 1.0).is_empty());
        assert!(rig.at(&mut e, &rules, 30.0).is_empty());
        // Taken back and still without a value once the quiet time is over: lost.
        rig.handed_back = false;
        assert_eq!(kinds(&rig.at(&mut e, &rules, 31.0)), ["started"]);
        // Lost, then handed back: the alert ends.
        rig.handed_back = true;
        assert_eq!(kinds(&rig.at(&mut e, &rules, 32.0)), ["ended"]);
        assert!(rig.at(&mut e, &rules, 33.0).is_empty());
    }

    #[test]
    fn lost_sensors_wait_for_the_sources_to_start() {
        let mut lost = rule("lost", Condition::Lost);
        lost.for_s = 0.0;
        let rules = [lost];
        let mut e = Engine::default();
        let mut rig = Rig::new();
        rig.up = Duration::ZERO;
        rig.cpu = None;
        assert!(rig.at(&mut e, &rules, 30.0).is_empty());
        assert!(rig.at(&mut e, &rules, 59.0).is_empty());
        assert_eq!(kinds(&rig.at(&mut e, &rules, 60.0)), ["started"]);
    }

    #[test]
    fn a_power_action_counts_down_and_can_be_stopped_or_cancelled() {
        let mut r = rule("a1", Condition::Above);
        r.power = PowerAction::Shutdown;
        r.countdown_s = 30.0;
        let rules = [r];
        let mut e = Engine::default();
        let mut rig = Rig::new();
        rig.cpu = Some(95.0);
        rig.at(&mut e, &rules, 0.0);
        assert_eq!(kinds(&rig.at(&mut e, &rules, 5.0)), ["started", "countdown"]);
        assert!(rig.at(&mut e, &rules, 20.0).is_empty());
        assert_eq!(e.countdown().map(|c| c.action), Some(PowerAction::Shutdown));
        // It cools down before the end: no shutdown.
        rig.cpu = Some(80.0);
        assert_eq!(kinds(&rig.at(&mut e, &rules, 21.0)), ["ended", "stopped"]);
        assert!(e.countdown().is_none());
        // Hot again: a new countdown, which runs out.
        rig.cpu = Some(95.0);
        rig.at(&mut e, &rules, 22.0);
        assert_eq!(kinds(&rig.at(&mut e, &rules, 27.0)), ["started", "countdown"]);
        assert!(rig.at(&mut e, &rules, 56.0).is_empty());
        let ev = rig.at(&mut e, &rules, 57.0);
        assert!(matches!(&ev[..], [Event::Power { action: PowerAction::Shutdown, .. }]), "{ev:?}");
        // Done once for this time on: no second countdown while it lasts.
        assert!(rig.at(&mut e, &rules, 100.0).is_empty());
        // Ends and starts again: counts down again, and is cancelled.
        rig.cpu = Some(80.0);
        rig.at(&mut e, &rules, 101.0);
        rig.cpu = Some(95.0);
        rig.at(&mut e, &rules, 102.0);
        assert_eq!(kinds(&rig.at(&mut e, &rules, 107.0)), ["started", "countdown"]);
        assert!(e.cancel().is_some());
        assert!(e.cancel().is_none());
        assert!(rig.at(&mut e, &rules, 200.0).is_empty(), "cancelled for this time on");
        assert_eq!(e.active(&rules).len(), 1, "the alert itself stays on");
    }

    /// The PC slept through the countdown's deadline (on Windows the clock counts
    /// through sleep) and the readings from before are too old: no shutdown right
    /// after the wake. The countdown starts again, in full, on a fresh value.
    #[test]
    fn a_countdown_starts_over_after_a_wake_and_waits_for_a_fresh_value() {
        let mut r = rule("a1", Condition::Above);
        r.power = PowerAction::Shutdown;
        r.countdown_s = 30.0;
        let rules = [r];
        let mut e = Engine::default();
        let mut rig = Rig::new();
        rig.cpu = Some(95.0);
        rig.at(&mut e, &rules, 0.0);
        assert_eq!(kinds(&rig.at(&mut e, &rules, 5.0)), ["started", "countdown"]);
        // Asleep for an hour; awake, the value is missing at first.
        e.woke();
        rig.cpu = None;
        let ev = rig.at(&mut e, &rules, 3600.0);
        assert!(matches!(&ev[..], [Event::Stopped { woke: true, .. }]), "{ev:?}");
        assert!(rig.at(&mut e, &rules, 3700.0).is_empty(), "no countdown on old news");
        assert_eq!(e.active(&rules).len(), 1, "the alert itself stays on");
        // Still hot on a fresh value: the whole countdown again.
        rig.cpu = Some(95.0);
        assert_eq!(kinds(&rig.at(&mut e, &rules, 3701.0)), ["countdown"]);
        assert!(rig.at(&mut e, &rules, 3730.0).is_empty());
        assert_eq!(kinds(&rig.at(&mut e, &rules, 3731.0)), ["power"]);

        // Cool after the wake: the alert ends and nothing counts down.
        let mut e = Engine::default();
        rig.at(&mut e, &rules, 0.0);
        rig.at(&mut e, &rules, 5.0);
        e.woke();
        rig.cpu = Some(60.0);
        assert_eq!(kinds(&rig.at(&mut e, &rules, 3600.0)), ["stopped", "ended"]);
        assert!(rig.at(&mut e, &rules, 3700.0).is_empty());
    }

    /// A device that warns of danger is an alert at once; another that joins is said
    /// again, and it ends when none warns any more.
    #[test]
    fn a_device_that_warns_of_danger_is_an_alert() {
        let mut r = rule("a1", Condition::Danger);
        r.for_s = 0.0;
        let rules = [r];
        let mut e = Engine::default();
        let mut rig = Rig::new();
        assert!(rig.at(&mut e, &rules, 0.0).is_empty());
        let danger = |id: &str| Danger { device: id.into(), device_name: "MPG A1000GS".into(), text: "Too much.".into() };
        rig.dangers = vec![danger("psu")];
        let ev = rig.at(&mut e, &rules, 1.0);
        assert_eq!(kinds(&ev), ["started"]);
        assert!(matches!(&ev[0], Event::Started { seen: Seen::Dangers(d), .. } if d[0].text == "Too much."));
        assert!(rig.at(&mut e, &rules, 2.0).is_empty(), "once");
        rig.dangers.push(danger("cooler"));
        assert_eq!(kinds(&rig.at(&mut e, &rules, 3.0)), ["started"], "another device joins");
        rig.dangers.clear();
        assert_eq!(kinds(&rig.at(&mut e, &rules, 4.0)), ["ended"]);
    }

    /// The too-hot override may still be held by what was read before the sleep:
    /// its alert counts for a countdown again a moment after the wake.
    #[test]
    fn alerts_without_a_value_wait_a_moment_after_a_wake() {
        let mut r = rule("a1", Condition::Critical);
        r.power = PowerAction::Suspend;
        r.for_s = 5.0;
        r.countdown_s = 30.0;
        let rules = [r];
        let mut e = Engine::default();
        let mut rig = Rig::new();
        rig.critical = vec![(Part::Coolant, 61.0)];
        rig.at(&mut e, &rules, 0.0);
        assert_eq!(kinds(&rig.at(&mut e, &rules, 5.0)), ["started", "countdown"]);
        e.woke();
        assert_eq!(kinds(&rig.at(&mut e, &rules, 100.0)), ["stopped"]);
        assert!(rig.at(&mut e, &rules, 114.0).is_empty());
        assert_eq!(kinds(&rig.at(&mut e, &rules, 115.0)), ["countdown"]);
    }

    /// A processor at its own limit under full load notifies, but never counts down:
    /// the graphics card or the coolant does, from when it joins, while it lasts.
    #[test]
    fn the_processor_alone_never_shuts_the_pc_down() {
        let mut r = rule("a1", Condition::Critical);
        r.power = PowerAction::Shutdown;
        r.countdown_s = 30.0;
        let rules = [r];
        let mut e = Engine::default();
        let mut rig = Rig::new();
        rig.critical = vec![(Part::Cpu, 95.1)];
        rig.at(&mut e, &rules, 0.0);
        assert_eq!(kinds(&rig.at(&mut e, &rules, 5.0)), ["started"]);
        assert!(rig.at(&mut e, &rules, 600.0).is_empty(), "ten minutes at the limit");
        rig.critical.push((Part::Gpu, 90.5));
        assert_eq!(kinds(&rig.at(&mut e, &rules, 601.0)), ["countdown"]);
        rig.critical.pop();
        let ev = rig.at(&mut e, &rules, 602.0);
        assert!(matches!(&ev[..], [Event::Stopped { woke: false, cpu: true, .. }]), "{ev:?}");
        assert_eq!(e.active(&rules).len(), 1, "the alert itself stays on");
        rig.critical.push((Part::Coolant, 61.0));
        assert_eq!(kinds(&rig.at(&mut e, &rules, 603.0)), ["countdown"]);
        assert!(rig.at(&mut e, &rules, 632.0).is_empty());
        assert_eq!(kinds(&rig.at(&mut e, &rules, 633.0)), ["power"]);
    }

    #[test]
    fn no_countdown_right_after_the_start() {
        let mut r = rule("a1", Condition::Critical);
        r.power = PowerAction::Suspend;
        r.for_s = 5.0;
        let rules = [r];
        let mut e = Engine::default();
        let mut rig = Rig::new();
        rig.up = Duration::ZERO;
        rig.critical = vec![(Part::Coolant, 61.0)];
        rig.at(&mut e, &rules, 0.0);
        assert_eq!(kinds(&rig.at(&mut e, &rules, 5.0)), ["started"]);
        assert!(rig.at(&mut e, &rules, 119.0).is_empty());
        assert_eq!(kinds(&rig.at(&mut e, &rules, 120.0)), ["countdown"]);
    }

    #[test]
    fn changing_or_removing_a_rule_ends_its_alert_and_countdown() {
        let mut r = rule("a1", Condition::Above);
        r.power = PowerAction::Shutdown;
        let mut rules = vec![r.clone()];
        let mut e = Engine::default();
        let mut rig = Rig::new();
        rig.cpu = Some(95.0);
        rig.at(&mut e, &rules, 0.0);
        assert_eq!(kinds(&rig.at(&mut e, &rules, 5.0)), ["started", "countdown"]);
        rules[0].power = PowerAction::None;
        let ev = rig.at(&mut e, &rules, 6.0);
        assert_eq!(kinds(&ev), ["ended", "stopped"]);
        assert!(matches!(&ev[0], Event::Ended { changed: true, .. }));
        // The changed rule waits its time again.
        assert_eq!(kinds(&rig.at(&mut e, &rules, 11.0)), ["started"]);
        rules[0].enabled = false;
        assert_eq!(kinds(&rig.at(&mut e, &rules, 12.0)), ["ended"]);
        rules.clear();
        assert!(rig.at(&mut e, &rules, 13.0).is_empty());
        assert!(e.tracked().is_empty());
    }

    #[test]
    fn the_first_alert_on_chooses_the_profile() {
        let mut a = rule("a1", Condition::Above);
        a.profile = Some("Red".into());
        a.limit = 95.0;
        let mut b = rule("a2", Condition::Above);
        b.profile = Some("Amber".into());
        let rules = [a, b];
        let mut e = Engine::default();
        let mut rig = Rig::new();
        rig.cpu = Some(92.0);
        rig.at(&mut e, &rules, 0.0);
        rig.at(&mut e, &rules, 5.0);
        assert_eq!(e.profile(&rules), Some(("Rule a2".into(), "Amber".into())));
        rig.cpu = Some(97.0);
        rig.at(&mut e, &rules, 6.0);
        rig.at(&mut e, &rules, 11.0);
        assert_eq!(e.profile(&rules), Some(("Rule a1".into(), "Red".into())));
        rig.cpu = Some(80.0);
        rig.at(&mut e, &rules, 12.0);
        assert_eq!(e.profile(&rules), None);
    }
    #[test]
    fn a_renamed_profile_keeps_its_alert_on() {
        let mut a = rule("a1", Condition::Above);
        a.profile = Some("Red".into());
        a.power = PowerAction::Shutdown;
        let mut rules = vec![a];
        let mut e = Engine::default();
        let mut rig = Rig::new();
        rig.cpu = Some(95.0);
        rig.at(&mut e, &rules, 0.0);
        assert_eq!(kinds(&rig.at(&mut e, &rules, 5.0)), ["started", "countdown"]);
        // The profile is renamed: the saved rule and the engine's follow together.
        e.rename_profile("Red", "Alarm");
        rules[0].profile = Some("Alarm".into());
        assert!(rig.at(&mut e, &rules, 6.0).is_empty(), "not ended, the countdown goes on");
        assert_eq!(e.profile(&rules), Some(("Rule a1".into(), "Alarm".into())));
    }
}
