//! What happened, kept with the readings: the service starting and stopping,
//! sleep and wake, profile switches, games starting and ending, GPU tuning, the
//! fans' safety override, devices failing and coming back, and alerts. The
//! graphs show them as marks.
//!
//! Other threads record events with [`HistoryService::event`]; they wait in a
//! queue of their own (never behind a write) until the history thread writes
//! them, within a second. Devices and games are watched here, every
//! [`WATCH_EVERY`], by comparing what is seen with the look before.

use super::HistoryService;
use crate::devices::Health;
use crate::programs::{Library, RunningGame};
use crate::state::{AppState, lock};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::time::{Duration, Instant};

/// Most events waiting to be written; more are dropped.
const MAX_QUEUED: usize = 1000;
/// The same event (kind, what and subject) is kept at most once in this long.
const REPEAT_MS: i64 = 5000;
/// Longest text, characters.
const MAX_TEXT: usize = 300;
/// Devices and games are looked at this often.
pub const WATCH_EVERY: Duration = Duration::from_secs(5);

/// What an event is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    /// Candela started or stopped.
    Service,
    /// The PC went to sleep or woke up.
    Power,
    /// Another profile runs.
    Profile,
    /// A game started or ended.
    Game,
    /// GPU tuning changed a card's values.
    Gpu,
    /// Every fan and pump at full speed for a critical temperature, or no more.
    FanSafety,
    /// A device failed, came back, was found or went away.
    Device,
    /// An alert came on or went off.
    Alert,
}

impl EventKind {
    pub const ALL: [EventKind; 8] = [
        EventKind::Service,
        EventKind::Power,
        EventKind::Profile,
        EventKind::Game,
        EventKind::Gpu,
        EventKind::FanSafety,
        EventKind::Device,
        EventKind::Alert,
    ];

    pub fn name(self) -> &'static str {
        match self {
            EventKind::Service => "service",
            EventKind::Power => "power",
            EventKind::Profile => "profile",
            EventKind::Game => "game",
            EventKind::Gpu => "gpu",
            EventKind::FanSafety => "fan_safety",
            EventKind::Device => "device",
            EventKind::Alert => "alert",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.name() == name)
    }
}

/// Something that happened, as kept and as `GET /api/history/events` gives it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HistoryEvent {
    /// When, in milliseconds since 1970 (UTC).
    pub t: i64,
    pub kind: EventKind,
    /// What happened: `started`, `stopped`, `switched`, `error`, ...
    pub what: String,
    /// For people: "Pump (iCUE H150i) stopped".
    pub text: String,
    /// What other computers get in place of `text`, when that says something private.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub elsewhere: Option<String>,
    /// What it is about: a profile's or game's name, a device's or alert's id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subject: Option<String>,
    /// The subject is a game known only by its program's name, which other computers
    /// aren't told.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub program: bool,
}

/// Events waiting for the history thread.
#[derive(Default)]
pub(super) struct Queue {
    pub events: Vec<HistoryEvent>,
    /// When each kind, what and subject was last kept.
    last: HashMap<(EventKind, String, Option<String>), i64>,
    /// Logging is off: events are not kept.
    pub off: bool,
    pub dropped: u64,
}

impl Queue {
    fn push(&mut self, e: HistoryEvent) {
        if self.off {
            return;
        }
        let key = (e.kind, e.what.clone(), e.subject.clone());
        if self.last.get(&key).is_some_and(|&t| (e.t - t).abs() < REPEAT_MS) {
            return;
        }
        if self.events.len() >= MAX_QUEUED {
            self.dropped += 1;
            return;
        }
        if self.last.len() >= 256 {
            let t = e.t;
            self.last.retain(|_, at| (t - *at).abs() < REPEAT_MS);
        }
        self.last.insert(key, e.t);
        self.events.push(e);
    }
}

impl HistoryEvent {
    /// As a page gets it, on this PC (`here`) or another computer. Which programs run
    /// stays with this PC: another one doesn't hear of a game known only by its
    /// program's name.
    pub(super) fn shown(mut self, here: bool) -> Option<Self> {
        if let Some(elsewhere) = self.elsewhere.take()
            && !here
        {
            self.text = elsewhere;
        }
        (here || !self.program).then_some(self)
    }
}

impl HistoryService {
    /// Records that something happened now. `text` is for people (made safe for
    /// files and terminals); `subject` names what it is about. Never waits for the
    /// disk; the same event comes at most once in 5 seconds.
    pub fn event(&self, kind: EventKind, what: &str, text: impl AsRef<str>, subject: Option<&str>) {
        self.put(kind, what, text.as_ref(), None, subject, false);
    }

    /// As [`Self::event`], with `elsewhere` for other computers in place of `text`.
    pub fn event_with(&self, kind: EventKind, what: &str, text: impl AsRef<str>, elsewhere: Option<String>, subject: Option<&str>) {
        self.put(kind, what, text.as_ref(), elsewhere.as_deref(), subject, false);
    }

    /// As [`Self::event`]; `program`: see [`HistoryEvent::program`].
    pub(crate) fn note(&self, kind: EventKind, what: &str, text: &str, subject: Option<&str>, program: bool) {
        self.put(kind, what, text, None, subject, program);
    }

    fn put(&self, kind: EventKind, what: &str, text: &str, elsewhere: Option<&str>, subject: Option<&str>, program: bool) {
        let clean = |text: &str| crate::gamelog::sanitize(text).chars().take(MAX_TEXT).collect::<String>();
        lock(&self.queue).push(HistoryEvent {
            t: super::now_ms(),
            kind,
            what: what.to_string(),
            text: clean(text),
            elsewhere: elsewhere.map(clean),
            subject: subject.map(|s| s.chars().take(MAX_TEXT).collect()),
            program,
        });
    }

    /// Tests: the events recorded and not written yet.
    #[cfg(test)]
    pub fn queued(&self) -> Vec<HistoryEvent> {
        lock(&self.queue).events.clone()
    }

    /// The events recorded since the last call, for writing.
    pub(super) fn take_events(&self) -> Vec<HistoryEvent> {
        std::mem::take(&mut lock(&self.queue).events)
    }

    /// Events are kept (`true`) or dropped while logging is off.
    pub(super) fn keep_events(&self, on: bool) {
        lock(&self.queue).off = !on;
    }
}

/// A device as a look sees it.
#[derive(Clone, Debug, PartialEq)]
struct Seen {
    name: String,
    health: Health,
    /// How often it was started or opened again after a failure.
    reconnects: u32,
}

/// What the last look at devices and games saw.
#[derive(Default)]
pub(super) struct Watch {
    devices: Option<BTreeMap<String, Seen>>,
    games: Option<BTreeMap<String, String>>,
    library: Library,
    /// The games seen that are known only by their program's name.
    unnamed: BTreeSet<String>,
    next: Option<Instant>,
}

impl Watch {
    /// Looks at the devices and games when due, and records what changed. Returns the
    /// games whose programs run then.
    pub fn look(&mut self, state: &AppState, now: Instant) -> Option<Vec<RunningGame>> {
        if self.next.is_some_and(|at| now < at) {
            return None;
        }
        self.next = Some(now + WATCH_EVERY);
        let running = self.library.running(state, now);
        let snaps = state.devices.snapshot();
        let now = {
            let cfg = lock(&state.config);
            snaps
                .iter()
                .map(|s| {
                    let seen = Seen {
                        name: cfg.device(&s.info.id).name.unwrap_or_else(|| s.info.name.clone()),
                        health: s.status.health,
                        reconnects: s.status.reconnects,
                    };
                    let error = s.status.error.clone().or_else(|| s.status.last_error.clone());
                    (s.info.id.clone(), (seen, error))
                })
                .collect()
        };
        for (what, text, subject) in self.devices_changed(now) {
            state.history.event(EventKind::Device, what, text, Some(&subject));
        }
        let games = running.iter().map(|g| (g.id.clone(), g.name.clone())).collect();
        self.unnamed.extend(running.iter().filter(|g| g.only_program()).map(|g| g.name.clone()));
        for (what, text, subject) in self.games_changed(games) {
            let program = self.unnamed.contains(&subject);
            state.history.note(EventKind::Game, what, &text, Some(&subject), program);
        }
        Some(running)
    }

    /// What changed for the devices since the last look: `(what, text, device
    /// id)`. `now` has each device's id, how it is and its error, if any.
    fn devices_changed(
        &mut self,
        now: BTreeMap<String, (Seen, Option<String>)>,
    ) -> Vec<(&'static str, String, String)> {
        let mut out = Vec::new();
        if let Some(before) = &self.devices {
            for (id, (seen, error)) in &now {
                let Some(was) = before.get(id) else {
                    out.push(("connected", format!("{} connected", seen.name), id.clone()));
                    continue;
                };
                let why = error.as_deref().map(|e| format!(": {e}")).unwrap_or_default();
                match (was.health, seen.health) {
                    (Health::Connected, Health::Reconnecting | Health::NotAnswering) => {
                        out.push(("error", format!("{} stopped working{why}", seen.name), id.clone()));
                    }
                    (Health::Reconnecting | Health::Failed | Health::NotAnswering, Health::Connected) => {
                        out.push(("reconnected", format!("{} works again", seen.name), id.clone()));
                    }
                    (h, Health::Failed) if h != Health::Failed => {
                        out.push(("failed", format!("Candela gave up on {}{why}", seen.name), id.clone()));
                    }
                    (Health::Connected, Health::Connected) if seen.reconnects > was.reconnects => {
                        out.push(("reconnected", format!("{} reconnected", seen.name), id.clone()));
                    }
                    _ => {}
                }
            }
            for (id, was) in before {
                if !now.contains_key(id) {
                    out.push(("disconnected", format!("{} is gone", was.name), id.clone()));
                }
            }
        }
        self.devices = Some(now.into_iter().map(|(id, (seen, _))| (id, seen)).collect());
        out
    }

    /// What changed for the games since the last look: `(what, text, game)`.
    /// `now` maps each running game's program to its name.
    fn games_changed(&mut self, now: BTreeMap<String, String>) -> Vec<(&'static str, String, String)> {
        let mut out = Vec::new();
        if let Some(before) = &self.games {
            for (program, name) in &now {
                if !before.contains_key(program) {
                    out.push(("started", format!("{name} started"), name.clone()));
                }
            }
            for (program, name) in before {
                if !now.contains_key(program) {
                    out.push(("ended", format!("{name} ended"), name.clone()));
                }
            }
        } else {
            // Games already running when Candela starts count as started then.
            for name in now.values() {
                out.push(("started", format!("{name} is running"), name.clone()));
            }
        }
        self.games = Some(now);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(t: i64, what: &str, subject: Option<&str>) -> HistoryEvent {
        HistoryEvent {
            t,
            kind: EventKind::Device,
            what: what.into(),
            text: what.into(),
            elsewhere: None,
            subject: subject.map(str::to_string),
            program: false,
        }
    }

    #[test]
    fn the_queue_keeps_an_event_once_in_five_seconds_and_stays_bounded() {
        let mut q = Queue::default();
        q.push(event(0, "error", Some("a")));
        q.push(event(1000, "error", Some("a")));
        q.push(event(1000, "error", Some("b")));
        q.push(event(1000, "reconnected", Some("a")));
        q.push(event(5000, "error", Some("a")));
        assert_eq!(q.events.len(), 4);
        for i in 0..2000 {
            q.push(event(10_000 + i, "error", Some(&format!("d{i}"))));
        }
        assert_eq!(q.events.len(), MAX_QUEUED);
        assert!(q.dropped > 0);
        assert!(q.last.len() <= 2 * MAX_QUEUED);
        let mut off = Queue { off: true, ..Queue::default() };
        off.push(event(0, "error", None));
        assert!(off.events.is_empty());
    }

    #[test]
    fn events_are_named_in_snake_case() {
        for k in EventKind::ALL {
            assert_eq!(serde_json::to_value(k).expect("json"), serde_json::json!(k.name()));
            assert_eq!(EventKind::parse(k.name()), Some(k));
        }
        assert_eq!(EventKind::parse("fan_safety"), Some(EventKind::FanSafety));
        assert_eq!(EventKind::parse("nope"), None);
    }

    /// One device as a look sees it.
    fn dev(id: &str, health: Health, reconnects: u32, error: Option<&str>) -> BTreeMap<String, (Seen, Option<String>)> {
        let name = if id == "hub" { "Commander Pro" } else { id };
        let seen = Seen { name: name.into(), health, reconnects };
        BTreeMap::from([(id.to_string(), (seen, error.map(str::to_string)))])
    }

    #[test]
    fn devices_failing_coming_back_and_going_are_noticed() {
        let mut w = Watch::default();
        // The first look only learns what there is.
        assert!(w.devices_changed(dev("hub", Health::Connected, 0, None)).is_empty());
        let got = w.devices_changed(dev("hub", Health::Reconnecting, 0, Some("no answer")));
        assert_eq!(got, vec![("error", "Commander Pro stopped working: no answer".into(), "hub".into())]);
        let got = w.devices_changed(dev("hub", Health::Connected, 1, None));
        assert_eq!(got, vec![("reconnected", "Commander Pro works again".into(), "hub".into())]);
        // Back between two looks.
        let got = w.devices_changed(dev("hub", Health::Connected, 2, None));
        assert_eq!(got, vec![("reconnected", "Commander Pro reconnected".into(), "hub".into())]);
        let got = w.devices_changed(dev("hub", Health::Failed, 2, Some("kept crashing")));
        assert_eq!(got, vec![("failed", "Candela gave up on Commander Pro: kept crashing".into(), "hub".into())]);
        // Turned off: nothing to say.
        assert!(w.devices_changed(dev("hub", Health::Off, 2, None)).is_empty());
        let got = w.devices_changed(dev("pad", Health::Connected, 0, None));
        assert_eq!(
            got,
            vec![
                ("connected", "pad connected".into(), "pad".into()),
                ("disconnected", "Commander Pro is gone".into(), "hub".into()),
            ]
        );
    }

    #[test]
    fn games_starting_and_ending_are_noticed() {
        let mut w = Watch::default();
        let wt = BTreeMap::from([("aces".to_string(), "War Thunder".to_string())]);
        assert_eq!(
            w.games_changed(wt.clone()),
            vec![("started", "War Thunder is running".into(), "War Thunder".into())]
        );
        assert!(w.games_changed(wt).is_empty());
        assert_eq!(
            w.games_changed(BTreeMap::new()),
            vec![("ended", "War Thunder ended".into(), "War Thunder".into())]
        );
    }
}
