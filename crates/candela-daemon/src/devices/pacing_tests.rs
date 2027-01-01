//! Timing of devices slower than the render loop, measured on fake devices fed
//! at 60 frames a second in real time (see `worker::Sampler`).
//!
//! Each frame encodes the moment it was drawn for (in ms since the start) in its
//! LEDs' red, spread over [`CODE_LEDS`] LEDs that fill up one after another (one
//! step per ms), so a frame drawn between two encodes the moment between theirs.
//! Each device notes when each write (or each part of one) started and the moment
//! it showed. The lighting moves evenly when each write shows a moment the same
//! time before it starts: the spread of that lateness over the writes is the
//! stutter.

use super::testing::FAST;
use super::*;
use candela_core::{DeviceKind, DeviceResult, ZoneLayout};

/// LEDs that encode a moment: 16 × 255 ms, enough for the test's 3.4 s.
const CODE_LEDS: usize = 16;
/// The render loop's frame time.
const RENDER: Duration = Duration::from_micros(16_667);

/// A frame of `parts` parts that each show moment `ms`.
fn moment(ms: f64, parts: usize) -> Vec<Rgb> {
    let code = (0..CODE_LEDS).map(|i| Rgb::new((ms - 255.0 * i as f64).clamp(0.0, 255.0).round() as u8, 0, 0));
    code.cycle().take(CODE_LEDS * parts).collect()
}

/// The moment the LEDs of one part show.
fn decode(leds: &[Rgb]) -> f64 {
    leds.iter().map(|c| f64::from(c.r)).sum()
}

/// One write or part: when it started (ms since the start) and the moment it showed.
#[derive(Clone, Copy, Debug)]
struct Shown {
    at: f64,
    moment: f64,
    part: usize,
}

/// A device whose writes take `part` per part (a fan hub: about 26 ms per fan
/// port, four ports), declaring 30 frames a second like the hub.
struct Timed {
    info: DeviceInfo,
    zones: Vec<ZoneInfo>,
    parts: usize,
    part: Duration,
    fps: f32,
    /// Plays loops: the worker hands it frames as they come, as before.
    loops: bool,
    t0: Instant,
    log: Arc<Mutex<Vec<Shown>>>,
}

impl Timed {
    fn new(name: &str, parts: usize, part: Duration, fps: f32, loops: bool, t0: Instant) -> Self {
        let mut info = VirtualDevice::fan(name, name).info().clone();
        info.kind = DeviceKind::Fan;
        Self {
            info,
            zones: (0..parts).map(|i| ZoneInfo::new(format!("Part {i}"), CODE_LEDS, ZoneLayout::Linear)).collect(),
            parts,
            part,
            fps,
            loops,
            t0,
            log: Arc::default(),
        }
    }

    /// Shows part `i` of `colors`, taking the part's time.
    fn show(&self, colors: &[Rgb], i: usize) {
        let at = self.t0.elapsed().as_secs_f64() * 1000.0;
        let moment = decode(&colors[i * CODE_LEDS..(i + 1) * CODE_LEDS]);
        self.log.lock().unwrap().push(Shown { at, moment, part: i });
        std::thread::sleep(self.part);
    }
}

impl Device for Timed {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }
    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities::live(self.fps)
    }
    fn start(&mut self) -> DeviceResult<()> {
        Ok(())
    }
    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        for i in 0..self.parts {
            self.show(colors, i);
        }
        Ok(())
    }
    fn write_frame_fresh(
        &mut self,
        colors: &[Rgb],
        fresher: &mut dyn FnMut() -> Option<Vec<Rgb>>,
    ) -> DeviceResult<()> {
        let mut frame = colors.to_vec();
        for i in 0..self.parts {
            if i > 0
                && let Some(newer) = fresher()
            {
                frame = newer;
            }
            self.show(&frame, i);
        }
        Ok(())
    }
    fn plays_cycles(&self) -> bool {
        self.loops
    }
    fn stop(&mut self) -> DeviceResult<()> {
        Ok(())
    }
}

/// Runs `devices` for `run`, all fed the same frames at 60 a second (each drawn
/// for the moment it is due, as the render loop does), then for `rest` with no
/// more frames (the render loop resting); returns what each showed.
fn feed(devices: Vec<Timed>, t0: Instant, run: Duration, rest: Duration) -> Vec<Vec<Shown>> {
    feed_at(devices, t0, run, rest, RENDER)
}

/// As [`feed`], with a frame every `render`.
fn feed_at(devices: Vec<Timed>, t0: Instant, run: Duration, rest: Duration, render: Duration) -> Vec<Vec<Shown>> {
    let mut workers = Vec::new();
    let mut logs = Vec::new();
    for dev in devices {
        let parts = dev.parts;
        logs.push(Arc::clone(&dev.log));
        let mailbox = Arc::new(Mailbox::default());
        let shared = worker::Shared {
            mailbox: Arc::clone(&mailbox),
            status: Arc::new(Mutex::new(WorkerStatus::default())),
            timing: FAST,
            wake: Arc::default(),
            for_now: Arc::default(),
            still: Arc::default(),
        };
        let t = std::thread::spawn(move || worker::run(Box::new(dev), shared, false, false));
        workers.push((mailbox, t, parts));
    }
    let mut k = 0u32;
    loop {
        let due = t0 + render * k;
        if due >= t0 + run {
            break;
        }
        if let Some(wait) = due.checked_duration_since(Instant::now()) {
            std::thread::sleep(wait);
        }
        let ms = (due - t0).as_secs_f64() * 1000.0;
        for (mailbox, _, parts) in &workers {
            mailbox.post_frame_at(moment(ms, *parts), None, due);
        }
        k += 1;
    }
    std::thread::sleep(rest);
    for (mailbox, t, _) in workers {
        mailbox.stop();
        t.join().unwrap();
    }
    logs.iter().map(|l| l.lock().unwrap().clone()).collect()
}

/// How far behind its start each part in `from..to` (ms) showed the lighting:
/// lowest, highest and average.
fn lateness(shown: &[Shown], from: f64, to: f64) -> (f64, f64, f64) {
    let late: Vec<f64> = shown.iter().filter(|s| s.at >= from && s.at < to).map(|s| s.at - s.moment).collect();
    assert!(late.len() >= 8, "too few writes measured: {}", late.len());
    let lo = late.iter().copied().fold(f64::INFINITY, f64::min);
    let hi = late.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    (lo, hi, late.iter().sum::<f64>() / late.len() as f64)
}

/// A device slower than the render loop showed what it took, so its motion
/// stuttered by up to a render frame per write; now each write shows the
/// lighting for a fixed time before it starts. Devices sent in parts (a fan
/// hub's ports) get the lighting for each part's moment, so the last port isn't
/// three ports' time behind the first. A device as fast as the render loop
/// still gets every frame as it comes, unblended.
///
/// It measures to a few milliseconds of real time, which the simulations beside it
/// disturb: `scripts/test-all.sh` runs it on its own.
#[test]
#[ignore = "measures real time: run on its own"]
fn slow_devices_show_the_lighting_for_the_moment_each_write_goes_out() {
    let t0 = Instant::now();
    let ms = Duration::from_millis;
    let devices = vec![
        // A fan hub's four ports, 26 ms each: about 9.6 updates a second.
        Timed::new("hub", 4, ms(26), 30.0, false, t0),
        // The same, taking frames as they come (the path that plays loops keeps).
        Timed::new("hub as before", 4, ms(26), 30.0, true, t0),
        // One part of 104 ms.
        Timed::new("one part", 1, ms(104), 30.0, false, t0),
        Timed::new("one part as before", 1, ms(104), 30.0, true, t0),
        // An AIO's fans: 30 a second, quick writes, paced by the worker.
        Timed::new("aio fans", 1, ms(2), 30.0, false, t0),
        Timed::new("aio fans as before", 1, ms(2), 30.0, true, t0),
        // As fast as the render loop.
        Timed::new("fast", 1, ms(1), 60.0, false, t0),
    ];
    let shown = feed(devices, t0, ms(3400), Duration::ZERO);
    // The first second decides that a device is slow; measured after that.
    let (from, to) = (1800.0, 3300.0);
    let [hub, hub_before, one, one_before, aio, aio_before, fast] = &shown[..] else { unreachable!() };

    let r = RENDER.as_secs_f64() * 1000.0;
    let report = |name: &str, s: &[Shown]| {
        let (lo, hi, avg) = lateness(s, from, to);
        eprintln!("{name}: shows the lighting {lo:.1} to {hi:.1} ms behind (average {avg:.1}): spread {:.1} ms", hi - lo);
        (lo, hi, avg)
    };
    let (lo, hi, _) = report("one part", one);
    assert!(hi - lo <= 6.0, "even: {lo:.1}..{hi:.1}");
    assert!(hi <= 2.0 * r + 4.0, "no backlog: {hi:.1}");
    let (lo, hi, _) = report("one part as before", one_before);
    assert!(hi - lo >= 9.0, "the old path stutters by about a render frame: {lo:.1}..{hi:.1}");

    let (lo, hi, _) = report("hub, every port", hub);
    assert!(hi - lo <= 8.0, "every port of every write equally late: {lo:.1}..{hi:.1}");
    assert!(hi <= 2.0 * r + 4.0, "no backlog: {hi:.1}");
    for part in 0..4 {
        let p: Vec<Shown> = hub_before.iter().filter(|s| s.part == part).copied().collect();
        report(&format!("hub as before, port {}", part + 1), &p);
    }
    let last: Vec<Shown> = hub_before.iter().filter(|s| s.part == 3).copied().collect();
    let first: Vec<Shown> = hub_before.iter().filter(|s| s.part == 0).copied().collect();
    let (_, _, late_last) = lateness(&last, from, to);
    let (_, _, late_first) = lateness(&first, from, to);
    assert!(late_last - late_first > 70.0, "the old path shows port 4 three ports' time behind port 1");

    let (lo, hi, _) = report("aio fans", aio);
    assert!(hi - lo <= 6.0, "{lo:.1}..{hi:.1}");
    assert!(hi <= 2.0 * r + 4.0, "no backlog: {hi:.1}");
    report("aio fans as before", aio_before);

    // The fast device got every frame unblended: each shows a frame's moment.
    let moments: Vec<f64> = fast.iter().filter(|s| s.at >= from && s.at < to).map(|s| s.moment).collect();
    assert!(moments.len() > 60, "{} frames", moments.len());
    for m in moments {
        let k = m / r;
        assert!((k - k.round()).abs() * r <= 1.0, "a blend reached the fast device: {m}");
    }
}

/// The render loop rests after a change (motion that stops, a still colour, the
/// lights off) and sends nothing newer for up to a second. A slow device whose
/// last write showed a moment before the last frame's, or a hub whose first port
/// showed an earlier frame than its others, still ends on that frame in full,
/// once its moment comes; then nothing more goes out.
#[test]
fn slow_devices_end_on_the_last_frame_when_the_render_loop_rests() {
    let t0 = Instant::now();
    let ms = Duration::from_millis;
    let devices = vec![
        Timed::new("hub", 4, ms(26), 30.0, false, t0),
        Timed::new("one part", 1, ms(104), 30.0, false, t0),
        Timed::new("aio fans", 1, ms(2), 30.0, false, t0),
        Timed::new("fast", 1, ms(1), 60.0, false, t0),
    ];
    let (run, rest) = (ms(1900), ms(700));
    let shown = feed(devices, t0, run, rest);
    // The moment of the last frame fed.
    let frames = (run.as_secs_f64() / RENDER.as_secs_f64()).ceil() as u32;
    let last = decode(&moment((RENDER * (frames - 1)).as_secs_f64() * 1000.0, 1));
    let stopped = run.as_secs_f64() * 1000.0;
    for (name, s) in ["hub", "one part", "aio fans", "fast"].iter().zip(&shown) {
        let parts = if *name == "hub" { 4 } else { 1 };
        for part in 0..parts {
            let end = s.iter().rev().find(|w| w.part == part).expect("writes");
            assert_eq!(end.moment, last, "{name}, part {part} ends on the last frame: {end:?}");
        }
        // The last write, and nothing after it (no writes go round and round).
        let late: Vec<&Shown> = s.iter().filter(|w| w.at > stopped + 300.0).collect();
        assert!(late.is_empty(), "{name} kept writing after the frames stopped: {late:?}");
        let after = s.iter().filter(|w| w.at >= stopped).count();
        eprintln!("{name}: {after} parts written after the frames stopped");
    }
}

/// The render loop draws a quarter more frames than the fastest device takes
/// (`render::frame_rate`), at 40 frames a second for one of 32, where it drew 60.
/// A device of 25 a second is slower than the loop at either rate: its worker
/// shows it the lighting for the moment of each write, drawn between the two
/// frames before it. At 40 those are 25 ms apart instead of 17, so it shows the
/// lighting up to a frame of 25 ms later than the moment of each write, where it
/// was up to 17 ms; each write moves on as far as the time since the last, so the
/// motion is as even as at 60.
///
/// It measures to a few milliseconds of real time: `scripts/test-all.sh` runs it on
/// its own.
#[test]
#[ignore = "measures real time: run on its own"]
fn a_device_of_25_a_second_moves_as_evenly_with_the_loop_at_40_as_at_60() {
    let ms = Duration::from_millis;
    let mut seen = Vec::new();
    for fps in [60.0, 40.0] {
        let t0 = Instant::now();
        let render = Duration::from_secs_f64(1.0 / fps);
        let devices = vec![Timed::new("25 a second", 1, ms(2), 25.0, false, t0)];
        let shown = feed_at(devices, t0, ms(3400), Duration::ZERO, render);
        let (lo, hi, avg) = lateness(&shown[0], 1800.0, 3300.0);
        let r = render.as_secs_f64() * 1000.0;
        eprintln!("at {fps} frames a second: shows the lighting {lo:.1} to {hi:.1} ms behind (average {avg:.1}): spread {:.1} ms", hi - lo);
        assert!(hi - lo <= 6.0, "even at {fps}: {lo:.1}..{hi:.1}");
        assert!(hi <= r + 6.0, "at most a frame behind at {fps}: {hi:.1}");
        seen.push((hi - lo, avg));
    }
    let [(_, late60), (_, late40)] = seen[..] else { unreachable!() };
    assert!(late40 >= late60 - 2.0, "no earlier with fewer frames: {late60:.1}, {late40:.1}");
}

/// Of what the render loop draws, the devices want as many frames a second as the
/// fastest of those that take frames as they come: running, neither paused nor
/// held. One that tells no rate wants the rate set. Devices that only take
/// lighting that stands still want none (they get a frame once it has settled).
#[test]
fn the_devices_want_the_rate_of_the_fastest_that_takes_frames() {
    let t0 = Instant::now();
    let ms = Duration::from_millis;
    let m = DeviceManager::with_timing(FAST);
    let running = |m: &DeviceManager, n: usize| {
        let deadline = Instant::now() + Duration::from_secs(30);
        while m.snapshot().iter().filter(|d| d.status.state == WorkerState::Running).count() < n {
            assert!(Instant::now() < deadline, "{n} devices running");
            std::thread::sleep(ms(5));
        }
    };
    assert_eq!(m.frame_rate(60.0), None, "no devices");
    m.adopt(Box::new(VirtualDevice::fan("still", "Still").only_still(ms(1000))), &DeviceSettings::default());
    running(&m, 1);
    assert_eq!(m.frame_rate(60.0), None, "one for lighting that stands still");
    m.adopt(Box::new(Timed::new("hub", 1, ms(1), 30.0, false, t0)), &DeviceSettings::default());
    m.adopt(Box::new(Timed::new("aio", 1, ms(1), 40.0, false, t0)), &DeviceSettings::default());
    running(&m, 3);
    assert_eq!(m.frame_rate(60.0), Some(40.0));
    m.adopt(Box::new(Timed::new("unsure", 1, ms(1), 0.0, false, t0)), &DeviceSettings::default());
    running(&m, 4);
    assert_eq!(m.frame_rate(60.0), Some(60.0), "a device without a rate takes the rate set");
    m.set_paused(&["virtual:unsure".to_string(), "virtual:aio".to_string()].into_iter().collect());
    assert_eq!(m.frame_rate(60.0), Some(30.0), "paused devices take nothing");
    m.set_paused(&Default::default());
    assert_eq!(m.frame_rate(60.0), Some(60.0));
    m.stop_all();
}
