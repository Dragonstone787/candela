//! Fans that stand and must not: what a pump's alarm goes by, what a channel is left at
//! when Candela lets go of it, and a fan that stood when it took over. On fans made of
//! numbers and a made-up clock.

use super::*;
use crate::fans::config::{FanConfig, OnExit};
use crate::fans::measured::tests::{info, stops};

/// A fan that stops below 22 % and starts from standstill at `starts`, on one channel's
/// controller; a second passes with each [`Sim::tick`].
struct Sim {
    c: Controller,
    ch: FanChannel,
    cfg: Effective,
    measured: Option<Measured>,
    now: Instant,
    starts: f64,
    turns: bool,
    /// It has no speed signal: 0 rpm whatever it does.
    mute: bool,
}

impl Sim {
    fn new(ch: FanChannel, percent: f64, on_exit: OnExit) -> Self {
        let cfg = FanConfig { mode: FanMode::Fixed, duty: Some(percent), response_s: Some(0.0), on_exit: Some(on_exit), ..Default::default() };
        let cfg = Effective { duty: percent, on_exit, exit_duty: 26.0, ..cfg.effective(&ch) };
        Self { c: Controller::default(), ch, cfg, measured: None, now: Instant::now(), starts: 30.0, turns: true, mute: false }
    }

    /// One that stands, as an earlier service left it.
    fn standing(percent: f64) -> Self {
        Self { turns: false, ..Self::new(fan(), percent, OnExit::Keep) }
    }

    fn known(self) -> Self {
        Self { measured: Some(stops()), ..self }
    }

    /// The fan at `duty`.
    fn rpm(&mut self, duty: f64) -> u32 {
        self.turns = duty >= if self.turns { 22.0 } else { self.starts };
        if self.turns && !self.mute { (duty * 20.0) as u32 } else { 0 }
    }

    /// A tick; `test`: under a test run at that duty. The duty sent, and whether it is
    /// stalled.
    fn tick(&mut self, test: Option<f64>) -> (f64, bool) {
        self.now += Duration::from_secs(1);
        let under = Under { critical: false, test, measured: self.measured.as_ref(), named_pump: false };
        let s = self.c.step(self.now, &self.cfg, &[], &self.ch, &[], under);
        let duty = s.duty.expect("a duty");
        let rpm = self.rpm(duty);
        (duty, self.c.observe(self.now, &self.ch, Some(rpm), s.duty))
    }

    fn ticks(&mut self, n: usize) -> Vec<f64> {
        (0..n).map(|_| self.tick(None).0).collect()
    }

    /// What it is left at, should Candela let go of it now, and whether it turns then.
    fn left(&mut self, power_off: bool) -> (Option<f64>, bool) {
        let exit = self.c.worker_exit(&self.ch, power_off).expect("managed");
        let Some(FanSet::Duty(d)) = exit else {
            assert_eq!(exit, None);
            return (None, self.turns);
        };
        let was = self.turns;
        self.rpm(f64::from(d));
        (Some(f64::from(d)), std::mem::replace(&mut self.turns, was))
    }
}

fn fan() -> FanChannel {
    FanChannel::fan("port1", "Port 1", 3).with_stop(true)
}

/// A table that says 0 rpm at the floor is normal: from a test run that saw the pump stop
/// for a moment, or one made while the channel counted as a fan's.
fn at_the_floor(ch: &FanChannel) -> Measured {
    let mut m = Measured::new(1, &info("d", "Hub"), ch, &[[60.0, 1500.0], [80.0, 2000.0], [100.0, 2500.0]]);
    (m.stopped_at, m.starts_at) = (Some(50.0), Some(60.0));
    m
}

/// A pump at its floor that reads 0 rpm is stalled after 5 s and gets full speed, whatever
/// a test run saved.
#[test]
fn nothing_measured_weakens_a_pumps_alarm() {
    let ch = FanChannel::pump("pump", "Pump", 50.0);
    let mut p = Sim::new(ch.clone(), 50.0, OnExit::Duty);
    p.measured = Some(at_the_floor(&ch));
    assert_eq!(p.tick(None), (50.0, false));
    p.mute = true;
    let seen: Vec<_> = (0..7).map(|_| p.tick(None)).collect();
    assert_eq!(seen[5..], [(50.0, true), (100.0, true)], "{seen:?}");
}

/// Measured as a fan, then made a pump (the controller's setting, or the user's name for a
/// header): from then on it never stops.
#[test]
fn a_fan_made_a_pump_after_its_test_run_is_not_stopped_any_more() {
    let quiet = |ch: FanChannel, label: Option<&str>| {
        let mut s = Sim::new(ch, 18.0, OnExit::Duty).known();
        s.cfg.label = label.map(str::to_string);
        s.tick(None).0
    };
    let header = FanChannel::fan("fan2", "Fan 2", 3);
    assert_eq!(quiet(header.clone(), None), 0.0, "a fan is stopped cleanly");
    assert_eq!(quiet(header.clone(), Some("Pumpe")), 18.0);
    let pump = FanChannel { kind: FanKind::Pump, floor: Some(50.0), ..header.clone() };
    assert_eq!(quiet(pump, None), 50.0);
    // A header that may be the processor's: at least the lowest it turned at.
    let cpu = FanChannel::fan("fan1", "Fan 1", 1).with_min_duty(30.0);
    let mut s = Sim::new(cpu.clone(), 30.0, OnExit::Duty);
    s.measured = Some(Measured::new(1, &info("d", "Hub"), &cpu, &[[35.0, 700.0], [100.0, 2000.0]]));
    assert_eq!(s.tick(None).0, 35.0);
}

#[test]
fn keep_the_last_speed_leaves_no_fan_standing() {
    // Turning, not under test: its last speed.
    let mut s = Sim::new(fan(), 40.0, OnExit::Keep);
    s.ticks(5);
    assert_eq!((s.left(false), s.left(true)), ((None, true), (None, true)));
    // Under test, on the way down and stopped by the run.
    for test in [90.0, 50.0, 27.0, 24.0, 21.0, 24.0, 27.0] {
        s.tick(Some(test));
        let (at, turns) = s.left(false);
        assert!(turns && at.is_some_and(|d| d >= 40.0), "at {test} %: {at:?}");
        let (at, turns) = s.left(true);
        assert!(turns && at.is_some_and(|d| d >= 40.0), "at {test} %, power off: {at:?}");
    }
    // Its curve asks for little: the run doesn't leave it lower than it surely turns.
    let mut s = Sim::new(fan(), 23.0, OnExit::Keep);
    s.tick(Some(60.0));
    assert_eq!(s.left(false), (Some(30.0), true));
    // Stopped by the zero-rpm logic: the push it gets from standstill.
    let mut s = Sim::new(fan(), 15.0, OnExit::Keep).known();
    assert_eq!(s.tick(None).0, 0.0);
    assert_eq!((s.left(false), s.left(true)), ((Some(35.0), true), (Some(35.0), true)));
    // It stands though asked for some speed, and nothing is known of it.
    let mut s = Sim::new(fan(), 40.0, OnExit::Keep);
    s.ticks(2);
    s.cfg.duty = 10.0;
    s.ticks(2);
    assert_eq!(s.left(false), (Some(100.0), true));
    // Under test and gone, or not managed any more: the same is owed.
    let mut s = Sim::new(fan(), 40.0, OnExit::Keep);
    s.ticks(2);
    s.tick(Some(21.0));
    let off = FanConfig::default().effective(&s.ch);
    let mut lost = Sim { c: std::mem::take(&mut s.c), ..Sim::new(fan(), 40.0, OnExit::Keep) };
    let step = lost.c.step(lost.now + Duration::from_secs(9), &off, &[], &lost.ch, &[], false);
    assert_eq!(step.sets, [FanSet::Duty(100.0), FanSet::Release]);
    let mut s = Sim::new(fan(), 40.0, OnExit::Keep);
    s.tick(Some(21.0));
    s.c.ended(false);
    assert_eq!(s.c.worker_exit(&s.ch, false), Some(Some(FanSet::Duty(100.0))));
}

/// What the user chose for a fan that stands on purpose is left alone, and so is one that
/// nothing starts.
#[test]
fn a_fan_the_user_turned_off_stays_off() {
    let mut s = Sim::new(fan(), 0.0, OnExit::Keep);
    s.ticks(9);
    assert_eq!((s.left(false), s.left(true)), ((None, false), (None, false)));
    // Hand back is hand back.
    let mut s = Sim::new(fan(), 0.0, OnExit::Hardware);
    s.tick(None);
    assert_eq!(s.c.worker_exit(&s.ch, false), Some(Some(FanSet::Hardware)));
    // Without a speed signal: tried once, then its last speed is that.
    let mut s = Sim { mute: true, ..Sim::new(fan(), 60.0, OnExit::Keep) };
    s.ticks(30);
    assert_eq!(s.left(false).0, None);
}

/// An exit speed below the one it starts at wouldn't start a fan that stands.
#[test]
fn an_exit_speed_starts_a_fan_that_stands() {
    let mut s = Sim::new(fan(), 40.0, OnExit::Duty).known();
    s.tick(None);
    assert_eq!(s.left(false), (Some(26.0), true), "as set while it turns");
    s.cfg.duty = 15.0;
    s.tick(None);
    assert_eq!((s.left(false), s.left(true)), ((Some(35.0), true), (Some(35.0), true)));
    // Stopped by a test run, before anything is known.
    let mut s = Sim::new(fan(), 40.0, OnExit::Duty);
    s.tick(Some(21.0));
    assert_eq!(s.left(false), (Some(100.0), true));
}

/// A device that keeps its speed without power: the next start may be without Candela.
#[test]
fn a_device_that_remembers_its_speed_isnt_left_with_a_fan_at_0_at_power_off() {
    let mut s = Sim::new(fan().kept_without_power(), 40.0, OnExit::Keep);
    s.ticks(2);
    s.cfg.duty = 10.0;
    s.ticks(2);
    assert_eq!(s.left(true), (Some(100.0), true));
    // Another one is about to lose power: no full speed for that.
    let mut s = Sim::new(fan(), 40.0, OnExit::Keep);
    s.ticks(2);
    s.cfg.duty = 10.0;
    s.ticks(2);
    assert_eq!(s.left(true).0, None);
}

/// The service was killed while the fan stood; the next one asks for a speed it would only
/// keep turning at.
#[test]
fn a_fan_found_standing_is_started() {
    let mut s = Sim::standing(26.0);
    let duties = s.ticks(20);
    assert!(s.turns, "{duties:?}");
    assert_eq!(duties[..5], [26.0; 5], "it may start by itself");
    assert_eq!(duties.iter().filter(|d| **d == 100.0).count(), 3, "until it turned for 3 s: {duties:?}");
    assert_eq!(duties[19], 26.0);
    // Where it is known what it needs: that.
    let mut s = Sim::standing(26.0).known();
    let duties = s.ticks(20);
    assert!(s.turns && duties.contains(&35.0) && !duties.contains(&100.0), "{duties:?}");
    // One that turns when Candela takes over, or is asked for 0 %: nothing of the kind.
    let mut s = Sim::new(fan(), 26.0, OnExit::Keep);
    assert_eq!(s.ticks(20), [26.0; 20]);
    let mut s = Sim::standing(0.0);
    assert_eq!(s.ticks(20), [0.0; 20]);
}

/// A hub that drops out and comes back stands still (its own start, or what it was left at).
#[test]
fn a_fan_standing_after_a_dropout_is_started_again() {
    for restarted_between_ticks in [true, false] {
        let mut s = Sim::new(fan(), 26.0, OnExit::Keep);
        s.ticks(10);
        s.turns = false;
        if restarted_between_ticks {
            s.c.unanswered();
        } else {
            s.c.ended(false);
        }
        let duties = s.ticks(20);
        assert!(s.turns && duties[19] == 26.0, "{restarted_between_ticks}: {duties:?}");
    }
}

/// Blocked, or without a speed signal: full speed once, not each time the device drops out,
/// and it is said that it stands.
#[test]
fn a_fan_that_never_turns_isnt_pushed_for_ever() {
    let mut s = Sim { mute: true, ..Sim::standing(26.0) };
    let full = |d: &[f64]| d.iter().filter(|d| **d == 100.0).count();
    assert_eq!(full(&s.ticks(60)), 15);
    assert!(s.tick(None).1, "stalled, though 26 % needn't turn a fan");
    s.c.ended(false);
    assert_eq!(full(&s.ticks(60)), 0);
    s.c.unanswered();
    assert_eq!(full(&s.ticks(60)), 0);
    // Seen turning once, it counts again.
    s.mute = false;
    s.rpm(100.0);
    s.ticks(3);
    s.turns = false;
    s.c.unanswered();
    assert!(full(&s.ticks(20)) > 0 && s.turns);
}
