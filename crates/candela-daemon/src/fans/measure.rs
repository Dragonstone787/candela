//! The fan test run: measures a fan's or pump's speed at each duty on the way down,
//! where it stops, and where it starts again from standstill ([`super::measured`]).
//! Started by a click only, for one channel or for several, one after the other.
//!
//! **Safety.** The run only says which duty the channel under test gets instead of its
//! curve's; the tick, the controller and the driver treat it like any other (a pump
//! never goes below its floor, a graphics card's fan stays in its card's range), and
//! everything else runs on. The controller keeps following the curve underneath, so
//! the moment the run is over the channel gets its curve's speed, and a fan the run
//! left standing is started ([`super::shape`]).
//!
//! It doesn't start without a temperature that shows what slower fans do ([`needed`]): the
//! processor's, for a graphics card's own fans the card's.
//!
//! **What must turn does.** A pump that reads 0 rpm twice ends the run at once, and nothing
//! of it is saved (one reading alone may be a bad one: it is asked again). A header that may
//! be the processor's, or a graphics card's fan, is measured down to where it stops and no
//! further. Only a fan that may stand ([`Role`]) is stopped, and has a speed it stops at.
//!
//! The run ends ([`Ended`]) as soon as:
//! - a temperature comes within [`MARGIN`] °C of its critical level (the user's, or the
//!   default where that is lower), or the too-hot
//!   override is on; or a temperature that was there at the start is gone, also the
//!   sensor of the channel under test;
//! - the processor's temperature didn't move at all for [`STUCK`]: a sensor that froze and
//!   goes on reporting its last value;
//! - the device is lost, paused, handed back, refuses a speed or doesn't answer;
//! - the PC goes to sleep or shuts down, a game starts, or a graphics card test or
//!   tuning does;
//! - the channel's settings change (the user takes it, a profile switches);
//! - the page that started it wasn't heard of for [`HEARD_FOR`] (closed, asleep, the
//!   connection gone), or the user stops it;
//! - one channel takes longer than [`TIME_LIMIT`];
//! - a fan-control tick crashes. (If all of Candela does, the device's fans are left
//!   as after any crash: `leftover.rs`, and the workers' own watch.)

use super::config::Effective;
use super::curves::Line;
use super::measured::{Measured, Role};
use super::safety::{FanSafety, Part};
use super::{ChannelStatus, FanState, Key, PutError, gpu, left_to_maker, profiles, round1, status_of, tick};
use crate::devices::{DeviceSnapshot, WorkerState};
use crate::state::{AppState, lock};
use candela_core::FanChannel;
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// This far below a critical level the run ends, °C.
pub const MARGIN: f64 = 10.0;
/// It starts only when every temperature is this much below that, °C.
const COOL: f64 = 5.0;
/// The processor's temperature moves by [`MOVES`] °C in less than this, more so while fans
/// change their speed. One that doesn't is a sensor that froze.
const STUCK: Duration = Duration::from_secs(60);
const MOVES: f64 = 0.1;
/// The page that watches the run says so every couple of seconds; silent for this
/// long, the run ends.
pub const HEARD_FOR: Duration = Duration::from_secs(10);
/// The longest one channel may take.
pub const TIME_LIMIT: Duration = Duration::from_secs(360);
/// Each speed is held this long at least (some hubs take 3 s to pass a change on), and
/// at most until it is steady.
const HOLD: Duration = Duration::from_secs(7);
const HOLD_MOST: Duration = Duration::from_secs(20);
/// The first one longer: it is the widest change, up to full speed.
const HOLD_FIRST: Duration = Duration::from_secs(12);
/// Steady: the last three readings within this share, or this many rpm.
const STEADY: (f64, f64) = (0.03, 25.0);
/// From standstill each step gets this long to start the fan.
const START_HOLD: Duration = Duration::from_secs(5);
/// No reading for this long: it can't be measured.
const BLIND: Duration = Duration::from_secs(5);
/// The steps on the way down: wide ones, and below 30 % close together. (Not less than
/// 3 %: the Galahad II ignores a smaller change.)
const WIDE: [f64; 9] = [100.0, 90.0, 80.0, 70.0, 60.0, 50.0, 40.0, 35.0, 30.0];
const CLOSE: f64 = 3.0;
/// A speed that changes less than this share from full to slow doesn't follow the duty.
const FOLLOWS: f64 = 0.05;
/// Most channels in one run.
const MAX_CHANNELS: usize = 64;

/// Why a channel can't be measured now, for the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Not {
    /// It doesn't report a speed.
    NoRpm,
    /// No fan on it.
    NoFans,
    /// Candela doesn't set its speed: choose a mode that does first.
    Mode,
    /// Its device isn't running, or is paused or handed back.
    Device,
    /// Its maker's program sets it now.
    Program,
    /// Administrator rights are missing (a graphics card's fan).
    Admin,
    /// The processor's temperature is missing: slower fans could overheat it unseen.
    NoCpu,
    /// A temperature it follows is missing.
    Sensor,
    /// It stands though it should turn, or refuses its speed.
    Trouble,
}

impl Not {
    fn says(self) -> &'static str {
        match self {
            Not::NoRpm => "it doesn't report its speed",
            Not::NoFans => "there is no fan on it",
            Not::Mode => "Candela doesn't set its speed: choose a preset, a curve or a fixed speed first",
            Not::Device => "its device isn't running",
            Not::Program => "its maker's program sets it now",
            Not::Admin => "setting it needs administrator rights",
            Not::NoCpu => "there is no CPU temperature to watch meanwhile (on Windows it needs PawnIO and administrator rights)",
            Not::Sensor => "a temperature it follows is missing",
            Not::Trouble => "it stands still or doesn't take its speed",
        }
    }
}

/// How a run ended.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "how", content = "what", rename_all = "snake_case")]
pub enum Ended {
    /// Every channel was looked at.
    Done,
    Stopped,
    /// Too hot, or close to it: the part and its temperature.
    Hot(Option<(Part, f64)>),
    /// A temperature is gone.
    Sensor,
    /// The processor's temperature didn't move for [`STUCK`].
    Frozen,
    /// The device is gone, paused or refused a speed.
    Device(Option<String>),
    /// A pump stood still.
    Stalled,
    Sleep,
    /// A game runs: which one.
    Game(String),
    GpuTest,
    /// The channel's settings changed.
    Changed,
    /// The page that started it is gone.
    Page,
    Time,
    Crashed,
}

/// Why one channel couldn't be measured, while the run goes on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    /// 0 rpm at full speed: it reports no speed, or doesn't turn.
    NotTurning,
    NoReading,
    /// Its speed is the same at every duty.
    SameSpeed,
    /// It stopped and didn't start again.
    NoStart,
}

/* ───────────────────────── One channel ───────────────────────── */

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Down,
    Up,
}

/// What a probe says after a reading.
#[derive(Clone, Debug, PartialEq)]
enum Next {
    Going,
    Done,
    Failed(Why),
    /// A pump stands.
    Stalled,
}

/// The measurement of one channel, step by step: [`Probe::duty`] is sent, and
/// [`Probe::saw`] takes the speed after it. Pure logic on the caller's clock.
#[derive(Clone, Debug)]
struct Probe {
    role: Role,
    high: f64,
    steps: Vec<f64>,
    step: usize,
    phase: Phase,
    duty: f64,
    since: Instant,
    /// The readings of this step.
    seen: Vec<u32>,
    /// How often it read 0 rpm: in this step, or a pump in all of them.
    zeros: u32,
    blind: Option<Instant>,
    points: Vec<[f64; 2]>,
    stopped_at: Option<f64>,
    starts_at: Option<f64>,
}

/// The duties a run goes through on the way down, within the channel's limits: a pump
/// ends at its floor. Neighbours are at least [`CLOSE`] apart: a driver may hold a
/// smaller change back (a Commander Pro's does), and the last duty would then be
/// measured at the one before it.
fn steps(low: f64, high: f64) -> Vec<f64> {
    let apart = |d: f64| d >= low + CLOSE && d <= high - CLOSE;
    let mut out: Vec<f64> = vec![high];
    out.extend(WIDE.into_iter().filter(|d| apart(*d)));
    let mut d = out.last().copied().unwrap_or(high).min(30.0) - CLOSE;
    while apart(d) {
        out.push(d);
        d -= CLOSE;
    }
    if out.last().is_some_and(|d| *d > low) {
        out.push(low);
    }
    out
}

impl Probe {
    fn new(now: Instant, ch: &FanChannel, role: Role) -> Self {
        let (low, high) = (super::control::limit(ch, 0.0), super::control::limit(ch, 100.0));
        Self {
            role,
            high,
            steps: steps(low, high),
            step: 0,
            phase: Phase::Down,
            duty: high,
            since: now,
            seen: Vec::new(),
            zeros: 0,
            blind: None,
            points: Vec::new(),
            stopped_at: None,
            starts_at: None,
        }
    }

    fn go(&mut self, now: Instant, duty: f64) -> Next {
        (self.duty, self.since) = (duty, now);
        self.seen.clear();
        if self.role != Role::Pump {
            self.zeros = 0;
        }
        Next::Going
    }

    /// Takes the channel's speed after this tick's command.
    fn saw(&mut self, now: Instant, rpm: Option<u32>) -> Next {
        let Some(rpm) = rpm else {
            let since = *self.blind.get_or_insert(now);
            return if now.saturating_duration_since(since) >= BLIND { Next::Failed(Why::NoReading) } else { Next::Going };
        };
        self.blind = None;
        self.zeros += u32::from(rpm == 0);
        let must_turn = match self.role {
            Role::Pump => true,
            // (At full speed it gets its time to start.)
            Role::Turns => !self.points.is_empty(),
            Role::MayStop => false,
        };
        if rpm == 0 && must_turn {
            return match self.role {
                // One reading may be a bad one.
                _ if self.zeros < 2 => Next::Going,
                Role::Pump => Next::Stalled,
                // This is as low as it goes.
                _ => self.done(),
            };
        }
        self.seen.push(rpm);
        let held = now.saturating_duration_since(self.since);
        let last: Vec<f64> = self.seen.iter().rev().take(3).map(|r| f64::from(*r)).collect();
        match self.phase {
            Phase::Down => {
                let least = if self.points.is_empty() { HOLD_FIRST } else { HOLD };
                if held < least || last.len() < 3 {
                    return Next::Going;
                }
                let most = last.iter().copied().fold(0.0, f64::max);
                let least = last.iter().copied().fold(f64::INFINITY, f64::min);
                if most - least > (most * STEADY.0).max(STEADY.1) && held < HOLD_MOST {
                    return Next::Going;
                }
                // A single 0 among good readings says nothing: it is asked again.
                if least < 1.0 && self.zeros < 2 {
                    return Next::Going;
                }
                // One that turns and stops by turns doesn't keep turning.
                if least < 1.0 {
                    if self.points.is_empty() {
                        return Next::Failed(Why::NotTurning);
                    }
                    self.stopped_at = Some(self.duty);
                    self.phase = Phase::Up;
                    return self.go(now, (self.duty + CLOSE).min(self.high));
                }
                self.points.push([self.duty, last.iter().sum::<f64>() / last.len() as f64]);
                self.step += 1;
                match self.steps.get(self.step) {
                    Some(d) => self.go(now, *d),
                    None => self.done(),
                }
            }
            Phase::Up => {
                if last.len() >= 2 && last[..2].iter().all(|r| *r > 0.0) {
                    self.starts_at = Some(self.duty);
                    return self.done();
                }
                if held < START_HOLD {
                    Next::Going
                } else if self.duty < self.high {
                    self.go(now, (self.duty + CLOSE).min(self.high))
                } else if held < HOLD_MOST {
                    Next::Going
                } else {
                    Next::Failed(Why::NoStart)
                }
            }
        }
    }

    fn done(&self) -> Next {
        let rpm = |p: Option<&[f64; 2]>| p.map_or(0.0, |p| p[1]);
        let (full, slow) = (rpm(self.points.first()), rpm(self.points.last()));
        if self.points.len() < 2 || full - slow < full * FOLLOWS {
            Next::Failed(Why::SameSpeed)
        } else {
            Next::Done
        }
    }

    /// How far it is, 0 to 1. (How long finding the start takes isn't known before.)
    fn progress(&self) -> f64 {
        match self.phase {
            Phase::Down => 0.9 * self.step as f64 / self.steps.len().max(1) as f64,
            Phase::Up => 0.9,
        }
    }

    fn measured(&self, at: u64, snap: &DeviceSnapshot, ch: &FanChannel) -> Measured {
        Measured {
            stopped_at: self.stopped_at,
            starts_at: self.starts_at,
            ..Measured::new(at, &snap.info, ch, &self.points)
        }
    }
}

/* ───────────────────────── The run ───────────────────────── */

/// One channel of a run.
#[derive(Clone, Debug)]
struct Item {
    key: Key,
    name: String,
    device_name: String,
    state: ItemState,
}

#[derive(Clone, Debug)]
enum ItemState {
    Waiting,
    Running(Probe),
    Done(Measured, Role),
    Failed(Why),
    /// The run ended before, or while it was measured.
    Left,
}

/// A run going on, or the last one.
#[derive(Clone, Debug)]
pub struct Run {
    id: u64,
    items: Vec<Item>,
    /// The channel under test: which one, since when, and its settings then.
    at: usize,
    since: Instant,
    settings: Option<(Effective, Vec<Line>)>,
    heard: Instant,
    /// The temperatures there at the start; the run needs them all.
    watched: Vec<Part>,
    temps: BTreeMap<Part, f64>,
    limits: BTreeMap<Part, f64>,
    /// The processor's temperature when it last moved, and when that was.
    moved: Option<(f64, Instant)>,
    ended: Option<Ended>,
}

impl Run {
    fn end(&mut self, how: Ended) {
        if self.ended.is_some() {
            return;
        }
        match &how {
            Ended::Done => tracing::info!("fan test run: done"),
            how => tracing::info!("fan test run: ended early ({how:?}); the fans follow their settings"),
        }
        self.ended = Some(how);
        for i in &mut self.items {
            if matches!(i.state, ItemState::Waiting | ItemState::Running(_)) {
                i.state = ItemState::Left;
            }
        }
    }

    fn on(&self) -> bool {
        self.ended.is_none()
    }

    /// Whether the processor's temperature stands still, where the channel under test needs
    /// it.
    fn frozen(&mut self, now: Instant) -> bool {
        let Some(t) = self.temps.get(&Part::Cpu).copied() else {
            return false;
        };
        let (_, since) = *self.moved.insert(self.moved.filter(|(was, _)| (t - was).abs() < MOVES).unwrap_or((t, now)));
        let cooled = self.items.get(self.at).is_some_and(|i| needed(&i.key.0) == Part::Cpu);
        cooled && now.saturating_duration_since(since) >= STUCK
    }

    /// Goes on with the next channel, or ends.
    fn next(&mut self, now: Instant) {
        self.at += 1;
        self.since = now;
        self.settings = None;
        if self.at >= self.items.len() {
            self.end(Ended::Done);
        }
    }
}

/// What ends a run from outside fan control. Asked before a tick takes its locks.
pub(super) fn outside(state: &AppState) -> Option<Ended> {
    if !lock(&state.fans.test).as_ref().is_some_and(Run::on) {
        return None;
    }
    around(state)
}

/// Whether something goes on that a run must not go with.
fn around(state: &AppState) -> Option<Ended> {
    if crate::session_events::asleep(state) || crate::session_events::powering_off(state) {
        Some(Ended::Sleep)
    } else if state.gpu_test.running() {
        Some(Ended::GpuTest)
    } else {
        crate::game_hold::game_now(state).map(Ended::Game)
    }
}

/// The part closest to being too hot, if one is `below` °C from the level at which the
/// run ends or hotter.
fn hot(limits: &BTreeMap<Part, f64>, temps: &BTreeMap<Part, f64>, below: f64) -> Option<(Part, f64)> {
    let over = |(p, t): (&Part, &f64)| (*t >= limits.get(p)? - below).then_some((*p, *t));
    temps.iter().filter_map(over).max_by(|a, b| a.1.total_cmp(&b.1))
}

/// Where a run ends. Critical levels the user raised don't count: that is for a PC under
/// load whose fans all run, not for one whose fans are being stopped.
fn limits(s: &FanSafety) -> BTreeMap<Part, f64> {
    let usual = FanSafety::default();
    [Part::Cpu, Part::Gpu, Part::Coolant].map(|p| (p, s.critical(p).min(usual.critical(p)) - MARGIN)).into()
}

/// The part whose temperature a run on a channel of `device` can't go without: the
/// processor's, which any fan or pump of the PC may cool; a graphics card's own fans cool
/// only the card.
fn needed(device: &str) -> Part {
    if candela_gpu::fans::is_gpu_id(device) { Part::Gpu } else { Part::Cpu }
}

/// Before a tick's channels: ends the run where it must, else the channel under test.
pub(super) fn before(
    state: &AppState,
    now: Instant,
    snaps: &[DeviceSnapshot],
    outside: Option<Ended>,
    critical: bool,
    temps: &BTreeMap<Part, f64>,
    safety: &FanSafety,
) -> Option<Key> {
    // (A value no part can have is as good as none.)
    let temps: BTreeMap<Part, f64> = temps.iter().filter(|(_, t)| super::input::plausible(**t)).map(|(p, t)| (*p, *t)).collect();
    let temps = &temps;
    *lock(&state.fans.temps) = temps.clone();
    let mut test = lock(&state.fans.test);
    let run = test.as_mut().filter(|r| r.on())?;
    (run.temps, run.limits) = (temps.clone(), limits(safety));
    let ended = if critical {
        Some(Ended::Hot(hot(&run.limits, temps, 0.0)))
    } else if let Some(hot) = hot(&run.limits, temps, 0.0) {
        Some(Ended::Hot(Some(hot)))
    } else if !run.items.get(run.at).is_some_and(|i| {
        snaps.iter().any(|s| s.info.id == i.key.0 && s.fan_channels.iter().any(|c| c.id == i.key.1))
    }) {
        // (Before the temperatures: without a channel to cool none is asked for.)
        Some(Ended::Device(None))
    } else if run.watched.iter().any(|p| !temps.contains_key(p)) {
        Some(Ended::Sensor)
    } else if run.frozen(now) {
        Some(Ended::Frozen)
    } else if outside.is_some() {
        outside
    } else if now.saturating_duration_since(run.heard) >= HEARD_FOR {
        Some(Ended::Page)
    } else if now.saturating_duration_since(run.since) >= TIME_LIMIT {
        Some(Ended::Time)
    } else {
        None
    };
    if let Some(how) = ended {
        run.end(how);
        return None;
    }
    run.items.get(run.at).map(|i| i.key.clone())
}

/// The duty for the channel under test, whose settings are `cfg` and `lines` now. None
/// when that ended the run: its curve's then.
pub(super) fn duty(state: &AppState, now: Instant, key: &Key, cfg: &Effective, lines: &[Line], ch: &FanChannel) -> Option<f64> {
    let mut test = lock(&state.fans.test);
    let run = test.as_mut().filter(|r| r.on())?;
    let item = run.items.get_mut(run.at).filter(|i| i.key == *key)?;
    if !cfg.mode.sets_speed() || run.settings.as_ref().is_some_and(|(c, l)| c != cfg || l != lines) {
        run.end(Ended::Changed);
        return None;
    }
    if run.settings.is_none() {
        run.settings = Some((cfg.clone(), lines.to_vec()));
        run.since = now;
        item.state = ItemState::Running(Probe::new(now, ch, Role::of(ch, super::measured::says_pump(cfg.label.as_deref(), cfg.connected))));
        tracing::info!("fan test run: {:?} ({:?})", item.name, item.device_name);
    }
    match &item.state {
        ItemState::Running(p) => Some(p.duty),
        _ => None,
    }
}

/// The run ends (`how`), if one is going on.
pub(super) fn end(state: &AppState, how: Ended) {
    if let Some(run) = lock(&state.fans.test).as_mut() {
        run.end(how);
    }
}

/// After the tick's command to the channel under test: its status, and whether it got
/// the run's duty. Returns the measurement once it is there.
pub(super) fn after(state: &AppState, now: Instant, snap: &DeviceSnapshot, ch: &FanChannel, st: &ChannelStatus) -> Option<Measured> {
    let mut test = lock(&state.fans.test);
    let run = test.as_mut().filter(|r| r.on())?;
    let item = run.items.get_mut(run.at)?;
    let ItemState::Running(probe) = &mut item.state else {
        return None;
    };
    match st.state {
        FanState::Testing => {}
        FanState::Error => {
            let why = st.error.clone();
            run.end(Ended::Device(why));
            return None;
        }
        FanState::Paused | FanState::Unmanaged => {
            run.end(Ended::Device(None));
            return None;
        }
        FanState::Stalled => {
            run.end(Ended::Stalled);
            return None;
        }
        // (Not reached: a channel that lost a temperature isn't given the run's duty.)
        _ => {
            run.end(Ended::Sensor);
            return None;
        }
    }
    let found = match probe.saw(now, st.rpm) {
        Next::Going => return None,
        Next::Done => {
            let at = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
            let m = probe.measured(at, snap, ch);
            let edge = m.edge(probe.role);
            tracing::info!(
                "fan test run: {:?} ({:?}): {:.0} to {:.0} rpm{}",
                item.name,
                item.device_name,
                m.points.first().map_or(0.0, |p| p[1]),
                m.points.last().map_or(0.0, |p| p[1]),
                edge.map_or(String::new(), |e| format!(", stops below {} %, starts at {} %", e.lowest, e.starts)),
            );
            item.state = ItemState::Done(m.clone(), probe.role);
            Some(m)
        }
        Next::Failed(why) => {
            tracing::info!("fan test run: {:?} ({:?}) can't be measured: {why:?}", item.name, item.device_name);
            item.state = ItemState::Failed(why);
            None
        }
        Next::Stalled => {
            run.end(Ended::Stalled);
            return None;
        }
    };
    run.next(now);
    found
}

/// The processor's temperature last moved `by` earlier, for tests ([`age`] leaves that).
#[cfg(test)]
pub(super) fn freeze(state: &AppState, by: Duration) {
    if let Some((_, since)) = lock(&state.fans.test).as_mut().and_then(|r| r.moved.as_mut()) {
        *since = since.checked_sub(by).expect("time enough since the start");
    }
}

/// The run is `by` further on, for tests.
#[cfg(test)]
pub(super) fn age(state: &AppState, by: Duration) {
    let back = |t: &mut Instant| *t = t.checked_sub(by).expect("time enough since the start");
    if let Some(run) = lock(&state.fans.test).as_mut() {
        back(&mut run.since);
        back(&mut run.heard);
        for i in &mut run.items {
            if let ItemState::Running(p) = &mut i.state {
                back(&mut p.since);
            }
        }
    }
}

/* ───────────────────────── The API ───────────────────────── */

/// Why `ch` can't be measured now (`None`: it can). `cfg`: its settings in force.
pub(super) fn not_now(state: &AppState, snap: &DeviceSnapshot, ch: &FanChannel, cfg: &super::FanConfig, st: Option<&ChannelStatus>) -> Option<Not> {
    let running = matches!(snap.status.state, WorkerState::Running | WorkerState::Starting);
    if !ch.has_rpm {
        Some(Not::NoRpm)
    } else if ch.fans == 0 {
        Some(Not::NoFans)
    } else if snap.paused || snap.handed_back || !running {
        Some(Not::Device)
    } else if gpu::blocked(state, &snap.info.id) {
        Some(Not::Admin)
    } else if !cfg.mode.sets_speed() {
        Some(Not::Mode)
    } else if left_to_maker(state, snap).is_some() {
        Some(Not::Program)
    } else if st.is_some_and(|s| matches!(s.state, FanState::Error | FanState::Stalled)) {
        Some(Not::Trouble)
    } else if !lock(&state.fans.temps).contains_key(&needed(&snap.info.id)) {
        Some(if needed(&snap.info.id) == Part::Cpu { Not::NoCpu } else { Not::Sensor })
    } else if st.is_some_and(|s| matches!(s.state, FanState::Fallback | FanState::Degraded | FanState::Assumed)) {
        Some(Not::Sensor)
    } else {
        None
    }
}

/// A measurement as the API shows it: its table, and where the fan stops and starts
/// (`null` for one that turned at every duty, or must).
fn measured_view(m: &Measured, role: Role) -> Value {
    let edge = m.edge(role);
    json!({
        "at": m.at,
        "controller": m.controller,
        "fans": m.fans,
        "points": m.points,
        "stops_below": edge.map(|e| e.lowest),
        "starts_at": edge.map(|e| e.starts),
    })
}

/// What a channel's view says of measuring it: `measured` (its table, whether it
/// counts, where the fan stops and starts; `null` without one) and `no_test` (why it
/// can't be measured now; `null` when it can).
pub(super) fn extend_view(
    state: &AppState,
    v: &mut Value,
    snap: &DeviceSnapshot,
    ch: &FanChannel,
    all: &super::MeasuredFans,
    in_force: &BTreeMap<String, BTreeMap<String, super::FanConfig>>,
    st: Option<&ChannelStatus>,
) {
    let id = &snap.info.id;
    let cfg = in_force.get(id).and_then(|m| m.get(&ch.id)).cloned().unwrap_or_default();
    v["measured"] = all.get(id).and_then(|m| m.get(&ch.id)).map_or(Value::Null, |m| {
        let mut v = measured_view(m, Role::of(ch, super::measured::says_pump(cfg.label.as_deref(), cfg.connected)));
        v["fits"] = json!(m.fits(&snap.info, ch));
        v
    });
    v["no_test"] = json!(not_now(state, snap, ch, &cfg, st));
}

/// `GET /api/fans/test`: the run going on, or the last one; `null` without one.
pub fn view(state: &AppState) -> Value {
    lock(&state.fans.test).as_ref().map_or(Value::Null, |r| run_view(state, r))
}

fn run_view(state: &AppState, run: &Run) -> Value {
    let channels: Vec<Value> = run
        .items
        .iter()
        .map(|i| {
            let mut v = json!({ "device": i.key.0, "channel": i.key.1, "name": i.name, "device_name": i.device_name });
            let more = match &i.state {
                ItemState::Waiting => json!({ "state": "waiting" }),
                ItemState::Left => json!({ "state": "left" }),
                ItemState::Failed(why) => json!({ "state": "failed", "why": why }),
                ItemState::Done(m, role) => json!({ "state": "done", "measured": measured_view(m, *role) }),
                ItemState::Running(p) => json!({
                    "state": "running",
                    "step": if p.phase == Phase::Down { "down" } else { "start" },
                    "duty": round1(p.duty),
                    "rpm": status_of(state, &i.key).rpm,
                    "progress": round1(p.progress() * 100.0),
                }),
            };
            if let (Value::Object(v), Value::Object(more)) = (&mut v, more) {
                v.extend(more);
            }
            v
        })
        .collect();
    let temps: Vec<Value> = run
        .temps
        .iter()
        .filter_map(|(p, t)| Some(json!({ "part": p, "temp": round1(*t), "limit": run.limits.get(p)? })))
        .collect();
    json!({
        "id": run.id,
        "running": run.on(),
        "channels": channels,
        "temps": temps,
        "ended": run.ended,
    })
}

/// `POST /api/fans/test`: measures `channels`, one after the other. Refused where one
/// of them can't be measured now, or the PC does something it must not go with.
/// Blocking.
pub fn start(state: &AppState, body: &Map<String, Value>) -> Result<Value, PutError> {
    let invalid = |m: String| PutError::Invalid(m);
    if let Some(key) = body.keys().find(|k| *k != "channels") {
        return Err(invalid(format!("unknown field {key:?}")));
    }
    let snaps = gpu::for_change(state, state.devices.snapshot(), None);
    let present = super::present_channels(state);
    let keys = super::listed_channels(body.get("channels").unwrap_or(&Value::Null), &present, &[])?;
    if keys.is_empty() || keys.len() > MAX_CHANNELS {
        return Err(invalid(format!("channels: 1 to {MAX_CHANNELS}")));
    }
    let (configs, shared, safety) = {
        let cfg = lock(&state.config);
        (cfg.fans.clone(), cfg.fan_curves.clone(), cfg.fan_safety.in_force())
    };
    let configs = profiles::overlaid(state, configs, &shared);
    let names = super::channel_names(state, &keys);
    let mut items = Vec::new();
    for (key, (name, device_name)) in keys.into_iter().zip(names) {
        let snap = snaps.iter().find(|s| s.info.id == key.0);
        let ch = snap.and_then(|s| s.fan_channels.iter().find(|c| c.id == key.1));
        let (Some(snap), Some(ch)) = (snap, ch) else {
            return Err(PutError::NotFound(format!("no fan channel {} on {}", key.1, key.0)));
        };
        let saved = configs.get(&key.0).and_then(|m| m.get(&key.1)).cloned().unwrap_or_default();
        if let Some(why) = not_now(state, snap, ch, &saved, Some(&status_of(state, &key))) {
            let text = format!("{name} ({device_name}) can't be tested now: {}", why.says());
            return Err(if why == Not::Admin { PutError::NeedsAdmin(text) } else { PutError::Invalid(text) });
        }
        items.push(Item { key, name, device_name, state: ItemState::Waiting });
    }
    match around(state) {
        Some(Ended::Sleep) => return Err(invalid("the PC goes to sleep".into())),
        Some(Ended::GpuTest) => return Err(invalid("a graphics card test or tuning runs: end it first".into())),
        Some(Ended::Game(g)) => return Err(invalid(format!("not while a game runs ({g})"))),
        _ => {}
    }
    let temps = lock(&state.fans.temps).clone();
    let limits = limits(&safety);
    if lock(&state.fans.critical).active() || hot(&limits, &temps, COOL).is_some() {
        return Err(invalid("too warm now: let the PC cool down first".into()));
    }
    let now = Instant::now();
    {
        let mut test = lock(&state.fans.test);
        if test.as_ref().is_some_and(Run::on) {
            return Err(invalid("a fan test run is going on already".into()));
        }
        *test = Some(Run {
            // (Never the id of the run before, so an old page can't keep a new run going.)
            id: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_millis() as u64)
                .max(test.as_ref().map_or(0, |r| r.id + 1)),
            items,
            at: 0,
            since: now,
            settings: None,
            heard: now,
            watched: temps.keys().copied().collect(),
            temps,
            limits,
            moved: None,
            ended: None,
        });
    }
    tick(state);
    Ok(view(state))
}

/// `POST /api/fans/test/keep`: the page showing run `id` is still there. Returns the run.
pub fn keep(state: &AppState, body: &Map<String, Value>) -> Result<Value, PutError> {
    let mut test = lock(&state.fans.test);
    let run = test
        .as_mut()
        .filter(|r| body.get("id").and_then(Value::as_u64) == Some(r.id))
        .ok_or_else(|| PutError::NotFound("no such fan test run".into()))?;
    run.heard = Instant::now();
    Ok(run_view(state, run))
}

/// `POST /api/fans/test/stop`: ends the run; its fan is back at its settings' speed when
/// this returns. Blocking.
pub fn stop(state: &AppState) -> Value {
    end(state, Ended::Stopped);
    tick(state);
    view(state)
}

/// `DELETE /api/fans/{device}/{channel}/measured`: forgets a measurement.
pub fn forget(state: &AppState, device: &str, channel: &str) -> Result<Value, PutError> {
    if !super::measured::remove(&mut lock(&state.config).fan_measured, device, channel) {
        return Err(PutError::NotFound(format!("{device} {channel} has no measurement")));
    }
    state.save_config();
    tick(state);
    Ok(json!({ "ok": true }))
}

#[cfg(test)]
mod tests;
