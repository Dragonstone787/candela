//! The measurement of one channel on fans made of numbers. (The run with real workers,
//! and every way it ends: `fans/tests/measuring.rs`.)

use super::*;
use crate::fans::measured::Edge;

/// A fan that needs a while to change its speed, stops and starts at different duties.
struct Fan {
    /// Below this it stops, and from this on it starts again.
    stops_below: f64,
    starts_at: f64,
    /// Its speed at 0 % (as if it turned there) and at 100 %.
    rpm: [f64; 2],
    now: f64,
    stands: bool,
    /// What it reports instead of its speed.
    says: fn(f64, usize) -> Option<u32>,
    ticks: usize,
}

impl Fan {
    fn new(stops_below: f64, starts_at: f64) -> Self {
        Self { stops_below, starts_at, rpm: [0.0, 2000.0], now: 800.0, stands: false, says: |rpm, _| Some(rpm as u32), ticks: 0 }
    }

    /// A second at `duty`.
    fn second(&mut self, duty: f64) -> Option<u32> {
        self.stands = duty < self.stops_below || (self.stands && duty < self.starts_at);
        let to = if self.stands { 0.0 } else { self.rpm[0] + (self.rpm[1] - self.rpm[0]) * duty / 100.0 };
        self.now += (to - self.now) * 0.5;
        if self.stands && self.now < 60.0 {
            self.now = 0.0;
        }
        self.ticks += 1;
        (self.says)(self.now, self.ticks)
    }
}

/// The run of one channel: how it ended, the probe, every duty it asked for and how
/// many seconds it took.
fn run(ch: &FanChannel, fan: &mut Fan) -> (Next, Probe, Vec<f64>, u64) {
    let t0 = Instant::now();
    let mut p = Probe::new(t0, ch, Role::of(ch, None));
    let mut duties = Vec::new();
    for s in 0..TIME_LIMIT.as_secs() {
        if duties.last() != Some(&p.duty) {
            duties.push(p.duty);
        }
        let rpm = fan.second(p.duty);
        match p.saw(t0 + Duration::from_secs(s), rpm) {
            Next::Going => {}
            end => return (end, p, duties, s),
        }
    }
    panic!("it takes longer than the limit: {p:?}");
}

fn header() -> FanChannel {
    FanChannel::fan("fan", "Fan", 1).with_stop(true)
}

fn hub() -> candela_core::DeviceInfo {
    crate::fans::measured::tests::info("d", "Hub")
}

fn table(p: &Probe, ch: &FanChannel) -> Measured {
    let mut m = Measured::new(1, &hub(), ch, &p.points);
    (m.stopped_at, m.starts_at) = (p.stopped_at, p.starts_at);
    assert!(m.fits(&hub(), ch), "{m:?}");
    m
}

#[test]
fn the_way_down_stays_within_the_channels_limits() {
    assert_eq!(steps(0.0, 100.0), [100.0, 90.0, 80.0, 70.0, 60.0, 50.0, 40.0, 35.0, 30.0, 27.0, 24.0, 21.0, 18.0, 15.0, 12.0, 9.0, 6.0, 3.0, 0.0]);
    assert_eq!(steps(10.0, 100.0)[8..], [30.0, 27.0, 24.0, 21.0, 18.0, 15.0, 10.0]);
    assert_eq!(steps(50.0, 100.0), [100.0, 90.0, 80.0, 70.0, 60.0, 50.0], "a pump: down to its floor");
    assert_eq!(steps(30.0, 100.0), [100.0, 90.0, 80.0, 70.0, 60.0, 50.0, 40.0, 35.0, 30.0], "a graphics card's fan");
    assert_eq!(steps(20.0, 85.0), [85.0, 80.0, 70.0, 60.0, 50.0, 40.0, 35.0, 30.0, 27.0, 24.0, 20.0]);
    assert_eq!(steps(33.0, 92.0), [92.0, 80.0, 70.0, 60.0, 50.0, 40.0, 33.0]);
    assert_eq!(steps(25.0, 28.0), [28.0, 25.0]);
    assert_eq!(steps(100.0, 100.0), [100.0]);
    for (low, high) in [(0.0, 100.0), (10.0, 100.0), (42.0, 100.0), (33.0, 77.0), (50.0, 50.5)] {
        let s = steps(low, high);
        assert!(s.windows(2).all(|w| w[0] > w[1]) && s.iter().all(|d| (low..=high).contains(d)), "{s:?}");
        // A Commander Pro's driver sends no change below 2 %, and a Galahad II ignores one.
        assert!(high - low < CLOSE || s.windows(2).all(|w| w[0] - w[1] >= CLOSE), "{s:?}");
    }
}

#[test]
fn a_fan_that_stops_is_measured_down_and_up_again() {
    let ch = header();
    let (end, p, duties, took) = run(&ch, &mut Fan::new(22.0, 30.0));
    assert_eq!(end, Next::Done);
    assert_eq!(duties[9..], [27.0, 24.0, 21.0, 24.0, 27.0, 30.0], "until it stops, then up until it turns");
    let m = table(&p, &ch);
    assert_eq!(m.edge(p.role), Some(Edge { stopped: 21.0, lowest: 24.0, starts: 30.0 }));
    assert_eq!(m.points[0], [24.0, 480.0]);
    assert!((m.rpm_at(100.0) - 2000.0).abs() < 15.0, "{}", m.rpm_at(100.0));
    assert!((m.rpm_at(65.0) - 1300.0).abs() < 15.0, "{}", m.rpm_at(65.0));
    assert!(took < 150, "it took {took} s");
}

#[test]
fn one_that_never_stops_has_no_edge_and_a_pump_stays_above_its_floor() {
    // A hub that keeps its fans at 10 %.
    let ch = FanChannel::fan("port1", "Port 1", 3).with_min_duty(10.0);
    let (end, p, duties, _) = run(&ch, &mut Fan::new(0.0, 0.0));
    assert_eq!((end, duties.last()), (Next::Done, Some(&10.0)));
    assert_eq!((table(&p, &ch).edge(p.role), p.points.len()), (None, 15));
    // A pump: never below its floor, whatever it would do there.
    let ch = FanChannel::pump("pump", "Pump", 50.0);
    let mut pump = Fan { rpm: [800.0, 3600.0], ..Fan::new(45.0, 60.0) };
    let (end, p, duties, _) = run(&ch, &mut pump);
    assert_eq!((end, duties), (Next::Done, vec![100.0, 90.0, 80.0, 70.0, 60.0, 50.0]));
    assert_eq!((table(&p, &ch).edge(p.role), p.points.len()), (None, 6));
}

#[test]
fn fans_that_lie_or_say_nothing_are_not_measured() {
    let ch = header();
    let says = |says: fn(f64, usize) -> Option<u32>| run(&ch, &mut Fan { says, ..Fan::new(22.0, 30.0) });
    // 0 rpm at full speed (a tachometer wire that isn't there): said after 20 s or less,
    // and it never got less than full speed.
    let (end, p, duties, took) = says(|_, _| Some(0));
    assert_eq!((end, duties, p.points.len()), (Next::Failed(Why::NotTurning), vec![100.0], 0));
    assert!(took <= 20, "{took} s");
    assert_eq!(says(|_, _| None).0, Next::Failed(Why::NoReading));
    // The same speed whatever it is told.
    assert_eq!(says(|_, _| Some(1200)).0, Next::Failed(Why::SameSpeed));
    // Stands at the next step already: not a fan whose speed can be set.
    assert_eq!(run(&ch, &mut Fan::new(95.0, 96.0)).0, Next::Failed(Why::SameSpeed));
    // It never starts again.
    let (end, _, duties, _) = run(&ch, &mut Fan::new(22.0, 200.0));
    assert_eq!((end, duties.last()), (Next::Failed(Why::NoStart), Some(&100.0)));
}

#[test]
fn readings_that_miss_or_jump_are_borne() {
    let ch = header();
    // Every fourth reading is missing.
    let (end, p, ..) = run(&ch, &mut Fan { says: |rpm, i| (i % 4 != 0).then_some(rpm as u32), ..Fan::new(22.0, 30.0) });
    assert_eq!((end, table(&p, &ch).edge(p.role).map(|e| e.starts)), (Next::Done, Some(30.0)));
    // Never steady: 8 % to and fro.
    let jumps = |rpm: f64, i: usize| Some((rpm * if i.is_multiple_of(2) { 0.92 } else { 1.08 }) as u32);
    let (end, p, _, took) = run(&ch, &mut Fan { says: jumps, ..Fan::new(22.0, 30.0) });
    let m = table(&p, &ch);
    assert_eq!(end, Next::Done);
    assert!((m.rpm_at(60.0) - 1200.0).abs() < 60.0, "{}", m.rpm_at(60.0));
    assert!(took < TIME_LIMIT.as_secs(), "{took} s");
    // One that ticks at the edge (turns and stands by turns) counts as stopped there.
    let mut fan = Fan { says: |rpm, i| Some(if rpm < 500.0 && i % 3 == 0 { 0 } else { rpm as u32 }), ..Fan::new(15.0, 18.0) };
    let (end, p, ..) = run(&ch, &mut fan);
    assert_eq!((end, p.stopped_at), (Next::Done, Some(24.0)), "480 rpm at 24 %");
}

/// A pump that stands for a few seconds at its floor and goes on a step higher, one that
/// turns and stands by turns, one whose readings are bad now and then.
#[test]
fn a_pump_that_stands_ends_the_run_and_one_bad_reading_doesnt() {
    let ch = FanChannel::pump("pump", "Pump", 50.0);
    let says = |says: fn(f64, usize) -> Option<u32>| run(&ch, &mut Fan { rpm: [800.0, 3600.0], says, ..Fan::new(0.0, 0.0) });
    let (end, p, duties, _) = run(&ch, &mut Fan { rpm: [800.0, 3600.0], ..Fan::new(52.0, 53.0) });
    assert_eq!((end, duties.last()), (Next::Stalled, Some(&50.0)), "it never went on to find where it starts");
    assert_eq!((p.stopped_at, p.starts_at), (None, None));
    let (end, p, ..) = says(|rpm, i| Some(if rpm < 2300.0 && i % 2 == 0 { 0 } else { rpm as u32 }));
    assert_eq!((end, p.stopped_at), (Next::Stalled, None));
    // One bad reading in all: asked again.
    let (end, p, ..) = says(|rpm, i| Some(if i == 50 { 0 } else { rpm as u32 }));
    assert_eq!((end, p.stopped_at, p.points.len()), (Next::Done, None, 6));
    assert!(p.points.iter().all(|[_, rpm]| *rpm > 2000.0), "{:?}", p.points);
    // The same on a header the user calls the pump.
    let named = FanChannel::fan("fan2", "Fan 2", 1);
    let mut p = Probe::new(Instant::now(), &named, Role::of(&named, Some("AIO pump")));
    let t = Instant::now();
    assert_eq!([p.saw(t, Some(0)), p.saw(t, Some(0))], [Next::Going, Next::Stalled]);
}

/// A header that may be the processor's isn't kept standing to find out where it starts.
#[test]
fn a_fan_that_must_turn_is_measured_down_to_where_it_stops() {
    let ch = FanChannel::fan("fan1", "Fan 1", 1).with_min_duty(30.0);
    let mut fan = Fan::new(33.0, 45.0);
    let (end, p, duties, _) = run(&ch, &mut fan);
    assert_eq!((end, duties.last(), fan.ticks > 0), (Next::Done, Some(&30.0), true));
    assert_eq!((p.stopped_at, p.starts_at, p.points.last().map(|p| p[0])), (None, None, Some(35.0)));
    assert_eq!(table(&p, &ch).turns_from(p.role), Some(35.0));
}

/// A single 0 among good readings doesn't make a fan stop at 60 % for ever.
#[test]
fn one_bad_reading_is_no_standstill() {
    let ch = header();
    for bad in 13..60 {
        let mut ticks = 0;
        let t0 = Instant::now();
        let mut p = Probe::new(t0, &ch, Role::MayStop);
        let mut fan = Fan::new(22.0, 30.0);
        let end = loop {
            ticks += 1;
            let rpm = fan.second(p.duty).filter(|_| ticks != bad).or(Some(0));
            match p.saw(t0 + Duration::from_secs(ticks), rpm) {
                Next::Going => {}
                end => break end,
            }
        };
        assert_eq!((end, p.stopped_at), (Next::Done, Some(21.0)), "bad reading at {bad} s");
    }
}

#[test]
fn the_hottest_part_near_its_limit_ends_it() {
    let limits = limits(&FanSafety::default());
    let at = |cpu: f64, gpu: f64, below: f64| hot(&limits, &[(Part::Cpu, cpu), (Part::Gpu, gpu)].into(), below);
    assert_eq!(at(84.9, 79.9, 0.0), None);
    assert_eq!(at(85.0, 40.0, 0.0), Some((Part::Cpu, 85.0)));
    assert_eq!(at(86.0, 88.0, 0.0), Some((Part::Gpu, 88.0)));
    assert_eq!(at(80.0, 40.0, 5.0), Some((Part::Cpu, 80.0)), "to start it must be cooler");
    // Levels the user raised don't let it go on for longer, lower ones end it sooner.
    let own = FanSafety { cpu_critical: 120.0, gpu_critical: 80.0, ..Default::default() };
    assert_eq!(super::limits(&own), [(Part::Cpu, 85.0), (Part::Gpu, 70.0), (Part::Coolant, 50.0)].into());
}
