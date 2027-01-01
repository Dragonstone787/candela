//! The controller of one channel: from its settings, the sensor and the time to the
//! command for the device, about once a second. Pure logic; the caller passes the
//! time, so tests run it on a made-up clock.
//!
//! - **Hysteresis**: the curve's input only follows the sensor once it has moved at
//!   least `hysteresis` °C from the value last used, so a temperature hovering around
//!   a point doesn't make the fans hunt.
//! - **Response**: a new target is reached in a straight line over `response_s`
//!   seconds (0: at once); a target that keeps moving is followed by covering the
//!   remaining gap at the rate that would close it in `response_s`. The first
//!   command after Candela takes a channel goes straight to the target.
//! - **Several curves** ([`super::curves::Running`]): each is worked out as if the
//!   channel followed it alone, with its own hysteresis and response, and the
//!   highest duty counts. Each of them moves smoothly, so the highest does too: no
//!   jump when another one takes the lead. One whose sensor is lost asks for
//!   `fallback_duty`, never less than the others do.
//! - **Sensor lost**: no fresh value for [`LOST_AFTER`] gives `fallback_duty` at once
//!   (state `fallback`); when the sensor is back the curve takes over through the
//!   response ramp. A curve that has had no value yet since it started (Candela took
//!   the channel over, or the rounds stopped for longer than [`GAP_AFTER`], as in a
//!   sleep) waits [`LOST_AFTER`] for its first one and asks for nothing meanwhile; while all
//!   of a channel's curves wait, nothing is sent (the too-hot override still is).
//! - **A channel on which each new speed can be seen** ([`FanChannel::steady`]) keeps its
//!   speed while its curves only hover, as a processor's temperature makes them all the
//!   time ([`Steady`]).
//! - **Stall**: a channel with a tachometer that reads 0 rpm for [`STALL_AFTER`]
//!   (a pump: [`PUMP_STALL_AFTER`]) while driven at a duty that should turn it is
//!   `stalled`; a stalled pump is driven at full speed.
//! - Every duty is kept within the channel's limits: never below a pump's floor. What a
//!   test run measured never lowers that, nor the alarm of a pump ([`Role`]).
//! - Going back to unmanaged sends the exit setting, then a release. When the
//!   device doesn't take them (a USB error), they are sent again with the next
//!   ticks, [`RELEASE_TRIES`] times in all; after that the channel is left as it
//!   is and says so, and only the device's worker tries again whenever it lets go of
//!   the device ([`Controller::worker_exit`]). An exit setting the device's worker couldn't get through when it
//!   let go of the device is owed the same way ([`Controller::ended`]): it goes out as
//!   soon as the device takes commands again, unless Candela manages the channel then.
//!   So is that of a channel that went away (a hub's port set to no fans:
//!   [`Controller::went_away`]).
//!   So is one a driver took and hadn't sent yet when the device dropped out
//!   ([`SETTLED_AFTER`]).
//! - **The exit setting never leaves a fan standing** ([`Controller::leaves_at`]): "keep the
//!   last speed" is a speed at which it surely turns when it stands, and at least the one
//!   its settings ask for when a test run turned it down. (Only a fan the user set to 0 %
//!   themselves stays at that.)
//! - **Critical**: while the critical-temperature override is on (see `safety.rs`)
//!   every managed channel runs at full speed at once, hardware mode included
//!   (state `critical`); afterwards the curve takes over through the response ramp.
//! - **The PC shuts down or restarts** ([`power_off_exit`]): a channel whose exit
//!   setting is a speed stays at the speed it runs at, not that exit speed (the
//!   PC is about to lose power; a sudden 100 % only made noise), unless the device
//!   keeps its speed without power; see there.

use super::config::{Effective, FanMode};
use super::curve;
use super::curves::Line;
use super::measured::{Edge, Measured, Off, Role, Watch};
use super::shape::{Ask, PUSH, STANDS_AFTER, Shaper};
use candela_core::{FanChannel, FanKind, FanSet};
use serde::Serialize;
use std::time::{Duration, Instant};

/// A sensor with no fresh value for this long counts as lost.
pub const LOST_AFTER: Duration = Duration::from_secs(3);
/// Rounds that stopped for longer than this (the PC slept) start the curves' wait for a
/// first value afresh: what they saw before is no guide any more. A slow round isn't one.
const GAP_AFTER: Duration = Duration::from_secs(10);
/// 0 rpm for this long while it should turn: stalled (some fans take seconds to
/// spin up).
pub const STALL_AFTER: Duration = Duration::from_secs(10);
/// A pump that doesn't turn gets full speed sooner.
const PUMP_STALL_AFTER: Duration = Duration::from_secs(5);
/// A fan that can stop, or whose lowest duty isn't known (a motherboard header), is
/// only expected to turn from this duty on.
const STALL_DUTY_STOPPABLE: f64 = 30.0;
/// The slowest ramp, %/s, so small corrections don't crawl.
const MIN_RATE: f64 = 1.0;
/// How many ticks try to leave a channel at its exit setting before giving up: more
/// than fail before a device is started or opened afresh, so the next handle has some.
pub const RELEASE_TRIES: u32 = 30;
/// A driver may take a channel's release and send it with one of the next rounds (all
/// channels in one message, one message a second). A device that drops out within so many
/// ticks gets the exit setting again.
const SETTLED_AFTER: u32 = 5;

/// A channel's state, as the API shows it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FanState {
    /// Not under Candela's control.
    #[default]
    Unmanaged,
    Ok,
    /// The sensor is lost: running at the fallback duty.
    Fallback,
    /// 0 rpm while it should turn.
    Stalled,
    /// The device isn't running or refused the command.
    Error,
    /// The device is paused while a game runs: handed back, nothing sent.
    Paused,
    /// A temperature the curves follow is critical: full speed.
    Critical,
    /// Following the curve, but on an assumed CPU temperature: a game's
    /// auto-profile rule keeps Candela off PawnIO, which reads it.
    Assumed,
    /// Following the curve on fewer sensors than it names, or fewer curves: the
    /// others have no value now.
    Degraded,
    /// Under test (`measure.rs`): at the run's speed, not its settings'.
    Testing,
}

/// What the controller decided for one tick.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    /// Commands for the device, in order.
    pub sets: Vec<FanSet>,
    /// The channel is managed; `exit` is then what it is left at when that ends.
    pub managed: bool,
    pub exit: Option<FanSet>,
    /// `sets` leave the channel at its exit setting and release it: the caller
    /// says how that went ([`Controller::released`]); `exit` is that setting.
    pub releasing: bool,
    pub state: FanState,
    /// The duty commanded (none in hardware mode or unmanaged): what the settings ask
    /// for, past the speeds to skip and as the fan can run it ([`super::shape`]).
    pub duty: Option<f64>,
    /// The temperature the curve used (sensor modes, while the sensor is there); of
    /// several curves, the leading one's.
    pub temp: Option<f64>,
    /// What each curve asks for now, in their order (none in the other modes).
    pub lines: Vec<LineNow>,
}

/// What one of a channel's curves asks for.
#[derive(Clone, Debug, PartialEq)]
pub struct LineNow {
    /// Percent, on its way through the response time and within the channel's limits.
    pub duty: f64,
    /// Its input, while there is one.
    pub temp: Option<f64>,
    /// It has no input, so it asks for the fallback speed.
    pub lost: bool,
}

/// `duty` within the channel's limits ([`FanChannel::clamp`], in `f64`): never below
/// a pump's floor; not-a-number means full speed.
pub fn limit(ch: &FanChannel, duty: f64) -> f64 {
    let high = f64::from(ch.max_duty.clamp(0.0, 100.0));
    let low = f64::from(ch.lowest_duty()).clamp(0.0, high);
    if duty.is_nan() {
        high
    } else {
        duty.clamp(low, high)
    }
}

/// One channel's controller.
#[derive(Debug, Default)]
pub struct Controller {
    /// The settings' mode at the last step (`None`: not managed).
    mode: Option<FanMode>,
    /// The exit setting in force at the last step, for a release.
    exit: Option<FanSet>,
    /// The duty the settings asked for at the last step: what the next goes on from, and
    /// what the channel is left at when the PC powers off. (What was sent may differ:
    /// a skipped speed, a fan stopped or started, a test run.)
    duty: Option<f64>,
    last_step: Option<Instant>,
    /// The speed it keeps while it follows curves, on a channel that is kept steady.
    steady: Option<Steady>,
    /// What asks for a speed, from tick to tick: each curve the channel follows, or
    /// its fixed speed.
    tracks: Vec<Track>,
    /// Since when it reads 0 rpm while it should turn.
    zero_since: Option<Instant>,
    stalled: bool,
    /// It has read more than 0 rpm since the start.
    turned: bool,
    /// The last step ran on an alarm: the critical override or a lost sensor.
    alarm: bool,
    /// Going back to unmanaged: the exit setting still to get through, and how
    /// often it was tried.
    releasing: Option<(Option<FanSet>, u32)>,
    /// The exit setting the device took, and the ticks left of [`SETTLED_AFTER`]; none
    /// left: the device dropped out before, so it is owed again.
    settling: Option<(Option<FanSet>, u32)>,
    /// The exit setting that never got through, and what is said of it until it does
    /// when the device is let go of, or the channel is managed again.
    exit_failed: Option<(Option<FanSet>, String)>,
    /// Its device runs without the channel, and its driver doesn't know it now: what it is
    /// owed waits until it is back.
    waits: bool,
    /// The last step ran at a test run's duty.
    testing: bool,
    shaper: Shaper,
    /// From standstill the fan turns from this duty on, as measured.
    starts_at: Option<f64>,
    /// The last speed sent, and what is known of the fan at it.
    sent: Option<Sent>,
    /// Compares its speed with the measured one.
    watch: Watch,
}

/// A speed that was sent.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Sent {
    duty: f64,
    /// The channel's highest.
    high: f64,
    /// It should turn from here on ([`turns_from`]).
    turns_from: f64,
    edge: Option<Edge>,
    /// It was a test run's, not the settings'.
    testing: bool,
    /// The user chose 0 % as its fixed speed.
    off: bool,
    /// The speed it read after it: 0 rpm, and so for [`STANDS_AFTER`].
    zero: bool,
    stands: bool,
}

impl Sent {
    /// The fan stands at this speed, or may.
    fn may_stand(&self) -> bool {
        self.duty < 1.0
            || self.edge.is_some_and(|e| self.duty <= e.stopped)
            || (self.testing && (self.zero || self.duty < self.turns_from))
            || (self.zero && self.duty < self.turns_from)
            || self.stands
    }

    /// The speed at which it surely starts, if that is known.
    fn starts(&self) -> Option<f64> {
        self.edge.map(|e| (e.starts + PUSH).min(self.high))
    }
}

/// The lowest duty from which on the fan of `ch` is expected to turn. `starts`: where it
/// starts from standstill, as measured.
fn turns_from(ch: &FanChannel, starts: Option<f64>) -> f64 {
    let lowest = f64::from(ch.lowest_duty());
    if let Some(starts) = starts {
        starts.max(lowest)
    } else if ch.can_stop || lowest <= 0.0 {
        lowest.max(STALL_DUTY_STOPPABLE)
    } else {
        lowest
    }
}

/// What a step goes by besides the settings and their inputs.
#[derive(Clone, Copy, Debug, Default)]
pub struct Under<'a> {
    /// The critical-temperature override is on.
    pub critical: bool,
    /// A test run measures the channel: the duty it wants now.
    pub test: Option<f64>,
    /// What an earlier one measured.
    pub measured: Option<&'a Measured>,
    /// A fan channel the user named a pump ([`super::measured::counted`]): standing
    /// still, it is driven at full speed only once it has turned since the start (a
    /// header without a speed signal reads 0 rpm all along).
    pub named_pump: bool,
}

impl From<bool> for Under<'_> {
    fn from(critical: bool) -> Self {
        Self { critical, ..Default::default() }
    }
}

/// One curve (or fixed speed) from tick to tick.
#[derive(Debug, Default)]
struct Track {
    /// What it is: another curve, set of sensors or way to combine them starts afresh.
    key: String,
    /// Hysteresis: the temperature the curve was last read at.
    held: Option<f64>,
    /// The last fresh value of its input and when that came.
    seen: Option<(f64, Instant)>,
    /// Since when it waits for its first value (taken over, or after a gap in the rounds).
    waits: Option<Instant>,
    /// The duty it asked for at the last step.
    duty: Option<f64>,
    /// The ramp's rate (%/s) and the target it was set for.
    rate: f64,
    ramp_to: Option<f64>,
}

/// What a curve's input gives at a step.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Reading {
    /// The duty the curve gives, and the input.
    Duty(f64, f64),
    /// No value yet since it started, for less than [`LOST_AFTER`]: it asks for nothing.
    Waits,
    /// No fresh value for [`LOST_AFTER`], or its curve is gone.
    Lost,
}

impl Track {
    /// What `line` gives for `input`.
    fn read(&mut self, now: Instant, line: &Line, input: Option<f64>) -> Reading {
        if let Some(v) = input.filter(|v| v.is_finite()) {
            (self.seen, self.waits) = (Some((v, now)), None);
        }
        let Some((t, _)) = self
            .seen
            .filter(|(_, at)| !line.missing && now.saturating_duration_since(*at) <= LOST_AFTER)
        else {
            self.held = None;
            let since = *self.waits.get_or_insert(now);
            let waits = self.seen.is_none() && !line.missing && now.saturating_duration_since(since) <= LOST_AFTER;
            return if waits { Reading::Waits } else { Reading::Lost };
        };
        let held = match self.held {
            Some(h) if (t - h).abs() < line.hysteresis => h,
            _ => t,
        };
        self.held = Some(held);
        Reading::Duty(curve::duty_at(&line.points, held, line.smooth), t)
    }

    /// The rounds stopped for a while (the PC slept): what it last saw is too old to go
    /// by, and it waits for a fresh value as at the start.
    fn after_a_gap(&mut self) {
        (self.seen, self.waits, self.held) = (None, None, None);
    }

    /// The next duty on the way from the last one to `target`.
    fn ramp(&mut self, target: f64, dt: f64, response_s: f64, at_once: bool) -> f64 {
        let next = self.next(target, dt, response_s, at_once);
        self.duty = Some(next);
        next
    }

    fn next(&mut self, target: f64, dt: f64, response_s: f64, at_once: bool) -> f64 {
        let Some(current) = self.duty else {
            self.ramp_to = None;
            return target;
        };
        let gap = target - current;
        if at_once || response_s <= 0.0 || gap.abs() < 0.05 {
            self.ramp_to = None;
            return target;
        }
        if self.ramp_to != Some(target) {
            self.rate = (gap.abs() / response_s).max(MIN_RATE);
            self.ramp_to = Some(target);
        }
        let step = self.rate * dt;
        if gap.abs() <= step {
            self.ramp_to = None;
            target
        } else {
            current + step.copysign(gap)
        }
    }
}

/// The speed a channel keeps on which each new one can be seen
/// ([`FanChannel::steady`]). It follows the average of what its curves ask for, and only
/// once that is [`Steady::BAND`] away; but cooling comes first:
/// - [`Steady::JUMP`] more than it runs at goes out at once (the load really rose);
/// - more than the band for [`Steady::SHORT`] in a row goes out then, whatever the average;
/// - only less waits, for [`Steady::REST`] since the last new speed.
///
/// Worked out with a made-up processor at rest and in a game, jumping by 3 to 14 °C every
/// few seconds, on the balanced curve: a new speed every 2 to 13 minutes instead of every
/// 13 s, for 2 to 5 % more speed on average.
#[derive(Clone, Copy, Debug)]
struct Steady {
    duty: f64,
    average: f64,
    /// When it last looked, and when it last took a new speed.
    at: Instant,
    since: Instant,
    /// Since when its curves ask for more than the band above it.
    short: Option<Instant>,
}

impl Steady {
    /// Percent points.
    const BAND: f64 = 5.0;
    const JUMP: f64 = 15.0;
    /// What the average goes back over, s.
    const AVERAGE: f64 = 30.0;
    const SHORT: Duration = Duration::from_secs(10);
    const REST: Duration = Duration::from_secs(60);

    fn new(now: Instant, duty: f64) -> Self {
        Self { duty, average: duty, at: now, since: now, short: None }
    }

    /// What the channel runs at, with its curves asking for `asked` now.
    fn next(&mut self, now: Instant, asked: f64) -> f64 {
        let dt = now.saturating_duration_since(self.at).as_secs_f64();
        self.at = now;
        self.average += (asked - self.average) * (1.0 - (-dt / Self::AVERAGE).exp());
        self.short = (asked > self.duty + Self::BAND).then(|| self.short.unwrap_or(now));
        let short = self.short.is_some_and(|t| now.saturating_duration_since(t) >= Self::SHORT);
        let slower = self.average < self.duty - Self::BAND
            && asked <= self.average + Self::BAND
            && now.saturating_duration_since(self.since) >= Self::REST;
        if short || asked >= self.duty + Self::JUMP {
            self.average = self.average.max(asked);
            self.take(now, asked);
        } else if slower || self.average > self.duty + Self::BAND {
            self.take(now, self.average);
        }
        self.duty
    }

    fn take(&mut self, now: Instant, duty: f64) {
        (self.duty, self.since, self.short) = (duty, now, None);
    }
}

impl Controller {
    /// Forgets everything: the next step starts afresh. (That full speed didn't start the
    /// fan stays known, so a device that drops out all the time doesn't have it tried
    /// each time.)
    fn reset(&mut self) {
        *self = Self { shaper: self.shaper.afresh(), ..Self::default() };
    }

    /// The device's worker let go of the device (stopped, paused, failed) or lost it.
    /// `left`: it got the exit settings of the channels managed then through; if not,
    /// this one's is still to be sent. Nothing changes for a channel that wasn't managed.
    pub fn ended(&mut self, left: bool) {
        if self.settling.is_some() {
            // (The worker no longer knew of it.)
            self.unanswered();
        } else if left {
            self.reset();
        } else if self.mode.is_some() {
            self.owe(self.leaves_at());
        }
    }

    /// The device didn't answer this tick, or was started again since the last one: what
    /// it took and may not have sent yet is owed again.
    pub fn unanswered(&mut self) {
        self.settling = self.settling.map(|(exit, _)| (exit, 0));
        self.shaper.taken_over();
    }

    fn owe(&mut self, exit: Option<FanSet>) {
        self.reset();
        self.releasing = Some((exit, 0));
    }

    /// Whether the channel's exit setting is still to be sent.
    pub fn owes(&self) -> bool {
        self.releasing.is_some() || matches!(self.settling, Some((_, 0)))
    }

    /// Whether Candela holds nothing of the channel any more: not managed, no exit
    /// setting still to go out or to settle, none that failed. Its record for the
    /// emergency service goes then (`guard/records.rs`); on a device given back only as a
    /// whole, once that device was stopped as well (`WorkerStatus::taken`).
    pub fn clean(&self) -> bool {
        self.mode.is_none() && self.releasing.is_none() && self.settling.is_none() && self.exit_failed.is_none()
    }

    /// The service stops: whether the channel is let go of as far as fan control is
    /// concerned (not managed, and its exit setting didn't fail; one that may not
    /// have settled yet counts as sent). Managed ones are the workers' to hand back.
    pub fn let_go_of(&self) -> bool {
        self.mode.is_none() && self.releasing.is_none() && self.exit_failed.is_none()
    }

    /// Whether its exit setting is known not to have reached the device. (One the device
    /// took and may not have sent yet is owed too.)
    pub fn not_left(&self) -> bool {
        self.releasing.is_some()
    }

    /// Leaves a channel that Candela doesn't manage any more at its exit setting, then
    /// releases it: again each tick until the device took it ([`Controller::released`]).
    /// The commands of this tick, and the exit setting among them.
    fn let_go(&mut self) -> (Vec<FanSet>, Option<FanSet>) {
        match self.settling {
            _ if self.mode.is_some() => {
                self.owe(self.leaves_at());
                // (The user's doing, or its maker's program's: managed again, it gets
                // another try.)
                self.shaper = Shaper::default();
            }
            Some((exit, 0)) => self.owe(exit),
            Some((exit, ticks)) => self.settling = (ticks > 1).then_some((exit, ticks - 1)),
            None => {}
        }
        match &mut self.releasing {
            Some((exit, tries)) => {
                *tries += 1;
                ((*exit).into_iter().chain([FanSet::Release]).collect(), *exit)
            }
            None => (Vec::new(), None),
        }
    }

    /// What the channel is left at when Candela lets go of it now: its exit setting,
    /// but never so that a fan is left standing with nothing to start it again:
    ///
    /// - "keep the last speed" (`None`): a fan that stands, or may, gets the speed at which
    ///   it surely starts (full speed where that isn't known); one that a test run turned
    ///   down gets what its settings ask for, or the lowest at which it surely turns.
    /// - a speed: a fan that stands gets at least the one at which it starts.
    ///
    /// One the user set to 0 % themselves, or gave an exit speed of 0 %, stays at that.
    pub fn leaves_at(&self) -> Option<FanSet> {
        let Some(sent) = self.sent else {
            return self.exit;
        };
        let asked = self.duty.unwrap_or(sent.high);
        let least = match self.exit {
            Some(FanSet::Duty(d)) if d >= 1.0 && sent.may_stand() => {
                // (Not known: it did turn before the run stopped it, but not at what.)
                let starts = sent.starts().unwrap_or(if sent.testing { sent.high } else { 0.0 });
                f64::from(d).max(starts)
            }
            Some(set) => return Some(set),
            None if sent.off && !sent.testing => return None,
            None if sent.off => asked,
            None if sent.may_stand() => asked.max(sent.starts().unwrap_or(sent.high)),
            None if sent.testing => asked.max(sent.edge.map_or(sent.turns_from, |e| e.lowest)),
            None => return None,
        };
        Some(FanSet::Duty(least.min(sent.high) as f32))
    }

    /// The channel isn't there any more, though its device runs: it is let go of all the
    /// same, unless its driver doesn't know it ([`Controller::unknown`]).
    pub fn went_away(&mut self) -> Vec<FanSet> {
        if self.waits { Vec::new() } else { self.let_go().0 }
    }

    /// Its driver doesn't know the channel now.
    pub fn unknown(&mut self) {
        self.waits = true;
    }

    /// The first try of a release, or the last one: what the log says aloud of those
    /// that fail.
    pub fn first_or_last_try(&self) -> bool {
        self.releasing.is_none_or(|(_, tries)| tries <= 1 || tries >= RELEASE_TRIES)
    }

    /// The device took this tick's release, but not another channel's: a driver may
    /// send them all in one message with the last of them, so this one goes out again
    /// as well, for as long as there are tries left.
    pub fn released_with_a_failed_one(&mut self) {
        self.releasing = self.releasing.filter(|(_, tries)| *tries < RELEASE_TRIES);
    }

    /// How this tick's release went (after a [`Step`] with `releasing`): done when
    /// the device took it; else it is sent again next tick, until
    /// [`RELEASE_TRIES`] have failed and the channel is left as it is.
    pub fn released(&mut self, result: Result<(), &str>) {
        let Some((exit, tries)) = self.releasing.take() else {
            return;
        };
        match result {
            Ok(()) => self.settling = Some((exit, SETTLED_AFTER)),
            Err(_) if tries < RELEASE_TRIES => self.releasing = Some((exit, tries)),
            Err(e) => {
                let left = match exit {
                    Some(FanSet::Duty(d)) => format!("set to {d:.0} %"),
                    Some(_) => "handed back".to_string(),
                    None => "released".to_string(),
                };
                let why = format!(
                    "it couldn't be {left} when Candela stopped controlling it ({e}); it may still run at the last speed Candela set"
                );
                self.exit_failed = Some((exit, why));
            }
        }
    }

    /// Why the channel may not be at its exit setting, if leaving it there failed.
    pub fn exit_failed(&self) -> Option<&str> {
        self.exit_failed.as_ref().map(|(_, why)| why.as_str())
    }

    /// The tracks for `keys`: those that were there go on, and once one came or went
    /// they all start from the duty the channel runs at, so it moves on from there.
    fn follow(&mut self, keys: Vec<String>) {
        if self.tracks.iter().map(|t| &t.key).eq(&keys) {
            return;
        }
        let mut old = std::mem::take(&mut self.tracks);
        self.tracks = keys
            .into_iter()
            .map(|key| match old.iter().position(|t| t.key == key) {
                Some(i) => old.swap_remove(i),
                None => Track { key, ..Default::default() },
            })
            .collect();
        for t in &mut self.tracks {
            (t.duty, t.ramp_to) = (self.duty, None);
        }
    }

    /// For tests: the curves that wait for their first value have waited [`LOST_AFTER`].
    #[cfg(test)]
    pub fn waited(&mut self) {
        for t in &mut self.tracks {
            t.waits = t.waits.and_then(|w| w.checked_sub(LOST_AFTER + Duration::from_millis(1)));
        }
    }

    /// [`Controller::step`] on the channel's own curve, whatever shared ones it names.
    #[cfg(test)]
    fn step_own(&mut self, now: Instant, cfg: &Effective, ch: &FanChannel, sensor: Option<f64>, critical: bool) -> Step {
        let lines = if cfg.uses_sensor() { vec![Line::own(cfg, ch.kind)] } else { Vec::new() };
        self.step(now, cfg, &lines, ch, &[sensor], critical)
    }

    /// Decides this tick's commands. `lines`: the curves it follows, `inputs`: each
    /// one's input if fresh. `under`: the critical-temperature override, a test run and
    /// what is known of the fan.
    pub fn step<'a>(
        &mut self,
        now: Instant,
        cfg: &Effective,
        lines: &[Line],
        ch: &FanChannel,
        inputs: &[Option<f64>],
        under: impl Into<Under<'a>>,
    ) -> Step {
        let Under { critical, test, measured, named_pump } = under.into();
        self.waits = false;
        let tested = std::mem::take(&mut self.testing);
        if !cfg.managed() {
            let (sets, exit) = self.let_go();
            return Step {
                releasing: !sets.is_empty(),
                sets,
                managed: false,
                exit,
                state: FanState::Unmanaged,
                duty: None,
                temp: None,
                lines: Vec::new(),
            };
        }
        (self.releasing, self.settling, self.exit_failed) = (None, None, None);
        let exit = cfg.exit_set(ch);
        if self.mode != Some(cfg.mode) {
            self.tracks.iter_mut().for_each(|t| t.held = None);
            self.zero_since = None;
            self.stalled = false;
        }
        self.mode = Some(cfg.mode);
        self.exit = exit;
        if self.last_step.is_some_and(|t| now.saturating_duration_since(t) > GAP_AFTER) {
            self.tracks.iter_mut().for_each(Track::after_a_gap);
        }
        let dt = self.last_step.map_or(0.0, |t| {
            now.saturating_duration_since(t).as_secs_f64().min(10.0)
        });
        self.last_step = Some(now);
        if cfg.mode == FanMode::Hardware && !critical {
            (self.duty, self.sent) = (None, None);
            self.tracks.clear();
            self.alarm = false;
            return Step {
                sets: vec![FanSet::Hardware],
                managed: true,
                releasing: false,
                exit,
                state: FanState::Ok,
                duty: None,
                temp: None,
                lines: Vec::new(),
            };
        }

        // Overheating: full speed at once, also in place of the motherboard's curve.
        // A pump that doesn't turn is driven at full speed as well.
        let stalled_pump = self.stalled && ch.kind == FanKind::Pump && (self.turned || !named_pump);
        let flat_out = (critical || stalled_pump).then(|| f64::from(ch.max_duty));
        let mut now_lines = Vec::new();
        // Of the curves, those that wait for their first value.
        let mut waiting = Vec::new();
        if cfg.uses_sensor() {
            self.follow(lines.iter().map(|l| format!("{:?} {:?}:{}", l.id, l.combine, l.sensors.join(","))).collect());
            for (i, (track, line)) in self.tracks.iter_mut().zip(lines).enumerate() {
                let (target, temp, lost) = match track.read(now, line, inputs.get(i).copied().flatten()) {
                    Reading::Waits if flat_out.is_none() => {
                        // (What it asked for before a gap still counts meanwhile.)
                        let duty = track.duty.unwrap_or_else(|| limit(ch, 0.0));
                        now_lines.push(LineNow { duty, temp: None, lost: false });
                        waiting.push(true);
                        continue;
                    }
                    Reading::Duty(d, t) => (d, Some(t), false),
                    Reading::Waits | Reading::Lost => (cfg.fallback_duty, None, true),
                };
                let target = limit(ch, flat_out.unwrap_or(target));
                let duty = track.ramp(target, dt, line.response_s, lost || flat_out.is_some());
                now_lines.push(LineNow { duty, temp, lost });
                waiting.push(false);
            }
            if !waiting.is_empty() && waiting.iter().all(|w| *w) {
                // Nothing to go by yet: the channel keeps what it runs at, for at most
                // LOST_AFTER, and isn't taken over before.
                return Step {
                    sets: Vec::new(),
                    managed: true,
                    releasing: false,
                    exit: self.leaves_at(),
                    state: FanState::Ok,
                    duty: None,
                    temp: None,
                    lines: now_lines,
                };
            }
        } else {
            self.follow(vec!["fixed".into()]);
            let target = limit(ch, flat_out.unwrap_or(cfg.duty));
            self.tracks[0].ramp(target, dt, cfg.response_s, flat_out.is_some());
        }
        // The highest leads (of two alike the one that has its input); one that waits
        // doesn't.
        let lead = now_lines
            .iter()
            .zip(waiting.iter().copied().chain(std::iter::repeat(false)))
            .filter(|(_, waits)| !waits)
            .map(|(l, _)| l)
            .reduce(|a, b| if b.duty > a.duty || (b.duty == a.duty && a.lost) { b } else { a });
        let state = match lead {
            _ if critical => FanState::Critical,
            Some(l) if l.lost => FanState::Fallback,
            _ if now_lines.iter().any(|l| l.lost) => FanState::Degraded,
            _ => FanState::Ok,
        };
        let temp = lead.and_then(|l| l.temp);
        let duty = self.tracks.iter().filter_map(|t| t.duty).fold(0.0, f64::max);
        let duty = if ch.steady && cfg.uses_sensor() && flat_out.is_none() && !now_lines.iter().any(|l| l.lost) {
            self.steady.get_or_insert_with(|| Steady::new(now, duty)).next(now, duty)
        } else {
            self.steady = None;
            duty
        };
        // (What the channel is counts now: it may have been made a pump since the run.)
        let role = Role::of(ch, super::measured::says_pump(cfg.label.as_deref(), cfg.connected));
        let edge = measured.and_then(|m| m.edge(role));
        // One that must always turn stood below that in its test run.
        let turned = measured.and_then(|m| m.turns_from(role)).unwrap_or(0.0);
        // Within the limits again: the ramp starts from what was sent before.
        let duty = limit(ch, duty.max(turned));
        self.duty = Some(duty);
        self.alarm = matches!(state, FanState::Critical | FanState::Fallback);
        if tested {
            self.shaper.after_test(now);
        }
        self.starts_at = edge.map(|e| e.starts);
        let (duty, state) = match test {
            // Only while nothing is wrong: an alarm is always answered.
            Some(d) if state == FanState::Ok && flat_out.is_none() => {
                self.testing = true;
                (limit(ch, d), FanState::Testing)
            }
            _ if flat_out.is_some() => {
                self.shaper.flat_out();
                (duty, state)
            }
            _ => {
                let ask = Ask { duty, low: limit(ch, 0.0), high: limit(ch, 100.0), alarm: self.alarm, skip: &cfg.skip, edge };
                (limit(ch, self.shaper.next(now, &ask)), state)
            }
        };
        self.sent = Some(Sent {
            duty,
            high: limit(ch, 100.0),
            turns_from: turns_from(ch, self.starts_at),
            edge,
            testing: self.testing,
            off: cfg.mode == FanMode::Fixed && cfg.duty < 1.0,
            zero: false,
            stands: false,
        });
        self.note_standing(now, ch);
        Step {
            sets: vec![FanSet::Duty(duty as f32)],
            managed: true,
            releasing: false,
            exit: self.leaves_at(),
            state,
            duty: Some(duty),
            temp,
            lines: now_lines,
        }
    }

    /// What the device's worker is to leave this channel at when it lets go of it:
    /// `None` when the channel is neither managed nor still to get its exit setting (it
    /// isn't in the worker's list then); else that setting as [`Controller::leaves_at`] has
    /// it, or with `power_off` the one for the PC shutting down or restarting
    /// ([`power_off_exit`]).
    pub fn worker_exit(&self, ch: &FanChannel, power_off: bool) -> Option<Option<FanSet>> {
        let owed = self.releasing.map(|(exit, _)| exit);
        match self.mode {
            Some(mode) if power_off => {
                let stands = self.sent.filter(Sent::may_stand);
                if self.exit.is_none() {
                    // How to start a fan that stands isn't known: the PC is about to lose
                    // power, so no full speed for that, unless the device keeps it.
                    let keep = stands.is_some_and(|s| s.starts().is_none() && !s.testing) && !ch.keeps_without_power;
                    return Some(if keep { None } else { self.leaves_at() });
                }
                let starts = stands.filter(|s| !s.off).and_then(|s| s.starts()).unwrap_or(0.0);
                Some(power_off_exit(&PowerOff {
                    exit: self.exit,
                    hardware_mode: mode == FanMode::Hardware,
                    duty: self.duty.map(|d| d.max(starts)),
                    alarm: self.alarm || self.stalled || stands.is_some_and(|s| s.testing && s.zero),
                    ch,
                }))
            }
            Some(_) => Some(self.leaves_at()),
            None => owed.or_else(|| self.exit_failed.as_ref().map(|(exit, _)| *exit)),
        }
    }

    /// Whether the fan reads 0 rpm now, for what it would be left at. (Not of one that full
    /// speed didn't start: more speed is no help there, and it may only lack the signal.)
    fn note_standing(&mut self, now: Instant, ch: &FanChannel) {
        let zero = self.shaper.stands(now).filter(|_| ch.fans > 0 && !self.shaper.gave_up());
        if let Some(sent) = &mut self.sent {
            (sent.zero, sent.stands) = (zero.is_some(), zero.is_some_and(|t| t >= STANDS_AFTER));
        }
    }

    /// Compares the channel's speed after this tick's command with the measured one:
    /// clearly slower or faster for a while.
    pub fn compare(&mut self, now: Instant, measured: Option<&Measured>, rpm: Option<u32>, duty: Option<f64>) -> Option<Off> {
        self.watch.saw(now, measured.filter(|_| !self.testing), duty, rpm);
        self.watch.off()
    }

    /// Notes the channel's speed after this tick's command; true when it is stalled.
    pub fn observe(
        &mut self,
        now: Instant,
        ch: &FanChannel,
        rpm: Option<u32>,
        duty: Option<f64>,
    ) -> bool {
        self.shaper.saw(now, rpm);
        self.turned |= rpm.is_some_and(|r| r > 0);
        self.note_standing(now, ch);
        // One that full speed didn't start stands, however little it is asked for.
        let expected = if self.shaper.gave_up() {
            f64::from(ch.lowest_duty()).max(1.0)
        } else {
            turns_from(ch, self.starts_at)
        };
        // A test run turns fans down until they stop; a pump that does is still stalled.
        let duty = duty.filter(|_| !self.testing || ch.kind == FanKind::Pump);
        let after = if ch.kind == FanKind::Pump { PUMP_STALL_AFTER } else { STALL_AFTER };
        let should_turn = ch.has_rpm && ch.fans > 0 && duty.is_some_and(|d| d >= expected);
        match rpm {
            Some(0) if should_turn => {
                let since = *self.zero_since.get_or_insert(now);
                self.stalled = now.saturating_duration_since(since) >= after;
            }
            // Turning, not expected to, or no reading: no evidence of a stall.
            _ => {
                self.zero_since = None;
                self.stalled = false;
            }
        }
        self.stalled
    }
}

/// What [`power_off_exit`] decides from.
#[derive(Clone, Copy, Debug)]
pub struct PowerOff<'a> {
    /// The channel's exit setting (`None`: keep the last duty).
    pub exit: Option<FanSet>,
    /// It runs in hardware mode: its board or device drives it now.
    pub hardware_mode: bool,
    /// The duty Candela commands now (none in hardware mode, or before a first step).
    pub duty: Option<f64>,
    /// It runs on an alarm: the critical override, a lost sensor or a stall.
    pub alarm: bool,
    pub ch: &'a FanChannel,
}

/// What a fan on a device that keeps its speed without power is left at, at least, when
/// the PC shuts down (percent; see [`power_off_exit`]).
const KEPT_FAN: f64 = 60.0;

/// What a managed channel is left at when the PC shuts down or restarts (not when
/// the user signs out, the PC sleeps or Candela stops otherwise: the PC runs on
/// then, and the exit setting is what the user chose for that):
///
/// - exit "hand back" (to the motherboard, the device's own control): handed
///   back, as always; the hardware takes over at once and runs it as it would.
/// - exit "keep the last speed": kept, as always. (A fan that stands:
///   [`Controller::worker_exit`].)
/// - exit a speed (100 % by default for pumps and for fans nothing takes over):
///   the speed it runs at now instead, never below its floor (a pump's lowest
///   duty); on an alarm (the critical override, a lost sensor, a stall) the
///   higher of the two. On a device that keeps its speed without power
///   ([`FanChannel::keeps_without_power`]) the next start may come without Candela:
///   a pump gets the higher of the two there too, a fan the higher of its speed now
///   and [`KEPT_FAN`] (or the exit speed, if that is lower): enough on its own, and no
///   jump to 100 % either. In hardware mode (its board drives it now) it is handed
///   back instead, unless on an alarm (the exit speed then). With no duty known
///   yet, the exit speed.
pub fn power_off_exit(p: &PowerOff) -> Option<FanSet> {
    let Some(FanSet::Duty(exit)) = p.exit else {
        return p.exit;
    };
    let exit = f64::from(exit);
    let duty = match p.duty {
        Some(now) if p.alarm => now.max(exit),
        Some(now) if p.ch.keeps_without_power && p.ch.kind == FanKind::Pump => now.max(exit),
        Some(now) if p.ch.keeps_without_power => now.max(exit.min(KEPT_FAN)),
        Some(now) => now,
        None if p.hardware_mode && !p.alarm && p.ch.can_hand_back => return Some(FanSet::Hardware),
        None => exit,
    };
    Some(FanSet::Duty(limit(p.ch, duty) as f32))
}

#[cfg(test)]
mod standing;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fans::config::{FanConfig, OnExit};

    #[test]
    fn at_power_off_a_channel_keeps_its_speed_unless_handed_back() {
        let fan = fan();
        let pump = pump();
        let at = |exit, hardware_mode, duty, alarm, ch| {
            power_off_exit(&PowerOff { exit, hardware_mode, duty, alarm, ch })
        };
        let full = Some(FanSet::Duty(100.0));
        // Hand-back and "keep" exits are as they always are.
        assert_eq!(at(Some(FanSet::Hardware), false, Some(40.0), false, &fan), Some(FanSet::Hardware));
        assert_eq!(at(None, false, Some(40.0), true, &fan), None);
        // A speed exit: the speed it runs at now.
        assert_eq!(at(full, false, Some(40.0), false, &fan), Some(FanSet::Duty(40.0)));
        // Never below the floor (the pump's lowest duty).
        assert_eq!(at(full, false, Some(20.0), false, &pump), Some(FanSet::Duty(50.0)));
        // On an alarm the higher of the two.
        assert_eq!(at(full, false, Some(40.0), true, &fan), full);
        assert_eq!(
            at(Some(FanSet::Duty(30.0)), false, Some(80.0), true, &fan),
            Some(FanSet::Duty(80.0))
        );
        // A device that keeps its speed without power, as the PC may start without
        // Candela next time: a fan at a speed that is enough by itself, not at 100 %...
        let kept = fan.clone().kept_without_power();
        assert_eq!(at(full, false, Some(20.0), false, &kept), Some(FanSet::Duty(60.0)));
        assert_eq!(at(full, false, Some(75.0), false, &kept), Some(FanSet::Duty(75.0)));
        assert_eq!(at(Some(FanSet::Duty(45.0)), false, Some(20.0), false, &kept), Some(FanSet::Duty(45.0)));
        assert_eq!(at(full, false, Some(20.0), true, &kept), full, "on an alarm the exit speed");
        // ...and a pump at its exit speed.
        let kept_pump = pump.clone().kept_without_power();
        assert_eq!(at(full, false, Some(60.0), false, &kept_pump), full);
        assert_eq!(
            at(Some(FanSet::Duty(30.0)), false, Some(80.0), false, &kept),
            Some(FanSet::Duty(80.0)),
            "never slower than now"
        );
        assert_eq!(at(full, true, None, false, &kept), Some(FanSet::Hardware));
        assert_eq!(at(None, false, Some(40.0), false, &kept), None);
        // Run by its board now: handed back, unless on an alarm.
        assert_eq!(at(full, true, None, false, &fan), Some(FanSet::Hardware));
        assert_eq!(at(full, true, None, true, &fan), full);
        // No duty known yet: the exit speed.
        assert_eq!(at(full, false, None, false, &fan), full);
    }

    #[test]
    fn the_worker_gets_the_power_off_exit_only_when_asked() {
        let t0 = Instant::now();
        let mut c = Controller::default();
        assert_eq!(c.worker_exit(&pump(), true), None, "not managed");
        let fixed = FanConfig {
            mode: FanMode::Fixed,
            duty: Some(60.0),
            ..Default::default()
        }
        .effective(&pump());
        c.step_own(t0, &fixed, &pump(), None, false);
        assert_eq!(c.worker_exit(&pump(), false), Some(Some(FanSet::Duty(100.0))));
        assert_eq!(c.worker_exit(&pump(), true), Some(Some(FanSet::Duty(60.0))));
        // The critical override: full speed now, and the higher of the two.
        c.step_own(t0 + secs(1.0), &fixed, &pump(), None, true);
        assert_eq!(c.worker_exit(&pump(), true), Some(Some(FanSet::Duty(100.0))));
        // A curve whose sensor is lost runs at its fallback: an alarm too.
        let mut f = Controller::default();
        let lost = Effective {
            on_exit: OnExit::Duty,
            exit_duty: 90.0,
            fallback_duty: 70.0,
            ..curve_cfg(0.0, 0.0)
        };
        f.step_own(t0, &lost, &fan(), None, false);
        assert_eq!(f.worker_exit(&fan(), true), Some(Some(FanSet::Duty(90.0))));
        // Its sensor back: the curve's duty (40 °C: 40 %).
        f.step_own(t0 + secs(1.0), &lost, &fan(), Some(40.0), false);
        assert_eq!(f.worker_exit(&fan(), true), Some(Some(FanSet::Duty(40.0))));
        // Going back to unmanaged: the exit setting being sent, whatever the end.
        f.step_own(t0 + secs(2.0), &FanConfig::default().effective(&fan()), &fan(), None, false);
        assert_eq!(f.worker_exit(&fan(), true), Some(Some(FanSet::Duty(90.0))));
    }

    fn fan() -> FanChannel {
        FanChannel::fan("port1", "Port 1", 3).with_min_duty(10.0)
    }

    fn pump() -> FanChannel {
        FanChannel::pump("pump", "Pump", 50.0)
    }

    /// A header the user named a pump that reads 0 rpm from the start (no speed signal)
    /// isn't driven at full speed for it; once it has turned, standing still is a stall.
    #[test]
    fn a_header_named_a_pump_goes_flat_out_only_once_it_has_turned() {
        let t0 = Instant::now();
        let header = FanChannel::fan("fan2", "Fan 2", 1);
        let ch = crate::fans::measured::counted(&header, true);
        assert_eq!((ch.kind, ch.floor), (FanKind::Pump, Some(50.0)));
        let cfg = FanConfig { mode: FanMode::Fixed, duty: Some(60.0), ..Default::default() }.effective(&ch);
        let named = Under { named_pump: true, ..Default::default() };
        let mut c = Controller::default();
        // (Its one push from standstill, as any fan's, is over after a while.)
        let mut sent = 0.0;
        for s in 0..40 {
            let d = duty(&c.step(t0 + secs(f64::from(s)), &cfg, &[], &ch, &[], named));
            c.observe(t0 + secs(f64::from(s)), &ch, Some(0), Some(d));
            sent = d;
        }
        assert!(c.stalled, "stalled, as the page says");
        assert_eq!(sent, 60.0, "but not flat out");
        c.observe(t0 + secs(40.0), &ch, Some(1800), Some(60.0));
        c.observe(t0 + secs(41.0), &ch, Some(0), Some(60.0));
        assert!(c.observe(t0 + secs(47.0), &ch, Some(0), Some(60.0)));
        assert_eq!(duty(&c.step(t0 + secs(48.0), &cfg, &[], &ch, &[], named)), 100.0);
    }

    fn secs(s: f64) -> Duration {
        Duration::from_secs_f64(s)
    }

    /// A straight two-point curve, 20 % at 30 °C to 100 % at 70 °C (2 %/°C).
    fn curve_cfg(hysteresis: f64, response_s: f64) -> Effective {
        FanConfig {
            mode: FanMode::Curve,
            points: Some(vec![[30.0, 20.0], [70.0, 100.0]]),
            smooth: Some(false),
            hysteresis: Some(hysteresis),
            response_s: Some(response_s),
            ..Default::default()
        }
        .effective(&fan())
    }

    /// The one duty a step sends, to 6 decimals.
    fn duty(step: &Step) -> f64 {
        assert!(
            matches!(step.sets.as_slice(), [FanSet::Duty(_)]),
            "one duty: {:?}",
            step.sets
        );
        (step.duty.expect("a duty") * 1e6).round() / 1e6
    }

    #[test]
    fn unmanaged_channels_get_nothing() {
        let mut c = Controller::default();
        let cfg = FanConfig::default().effective(&fan());
        let t0 = Instant::now();
        for i in 0..10 {
            let s = c.step_own(t0 + secs(f64::from(i)), &cfg, &fan(), Some(50.0), false);
            assert!(s.sets.is_empty() && !s.managed);
            assert_eq!(s.state, FanState::Unmanaged);
        }
    }

    #[test]
    fn the_curve_follows_the_sensor() {
        let mut c = Controller::default();
        let cfg = curve_cfg(0.0, 0.0);
        let t0 = Instant::now();
        let s = c.step_own(t0, &cfg, &fan(), Some(50.0), false);
        assert_eq!(duty(&s), 60.0);
        assert_eq!(
            (s.state, s.temp, s.managed),
            (FanState::Ok, Some(50.0), true)
        );
        assert_eq!(
            s.exit,
            Some(FanSet::Hardware),
            "fans go back to the motherboard"
        );
        assert_eq!(
            duty(&c.step_own(t0 + secs(1.0), &cfg, &fan(), Some(65.0), false)),
            90.0
        );
        // Below the curve and the hub's 10 %: the lowest the channel runs at.
        let low = FanConfig {
            points: Some(vec![[30.0, 0.0], [70.0, 100.0]]),
            ..Default::default()
        };
        let low = Effective {
            points: low.points.unwrap(),
            ..cfg
        };
        assert_eq!(
            duty(&c.step_own(t0 + secs(2.0), &low, &fan(), Some(20.0), false)),
            10.0
        );
    }

    #[test]
    fn hysteresis_holds_small_moves() {
        let mut c = Controller::default();
        let cfg = curve_cfg(2.0, 0.0);
        let t0 = Instant::now();
        assert_eq!(duty(&c.step_own(t0, &cfg, &fan(), Some(50.0), false)), 60.0);
        // Up and down by less than 2 °C: no change.
        for (i, t) in [51.0, 51.9, 48.5, 50.5].iter().enumerate() {
            let s = c.step_own(t0 + secs(1.0 + i as f64), &cfg, &fan(), Some(*t), false);
            assert_eq!(duty(&s), 60.0, "at {t} °C");
            assert_eq!(s.temp, Some(*t), "the live value is still shown");
        }
        // 2 °C or more: the curve follows, from the new value.
        assert_eq!(
            duty(&c.step_own(t0 + secs(5.0), &cfg, &fan(), Some(52.0), false)),
            64.0
        );
        assert_eq!(
            duty(&c.step_own(t0 + secs(6.0), &cfg, &fan(), Some(50.5), false)),
            64.0
        );
        assert_eq!(
            duty(&c.step_own(t0 + secs(7.0), &cfg, &fan(), Some(49.9), false)),
            59.8
        );
    }

    #[test]
    fn response_ramps_to_a_new_target() {
        let mut c = Controller::default();
        let cfg = curve_cfg(0.0, 4.0);
        let t0 = Instant::now();
        assert_eq!(
            duty(&c.step_own(t0, &cfg, &fan(), Some(40.0), false)),
            40.0,
            "first command: at once"
        );
        // Target 80 %: 40 points in 4 s, 10 per second.
        let mut seen = Vec::new();
        for i in 1..=5 {
            seen.push(duty(&c.step_own(
                t0 + secs(f64::from(i)),
                &cfg,
                &fan(),
                Some(60.0),
                false,
            )));
        }
        assert_eq!(seen, vec![50.0, 60.0, 70.0, 80.0, 80.0]);
        // Down again just as smoothly.
        assert_eq!(
            duty(&c.step_own(t0 + secs(7.0), &cfg, &fan(), Some(40.0), false)),
            60.0,
            "2 s at 10 %/s"
        );
        // Fixed mode ramps as well; response 0 jumps.
        let fixed = Effective {
            mode: FanMode::Fixed,
            duty: 30.0,
            response_s: 0.0,
            ..cfg
        };
        assert_eq!(duty(&c.step_own(t0 + secs(8.0), &fixed, &fan(), None, false)), 30.0);
    }

    #[test]
    fn a_lost_sensor_falls_back_at_once_and_recovers_smoothly() {
        let mut c = Controller::default();
        let cfg = Effective {
            fallback_duty: 85.0,
            ..curve_cfg(0.0, 2.0)
        };
        let t0 = Instant::now();
        assert_eq!(duty(&c.step_own(t0, &cfg, &fan(), Some(40.0), false)), 40.0);
        // Missing for less than 3 s: the last value holds.
        let s = c.step_own(t0 + secs(2.0), &cfg, &fan(), None, false);
        assert_eq!((duty(&s), s.state), (40.0, FanState::Ok));
        // Then the fallback, at once, whatever the response.
        let s = c.step_own(t0 + secs(3.5), &cfg, &fan(), None, false);
        assert_eq!(
            (duty(&s), s.state, s.temp),
            (85.0, FanState::Fallback, None)
        );
        // Back: ramps down from the fallback to the curve (40 %) over 2 s.
        let s = c.step_own(t0 + secs(4.5), &cfg, &fan(), Some(40.0), false);
        assert_eq!((duty(&s), s.state), (62.5, FanState::Ok));
        assert_eq!(
            duty(&c.step_own(t0 + secs(5.5), &cfg, &fan(), Some(40.0), false)),
            40.0
        );
        // A sensor without a value from the start is lost once it had LOST_AFTER for one.
        let mut fresh = Controller::default();
        let s = fresh.step_own(t0, &cfg, &fan(), None, false);
        assert!(s.sets.is_empty() && s.managed, "{s:?}");
        let s = fresh.step_own(t0 + secs(3.5), &cfg, &fan(), None, false);
        assert_eq!((duty(&s), s.state), (85.0, FanState::Fallback));
    }

    #[test]
    fn a_curve_waits_for_its_first_value_and_sends_nothing_meanwhile() {
        let mut c = Controller::default();
        let cfg = curve_cfg(0.0, 2.0);
        let t0 = Instant::now();
        // Candela starts before the first sensor round: no full speed.
        for t in [0.0, 1.0, 2.0, 3.0] {
            let s = c.step_own(t0 + secs(t), &cfg, &fan(), None, false);
            assert!(s.sets.is_empty() && s.managed && s.duty.is_none(), "at {t} s: {s:?}");
        }
        let s = c.step_own(t0 + secs(3.0), &cfg, &fan(), Some(40.0), false);
        assert_eq!((duty(&s), s.state), (40.0, FanState::Ok), "straight to the curve");
        // After a sleep the readings are old: it waits again, from what it ran at.
        let woke = t0 + secs(3.0) + GAP_AFTER + secs(1.0);
        let s = c.step_own(woke, &cfg, &fan(), None, false);
        assert!(s.sets.is_empty(), "{s:?}");
        let s = c.step_own(woke + secs(1.0), &cfg, &fan(), Some(50.0), false);
        assert_eq!(duty(&s), 50.0);
        // Too hot while it waits: full speed all the same.
        let mut c = Controller::default();
        let s = c.step_own(t0, &cfg, &fan(), None, true);
        assert_eq!((duty(&s), s.state), (100.0, FanState::Critical));
        // A pump waits too, and gets no less than its floor once it goes by the curve.
        let mut c = Controller::default();
        let points = Some(vec![[30.0, 0.0], [70.0, 100.0]]);
        let pump_cfg = FanConfig { mode: FanMode::Curve, points, ..Default::default() }.effective(&pump());
        assert!(c.step_own(t0, &pump_cfg, &pump(), None, false).sets.is_empty());
        let s = c.step_own(t0 + secs(1.0), &pump_cfg, &pump(), Some(30.0), false);
        assert_eq!(duty(&s), f64::from(pump().lowest_duty()));
    }

    #[test]
    fn a_pump_never_goes_below_its_floor() {
        let mut c = Controller::default();
        let t0 = Instant::now();
        // Values below the floor can't be saved, but even if they were...
        let cfg = Effective {
            mode: FanMode::Fixed,
            duty: 20.0,
            fallback_duty: 0.0,
            exit_duty: 10.0,
            ..FanConfig::default().effective(&pump())
        };
        let s = c.step_own(t0, &cfg, &pump(), None, false);
        assert_eq!(duty(&s), 50.0);
        assert_eq!(s.exit, Some(FanSet::Duty(50.0)));
        let curve = Effective {
            mode: FanMode::Curve,
            points: vec![[30.0, 0.0], [80.0, 40.0]],
            ..cfg.clone()
        };
        assert_eq!(
            duty(&c.step_own(t0 + secs(1.0), &curve, &pump(), Some(70.0), false)),
            50.0
        );
        let s = c.step_own(t0 + secs(9.0), &curve, &pump(), None, false);
        assert_eq!((duty(&s), s.state), (50.0, FanState::Fallback));
        // The pump presets start at or above the floor anyway.
        let preset = Effective {
            mode: FanMode::Preset,
            preset: "quiet".into(),
            ..cfg
        };
        assert_eq!(
            duty(&c.step_own(t0 + secs(10.0), &preset, &pump(), Some(30.0), false)),
            50.0
        );
    }

    #[test]
    fn hardware_and_going_back_to_unmanaged() {
        let mut c = Controller::default();
        let t0 = Instant::now();
        let hw = Effective {
            mode: FanMode::Hardware,
            ..FanConfig::default().effective(&fan())
        };
        let s = c.step_own(t0, &hw, &fan(), None, false);
        assert_eq!(
            (s.sets.clone(), s.duty, s.managed),
            (vec![FanSet::Hardware], None, true)
        );
        // Unmanaged again: the exit setting once, then the release; nothing after.
        let off = FanConfig::default().effective(&fan());
        let s = c.step_own(t0 + secs(1.0), &off, &fan(), None, false);
        assert_eq!(s.sets, vec![FanSet::Hardware, FanSet::Release]);
        assert!(s.releasing && !s.managed);
        c.released(Ok(()));
        let s = c.step_own(t0 + secs(2.0), &off, &fan(), None, false);
        assert!(s.sets.is_empty() && !s.releasing);
        // A pump's default exit is 100 %; "keep" sends only the release.
        let mut p = Controller::default();
        let fixed = FanConfig {
            mode: FanMode::Fixed,
            ..Default::default()
        }
        .effective(&pump());
        p.step_own(t0, &fixed, &pump(), None, false);
        let s = p.step_own(
            t0 + secs(1.0),
            &FanConfig::default().effective(&pump()),
            &pump(),
            None,
            false,
        );
        assert_eq!(s.sets, vec![FanSet::Duty(100.0), FanSet::Release]);
        let keep = Effective {
            on_exit: OnExit::Keep,
            ..fixed
        };
        p.step_own(t0 + secs(2.0), &keep, &pump(), None, false);
        let s = p.step_own(
            t0 + secs(3.0),
            &FanConfig::default().effective(&pump()),
            &pump(),
            None,
            false,
        );
        assert_eq!(s.sets, vec![FanSet::Release]);
    }

    /// A pump fixed at 55 % goes back to unmanaged while its device doesn't answer:
    /// the 100 % and the release are sent again until they get through.
    #[test]
    fn an_exit_setting_the_device_didnt_take_is_sent_again() {
        let mut p = Controller::default();
        let t0 = Instant::now();
        let fixed = FanConfig {
            mode: FanMode::Fixed,
            duty: Some(55.0),
            ..Default::default()
        }
        .effective(&pump());
        let off = FanConfig::default().effective(&pump());
        let exit = vec![FanSet::Duty(100.0), FanSet::Release];
        p.step_own(t0, &fixed, &pump(), None, false);
        for i in 1..=3 {
            let s = p.step_own(t0 + secs(f64::from(i)), &off, &pump(), None, false);
            assert_eq!((s.sets, s.releasing, s.exit), (exit.clone(), true, Some(FanSet::Duty(100.0))));
            p.released(Err("USB error"));
            assert_eq!(p.exit_failed(), None);
        }
        // It got through: nothing more.
        assert_eq!(p.step_own(t0 + secs(4.0), &off, &pump(), None, false).sets, exit);
        p.released(Ok(()));
        assert!(p.step_own(t0 + secs(5.0), &off, &pump(), None, false).sets.is_empty());
        assert_eq!(p.exit_failed(), None);

        // It never gets through: given up after RELEASE_TRIES, and said until the
        // channel is managed again.
        p.step_own(t0 + secs(6.0), &fixed, &pump(), None, false);
        for i in 0..RELEASE_TRIES {
            let s = p.step_own(t0 + secs(7.0 + f64::from(i)), &off, &pump(), None, false);
            assert_eq!(s.sets, exit, "try {i}");
            p.released(Err("USB error"));
        }
        let s = p.step_own(t0 + secs(40.0), &off, &pump(), None, false);
        assert!(s.sets.is_empty() && !s.releasing);
        let why = p.exit_failed().expect("said");
        assert!(why.contains("set to 100 %") && why.contains("USB error"), "{why}");
        // The device's worker has it on its list still: said until it got through there.
        let gave_up = |p: &Controller| {
            assert!(!p.owes() && p.worker_exit(&pump(), false) == Some(Some(FanSet::Duty(100.0))));
            p.exit_failed().is_some()
        };
        p.ended(false);
        assert!(gave_up(&p));
        let mut q = Controller { exit_failed: p.exit_failed.clone(), ..Default::default() };
        assert!(gave_up(&q));
        q.ended(true);
        assert!(q.exit_failed().is_none() && q.worker_exit(&pump(), false).is_none());
        p.step_own(t0 + secs(41.0), &fixed, &pump(), None, false);
        assert_eq!(p.exit_failed(), None);
        // Managed again before the release got through: the release is dropped.
        p.step_own(t0 + secs(42.0), &off, &pump(), None, false);
        p.released(Err("USB error"));
        let s = p.step_own(t0 + secs(43.0), &fixed, &pump(), None, false);
        assert!(s.managed && !s.releasing);
        p.released(Err("late"));
        assert_eq!(p.exit_failed(), None);
    }

    /// What the device's worker couldn't leave at its exit setting is still owed that:
    /// it goes out once the device takes commands, unless the channel is managed then.
    #[test]
    fn an_exit_setting_that_is_owed_waits_for_the_device() {
        let mut p = Controller::default();
        let t0 = Instant::now();
        let fixed = FanConfig {
            mode: FanMode::Fixed,
            duty: Some(55.0),
            ..Default::default()
        }
        .effective(&pump());
        let off = FanConfig::default().effective(&pump());
        let exit = vec![FanSet::Duty(100.0), FanSet::Release];
        let step = |p: &mut Controller, cfg: &Effective, s: f64| p.step_own(t0 + secs(s), cfg, &pump(), None, false);
        // Never managed: nothing.
        p.ended(false);
        assert!(!p.owes());
        step(&mut p, &fixed, 1.0);
        for _ in 0..3 {
            p.ended(false);
            assert!(p.owes());
        }
        // Its channel is gone for the moment, and its driver doesn't know it: it waits.
        assert_eq!(p.went_away(), exit);
        p.unknown();
        assert!(p.went_away().is_empty() && p.owes());
        assert_eq!(p.worker_exit(&pump(), false), Some(Some(FanSet::Duty(100.0))));
        let s = step(&mut p, &off, 2.0);
        assert_eq!((s.sets, s.releasing, s.managed), (exit.clone(), true, false));
        p.released(Ok(()));
        assert!(!p.owes() && step(&mut p, &off, 3.0).sets.is_empty());
        // Managed when the device is back: Candela's speed, no exit setting.
        step(&mut p, &fixed, 4.0);
        p.ended(false);
        assert_eq!(step(&mut p, &fixed, 5.0).sets, [FanSet::Duty(55.0)]);
        assert!(!p.owes());
        // Nothing against this channel, but another's failed with it: again, as often,
        // and without a word in the end.
        for i in 0..RELEASE_TRIES {
            assert_eq!(step(&mut p, &off, 6.0 + f64::from(i)).sets, exit, "try {i}");
            p.released_with_a_failed_one();
        }
        assert!(!p.owes() && p.exit_failed().is_none());
    }

    /// A channel that goes away gets the exit setting it is owed until the device took it.
    #[test]
    fn a_channel_that_went_away_is_let_go_of() {
        let t0 = Instant::now();
        let fixed = FanConfig {
            mode: FanMode::Fixed,
            duty: Some(55.0),
            ..Default::default()
        }
        .effective(&pump());
        let exit = vec![FanSet::Duty(100.0), FanSet::Release];
        // While Candela manages it, and before the device that lost it is back.
        for lost in [false, true] {
            let mut p = Controller::default();
            p.step_own(t0, &fixed, &pump(), None, false);
            if lost {
                p.ended(false);
            }
            for _ in 0..3 {
                assert_eq!(p.went_away(), exit);
                p.released(Err("USB error"));
            }
            assert_eq!(p.went_away(), exit);
            p.ended(true);
            assert!(p.went_away().is_empty() && !p.owes());
        }
        // Never managed: nothing.
        assert!(Controller::default().went_away().is_empty());
        // Managed again when it is back, and gone again: its driver may know it by then.
        let mut p = Controller::default();
        p.step_own(t0, &fixed, &pump(), None, false);
        p.went_away();
        p.unknown();
        assert_eq!(p.step_own(t0 + secs(1.0), &fixed, &pump(), None, false).sets, [FanSet::Duty(55.0)]);
        assert_eq!(p.went_away(), exit);
    }

    /// A driver may take a release and send it a round later: a device that drops out
    /// before that is owed it again, one that ran on isn't.
    #[test]
    fn a_release_counts_once_the_device_ran_on() {
        let t0 = Instant::now();
        let fixed = FanConfig {
            mode: FanMode::Fixed,
            duty: Some(55.0),
            ..Default::default()
        }
        .effective(&pump());
        let off = FanConfig::default().effective(&pump());
        let exit = vec![FanSet::Duty(100.0), FanSet::Release];
        let after = |ticks: u32| {
            let mut p = Controller::default();
            p.step_own(t0, &fixed, &pump(), None, false);
            assert_eq!(p.step_own(t0 + secs(1.0), &off, &pump(), None, false).sets, exit);
            p.released(Ok(()));
            for i in 0..ticks {
                let s = p.step_own(t0 + secs(2.0 + f64::from(i)), &off, &pump(), None, false);
                assert!(s.sets.is_empty() && !p.owes(), "tick {i}");
            }
            p
        };
        let again = |p: &mut Controller, cfg: &Effective| p.step_own(t0 + secs(20.0), cfg, &pump(), None, false).sets;
        for ticks in 0..SETTLED_AFTER {
            // Whatever its worker says it left: this channel wasn't among them any more.
            for left in [false, true] {
                let mut p = after(ticks);
                for _ in 0..3 {
                    p.ended(left);
                    assert!(p.owes(), "{ticks} ticks, {left}");
                }
                assert_eq!(again(&mut p, &off), exit);
                // While the device is paused its worker lets go of it with that: done.
                p.ended(true);
                assert!(!p.owes() && again(&mut p, &off).is_empty());
            }
        }
        let mut p = after(1);
        p.unanswered();
        assert_eq!(again(&mut p, &off), exit);
        // Managed again: Candela's speed.
        let mut p = after(1);
        p.ended(false);
        assert_eq!(again(&mut p, &fixed), [FanSet::Duty(55.0)]);
        assert!(!p.owes());
        // It ran on for long enough.
        let mut p = after(SETTLED_AFTER);
        p.ended(false);
        p.unanswered();
        assert!(!p.owes() && again(&mut p, &off).is_empty());
    }

    #[test]
    fn a_channel_that_doesnt_turn_is_stalled_and_a_stalled_pump_runs_flat_out() {
        let mut c = Controller::default();
        let t0 = Instant::now();
        let cfg = FanConfig {
            mode: FanMode::Fixed,
            duty: Some(40.0),
            ..Default::default()
        }
        .effective(&fan());
        for i in 0..10 {
            let t = t0 + secs(f64::from(i));
            let s = c.step_own(t, &cfg, &fan(), None, false);
            assert!(
                !c.observe(t, &fan(), Some(0), s.duty),
                "spinning up at {i} s"
            );
        }
        let t = t0 + secs(10.0);
        let s = c.step_own(t, &cfg, &fan(), None, false);
        assert!(c.observe(t, &fan(), Some(0), s.duty));
        assert_eq!(
            duty(&c.step_own(t0 + secs(11.0), &cfg, &fan(), None, false)),
            100.0,
            "one try to start it (control/standing.rs)"
        );
        assert!(
            !c.observe(t0 + secs(11.0), &fan(), Some(300), Some(40.0)),
            "turning again"
        );
        // No tachometer reading, or no fans on the port: no stall.
        assert!(!c.observe(t0 + secs(20.0), &fan(), None, Some(40.0)));
        let empty = FanChannel::fan("port4", "Port 4", 0).with_min_duty(10.0);
        c.observe(t0, &empty, Some(0), Some(40.0));
        assert!(!c.observe(t0 + secs(20.0), &empty, Some(0), Some(40.0)));
        // A fan that may stop isn't stalled at a low duty.
        let stoppable = FanChannel::fan("f", "F", 1).with_stop(true);
        c.observe(t0, &stoppable, Some(0), Some(20.0));
        assert!(!c.observe(t0 + secs(20.0), &stoppable, Some(0), Some(20.0)));
        // Nor is one on a motherboard header, whose lowest duty isn't known; from
        // 30 % on it is.
        let mut h = Controller::default();
        let header = FanChannel::fan("header1", "Chassis 1", 1);
        h.observe(t0, &header, Some(0), Some(20.0));
        assert!(!h.observe(t0 + secs(20.0), &header, Some(0), Some(20.0)));
        h.observe(t0 + secs(21.0), &header, Some(0), Some(30.0));
        assert!(h.observe(t0 + secs(31.0), &header, Some(0), Some(30.0)));

        let mut p = Controller::default();
        let quiet = FanConfig {
            mode: FanMode::Fixed,
            duty: Some(60.0),
            ..Default::default()
        }
        .effective(&pump());
        p.step_own(t0, &quiet, &pump(), None, false);
        p.observe(t0, &pump(), Some(0), Some(60.0));
        assert!(p.observe(t0 + secs(6.0), &pump(), Some(0), Some(60.0)));
        assert_eq!(
            duty(&p.step_own(t0 + secs(7.0), &quiet, &pump(), None, false)),
            100.0,
            "at once"
        );
        p.observe(t0 + secs(7.0), &pump(), Some(2400), Some(100.0));
        let back = p.step_own(
            t0 + secs(8.0),
            &Effective {
                response_s: 0.0,
                ..quiet
            },
            &pump(),
            None,
            false,
        );
        assert_eq!(duty(&back), 60.0);
    }

    /// A channel kept steady on [`curve_cfg`]'s curve (2 %/°C), a tick a second: what it
    /// runs at with the temperature `temp` gives for each second.
    fn kept_steady(seconds: u32, temp: impl Fn(u32) -> f64) -> Vec<f64> {
        let mut c = Controller::default();
        let (cfg, ch) = (curve_cfg(0.0, 0.0), fan().kept_steady());
        let t0 = Instant::now();
        (0..seconds).map(|s| duty(&c.step_own(t0 + secs(f64::from(s)), &cfg, &ch, Some(temp(s)), false))).collect()
    }

    /// The seconds at which the speed changed.
    fn changes(duties: &[f64]) -> Vec<usize> {
        (1..duties.len()).filter(|i| duties[*i] != duties[i - 1]).collect()
    }

    #[test]
    fn a_steady_channel_keeps_its_speed_while_its_curve_hovers() {
        // 6 °C up for a second in every five: 12 % each time, but the average stays near.
        let jumps = |s: u32| if s % 5 == 4 { 46.0 } else { 40.0 };
        let d = kept_steady(600, jumps);
        assert!(d.iter().all(|d| *d == 40.0), "{:?}", changes(&d));
        // Another channel gets a new speed twice in every five seconds.
        let (mut c, cfg, t0) = (Controller::default(), curve_cfg(0.0, 0.0), Instant::now());
        let other: Vec<f64> = (0..600)
            .map(|s| duty(&c.step_own(t0 + secs(f64::from(s)), &cfg, &fan(), Some(jumps(s)), false)))
            .collect();
        assert!(changes(&other).len() > 230, "{}", changes(&other).len());
    }

    #[test]
    fn a_steady_channel_follows_more_heat_at_once_or_within_ten_seconds() {
        // A load: 30 % more goes out in the same second, and that is all.
        let d = kept_steady(600, |s| if s < 100 { 40.0 } else { 55.0 });
        assert_eq!((changes(&d), d[100]), (vec![100], 70.0));
        // 12 % more, for good: once it has been asked for for ten seconds at most.
        let d = kept_steady(600, |s| if s < 100 { 40.0 } else { 46.0 });
        let first = changes(&d)[0];
        assert!((100..=110).contains(&first) && d[110] >= 52.0 - Steady::BAND && *d.last().unwrap() >= 47.0, "{first} {d:?}");
        // However the temperature goes, it is never more than the band short for longer.
        let (mut short, mut longest) = (0, 0);
        let temp = |s: u32| 50.0 + 9.0 * f64::from(s * 7919 % 101) / 100.0 + 6.0 * (f64::from(s) / 40.0).sin();
        for (s, d) in kept_steady(3000, temp).into_iter().enumerate() {
            let asked = 20.0 + (temp(s as u32) - 30.0) * 2.0;
            assert!(asked - d < Steady::JUMP + 1e-6, "{s}: {d} for {asked}");
            short = if asked - d > Steady::BAND + 1e-6 { short + 1 } else { 0 };
            longest = longest.max(short);
        }
        assert!(longest <= 10, "{longest}");
    }

    #[test]
    fn a_steady_channel_slows_down_in_a_few_steps_a_minute_apart() {
        let d = kept_steady(900, |s| if s < 30 { 60.0 } else { 40.0 });
        let steps = changes(&d);
        assert!(steps[0] >= 60 && steps.len() <= 4 && steps.windows(2).all(|w| w[1] - w[0] >= 60), "{steps:?}");
        assert!((40.0..=45.0).contains(d.last().unwrap()), "{:?}", d.last());
    }

    #[test]
    fn a_steady_channel_takes_a_fixed_speed_an_alarm_and_a_test_run_at_once() {
        let mut c = Controller::default();
        let (curve, ch) = (curve_cfg(0.0, 0.0), fan().kept_steady());
        let fixed = Effective { mode: FanMode::Fixed, duty: 30.0, ..curve.clone() };
        let t0 = Instant::now();
        let at = |s: f64| t0 + secs(s);
        assert_eq!(duty(&c.step_own(at(0.0), &curve, &ch, Some(50.0), false)), 60.0);
        assert_eq!(duty(&c.step_own(at(1.0), &fixed, &ch, Some(50.0), false)), 30.0);
        // What the curve asked for before that is forgotten.
        assert_eq!(duty(&c.step_own(at(2.0), &curve, &ch, Some(40.0), false)), 40.0);
        assert_eq!(duty(&c.step_own(at(3.0), &curve, &ch, Some(40.0), true)), 100.0);
        assert_eq!(duty(&c.step_own(at(4.0), &curve, &ch, Some(40.0), false)), 40.0);
        // A test run turns it down whatever the curve asks for.
        let line = [Line::own(&curve, ch.kind)];
        let run = Under { test: Some(20.0), ..Default::default() };
        let s = c.step(at(5.0), &curve, &line, &ch, &[Some(50.0)], run);
        assert!(matches!(s.sets.as_slice(), [FanSet::Duty(d)] if *d == 20.0), "{:?}", s.sets);
        // The sensor is lost: its fallback speed, though that is only a little more.
        let near = Effective { fallback_duty: 43.0, ..curve.clone() };
        let mut c = Controller::default();
        assert_eq!(duty(&c.step_own(at(0.0), &near, &ch, Some(40.0), false)), 40.0);
        let s = c.step_own(at(4.0), &near, &ch, None, false);
        assert_eq!((duty(&s), s.state), (43.0, FanState::Fallback));
    }

    #[test]
    fn a_critical_temperature_runs_every_managed_channel_flat_out_then_ramps_back() {
        let t0 = Instant::now();
        let cfg = curve_cfg(0.0, 4.0);
        let mut c = Controller::default();
        assert_eq!(duty(&c.step_own(t0, &cfg, &fan(), Some(40.0), false)), 40.0);
        // At once, whatever the response time.
        let s = c.step_own(t0 + secs(1.0), &cfg, &fan(), Some(40.0), true);
        assert_eq!((duty(&s), s.state), (100.0, FanState::Critical));
        assert_eq!(s.temp, Some(40.0), "the curve's sensor is still shown");
        // Over: back to the curve through the ramp (60 points in 4 s).
        let s = c.step_own(t0 + secs(2.0), &cfg, &fan(), Some(40.0), false);
        assert_eq!((duty(&s), s.state), (85.0, FanState::Ok));
        // Hardware mode leaves the motherboard's curve meanwhile, and goes back after.
        let hw = Effective {
            mode: FanMode::Hardware,
            ..FanConfig::default().effective(&fan())
        };
        let mut h = Controller::default();
        assert_eq!(h.step_own(t0, &hw, &fan(), None, false).sets, vec![FanSet::Hardware]);
        let s = h.step_own(t0 + secs(1.0), &hw, &fan(), None, true);
        assert_eq!((s.sets.clone(), s.state), (vec![FanSet::Duty(100.0)], FanState::Critical));
        assert_eq!(h.step_own(t0 + secs(2.0), &hw, &fan(), None, false).sets, vec![FanSet::Hardware]);
        // A pump too; unmanaged channels are never touched.
        let mut p = Controller::default();
        let fixed = FanConfig {
            mode: FanMode::Fixed,
            duty: Some(60.0),
            ..Default::default()
        }
        .effective(&pump());
        assert_eq!(duty(&p.step_own(t0, &fixed, &pump(), None, true)), 100.0);
        let mut u = Controller::default();
        let off = FanConfig::default().effective(&fan());
        assert!(u.step_own(t0, &off, &fan(), Some(99.0), true).sets.is_empty());
    }

    #[test]
    fn switching_sensors_starts_afresh() {
        let mut c = Controller::default();
        let t0 = Instant::now();
        let cfg = curve_cfg(5.0, 0.0);
        c.step_own(t0, &cfg, &fan(), Some(50.0), false);
        let other = Effective {
            sensor: "gpu.temp".into(),
            sensors: vec!["gpu.temp".into()],
            ..cfg
        };
        // The hysteresis reference was the CPU's: the GPU's 52 °C applies at once.
        assert_eq!(
            duty(&c.step_own(t0 + secs(1.0), &other, &fan(), Some(52.0), false)),
            64.0
        );
    }

    /// Two curves with the points of [`curve_cfg`], the second `add` % above.
    fn two(hysteresis: [f64; 2], response_s: [f64; 2], add: f64) -> (Effective, Vec<Line>) {
        let cfg = Effective { fallback_duty: 70.0, ..curve_cfg(0.0, 0.0) };
        let line = |i: usize| Line {
            id: Some(format!("c{}", i + 1)),
            hysteresis: hysteresis[i],
            response_s: response_s[i],
            sensors: vec![["cpu.temp", "gpu.temp"][i].into()],
            points: vec![[30.0, 20.0 + add * i as f64], [70.0, 100.0]],
            ..Line::own(&cfg, FanKind::Fan)
        };
        (cfg.clone(), vec![line(0), line(1)])
    }

    #[test]
    fn the_highest_of_several_curves_counts() {
        let (cfg, lines) = two([0.0; 2], [0.0; 2], 0.0);
        let mut c = Controller::default();
        let t0 = Instant::now();
        let mut at = |s: f64, cpu: f64, gpu: f64| c.step(t0 + secs(s), &cfg, &lines, &fan(), &[Some(cpu), Some(gpu)], false);
        let s = at(0.0, 40.0, 50.0);
        assert_eq!((duty(&s), s.temp, s.state), (60.0, Some(50.0), FanState::Ok), "the graphics card's");
        assert_eq!(s.lines.iter().map(|l| l.duty).collect::<Vec<_>>(), [40.0, 60.0]);
        let s = at(1.0, 60.0, 50.0);
        assert_eq!((duty(&s), s.temp), (80.0, Some(60.0)), "the processor's");
        // Too hot: full speed, whichever.
        let s = c.step(t0 + secs(2.0), &cfg, &lines, &fan(), &[Some(30.0), Some(30.0)], true);
        assert_eq!((duty(&s), s.state), (100.0, FanState::Critical));
    }

    /// A curve with a slow response leads and falls away; one with none takes over: the
    /// fan comes down the slow one's way until it meets the other.
    #[test]
    fn the_fan_doesnt_jump_when_another_curve_takes_the_lead() {
        let (cfg, lines) = two([0.0; 2], [10.0, 0.0], 0.0);
        let mut c = Controller::default();
        let t0 = Instant::now();
        let mut at = |s: f64, cpu: f64, gpu: f64| duty(&c.step(t0 + secs(s), &cfg, &lines, &fan(), &[Some(cpu), Some(gpu)], false));
        assert_eq!(at(0.0, 60.0, 40.0), 80.0);
        // 80 % to 20 % in 10 s: 6 points a second, until the other one's 40 %.
        let way: Vec<f64> = (1..=9).map(|i| at(f64::from(i), 30.0, 40.0)).collect();
        assert_eq!(way, [74.0, 68.0, 62.0, 56.0, 50.0, 44.0, 40.0, 40.0, 40.0]);
        // Each keeps its own hysteresis: the leader's sensor hovers, the other's moves.
        let (cfg, lines) = two([5.0, 0.0], [0.0; 2], 0.0);
        let mut c = Controller::default();
        let mut at = |s: f64, cpu: f64, gpu: f64| duty(&c.step(t0 + secs(s), &cfg, &lines, &fan(), &[Some(cpu), Some(gpu)], false));
        assert_eq!(at(0.0, 50.0, 40.0), 60.0);
        assert_eq!(at(1.0, 47.0, 49.0), 60.0, "held at the processor's 50 °C");
        assert_eq!(at(2.0, 47.0, 51.0), 62.0);
        assert_eq!(at(3.0, 47.0, 40.0), 60.0, "back to the one held");
    }

    #[test]
    fn a_curve_without_its_sensor_asks_for_the_fallback_and_never_less_than_the_others() {
        let (cfg, lines) = two([0.0; 2], [4.0, 0.0], 0.0);
        let mut c = Controller::default();
        let t0 = Instant::now();
        let mut at = |s: f64, cpu: Option<f64>, gpu: Option<f64>| c.step(t0 + secs(s), &cfg, &lines, &fan(), &[cpu, gpu], false);
        assert_eq!(duty(&at(0.0, Some(40.0), Some(35.0))), 40.0);
        // The graphics card's sensor is gone: its curve asks for 70 % (the fallback).
        assert_eq!(duty(&at(2.0, Some(40.0), None)), 40.0, "for a moment the last value counts");
        let s = at(4.0, Some(40.0), None);
        assert_eq!((duty(&s), s.state, s.temp), (70.0, FanState::Fallback, None));
        assert_eq!(s.lines[1], LineNow { duty: 70.0, temp: None, lost: true });
        // The processor's wants more: that counts, and it is said that one is missing.
        at(5.0, Some(65.0), None);
        let s = at(9.0, Some(65.0), None);
        assert_eq!((duty(&s), s.state, s.temp), (90.0, FanState::Degraded, Some(65.0)));
        // Both gone: the fallback, at once.
        let s = at(13.0, None, None);
        assert_eq!((duty(&s), s.state), (70.0, FanState::Fallback));
        // At the start one curve may have its value before the other: that one counts
        // alone until the other has one or is lost.
        let mut c = Controller::default();
        let s = c.step(t0, &cfg, &lines, &fan(), &[Some(40.0), None], false);
        assert_eq!((duty(&s), s.state, s.temp), (40.0, FanState::Ok, Some(40.0)));
        assert!(!s.lines[1].lost);
        let s = c.step(t0 + secs(3.5), &cfg, &lines, &fan(), &[Some(40.0), None], false);
        assert_eq!((duty(&s), s.state), (70.0, FanState::Fallback));
        // A deleted curve is one without its sensor.
        let mut gone = lines.clone();
        gone[1] = Line { missing: true, sensors: Vec::new(), ..gone[1].clone() };
        let s = Controller::default().step(t0, &cfg, &gone, &fan(), &[Some(40.0), None], false);
        assert_eq!((duty(&s), s.state), (70.0, FanState::Fallback));
    }

    #[test]
    fn a_curve_added_or_taken_away_moves_the_fan_on_from_its_speed() {
        let (cfg, lines) = two([0.0; 2], [4.0, 4.0], 0.0);
        let mut c = Controller::default();
        let t0 = Instant::now();
        let mut at = |s: f64, lines: &[Line], temps: [f64; 2]| {
            duty(&c.step(t0 + secs(s), &cfg, lines, &fan(), &temps.map(Some), false))
        };
        assert_eq!(at(0.0, &lines[..1], [40.0, 60.0]), 40.0);
        let up: Vec<f64> = (1..=5).map(|i| at(f64::from(i), &lines, [40.0, 60.0])).collect();
        assert_eq!(up, [50.0, 60.0, 70.0, 80.0, 80.0]);
        let down: Vec<f64> = (6..=10).map(|i| at(f64::from(i), &lines[..1], [40.0, 60.0])).collect();
        assert_eq!(down, [70.0, 60.0, 50.0, 40.0, 40.0]);
    }
}
