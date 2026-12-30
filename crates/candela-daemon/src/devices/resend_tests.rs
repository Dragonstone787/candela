//! Still frames go out again (the worker's `Resends`): tests against a device that
//! sometimes takes a write without showing it, as real ones do now and then.

use super::testing::FAST;
use super::*;
use crate::config::DeviceSettings;
use crate::state::{AppState, lock};
use candela_core::{DeviceResult, Resend, ZoneLayout};
use serde_json::json;

/// What a [`Forgetful`] device's LEDs show, and what happened to it, shared with
/// the test.
#[derive(Default)]
struct Panel {
    /// The LEDs as they look now.
    leds: Vec<Rgb>,
    /// The last frame its driver was handed.
    handed: Vec<Rgb>,
    /// `write_frame` calls, and the different frames among them.
    writes: usize,
    distinct: usize,
    /// `forget_shown` calls.
    forgets: usize,
    /// The first write after a start is taken but not shown.
    lose_first: bool,
    /// Started, and nothing written since.
    fresh: bool,
    /// Writes (counted from 0) that are taken but not shown.
    lose: Vec<usize>,
    /// The next write of a frame all this colour is taken but not shown.
    lose_color: Option<Rgb>,
    /// Write numbers that were lost.
    lost: Vec<usize>,
}

impl Panel {
    /// Whether the LEDs show the last frame the driver was handed.
    fn shows_it(&self) -> bool {
        !self.handed.is_empty() && self.leds == self.handed
    }
}

type SharedPanel = Arc<Mutex<Panel>>;

/// The colour the device shows by itself (a rainbow, say).
const OWN: Rgb = Rgb::new(9, 0, 9);
const LEDS: usize = 8;

/// A device whose driver, like most real ones, only sends the LEDs it believes
/// changed, and which sometimes takes a write without showing it.
struct Forgetful {
    info: DeviceInfo,
    zones: Vec<ZoneInfo>,
    rule: Resend,
    /// What the driver believes the LEDs show.
    sent: Vec<Option<Rgb>>,
    panel: SharedPanel,
}

impl Forgetful {
    fn new(id: &str, rule: Resend) -> (Self, SharedPanel) {
        let panel = Arc::new(Mutex::new(Panel {
            leds: vec![OWN; LEDS],
            ..Default::default()
        }));
        let dev = Self {
            info: VirtualDevice::new(id, "Forgetful", candela_core::DeviceKind::LedStrip, Vec::new()).info().clone(),
            zones: vec![ZoneInfo::new("Strip", LEDS, ZoneLayout::Linear)],
            rule,
            sent: vec![None; LEDS],
            panel: Arc::clone(&panel),
        };
        (dev, panel)
    }
}

impl Device for Forgetful {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }
    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities::live(60.0)
    }
    fn start(&mut self) -> DeviceResult<()> {
        self.sent = vec![None; LEDS];
        self.panel.lock().unwrap().fresh = true;
        Ok(())
    }
    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        let mut p = self.panel.lock().unwrap();
        let n = p.writes;
        p.writes += 1;
        if p.handed != colors {
            p.distinct += 1;
            p.handed = colors.to_vec();
        }
        let first = std::mem::take(&mut p.fresh);
        let all = |c: Rgb| colors.iter().all(|&x| x == c);
        let lost = (p.lose_first && first)
            || p.lose.contains(&n)
            || p.lose_color.is_some_and(all) && p.lose_color.take().is_some();
        if lost {
            p.lost.push(n);
        }
        for (i, &c) in colors.iter().enumerate() {
            if self.sent[i] == Some(c) {
                continue; // Unchanged, as far as the driver knows.
            }
            self.sent[i] = Some(c);
            if !lost {
                p.leds[i] = c;
            }
        }
        Ok(())
    }
    fn resend(&self) -> Resend {
        self.rule
    }
    fn forget_shown(&mut self) {
        self.sent = vec![None; LEDS];
        self.panel.lock().unwrap().forgets += 1;
    }
    fn stop(&mut self) -> DeviceResult<()> {
        self.panel.lock().unwrap().leds = vec![OWN; LEDS];
        Ok(())
    }
}

/// A worker thread for `dev`, as a scan starts it.
fn spawn(dev: Box<dyn Device>) -> (Arc<Mailbox>, Arc<Mutex<WorkerStatus>>, JoinHandle<()>) {
    let mailbox = Arc::new(Mailbox::default());
    let status = Arc::new(Mutex::new(WorkerStatus::default()));
    let shared = worker::Shared {
        mailbox: Arc::clone(&mailbox),
        status: Arc::clone(&status),
        timing: FAST,
        wake: Arc::default(),
        for_now: Arc::default(),
        still: Arc::default(),
    };
    let t = std::thread::spawn(move || worker::run(dev, shared, false, false));
    (mailbox, status, t)
}

/// A tenth of the real pace, so the tests run quickly: the render loop's frame
/// once a second while it rests becomes one every 100 ms, and the device's
/// resends come 50 ms after the last change, then every 500 ms.
const TICK: Duration = Duration::from_millis(100);
const QUICK: Resend = Resend {
    first: Some(Duration::from_millis(50)),
    every: Some(Duration::from_millis(500)),
};

/// Posts `frame` every [`TICK`], as the resting render loop does, until `done`
/// or `within` has passed; returns how long it took, `None` if never.
fn rest_until(mailbox: &Mailbox, frame: &[Rgb], within: Duration, done: impl Fn() -> bool) -> Option<Duration> {
    let start = Instant::now();
    while start.elapsed() < within {
        mailbox.post_frame(frame.to_vec());
        let tick = Instant::now();
        while tick.elapsed() < TICK {
            if done() {
                return Some(start.elapsed());
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    None
}

fn solid(c: Rgb) -> Vec<Rgb> {
    vec![c; LEDS]
}

#[test]
fn resends_come_first_soon_after_a_change_then_now_and_then() {
    let t0 = Instant::now();
    let ms = |v: u64| t0 + Duration::from_millis(v);
    let mut r = worker::Resends::default();
    // Nothing written yet: nothing to send again.
    assert!(!r.due(Resend::DEFAULT, ms(10_000)));
    r.changed(t0);
    assert!(!r.due(Resend::DEFAULT, ms(499)));
    assert!(r.due(Resend::DEFAULT, ms(500)));
    r.sent(ms(1000));
    assert!(!r.due(Resend::DEFAULT, ms(5999)));
    assert!(r.due(Resend::DEFAULT, ms(6000)));
    // The SMBus's pace: a second, then every 30 s.
    assert!(!r.due(Resend::SLOW, ms(30_999)));
    assert!(r.due(Resend::SLOW, ms(31_000)));
    // A change starts over.
    r.changed(ms(7000));
    assert!(!r.due(Resend::DEFAULT, ms(7499)) && r.due(Resend::DEFAULT, ms(7500)));
    // Devices that take none never get one; without a first, the first waits as
    // long as the others.
    assert!(!r.due(Resend::NEVER, ms(1_000_000)));
    let seldom = Resend { first: None, every: Some(Duration::from_secs(10)) };
    assert!(!r.due(seldom, ms(16_999)) && r.due(seldom, ms(17_000)));
}

/// The device takes its first write after a start without showing it, and the
/// lighting stands still: the frame goes out again soon after.
#[test]
fn a_first_frame_the_device_missed_shows_soon_after() {
    let (dev, panel) = Forgetful::new("first", QUICK);
    panel.lock().unwrap().lose_first = true;
    let (mailbox, status, t) = spawn(Box::new(dev));
    let red = solid(Rgb::new(255, 0, 0));
    let took = rest_until(&mailbox, &red, Duration::from_secs(3), || panel.lock().unwrap().shows_it());
    let p = panel.lock().unwrap();
    assert_eq!(p.lost, vec![0], "the first write was lost");
    let took = took.expect("the device shows the frame");
    // 50 ms after the change, with the next frame: within a tick or two.
    assert!(took < Duration::from_millis(600), "{took:?}");
    assert_eq!(p.forgets, 1, "the driver sent every LED again");
    drop(p);
    assert_eq!(status.lock().unwrap().resends, 1);
    mailbox.stop();
    t.join().unwrap();
}

/// The device goes back to its own effect by itself a while after it showed the
/// frame: the next resend brings the frame back.
#[test]
fn a_device_back_on_its_own_effect_gets_the_still_frame_again() {
    let (dev, panel) = Forgetful::new("own", QUICK);
    let (mailbox, status, t) = spawn(Box::new(dev));
    let blue = solid(Rgb::new(0, 0, 255));
    assert!(rest_until(&mailbox, &blue, Duration::from_secs(3), || panel.lock().unwrap().shows_it()).is_some());
    // Long enough for the first resend; then it shows its own effect.
    rest_until(&mailbox, &blue, Duration::from_millis(300), || false);
    panel.lock().unwrap().leds = vec![OWN; LEDS];
    let took = rest_until(&mailbox, &blue, Duration::from_secs(3), || panel.lock().unwrap().shows_it());
    let took = took.expect("the device shows the frame again");
    // Within one `every` (500 ms) and a tick.
    assert!(took < Duration::from_millis(900), "{took:?}");
    assert!(status.lock().unwrap().resends >= 2);
    mailbox.stop();
    t.join().unwrap();
}

/// A wipe: frame `k` lights LEDs 0 to `k`, so each LED changes once. A write lost
/// on the way leaves its LED unlit (the driver believes it sent it) until the
/// frame goes out whole again, once the lighting stands still. Returns how long
/// that took once it stood still, the worker's status, and the panel with the
/// LEDs as they were then.
fn wipe_with_a_lost_write(rule: Resend, lose: usize) -> (Option<Duration>, WorkerStatus, Panel) {
    let (dev, panel) = Forgetful::new("wipe", rule);
    panel.lock().unwrap().lose = vec![lose];
    let (mailbox, status, t) = spawn(Box::new(dev));
    wait_for("it runs", Duration::from_secs(30), || status.lock().unwrap().state == WorkerState::Running);
    let frame = |k: usize| (0..LEDS).map(|i| if i <= k { Rgb::new(255, 255, 255) } else { Rgb::BLACK }).collect::<Vec<_>>();
    for k in 0..LEDS {
        mailbox.post_frame(frame(k));
        std::thread::sleep(Duration::from_millis(25));
    }
    let took = rest_until(&mailbox, &frame(LEDS - 1), Duration::from_millis(1500), || panel.lock().unwrap().shows_it());
    let seen = std::mem::take(&mut *panel.lock().unwrap());
    mailbox.stop();
    t.join().unwrap();
    let status = status.lock().unwrap().clone();
    (took, status, seen)
}

#[test]
fn a_write_lost_at_random_is_put_right_once_the_lighting_stands_still() {
    // Which write is lost, picked at random (a fixed seed, so a failure repeats).
    let mut seed = 0x2545_f491_4f6c_dd1du64;
    let mut pick = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % LEDS as u64) as usize
    };
    let runs: Vec<_> = (0..4)
        .map(|_| pick())
        .map(|lose| (lose, std::thread::spawn(move || wipe_with_a_lost_write(QUICK, lose))))
        .collect();
    for (lose, run) in runs {
        let (took, status, p) = run.join().unwrap();
        assert_eq!(p.lost, vec![lose]);
        let took = took.unwrap_or_else(|| panic!("write {lose} lost: the LEDs show {:?}", p.leds));
        assert!(took < Duration::from_millis(700), "write {lose} lost: {took:?}");
        assert!(status.resends >= 1);
    }
    // Without resends (as before), what the lost write lit stays unlit for good.
    let (took, status, p) = wipe_with_a_lost_write(Resend::NEVER, 3);
    assert_eq!(p.lost, vec![3]);
    assert!(took.is_none(), "{:?}", p.leds);
    assert!(p.leds.contains(&Rgb::BLACK), "{:?}", p.leds);
    assert_eq!((status.resends, p.forgets), (0, 0));
}

/// Lighting that keeps changing gets no extra writes: one write per frame that
/// went out, and nothing sent again.
#[test]
fn moving_lighting_gets_no_extra_writes() {
    let (dev, panel) = Forgetful::new("moving", QUICK);
    let (mailbox, status, t) = spawn(Box::new(dev));
    // 60 different frames over a second, as a slow effect: each LED steps up.
    for k in 0..60u8 {
        mailbox.post_frame(solid(Rgb::new(k * 4, 0, 255 - k * 4)));
        std::thread::sleep(Duration::from_millis(16));
    }
    std::thread::sleep(Duration::from_millis(50));
    mailbox.stop();
    t.join().unwrap();
    let p = panel.lock().unwrap();
    assert!(p.writes > 0 && p.writes <= 60, "{}", p.writes);
    assert_eq!(p.writes, p.distinct, "every write was a new frame");
    assert_eq!(p.forgets, 0);
    assert_eq!(status.lock().unwrap().resends, 0);
}

/// A service without devices, its configuration in a folder of its own.
fn service(name: &str) -> (Arc<AppState>, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("candela-resend-{}-{name}", std::process::id()));
    let state = AppState::new(crate::config::Config::default(), dir.join("config.json"), Default::default());
    (state, dir)
}

fn wait_for(what: &str, within: Duration, mut done: impl FnMut() -> bool) -> Duration {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < within, "{what}");
        std::thread::sleep(Duration::from_millis(10));
    }
    start.elapsed()
}

/// The real render loop, resting on a still scene (one frame a second), at the
/// real pace: a frame the device missed shows within about a second, and again
/// after the device went back to its own effect; a device held for a game gets
/// nothing; with the lights off it ends up dark, even when it missed the frame
/// that turned it dark.
#[test]
fn a_still_scene_reaches_a_device_that_missed_it_while_the_render_loop_rests() {
    let (state, dir) = service("rests");
    // The real first resend, and a resend every second, so the hold below would
    // see some if a held device got frames.
    let rule = Resend { every: Some(Duration::from_secs(1)), ..Resend::DEFAULT };
    let (dev, panel) = Forgetful::new("forgetful", rule);
    panel.lock().unwrap().lose_first = true;
    state.devices.adopt(Box::new(dev), &DeviceSettings::default());
    state.rebuild_engine();
    let red = serde_json::from_value(json!({ "layers": [{ "name": "Red", "effect": { "type": "solid", "color": "#ff0000" } }] })).unwrap();
    lock(&state.engine).set_scene(red).unwrap();
    let render = crate::render::spawn(Arc::clone(&state)).unwrap();
    let resends = || state.devices.snapshot()[0].status.resends;

    let first = wait_for("a frame", Duration::from_secs(30), || panel.lock().unwrap().writes > 0);
    let took = wait_for("the device shows the scene", Duration::from_secs(30), || panel.lock().unwrap().shows_it());
    {
        let p = panel.lock().unwrap();
        assert_eq!((p.lost.as_slice(), p.distinct), (&[0][..], 1), "the one frame of the scene was lost");
    }
    assert!(lock(&state.stats).idle, "the render loop rests");
    // The keep-alive frame a second after it: the first after the half second.
    assert!(took < Duration::from_millis(2000), "{took:?} after the frame at {first:?}");
    assert!(resends() >= 1);

    // Back on its own effect by itself: the next resend brings the scene back.
    panel.lock().unwrap().leds = vec![OWN; LEDS];
    let took = wait_for("the device shows the scene again", Duration::from_secs(30), || panel.lock().unwrap().shows_it());
    assert!(took < Duration::from_millis(2500), "{took:?}");
    assert!(lock(&state.stats).idle, "the render loop rests");

    // Held for a game: no frames, so nothing at all goes to it.
    let id = state.devices.snapshot()[0].info.id.clone();
    // (Looked at again and again, as the service does: it started not long ago.)
    wait_for("it is held", Duration::from_secs(30), || {
        state.devices.set_held(&[id.clone()].into());
        state.devices.snapshot()[0].held
    });
    std::thread::sleep(Duration::from_millis(300));
    let writes = panel.lock().unwrap().writes;
    std::thread::sleep(Duration::from_millis(2500));
    assert_eq!(panel.lock().unwrap().writes, writes, "a held device gets nothing");
    state.devices.set_held(&Default::default());

    // The lights off, and the device misses the frame that turns it dark.
    panel.lock().unwrap().lose_color = Some(Rgb::BLACK);
    lock(&state.engine).set_master_brightness(0.0);
    state.render_wake.wake();
    let took = wait_for("the device goes dark", Duration::from_secs(30), || {
        let p = panel.lock().unwrap();
        p.shows_it() && p.leds.iter().all(|&c| c == Rgb::BLACK)
    });
    assert!(panel.lock().unwrap().lose_color.is_none(), "the dark frame was lost once");
    assert!(lock(&state.stats).idle, "the render loop rests");
    assert!(took < Duration::from_millis(2500), "{took:?}");

    state.shutdown.store(true, std::sync::atomic::Ordering::SeqCst);
    render.join().unwrap();
    state.devices.stop_all();
    let _ = std::fs::remove_dir_all(dir);
}

/// The real render loop and the real looks for a game: memory opened again while a
/// game runs, which misses its first frame, and then identified, ends up showing
/// the scene both times, and nothing is written once it is held.
#[test]
fn memory_opened_or_identified_during_a_game_shows_the_scene_and_holds() {
    let (state, dir) = service("game");
    lock(&state.config).hold_in_games = true;
    let red = serde_json::from_value(json!({ "layers": [{ "name": "Red", "effect": { "type": "solid", "color": "#ff0000" } }] })).unwrap();
    lock(&state.engine).set_scene(red).unwrap();
    let (mut dev, panel) = Forgetful::new("memory", Resend::SLOW);
    dev.info.kind = candela_core::DeviceKind::Memory;
    panel.lock().unwrap().lose_first = true;
    let id = dev.info.id.clone();
    // The game's hold is on already, and the device comes only now.
    state.devices.set_held(&[id.clone()].into());
    state.devices.adopt(Box::new(dev), &DeviceSettings::default());
    state.rebuild_engine();
    let render = crate::render::spawn(Arc::clone(&state)).unwrap();
    let held = || state.devices.snapshot()[0].held;
    let shows_red = || panel.lock().unwrap().leds.iter().all(|&c| c == Rgb::new(255, 0, 0));
    let quiet = || {
        let writes = panel.lock().unwrap().writes;
        std::thread::sleep(Duration::from_millis(2500));
        assert_eq!(panel.lock().unwrap().writes, writes, "a held device gets nothing");
    };
    wait_for("it is held", Duration::from_secs(30), || {
        state.devices.set_held(&[id.clone()].into());
        held()
    });
    std::thread::sleep(Duration::from_millis(200));
    assert!(shows_red(), "{:?}", panel.lock().unwrap().leds);
    quiet();

    // Identified for longer than a new look shows (3 s here).
    lock(&state.games).insert("cs2".into(), crate::state::GameEntry {
        id: "cs2".into(),
        name: "Counter-Strike 2".into(),
        kind: "adapter".into(),
        status: candela_core::GameStatus { game: "cs2".into(), running: true, ..Default::default() },
        signals: Vec::new(),
        events: Vec::new(),
        values: Default::default(),
        diagnostics: Default::default(),
    });
    let mut hold = crate::game_hold::Hold::default();
    let mut look = || crate::game_hold::tick(&state, &mut hold, Instant::now());
    wait_for("the game's hold", Duration::from_secs(30), || {
        look();
        held()
    });
    let until = state.now_s() + 3.0;
    lock(&state.engine).set_highlight(&id, Some(candela_core::Highlight { fill: Rgb::WHITE, ranges: vec![], until }));
    look();
    wait_for("it is identified", Duration::from_secs(30), || panel.lock().unwrap().leds.iter().all(|&c| c == Rgb::WHITE));
    wait_for("it is held again", Duration::from_secs(30), || {
        std::thread::sleep(Duration::from_millis(100));
        look();
        held()
    });
    std::thread::sleep(Duration::from_millis(200));
    assert!(shows_red(), "back to the lighting: {:?}", panel.lock().unwrap().leds);
    quiet();

    state.shutdown.store(true, std::sync::atomic::Ordering::SeqCst);
    render.join().unwrap();
    state.devices.stop_all();
    let _ = std::fs::remove_dir_all(dir);
}

/// A scan drops a device from the list at its start and rebuilds the engine only
/// at its end. Between the two the render loop's frames still reach the devices
/// they were drawn for: those listed behind the dropped one don't get their
/// neighbour's.
#[test]
fn frames_reach_their_own_device_while_a_scan_has_dropped_another() {
    let (state, dir) = service("dropped");
    let mut panels = Vec::new();
    for id in ["first", "second", "third"] {
        let (dev, panel) = Forgetful::new(id, Resend::DEFAULT);
        state.devices.adopt(Box::new(dev), &DeviceSettings::default());
        panels.push(panel);
    }
    state.rebuild_engine();
    let scene = |colors: [&str; 3]| {
        let layer = |id: &str, color: &str| json!({ "name": id, "devices": [format!("virtual:{id}")], "effect": { "type": "solid", "color": color } });
        serde_json::from_value(json!({ "layers": [
            layer("first", colors[0]), layer("second", colors[1]), layer("third", colors[2]),
        ] }))
        .unwrap()
    };
    lock(&state.engine).set_scene(scene(["#ff0000", "#00ff00", "#0000ff"])).unwrap();
    let render = crate::render::spawn(Arc::clone(&state)).unwrap();
    let shows = |panel: &SharedPanel, c: Rgb| panel.lock().unwrap().handed.iter().all(|&l| l == c) && !panel.lock().unwrap().handed.is_empty();
    wait_for("each shows its colour", Duration::from_secs(30), || {
        shows(&panels[0], Rgb::new(255, 0, 0)) && shows(&panels[1], Rgb::new(0, 255, 0)) && shows(&panels[2], Rgb::new(0, 0, 255))
    });

    // What a scan does first with a device that is gone; the engine is as it was.
    assert_eq!(state.devices.stop_where(|d| d.info.id == "virtual:first", Ending::Dropped), 1);
    lock(&state.engine).set_scene(scene(["#ffffff", "#ffff00", "#00ffff"])).unwrap();
    state.render_wake.wake();
    wait_for("the two left show their own new colours", Duration::from_secs(30), || {
        shows(&panels[1], Rgb::new(255, 255, 0)) && shows(&panels[2], Rgb::new(0, 255, 255))
    });
    // And they keep them: nothing drawn for another device follows.
    std::thread::sleep(Duration::from_millis(300));
    assert!(shows(&panels[1], Rgb::new(255, 255, 0)), "{:?}", panels[1].lock().unwrap().handed);
    assert!(shows(&panels[2], Rgb::new(0, 255, 255)), "{:?}", panels[2].lock().unwrap().handed);

    state.shutdown.store(true, std::sync::atomic::Ordering::SeqCst);
    render.join().unwrap();
    state.devices.stop_all();
    let _ = std::fs::remove_dir_all(dir);
}
