//! Alerts that act: rules with a condition (a sensor above or below a limit for
//! some seconds, a sensor lost, a fan or pump stalled, slower than measured or out of
//! Candela's control, the too-hot override on) and what to do while it holds: tell the user (the
//! website's banner, the tray, a Windows notification and a sound), switch to a
//! profile while it lasts, and shut the PC down or put it to sleep after a countdown
//! that can be cancelled.
//!
//! A thread judges the rules once a second (see `engine.rs` for the timing). Every
//! start, end and action is logged (the service's log and `GET /api/alerts`).
//! Temperatures pass the fan curves' plausibility check (`fans/input.rs`), and a
//! rule that shuts down or suspends must hold for at least [`MIN_POWER_FOR_S`], so
//! no single bad reading can turn the PC off; no countdown starts in the first two
//! minutes after the service starts. The defaults only notify (a fan or pump
//! stopped or out of control, the too-hot override on, a WireView fault, and one per
//! reading only some PCs have, once it is there: `offered.rs`); nothing shuts down
//! unless the user asks.
//!
//! A shutdown closes open programs without asking to save (on Windows; the countdown
//! is the time for that), so it never starts while a screen's memory is written: it
//! waits for the write, at most [`crate::lcd::FLASH_WAIT`], and then happens if the
//! alert is still on. A PC still on [`STILL_ON_AFTER`] the order is said once.
//!
//! What an alert says is in the language on the screen (`words.rs`), except in the
//! service's log, which is English.

mod api;
mod engine;
mod offered;
mod power;
pub(crate) mod words;

pub use api::routes;

use crate::fans::Part;
use crate::language::{Lang, Text};
use crate::state::{AppState, lock};
use candela_games::AutoProfileRule;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Most alert rules.
pub const MAX_ALERTS: usize = 32;
/// Longest name, characters.
const MAX_NAME: usize = 64;
/// Longest signal, device, channel or profile name, characters.
const MAX_TEXT: usize = 128;
/// Most channels one "stalled", "no_control" or "slower" rule names.
const MAX_CHANNELS: usize = 32;
/// The longest wait before an alert starts, seconds.
const MAX_FOR_S: f64 = 3600.0;
/// A rule that shuts down or suspends must hold at least this long, seconds.
pub const MIN_POWER_FOR_S: f64 = 5.0;
/// The countdown before shutting down or suspending, seconds.
pub const COUNTDOWN_S: (f64, f64) = (10.0, 600.0);
/// The largest limit either way, and the largest hysteresis.
const MAX_LIMIT: f64 = 1_000_000.0;
const MAX_HYSTERESIS: f64 = 1000.0;
/// A value counts while it is at most this old (as a fan curve's input).
const MAX_AGE: Duration = Duration::from_secs(3);
/// How many log entries are kept.
const LOG_LEN: usize = 100;
/// How long the live view still lists an alert that ended (`ended`): the tray app
/// looks every 10 s, and says so of one that came and went in between.
const ENDED_FOR: Duration = Duration::from_secs(30);
/// An alert on again this soon after it ended is the same trouble going on: no new
/// sound (nor a new notification: the tray app's `AGAIN_S`).
const AGAIN: Duration = Duration::from_secs(120);
/// A PC still on this long after the order to shut down is news, once.
const STILL_ON_AFTER: Duration = Duration::from_secs(120);

/// What an alert watches.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Condition {
    /// `signal` above `limit` for `for_s`.
    Above,
    /// `signal` below `limit` for `for_s`.
    Below,
    /// `signal` without a plausible value for `for_s`.
    Lost,
    /// A fan or pump (one of `channels`, or any) stalled for `for_s`.
    Stalled,
    /// A fan or pump (one of `channels`, or any) whose speed Candela should set but
    /// can't for `for_s`: its controller is gone, doesn't answer or refuses it.
    NoControl,
    /// A fan or pump (one of `channels`, or any) clearly slower than its test run
    /// measured it at the same duty, for a minute (`fans::measured`) and then `for_s`.
    /// In no default rule: whoever measures the fans adds it.
    Slower,
    /// The CPU, the graphics card or the coolant (or a temperature the curves
    /// follow) at its critical level of Cooling › Safety for `for_s`, whether
    /// Candela runs a fan or not (`fans::too_hot`). Never shuts down or suspends for
    /// the CPU alone (`engine.rs`).
    Critical,
    /// A device warns of danger (`candela_core::Weight`: too much current in a
    /// power pin, a cooler that doesn't take the speeds, hot liquid, a pump fault)
    /// for `for_s`. Its driver's sentence is the alert's text.
    Danger,
}

/// What an alert does to the PC once its countdown runs out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PowerAction {
    #[default]
    None,
    Shutdown,
    Suspend,
}

impl PowerAction {
    /// "Shuts the PC down", for sentences.
    fn says(self) -> &'static str {
        match self {
            Self::None => "does nothing",
            Self::Shutdown => "shuts the PC down",
            Self::Suspend => "puts the PC to sleep",
        }
    }
}

/// A fan channel a "stalled", "no_control" or "slower" rule watches.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelRef {
    pub device: String,
    pub channel: String,
}

fn yes() -> bool {
    true
}
fn d_for() -> f64 {
    10.0
}
fn d_hysteresis() -> f64 {
    2.0
}
fn d_countdown() -> f64 {
    60.0
}
fn d_sound() -> String {
    crate::sounds::WINDOWS.into()
}
fn d_sound_volume() -> u8 {
    crate::sounds::VOLUME
}

/// One alert rule, as `config.json` keeps it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AlertRule {
    /// `a1`, `a2`, ... given when the rule is added.
    #[serde(default)]
    pub id: String,
    pub name: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    pub when: Condition,
    /// The signal of `above`, `below` and `lost` (`cpu.temp`, `sensor:<id>`).
    #[serde(default)]
    pub signal: String,
    /// The limit of `above` and `below`, in the signal's unit.
    #[serde(default)]
    pub limit: f64,
    /// How long the condition must hold before the alert starts, seconds.
    #[serde(default = "d_for")]
    pub for_s: f64,
    /// How far back past the limit the value must come before the alert ends.
    #[serde(default = "d_hysteresis")]
    pub hysteresis: f64,
    /// The channels of `stalled`, `no_control` and `slower`; none for every fan and pump.
    #[serde(default)]
    pub channels: Vec<ChannelRef>,
    /// Shown in the website and the tray while on.
    #[serde(default = "yes")]
    pub notify: bool,
    /// What it sounds like when it comes on, if it notifies: Windows' own sound with
    /// the notification (`windows`), `none`, or one Candela plays (`sounds.rs`).
    #[serde(default = "d_sound", deserialize_with = "crate::sounds::setting")]
    pub sound: String,
    /// The volume of one Candela plays, percent.
    #[serde(default = "d_sound_volume")]
    pub sound_volume: u8,
    /// The profile to run while it is on.
    #[serde(default)]
    pub profile: Option<String>,
    #[serde(default)]
    pub power: PowerAction,
    /// The countdown before `power`, seconds.
    #[serde(default = "d_countdown")]
    pub countdown_s: f64,
}

impl AlertRule {
    /// Whether a rule on fans and pumps watches this channel.
    fn watches(&self, device: &str, channel: &str) -> bool {
        self.channels.is_empty() || self.channels.iter().any(|c| c.device == device && c.channel == channel)
    }

    /// What's wrong with it, for people.
    pub fn check(&self) -> Result<(), String> {
        let name = self.name.trim();
        if name.is_empty() || name.chars().count() > MAX_NAME {
            return Err(format!("the name must be 1 to {MAX_NAME} characters"));
        }
        let text_ok = |s: &str| !s.trim().is_empty() && s.chars().count() <= MAX_TEXT;
        match self.when {
            Condition::Above | Condition::Below | Condition::Lost if !text_ok(&self.signal) => {
                return Err("choose the sensor it watches".into());
            }
            Condition::Above | Condition::Below => {
                if !self.limit.is_finite() || self.limit.abs() > MAX_LIMIT {
                    return Err("the limit must be a number".into());
                }
                if !(0.0..=MAX_HYSTERESIS).contains(&self.hysteresis) {
                    return Err(format!("the hysteresis must be 0 to {MAX_HYSTERESIS}"));
                }
            }
            Condition::Stalled | Condition::NoControl | Condition::Slower => {
                if self.channels.len() > MAX_CHANNELS
                    || self.channels.iter().any(|c| !text_ok(&c.device) || !text_ok(&c.channel))
                {
                    return Err(format!("at most {MAX_CHANNELS} fans or pumps, each with its device and channel"));
                }
            }
            Condition::Lost | Condition::Critical | Condition::Danger => {}
        }
        if !(0.0..=MAX_FOR_S).contains(&self.for_s) {
            return Err(format!("the time must be 0 to {MAX_FOR_S} seconds"));
        }
        if !(COUNTDOWN_S.0..=COUNTDOWN_S.1).contains(&self.countdown_s) {
            return Err(format!(
                "the countdown must be {} to {} seconds",
                COUNTDOWN_S.0, COUNTDOWN_S.1
            ));
        }
        if self.power != PowerAction::None && self.for_s < MIN_POWER_FOR_S {
            return Err(format!(
                "a rule that {} must hold for at least {MIN_POWER_FOR_S} seconds, so one bad reading can't do it",
                self.power.says()
            ));
        }
        if let Some(p) = &self.profile
            && !text_ok(p)
        {
            return Err("choose the profile it switches to, or none".into());
        }
        Ok(())
    }
}

/// The rules a configuration without any gets: notifications only.
pub fn default_rules() -> Vec<AlertRule> {
    vec![
        default_rule("a1", &words::STOPPED, Condition::Stalled, 5.0),
        default_rule("a2", &words::CRITICAL, Condition::Critical, 0.0),
        wireview_rule("a3"),
        no_control_rule("a4"),
    ]
}

/// A rule that only notifies. It is saved by its English name, whatever the language
/// ([`words::name`]).
fn default_rule(id: &str, name: &Text, when: Condition, for_s: f64) -> AlertRule {
    AlertRule {
        id: id.into(),
        name: Lang::En.of_text(name).into(),
        enabled: true,
        when,
        signal: String::new(),
        limit: 0.0,
        for_s,
        hysteresis: d_hysteresis(),
        channels: Vec::new(),
        notify: true,
        sound: d_sound(),
        sound_volume: d_sound_volume(),
        profile: None,
        power: PowerAction::None,
        countdown_s: d_countdown(),
    }
}

/// The WireView reports a fault itself (over-current, too hot, ...): its signal is
/// 1 meanwhile, else 0. Without a WireView it has no value, and nothing alerts.
fn wireview_rule(id: &str) -> AlertRule {
    AlertRule {
        signal: WIREVIEW_FAULT.into(),
        limit: 0.5,
        hysteresis: 0.5,
        ..default_rule(id, &words::WIREVIEW, Condition::Above, 0.0)
    }
}

/// Fans and pumps Candela can't control. A controller that stops answering for a
/// moment, or comes back when it is opened again (a first try after 30 s at the
/// latest, see `devices/worker.rs`), alerts nobody.
fn no_control_rule(id: &str) -> AlertRule {
    default_rule(id, &words::CONTROL_LOST, Condition::NoControl, 45.0)
}

const WIREVIEW_FAULT: &str = "wireview.fault";

/// Format 2 to 3 of the configuration: the WireView's alert came to the default
/// rules, so a file that has rules gets it once.
pub fn migrate(file: Value) -> Value {
    with_rule(file, wireview_rule, |r| r["signal"] == WIREVIEW_FAULT)
}

/// Format 3 to 4: so did the alert on fans and pumps Candela can't control.
pub fn migrate_no_control(file: Value) -> Value {
    with_rule(file, no_control_rule, |r| r["when"] == json!(Condition::NoControl))
}

/// `file` with the rule `new` makes for an id added to its rules, if it has rules,
/// room for one more and none like it (`has`).
fn with_rule(mut file: Value, new: fn(&str) -> AlertRule, has: impl Fn(&Value) -> bool) -> Value {
    if let Some(rules) = file.get_mut("alerts").and_then(Value::as_array_mut)
        && rules.len() < MAX_ALERTS
        && !rules.iter().any(has)
    {
        let id = (1..).map(|n| format!("a{n}")).find(|id| !rules.iter().any(|r| r["id"] == **id));
        rules.extend(id.and_then(|id| serde_json::to_value(new(&id)).ok()));
    }
    file
}

/// The id for a new rule: one more than the highest `a<n>`.
fn next_id(rules: &[AlertRule]) -> String {
    let n = rules
        .iter()
        .filter_map(|r| r.id.strip_prefix('a')?.parse::<u32>().ok())
        .max()
        .unwrap_or(0);
    format!("a{}", n + 1)
}

/// Checks a whole list before it is saved: each rule, unique ids, and profiles
/// that exist (`profile_exists`).
pub(crate) fn check_all(rules: &[AlertRule], profile_exists: impl Fn(&str) -> bool) -> Result<(), String> {
    for r in rules {
        r.check().map_err(|e| format!("{}: {e}", r.name.trim()))?;
        if let Some(p) = &r.profile
            && !profile_exists(p)
        {
            return Err(format!("{}: there is no profile {p:?}", r.name.trim()));
        }
    }
    check_list(rules)
}

/// What a list must be as a whole: at most [`MAX_ALERTS`] and unique ids. One rule that
/// no longer passes its own check (an older one on a value it may not watch) doesn't
/// stop changes to the others: it shows what it needs.
pub(crate) fn check_list(rules: &[AlertRule]) -> Result<(), String> {
    if rules.len() > MAX_ALERTS {
        return Err(format!("at most {MAX_ALERTS} alerts"));
    }
    let mut ids = HashSet::new();
    for r in rules {
        if r.id.is_empty() || r.id.len() > 16 || !ids.insert(r.id.as_str()) {
            return Err(format!("{}: its id {:?} isn't valid or is taken", r.name.trim(), r.id));
        }
    }
    Ok(())
}

/// One line of the alerts' log.
#[derive(Clone, Debug, Serialize)]
pub struct LogEntry {
    /// Unix time, milliseconds.
    pub at_ms: u64,
    /// The rule's id, and its name as it was said.
    pub alert: String,
    pub name: String,
    /// `started`, `ended`, `countdown`, `stopped`, `cancelled`, `waiting` (a shutdown
    /// waits for a screen's memory), `shutdown`, `suspend`, `failed` or `still_on`
    /// (the PC runs [`STILL_ON_AFTER`] the order to shut down).
    pub what: &'static str,
    pub text: String,
}

/// An alert as the live view shows it: on, or ended a moment ago.
struct Shown {
    since: Instant,
    joined: Option<Instant>,
    ended: Option<Instant>,
    view: Value,
    /// Its text with what to do now ([`advice`]), shown while it is on.
    advised: Option<String>,
    /// Of a kind the on-screen display shows even while it is off ([`grave`]).
    grave: bool,
}

impl Shown {
    /// What it says: with what to do now while it is on.
    fn text(&self) -> Option<String> {
        let advised = self.advised.clone().filter(|_| self.ended.is_none());
        advised.or_else(|| self.view["text"].as_str().map(str::to_string))
    }
}

/// A shutdown whose countdown ran out while a screen's memory was written: it waits
/// for the write ([`crate::lcd::LcdManager::flash_busy`]).
struct Held {
    rule: AlertRule,
    since: Instant,
}

/// The order to shut down, and what the system answered, to tell once when the PC
/// is still on [`STILL_ON_AFTER`] it.
struct Ordered {
    rule: AlertRule,
    at: Instant,
    answer: Result<(), String>,
}

/// The alerts' state in the service.
pub struct AlertService {
    engine: Mutex<engine::Engine>,
    /// What turns the PC off: the real thing, the demo's log, a test's fake.
    power: Mutex<Arc<dyn power::Power>>,
    log: Mutex<VecDeque<LogEntry>>,
    /// The log was filled from the history after a start ([`restore_log`]).
    restored: AtomicBool,
    /// The profile an alert asks for now, with the alert's name as it is said.
    profile: Mutex<Option<(String, String)>>,
    /// A profile that couldn't be started, so that is logged once.
    failed: Mutex<Option<String>>,
    /// The alerts on in the last round, and those that ended in the last
    /// [`ENDED_FOR`].
    shown: Mutex<Vec<Shown>>,
    /// The alerts that notify and are on (`None`), and when one that isn't any more
    /// ended: whether it is news when one starts ([`AGAIN`]).
    heard: Mutex<HashMap<String, Option<Instant>>>,
    /// How often a rule was changed, turned off or deleted while its alert was on, by
    /// its id: the next time it comes on is news, for the tray app's notifications too.
    edits: Mutex<HashMap<String, u32>>,
    /// The latest `live_view`, made each round.
    live: Mutex<Value>,
    /// When the last round ran, to notice a sleep no notice told of.
    last_round: Mutex<Option<Instant>>,
    /// A shutdown that waits for a screen's memory to be written.
    held: Mutex<Option<Held>>,
    /// The last order to shut down, until it is [`STILL_ON_AFTER`] old.
    ordered: Mutex<Option<Ordered>>,
    /// The desktop notifications sent ([`desktop`]), as "title: text".
    #[cfg(test)]
    pub notified: Mutex<Vec<String>>,
}

impl AlertService {
    /// `demo`: shutting down or suspending is only logged.
    pub fn new(demo: bool) -> Self {
        Self {
            engine: Mutex::default(),
            power: Mutex::new(power::for_service(demo)),
            log: Mutex::default(),
            restored: AtomicBool::new(false),
            profile: Mutex::default(),
            failed: Mutex::default(),
            shown: Mutex::default(),
            heard: Mutex::default(),
            edits: Mutex::default(),
            live: Mutex::new(json!({ "language": Lang::En.tag(), "active": [], "ended": [], "countdown": null })),
            last_round: Mutex::default(),
            held: Mutex::default(),
            ordered: Mutex::default(),
            #[cfg(test)]
            notified: Mutex::default(),
        }
    }

    /// Replaces what turns the PC off (tests).
    #[cfg(test)]
    pub fn set_power(&self, p: Arc<dyn power::Power>) {
        *lock(&self.power) = p;
    }

    fn record(&self, lang: Lang, rule: &AlertRule, what: &'static str, text: String) {
        let at_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64);
        let mut log = lock(&self.log);
        log.push_back(LogEntry {
            at_ms,
            alert: rule.id.clone(),
            name: words::name(lang, rule),
            what,
            text,
        });
        while log.len() > LOG_LEN {
            log.pop_front();
        }
    }
}

/// How far back the log looks in the history after a start.
const RESTORE_BACK_MS: i64 = 30 * 24 * 3600 * 1000;

/// After a start (also one after a shutdown an alert caused) the log shows what the
/// history kept of the alerts, once the history is open. Older than what was logged
/// since; texts said in the language of then.
fn restore_log(state: &AppState, lang: Lang) {
    let service = &state.alerts;
    if service.restored.load(Ordering::Relaxed) || !state.history.is_open() {
        return;
    }
    service.restored.store(true, Ordering::Relaxed);
    let now = crate::history::now_ms();
    let kinds = [crate::history::EventKind::Alert];
    let (events, _) = state.history.events_between(now - RESTORE_BACK_MS, now, Some(&kinds), LOG_LEN);
    let rules = lock(&state.config).alerts.clone();
    let mut log = lock(&service.log);
    let first = log.front().map(|e| e.at_ms);
    let mut kept: Vec<LogEntry> = Vec::new();
    for e in events {
        let at_ms = u64::try_from(e.t).unwrap_or(0);
        if first.is_some_and(|f| at_ms >= f) {
            continue;
        }
        let what = match e.what.as_str() {
            "raised" => "started",
            "cleared" => "ended",
            "waiting" => "waiting",
            "shutdown" => "shutdown",
            "suspend" => "suspend",
            "still_on" => "still_on",
            _ => continue,
        };
        let id = e.subject.unwrap_or_default();
        let name = rules.iter().find(|r| r.id == id).map_or_else(|| id.clone(), |r| words::name(lang, r));
        let text = unnamed(&e.text, &name);
        kept.push(LogEntry { at_ms, alert: id, name, what, text });
    }
    for e in kept.into_iter().rev() {
        log.push_front(e);
    }
    while log.len() > LOG_LEN {
        log.pop_front();
    }
}

/// The history's text of an alert without the name in front ("Pump stopped: …"),
/// where it has the name it has now.
fn unnamed(text: &str, name: &str) -> String {
    for pattern in words::NAMED.iter().chain(words::ENDED.iter()) {
        let prefix = pattern.split("{text}").next().unwrap_or("").replace("{name}", name);
        if let Some(rest) = text.strip_prefix(&prefix).filter(|_| !prefix.is_empty()) {
            return rest.to_string();
        }
    }
    text.to_string()
}

/// Starts the alerts thread: a round every second until shutdown.
pub fn spawn(state: Arc<AppState>) {
    let result = std::thread::Builder::new()
        .name("alerts".into())
        .spawn(move || {
            let mut guard = crate::supervise::Guard::new("the alerts thread");
            while !state.shutdown.load(Ordering::Relaxed) {
                let started = Instant::now();
                let round = guard.run(|| tick(&state));
                let deadline = started + round.err().unwrap_or(Duration::from_secs(1));
                state.shutdown.wait_until(deadline);
            }
        });
    if let Err(e) = result {
        tracing::error!("cannot start the alerts thread: {e}");
    }
}

/// Rounds come every second: one this long after the last means the PC slept
/// (where the clock counts through sleep) or the thread hung.
const WAKE_GAP: Duration = Duration::from_secs(20);

/// One round now.
pub fn tick(state: &Arc<AppState>) {
    let now = Instant::now();
    // The wake notice may come after this round: a countdown must not run out on
    // the time asleep meanwhile.
    let last = lock(&state.alerts.last_round).replace(now);
    if last.is_some_and(|t| now.saturating_duration_since(t) >= WAKE_GAP) {
        woke(state);
    }
    offered::look(state);
    // (The language first: `restore_log` takes the configuration's lock itself.)
    let lang = Lang::of_screen(&lock(&state.config));
    restore_log(state, lang);
    if tick_at(state, now, state.started.elapsed()) {
        // Over the game also while the display is off or hidden.
        crate::osd::alert_apart(state);
    }
}

/// The PC woke up: a shutdown or suspend counting down stops, and starts over only
/// once its alert is still on with fresh readings (see `engine.rs`).
pub fn woke(state: &AppState) {
    lock(&state.alerts.engine).woke();
}

/// The fan and pump channels stalled now.
fn stalled_channels(state: &AppState) -> Vec<(String, String, String)> {
    let mut stalled: Vec<(String, String)> = state
        .fans
        .live_summary()
        .iter()
        .filter(|c| c["state"] == "stalled")
        .filter_map(|c| Some((c["device"].as_str()?.to_string(), c["channel"].as_str()?.to_string())))
        .collect();
    // A pump its cooler reports failing, whatever its speed says.
    let failing: Vec<(String, Option<String>)> = state
        .devices
        .snapshot()
        .iter()
        .filter(|s| s.status.warning_weight == candela_core::Weight::PumpFault)
        .map(|s| (s.info.id.clone(), s.fan_channels.iter().find(|c| c.kind == candela_core::FanKind::Pump).map(|c| c.id.clone())))
        .collect();
    let channels = with_failing_pumps(&mut stalled, &failing);
    let mut out = named(state, stalled);
    // A cooler whose pump has modes, not a channel: "Pump (iCUE H150i)".
    let names = if channels.is_empty() { Vec::new() } else { crate::fans::channel_names(state, &channels) };
    for ((device, channel), (_, device_name)) in channels.into_iter().zip(names) {
        out.push((device, channel, format!("Pump ({device_name})")));
    }
    out
}

/// The channel a pump fault is told for on a cooler whose pump is no fan channel.
const PUMP: &str = "pump";

/// Adds the pumps that `failing` devices report failing (device id, its pump's fan
/// channel) to `stalled`, once each. Returns those of coolers whose pump is no fan
/// channel, as [`PUMP`].
fn with_failing_pumps(stalled: &mut Vec<(String, String)>, failing: &[(String, Option<String>)]) -> Vec<(String, String)> {
    let mut apart = Vec::new();
    for (device, pump) in failing {
        match pump {
            Some(c) if !stalled.iter().any(|(d, s)| d == device && s == c) => stalled.push((device.clone(), c.clone())),
            Some(_) => {}
            None => apart.push((device.clone(), PUMP.to_string())),
        }
    }
    apart
}

/// The devices whose warning tells of danger now, with the user's names for them.
fn dangers(state: &AppState) -> Vec<engine::Danger> {
    let snaps = state.devices.snapshot();
    let cfg = lock(&state.config);
    let named = |s: &crate::devices::DeviceSnapshot| cfg.devices.get(&s.info.id).and_then(|d| d.name.clone());
    snaps
        .iter()
        .filter(|s| !s.status.warning_weight.is_hint())
        .filter_map(|s| {
            Some(engine::Danger {
                device: s.info.id.clone(),
                device_name: named(s).unwrap_or_else(|| s.info.name.clone()),
                text: s.status.warning.clone()?,
            })
        })
        .collect()
}

/// Fan and pump channels with their names, "Pump (iCUE H150i)".
fn named(state: &AppState, channels: Vec<(String, String)>) -> Vec<(String, String, String)> {
    if channels.is_empty() {
        return Vec::new();
    }
    let names = crate::fans::channel_names(state, &channels);
    channels
        .into_iter()
        .zip(names)
        .map(|((d, c), (name, device_name))| (d, c, format!("{name} ({device_name})")))
        .collect()
}

/// The fan and pump channels Candela can't control now though it should.
fn fan_faults(state: &AppState) -> Vec<engine::Fault> {
    fan_faults_with(state, crate::fans::missing_now(state))
}

/// [`fan_faults`] with the controllers `missing` now.
fn fan_faults_with(state: &AppState, missing: Vec<crate::fans::Missing>) -> Vec<engine::Fault> {
    let (channels, whys): (Vec<_>, Vec<_>) = state.fans.faults().into_iter().unzip();
    let mut out: Vec<engine::Fault> = if channels.is_empty() {
        Vec::new()
    } else {
        let names = crate::fans::channel_names(state, &channels);
        channels
            .into_iter()
            .zip(names)
            .zip(whys)
            .map(|(((device, channel), (name, device_name)), why)| engine::Fault {
                device,
                channel,
                name,
                device_name,
                why,
            })
            .collect()
    };
    // A controller that isn't found or never opened has no channels in the status.
    for m in missing {
        for (channel, label, _) in m.channels.into_iter().filter(|c| c.2) {
            out.push(engine::Fault {
                device: m.device.clone(),
                name: label.unwrap_or_else(|| channel.clone()),
                channel,
                device_name: m.device_name.clone(),
                why: m.error.clone().unwrap_or_else(|| crate::fans::NOT_FOUND.into()),
            });
        }
    }
    out
}

/// Whether a signal is a sensor of a device or screen handed back
/// (`crate::handback`), or taken back less than [`engine::LOST_GRACE`] ago: the
/// device's sensors (`sensor:<device id>/…`) and the screen's readings. Also one that
/// a game's rule stops by keeping Candela off PawnIO, while it does and as long after.
fn quiet_signals(state: &AppState, now: Instant) -> Box<dyn Fn(&str) -> bool + '_> {
    use crate::handback::Kind;
    let quiet = state.hand_back.quiet(now, engine::LOST_GRACE);
    let kernel = state.fans.kernel_paused(now, engine::LOST_GRACE);
    if quiet.is_empty() && !kernel {
        return Box::new(|_| false);
    }
    let devices: Vec<String> = quiet
        .iter()
        .filter(|(k, _)| *k == Kind::Device)
        .map(|(_, id)| format!("sensor:{id}/"))
        .collect();
    let readings: HashSet<String> = if quiet.is_empty() {
        HashSet::new()
    } else {
        state
            .lcds
            .snapshot()
            .into_iter()
            .filter(|s| quiet.contains(&(Kind::Screen, s.id.clone())))
            .flat_map(|s| s.readings.into_iter().map(|(name, _)| name))
            .collect()
    };
    Box::new(move |s: &str| {
        readings.contains(s) || devices.iter().any(|d| s.starts_with(d.as_str())) || (kernel && state.fans.read_through_kernel(s))
    })
}

/// One round at `now`, the service having run `uptime`. True when an alert of a
/// grave kind came on, or a countdown started: news for the on-screen display.
fn tick_at(state: &AppState, now: Instant, uptime: Duration) -> bool {
    let (rules, demo, lang) = {
        let cfg = lock(&state.config);
        (cfg.alerts.clone(), state.overrides.demo(&cfg), Lang::of_screen(&cfg))
    };
    let on = |c: Condition| rules.iter().any(|r| r.enabled && r.when == c);
    let wanted: HashSet<&str> = rules
        .iter()
        .filter(|r| r.enabled && matches!(r.when, Condition::Above | Condition::Below | Condition::Lost))
        .map(|r| r.signal.as_str())
        .collect();
    let values: HashMap<&str, f64> = {
        let bus = lock(&state.signals);
        wanted
            .iter()
            .filter_map(|s| bus.get_fresh(s, MAX_AGE).map(|v| (*s, f64::from(v))))
            .collect()
    };
    let temperature: Box<dyn Fn(&str) -> bool> = if wanted.is_empty() {
        Box::new(|_| false)
    } else {
        Box::new(crate::fans::temperature_check(state))
    };
    let stalled = if on(Condition::Stalled) {
        stalled_channels(state)
    } else {
        Vec::new()
    };
    let faults = if on(Condition::NoControl) {
        fan_faults(state)
    } else {
        Vec::new()
    };
    let slower = if on(Condition::Slower) {
        named(state, state.fans.slower())
    } else {
        Vec::new()
    };
    let critical = if on(Condition::Critical) {
        crate::fans::too_hot(state)
    } else {
        crate::fans::forget_heat(state);
        Vec::new()
    };
    let dangers = if on(Condition::Danger) {
        dangers(state)
    } else {
        Vec::new()
    };
    let quiet = quiet_signals(state, now);
    let world = engine::World {
        now,
        uptime,
        value: &|s: &str| values.get(s).copied(),
        temperature: &*temperature,
        stalled: &stalled,
        slower: &slower,
        faults: &faults,
        critical: &critical,
        dangers: &dangers,
        quiet: &*quiet,
    };
    let (events, profile) = {
        let mut e = lock(&state.alerts.engine);
        let events = e.step(&rules, &world);
        (events, e.profile(&rules))
    };
    let said = |name: String| rules.iter().find(|r| r.name == name).map_or(name, |r| words::name(lang, r));
    let profile = profile.map(|(name, profile)| (said(name), profile));
    let news = !events.is_empty();
    let grave_news = events.iter().any(|ev| match ev {
        engine::Event::Started { rule, .. } => rule.notify && grave(rule),
        engine::Event::Countdown { .. } => true,
        _ => false,
    });
    if !demo && wants_app(&events) {
        // The only part that shows Windows' notifications, and opens the window
        // for a countdown: also while its icon is turned off.
        crate::tray::for_alert();
    }
    for ev in events {
        let heard = sound(state, &ev, now);
        act(state, ev, now, demo, lang, heard);
    }
    let still_on = |r: &AlertRule| lock(&state.alerts.engine).active(&rules).iter().any(|a| a.rule == *r);
    follow_shutdown(state, now, &still_on, demo, lang);
    let changed = {
        let mut p = lock(&state.alerts.profile);
        let changed = *p != profile;
        *p = profile;
        changed
    };
    if changed {
        // The profile follows at once, not at the auto-profiles' next check.
        let mut failed = lock(&state.alerts.failed).take();
        crate::profiles::check(state, |p| state.game_ctx.processes.is_running(p), &mut failed);
        *lock(&state.alerts.failed) = failed;
    }
    refresh_live(state, now);
    if news {
        // The notification comes with the sound, not up to 10 s later.
        crate::tray::look();
    }
    grave_news
}

/// Whether `events` need the tray app: an alert that notifies came on, or a
/// countdown started. Not one that only switches a profile or plays a sound.
fn wants_app(events: &[engine::Event]) -> bool {
    events.iter().any(|ev| match ev {
        engine::Event::Started { rule, .. } => rule.notify,
        engine::Event::Countdown { .. } => true,
        _ => false,
    })
}

/// Whether `rule`'s alert is of a grave kind, which the on-screen display shows
/// even while it is off or hidden: a fan or pump that stopped, a part critically
/// hot, too much current in a power pin, a device that warns of danger. (A countdown is too, whatever its alert.)
fn grave(rule: &AlertRule) -> bool {
    match rule.when {
        Condition::Stalled | Condition::Critical | Condition::Danger => true,
        Condition::Above => rule.signal == offered::PIN_MAX,
        _ => false,
    }
}

/// Plays an alert's sound when it comes on, or another fan or pump joins one that is
/// on: once, not each time a fan stops and starts again and again. Whether the alert
/// that came on is news, which a desktop notification follows too.
fn sound(state: &AppState, ev: &engine::Event, now: Instant) -> bool {
    use engine::Event;
    let mut heard = lock(&state.alerts.heard);
    heard.retain(|_, ended| ended.is_none_or(|t| now.saturating_duration_since(t) <= AGAIN));
    match ev {
        Event::Started { rule, .. } => {
            let again = matches!(heard.insert(rule.id.clone(), None), Some(Some(_)));
            // Windows' own comes with its notification.
            if rule.notify && !again && rule.sound != crate::sounds::WINDOWS {
                state.sounds.play(&rule.sound, rule.sound_volume);
            }
            return !again;
        }
        // A changed rule is a new one: whoever changed it hears it.
        Event::Ended { rule, changed: true, .. } => {
            heard.remove(&rule.id);
            *lock(&state.alerts.edits).entry(rule.id.clone()).or_default() += 1;
        }
        Event::Ended { rule, .. } => {
            heard.insert(rule.id.clone(), Some(now));
        }
        _ => {}
    }
    false
}

/// On Linux, the desktop's notification of an alert ([`crate::desktop_notify`]);
/// `critical` ones stay until they are closed. On Windows the tray app shows them.
fn desktop(state: &AppState, title: &str, text: &str, critical: bool, demo: bool) {
    #[cfg(test)]
    lock(&state.alerts.notified).push(format!("{title}: {text}{}", if critical { " (stays)" } else { "" }));
    #[cfg(all(target_os = "linux", not(test)))]
    if !demo {
        crate::desktop_notify::send(title, text, critical);
    }
    let _ = (state, title, text, critical, demo);
}

/// Logs an event (in English), says it in `lang` and carries its action out; `news`:
/// an alert that came on hasn't been seen lately ([`sound`]).
fn act(state: &AppState, ev: engine::Event, now: Instant, demo: bool, lang: Lang, news: bool) {
    use engine::Event;
    let service = &state.alerts;
    let history = |what: &str, text: String, rule: &AlertRule| {
        state.history.event(crate::history::EventKind::Alert, what, text, Some(&rule.id));
    };
    let named = |rule: &AlertRule, text: &str| {
        lang.say(&words::NAMED, &[("name", &words::name(lang, rule)), ("text", text)])
    };
    match ev {
        Event::Started { rule, seen } => {
            let text = |lang: Lang| {
                let text = started_text(state, lang, &rule, &seen);
                match rule.profile.as_deref().filter(|p| !p.trim().is_empty()) {
                    Some(p) => lang.say(&words::WITH_PROFILE, &[("text", &text), ("profile", p)]),
                    None => text,
                }
            };
            tracing::warn!("alert {:?}: {:?}", rule.name, text(Lang::En));
            history("raised", named(&rule, &text(lang)), &rule);
            if rule.notify && news && cfg!(target_os = "linux") {
                desktop(state, &words::name(lang, &rule), &text(lang), grave(&rule), demo);
            }
            service.record(lang, &rule, "started", text(lang));
        }
        Event::Ended { rule, last, changed } => {
            let text = |lang: Lang| {
                if changed { lang.of_text(&words::CHANGED).into() } else { ended_text(state, lang, &rule, last) }
            };
            tracing::info!("alert {:?} ended: {:?}", rule.name, text(Lang::En));
            let (name, said) = (words::name(lang, &rule), text(lang));
            history("cleared", lang.say(&words::ENDED, &[("name", &name), ("text", &said)]), &rule);
            service.record(lang, &rule, "ended", said);
        }
        Event::Countdown { rule, seconds } => {
            let said = if rule.power == PowerAction::Suspend { words::SLEEP_IN } else { words::SHUTDOWN_IN };
            let text = |lang: Lang| lang.say(&said, &[("time", &words::seconds(lang, seconds))]);
            tracing::warn!("alert {:?}: {:?}", rule.name, text(Lang::En));
            // A countdown must be seen: it stays on the desktop until it is closed.
            if cfg!(target_os = "linux") {
                desktop(state, &words::name(lang, &rule), &text(lang), true, demo);
            }
            service.record(lang, &rule, "countdown", text(lang));
        }
        Event::Stopped { rule, woke, cpu } => {
            let text = if woke {
                words::WOKE
            } else if cpu {
                words::ONLY_CPU
            } else {
                words::STAYS_ON
            };
            tracing::info!("alert {:?}: {}", rule.name, Lang::En.of_text(&text));
            service.record(lang, &rule, "stopped", lang.of_text(&text).into());
        }
        Event::Power { rule, action: PowerAction::Shutdown } if state.lcds.flash_busy() => {
            // A forced end can't be refused: cut off, the screen would be left without
            // firmware. It waits for the write (`follow_shutdown`).
            let minutes = crate::lcd::FLASH_WAIT.as_secs().div_ceil(60) as f64;
            let text = |lang: Lang| lang.say(&words::WAITS_FOR_SCREEN, &[("time", &lang.value(minutes, "min"))]);
            tracing::warn!("alert {:?}: {:?}", rule.name, text(Lang::En));
            history("waiting", named(&rule, &text(lang)), &rule);
            service.record(lang, &rule, "waiting", text(lang));
            *lock(&service.held) = Some(Held { rule, since: now });
        }
        Event::Power { rule, action } => power_off(state, &rule, action, now, demo, lang),
    }
}

/// Shuts the PC down or suspends it for the alert of `rule`, now.
fn power_off(state: &AppState, rule: &AlertRule, action: PowerAction, now: Instant, demo: bool, lang: Lang) {
    let service = &state.alerts;
    let (what, said) = match action {
        PowerAction::Suspend => ("suspend", words::SLEEP_NOW),
        _ => ("shutdown", words::SHUTDOWN_NOW),
    };
    let text = |lang: Lang| {
        let said = lang.of_text(&said);
        if demo { lang.say(&words::DEMO_ONLY, &[("text", said)]) } else { said.into() }
    };
    tracing::warn!("alert {:?}: {:?}", rule.name, text(Lang::En));
    let named = lang.say(&words::NAMED, &[("name", &words::name(lang, rule)), ("text", &text(lang))]);
    state.history.event(crate::history::EventKind::Alert, what, named, Some(&rule.id));
    // Before the PC goes off, what the history holds goes to its files.
    state.history.write_now();
    service.record(lang, rule, what, text(lang));
    // The demo mode never turns the PC off, whatever it was started with.
    let power: Arc<dyn power::Power> = if demo {
        Arc::new(power::LogOnly)
    } else {
        Arc::clone(&*lock(&service.power))
    };
    let answer = power::run(power.as_ref(), action);
    if let Err(e) = &answer {
        tracing::error!("alert {:?}: {e}", rule.name);
        // (Windows' own words.)
        service.record(lang, rule, "failed", e.clone());
    }
    // Only a real order can leave the PC on (sleep returns once it is awake again).
    if action == PowerAction::Shutdown && !demo {
        *lock(&service.ordered) = Some(Ordered { rule: rule.clone(), at: now, answer });
    }
}

/// What follows a shutdown: one that waits for a screen's memory happens once the
/// write has ended or [`crate::lcd::FLASH_WAIT`] has passed, if its alert is still on
/// (`still_on`); and a PC still on [`STILL_ON_AFTER`] the order says so, once.
fn follow_shutdown(state: &AppState, now: Instant, still_on: &dyn Fn(&AlertRule) -> bool, demo: bool, lang: Lang) {
    let service = &state.alerts;
    let held = {
        let mut held = lock(&service.held);
        let due = held.as_ref().is_some_and(|h| {
            !still_on(&h.rule)
                || !state.lcds.flash_busy()
                || now.saturating_duration_since(h.since) >= crate::lcd::FLASH_WAIT
        });
        if due { held.take() } else { None }
    };
    if let Some(h) = held {
        if still_on(&h.rule) {
            if state.lcds.flash_busy() {
                tracing::warn!("the screen's memory is still being written after the wait: shutting down now");
            }
            power_off(state, &h.rule, PowerAction::Shutdown, now, demo, lang);
        } else {
            let text = words::HELD_ENDED;
            tracing::info!("alert {:?}: {}", h.rule.name, Lang::En.of_text(&text));
            service.record(lang, &h.rule, "stopped", lang.of_text(&text).into());
        }
    }
    let ordered = {
        let mut ordered = lock(&service.ordered);
        let due = ordered.as_ref().is_some_and(|o| now.saturating_duration_since(o.at) >= STILL_ON_AFTER);
        if due { ordered.take() } else { None }
    };
    if let Some(o) = ordered {
        let minutes = STILL_ON_AFTER.as_secs().div_ceil(60) as f64;
        let text = |lang: Lang| {
            let time = lang.value(minutes, "min");
            match &o.answer {
                Ok(()) => lang.say(&words::STILL_ON, &[("time", &time)]),
                Err(e) => lang.say(&words::STILL_ON_REFUSED, &[("time", &time), ("answer", e)]),
            }
        };
        tracing::warn!("alert {:?}: {:?}", o.rule.name, text(Lang::En));
        let named = lang.say(&words::NAMED, &[("name", &words::name(lang, &o.rule)), ("text", &text(lang))]);
        state.history.event(crate::history::EventKind::Alert, "still_on", named, Some(&o.rule.id));
        service.record(lang, &o.rule, "still_on", text(lang));
    }
}

/// A signal's name for people and its unit: "CPU temperature", "°C". A sensor, and a
/// reading the user made, has the name it was given.
fn describe(state: &AppState, lang: Lang, signal: &str) -> (String, String) {
    if let Some(id) = crate::calculated::calc_id(signal) {
        let name = lock(&state.config)
            .calculated_sensors
            .iter()
            .find(|d| d.id == id)
            .map(|d| d.name.clone());
        let unit = lock(&state.calculated)
            .outcomes()
            .get(id)
            .map(|o| o.unit.clone())
            .unwrap_or_default();
        return (name.unwrap_or_else(|| signal.to_string()), unit);
    }
    if let Some(id) = signal.strip_prefix("sensor:")
        && let Some((e, _)) = lock(&state.sensors).entries.get(id)
    {
        let r = &e.reading;
        return (format!("{} {}", r.hardware, r.label), r.unit.clone());
    }
    candela_sensors::alias_catalog()
        .into_iter()
        .chain(state.lcds.reading_catalog())
        .find(|d| d.name == signal)
        .map_or_else(
            || (signal.to_string(), String::new()),
            |d| (words::signal(lang, signal).map_or(d.description, str::to_string), d.unit),
        )
}

/// "CPU temperature at 96 °C, above 90 °C for 10 s": what an alert on a value says of
/// `name` at `value`, both written out, beyond the limit.
fn beyond_text(lang: Lang, rule: &AlertRule, name: &str, value: &str, limit: &str) -> String {
    let (at_once, held) = match rule.when {
        Condition::Below => (words::BELOW, words::BELOW_FOR),
        _ => (words::ABOVE, words::ABOVE_FOR),
    };
    let text = if rule.for_s > 0.0 { held } else { at_once };
    let time = words::seconds(lang, rule.for_s);
    lang.say(&text, &[("name", name), ("value", value), ("limit", limit), ("time", &time)])
}

/// The WireView's own alert: its signal only says that there is a fault, by a 1.
fn on_wireview_fault(rule: &AlertRule) -> bool {
    rule.when == Condition::Above && rule.signal == WIREVIEW_FAULT
}

/// What the WireView says is wrong now: "over-current at the graphics card's power
/// connector".
fn wireview_text(state: &AppState, lang: Lang) -> String {
    let sensors = lock(&state.sensors);
    let status = sensors
        .entries
        .iter()
        .find(|(id, _)| id.starts_with("wireview/") && id.ends_with("/fault_status"));
    let faults = status.map_or_else(Vec::new, |(_, (e, _))| candela_sensors::wireview_faults(e.reading.value));
    let faults: Vec<String> = faults.into_iter().map(|f| words::reason(lang, f)).collect();
    let what = if faults.is_empty() { lang.of_text(&words::A_FAULT).into() } else { faults.join(", ") };
    lang.say(&words::AT_CONNECTOR, &[("faults", &what)])
}

/// What the alert of `rule` saw when it came on.
fn started_text(state: &AppState, lang: Lang, rule: &AlertRule, seen: &engine::Seen) -> String {
    use engine::Seen;
    match (rule.when, seen) {
        _ if on_wireview_fault(rule) => wireview_text(state, lang),
        (Condition::Above | Condition::Below, Seen::Value(v)) => {
            if let Some(text) = offered::started_text(state, lang, rule, *v) {
                return text;
            }
            let (label, unit) = describe(state, lang, &rule.signal);
            beyond_text(lang, rule, &label, &lang.value(*v, &unit), &lang.value(rule.limit, &unit))
        }
        (Condition::Lost, _) => {
            let (label, _) = describe(state, lang, &rule.signal);
            let text = if rule.for_s > 0.0 { words::NO_VALUE_FOR } else { words::NO_VALUE };
            lang.say(&text, &[("name", &label), ("time", &words::seconds(lang, rule.for_s))])
        }
        (Condition::Slower, Seen::Channels(names)) if !names.is_empty() => {
            lang.say(&words::SLOWER, &[("fans", &names.join(", "))])
        }
        (_, Seen::Channels(names)) if !names.is_empty() => lang.say(&words::STANDS, &[("fans", &names.join(", "))]),
        (_, Seen::Faults(faults)) if !faults.is_empty() => {
            lang.say(&words::NO_CONTROL, &[("fans", &faults_text(lang, faults))])
        }
        (_, Seen::Dangers(dangers)) if !dangers.is_empty() => {
            let named = |d: &engine::Danger| lang.say(&words::NAMED, &[("name", &d.device_name), ("text", &d.text)]);
            dangers.iter().map(named).collect::<Vec<_>>().join("; ")
        }
        (_, Seen::TooHot(parts)) if !parts.is_empty() => {
            let name = |p: &Part| if *p == Part::Coolant { lang.of_text(&words::COOLANT) } else { p.name() };
            let parts: Vec<String> = parts.iter().map(|(p, t)| format!("{} {}", name(p), lang.value(*t, "°C"))).collect();
            // The fans at full speed only if the override is on too.
            let text = if crate::fans::full_speed(state) { words::TOO_HOT } else { words::TOO_HOT_ONLY };
            lang.say(&text, &[("parts", &parts.join(", "))])
        }
        _ => lang.of_text(&words::ON).into(),
    }
}

/// Each device once, with its channels and the reason: "Front, Rear (SL-INF Hub):
/// device disconnected; Pump (Galahad II): the device did not answer".
fn faults_text(lang: Lang, faults: &[engine::Fault]) -> String {
    let mut groups: Vec<(&engine::Fault, Vec<&str>)> = Vec::new();
    for f in faults {
        match groups.iter_mut().find(|(g, _)| g.device == f.device && g.why == f.why) {
            Some((_, names)) => names.push(&f.name),
            None => groups.push((f, vec![&f.name])),
        }
    }
    let texts: Vec<String> = groups
        .iter()
        .map(|(f, names)| {
            let why = words::reason(lang, &f.why);
            lang.say(&words::FANS_OF, &[("fans", &names.join(", ")), ("device", &f.device_name), ("why", &why)])
        })
        .collect();
    texts.join("; ")
}

/// How the alert of `rule` ended, its value `last` if it watches one.
fn ended_text(state: &AppState, lang: Lang, rule: &AlertRule, last: Option<f64>) -> String {
    let text = match rule.when {
        _ if on_wireview_fault(rule) => words::NO_FAULT,
        Condition::Above | Condition::Below => {
            if let Some(text) = offered::ended_text(lang, rule, last) {
                return text;
            }
            let (label, unit) = describe(state, lang, &rule.signal);
            return match last {
                Some(v) => lang.say(&words::BACK_AT, &[("name", &label), ("value", &lang.value(v, &unit))]),
                None => lang.say(&words::BACK, &[("name", &label)]),
            };
        }
        Condition::Lost => {
            // Without a value its device was handed back (`engine::World::quiet`).
            let text = if last.is_some() { words::VALUE_AGAIN } else { words::NOT_WATCHED };
            return lang.say(&text, &[("name", &describe(state, lang, &rule.signal).0)]);
        }
        Condition::Stalled => words::TURNS_AGAIN,
        Condition::Slower => words::AS_MEASURED,
        // (Also once its device was handed back, turned off or taken off the list.)
        Condition::NoControl => words::IN_CONTROL,
        Condition::Critical if crate::fans::heat_with_fans(state) => words::COOLED,
        Condition::Critical => words::COOLED_ONLY,
        Condition::Danger => words::NO_DANGER,
    };
    lang.of_text(&text).into()
}

/// What to do now about the alert of `rule` that saw `seen`, for Candela's own kinds
/// of trouble: a power pin or the WireView, a fan or pump stopped, a critical
/// temperature (for the processor alone: that it may be normal), a drive's health,
/// fan control lost. None for the user's own alerts on a reading.
fn advice(rule: &AlertRule, seen: &engine::Seen) -> Option<Text> {
    use engine::Seen;
    match (rule.when, seen) {
        (Condition::Above, _) => match rule.signal.as_str() {
            offered::PIN_MAX | offered::PINS_IDLE | WIREVIEW_FAULT => Some(words::DO_PLUG),
            offered::DRIVE_FAULT => Some(words::DO_BACK_UP),
            _ => None,
        },
        (Condition::Stalled, _) => Some(words::DO_STOPPED),
        (Condition::NoControl, _) => Some(words::DO_RECONNECT),
        (Condition::Critical, Seen::TooHot(parts)) if !parts.is_empty() && parts.iter().all(|(p, _)| *p == Part::Cpu) => {
            Some(words::DO_CPU)
        }
        (Condition::Critical, _) => Some(words::DO_COOL),
        _ => None,
    }
}

/// What the alert of `rule` that saw `seen` says while it is on: what it saw and,
/// for Candela's own kinds, what to do now ([`advice`]). The fact first, unless both
/// don't fit a Windows notification (many fans named): then what to do comes first.
fn advised_text(state: &AppState, lang: Lang, rule: &AlertRule, seen: &engine::Seen) -> String {
    let text = started_text(state, lang, rule, seen);
    let Some(advice) = advice(rule, seen) else {
        return text;
    };
    let advice = lang.of_text(&advice);
    if text.chars().count() + advice.chars().count() + 2 <= words::NOTIFICATION {
        return lang.say(&words::ADVISED, &[("text", &text), ("advice", advice)]);
    }
    let mut chars = text.chars();
    let text: String = chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default();
    format!("{advice} {text}")
}

/// Seconds from `then` to `now`, whole.
fn age(now: Instant, then: Instant) -> u64 {
    now.saturating_duration_since(then).as_secs()
}

/// The countdown that runs; or a shutdown whose countdown is over and that waits for a
/// screen's memory: at 0, until it happens, so that it can still be cancelled.
fn countdown_now(state: &AppState) -> Option<engine::Countdown> {
    let running = lock(&state.alerts.engine).countdown().cloned();
    running.or_else(|| {
        let held = lock(&state.alerts.held);
        held.as_ref().map(|h| engine::Countdown {
            rule: h.rule.clone(),
            action: PowerAction::Shutdown,
            started: h.since.checked_sub(Duration::from_secs_f64(h.rule.countdown_s)).unwrap_or(h.since),
            deadline: h.since,
        })
    })
}

/// Makes the live view again.
fn refresh_live(state: &AppState, now: Instant) {
    let (rules, lang) = {
        let cfg = lock(&state.config);
        (cfg.alerts.clone(), Lang::of_screen(&cfg))
    };
    let active = lock(&state.alerts.engine).active(&rules);
    let countdown = countdown_now(state);
    let edits = lock(&state.alerts.edits).clone();
    let full_speed = crate::fans::full_speed(state);
    let on: Vec<Shown> = active
        .iter()
        .map(|a| {
            let mut view = json!({
                "id": a.rule.id,
                "edits": edits.get(&a.rule.id).copied().unwrap_or(0),
                "name": words::name(lang, &a.rule),
                "when": a.rule.when,
                "text": a.seen.as_ref().map(|s| started_text(state, lang, &a.rule, s)),
                "notify": a.rule.notify,
                "sound": a.rule.sound,
                "profile": a.rule.profile,
                "power": a.rule.power,
            });
            if a.rule.when == Condition::Critical {
                // The page's banner on overheating says it only then.
                view["full_speed"] = json!(full_speed);
            }
            Shown {
                since: a.since,
                joined: a.joined,
                ended: None,
                view,
                advised: a.seen.as_ref().map(|s| advised_text(state, lang, &a.rule, s)),
                grave: grave(&a.rule),
            }
        })
        .collect();
    let mut shown = lock(&state.alerts.shown);
    let ended: Vec<Shown> = std::mem::take(&mut *shown)
        .into_iter()
        .filter(|s| !on.iter().any(|o| o.since == s.since && o.view["id"] == s.view["id"]))
        .map(|s| Shown {
            ended: s.ended.or(Some(now)),
            ..s
        })
        .filter(|s| s.ended.is_some_and(|t| now.saturating_duration_since(t) < ENDED_FOR))
        .collect();
    let views = |list: &[Shown]| -> Vec<Value> {
        list.iter()
            .map(|s| {
                let mut v = s.view.clone();
                v["text"] = json!(s.text());
                v["since_s"] = json!(age(now, s.since));
                for (key, at) in [("joined_s", s.joined), ("ended_s", s.ended)] {
                    if let Some(t) = at {
                        v[key] = json!(age(now, t));
                    }
                }
                v
            })
            .collect()
    };
    let (active, over) = (views(&on), views(&ended));
    shown.extend(on.into_iter().chain(ended));
    drop(shown);
    let countdown = countdown.map(|c| {
        json!({
            "id": c.rule.id,
            "name": words::name(lang, &c.rule),
            "action": c.action,
            "left_s": c.deadline.saturating_duration_since(now).as_secs_f64().ceil(),
            "total_s": c.deadline.saturating_duration_since(c.started).as_secs_f64().round(),
        })
    });
    // (The language: the tray app's own words around them follow it.)
    *lock(&state.alerts.live) =
        json!({ "language": lang.tag(), "active": active, "ended": over, "countdown": countdown });
}

/// The alerts on now, those that ended a moment ago and the countdown, if one
/// runs: in `/api/status` and the live status message (once a second).
pub fn live_view(state: &AppState) -> Value {
    lock(&state.alerts.live).clone()
}

/// An alert for the on-screen display ([`on_screen`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Notice {
    pub name: String,
    /// What it saw, as the page's log has it; empty when it doesn't know (yet).
    pub text: String,
    /// Since it came on, or since another fan or pump joined it.
    pub age: Duration,
    /// How long it lasted, once it is over.
    pub lasted: Option<Duration>,
    /// It is about to turn the PC off: how, and in how long.
    pub countdown: Option<(PowerAction, Duration)>,
    /// Of a grave kind: a fan or pump stopped, a part critically hot, too much
    /// current in a power pin, or a countdown.
    pub grave: bool,
}

/// The alerts that notify, on now or over a moment ago, and the one counting down,
/// if any (that one also if it doesn't notify), oldest first.
pub fn on_screen(state: &AppState) -> Vec<Notice> {
    let now = Instant::now();
    let since = |then: Instant| now.saturating_duration_since(then);
    let countdown = countdown_now(state);
    let mut out: Vec<Notice> = lock(&state.alerts.shown)
        .iter()
        .filter_map(|s| {
            let counting = countdown.as_ref().filter(|c| s.ended.is_none() && s.view["id"] == *c.rule.id);
            if counting.is_none() && s.view["notify"] != true {
                return None;
            }
            Some(Notice {
                name: s.view["name"].as_str().unwrap_or_default().to_string(),
                text: s.text().unwrap_or_default(),
                age: since(s.joined.unwrap_or(s.since)),
                lasted: s.ended.map(|t| t.saturating_duration_since(s.since)),
                countdown: counting.map(|c| (c.action, c.deadline.saturating_duration_since(now))),
                grave: s.grave || counting.is_some(),
            })
        })
        .collect();
    out.sort_by_key(|n| std::cmp::Reverse(n.age));
    out
}

/// Where a countdown was cancelled, for the log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Canceller {
    ThisPc,
    AnotherComputer,
    QuickControl,
}

/// Cancels the countdown, if one runs, or a shutdown that waits for a screen's
/// memory. True when one was cancelled.
pub fn cancel(state: &AppState, from: Canceller) -> bool {
    let cancelled = lock(&state.alerts.engine).cancel();
    let held = lock(&state.alerts.held).take();
    let cancelled = cancelled.map(|c| (c.rule, c.action)).or_else(|| held.map(|h| (h.rule, PowerAction::Shutdown)));
    let Some((rule, action)) = cancelled else {
        return false;
    };
    let from = match from {
        Canceller::ThisPc => words::THIS_PC,
        Canceller::AnotherComputer => words::ANOTHER_COMPUTER,
        Canceller::QuickControl => words::QUICK_CONTROL,
    };
    let said = if action == PowerAction::Suspend { words::SLEEP_CANCELLED } else { words::SHUTDOWN_CANCELLED };
    let text = |lang: Lang| lang.say(&said, &[("from", lang.of_text(&from))]);
    tracing::warn!("alert {:?}: {}", rule.name, text(Lang::En));
    let lang = Lang::of_screen(&lock(&state.config));
    state.alerts.record(lang, &rule, "cancelled", text(lang));
    refresh_live(state, Instant::now());
    true
}

/// Whether signals pushed over HTTP (`POST /api/signals`) may set `names`. From
/// another computer never the hardware's signals (`sensor:<id>`, `cpu.temp`, ...),
/// which the fans and the too-hot check follow; and while an alert may shut down or
/// suspend the PC, nor whatever such an alert watches (with the inputs of a
/// calculated sensor it watches), so a computer on the network can't fake a reading
/// that turns this PC off.
pub fn check_push<'a>(
    state: &AppState,
    this_pc: bool,
    names: impl IntoIterator<Item = &'a str>,
) -> Result<(), String> {
    if this_pc {
        return Ok(());
    }
    let names: Vec<&str> = names.into_iter().collect();
    // Hardware readings, also those of parts or screens that aren't connected now:
    // what the fans, the too-hot check and the alerts read (`cpu.temp`,
    // `gpu.hotspot`, a fan's `sensor:…`, …) and every reading a screen can report.
    // Always this PC's own: a false low temperature from elsewhere would slow the
    // fans. Values under names of their own stay open to other computers.
    let aliases: HashSet<String> = candela_sensors::alias_catalog().into_iter().map(|d| d.name).collect();
    let hardware = |n: &str| {
        n.starts_with("sensor:")
            || aliases.contains(n)
            || crate::fans::part_of(n, None).is_some()
            || crate::lcd::reading_desc(n).is_some()
    };
    if let Some(n) = names.iter().find(|n| hardware(n)) {
        return Err(format!("{n}: hardware readings come from this PC only"));
    }
    let (watched, calculated) = {
        let cfg = lock(&state.config);
        let watched: Vec<String> = cfg
            .alerts
            .iter()
            .filter(|r| r.enabled && r.power != PowerAction::None)
            .map(|r| r.signal.clone())
            .collect();
        if watched.is_empty() {
            return Ok(());
        }
        (watched, cfg.calculated_sensors.clone())
    };
    let guarded: HashSet<String> = crate::calculated::expand(&calculated, watched.clone())
        .into_iter()
        .chain(watched)
        .filter(|s| !s.is_empty())
        .collect();
    match names.into_iter().find(|n| guarded.contains(*n)) {
        Some(n) => Err(format!(
            "{n}: an alert may shut down or suspend this PC, so only this PC may set what such an alert watches"
        )),
        None => Ok(()),
    }
}

/// The rule the auto-profile check follows while an alert asks for a profile: it
/// wins over the auto-profile rules while the alert lasts (`profiles.rs`). It has
/// no condition, which tells it from the user's rules.
pub fn profile_rule(state: &AppState) -> Option<AutoProfileRule> {
    let (_, profile) = lock(&state.alerts.profile).clone()?;
    Some(AutoProfileRule { profile, ..Default::default() })
}

/// Profile `from` is now called `to` (`AppState::rename_profile`): the alerts on
/// now and the profile one asks for follow, so a renamed alert rule doesn't count
/// as changed (which would end its alert).
pub fn profile_renamed(state: &AppState, from: &str, to: &str) {
    lock(&state.alerts.engine).rename_profile(from, to);
    if let Some((_, p)) = lock(&state.alerts.profile).as_mut().filter(|(_, p)| p == from) {
        *p = to.to_string();
    }
}

/// Profile `name` is deleted: the alerts that switch to it switch to none, so every
/// other alert can still be saved and the setup backed up whole. Returns their names
/// as `lang` shows them.
pub fn unlink_profile(rules: &mut [AlertRule], name: &str, lang: Lang) -> Vec<String> {
    let mut names = Vec::new();
    for r in rules.iter_mut().filter(|r| r.profile.as_deref() == Some(name)) {
        r.profile = None;
        names.push(words::name(lang, r));
    }
    names
}

/// Profile `name` was deleted ([`unlink_profile`]): the alerts on now follow, so their
/// rules don't count as changed (which would end them, a countdown too).
pub fn profile_deleted(state: &AppState, name: &str) {
    lock(&state.alerts.engine).forget_profile(name);
}

/// The name of the alert that made `rule` ([`profile_rule`]), if one did.
pub fn behind(state: &AppState, rule: &AutoProfileRule) -> Option<String> {
    if rule.has_condition() {
        return None;
    }
    lock(&state.alerts.profile).as_ref().map(|(name, _)| name.clone())
}

#[cfg(test)]
mod tests;
