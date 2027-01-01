//! Whole runs with a scripted benchmark process and a scripted program, in the
//! demo's service, without waiting: what the result says, and what ends a run.

use super::*;
use crate::config::{Config, Overrides};
use crate::gpu_test::cards::Card;
use candela_gputest::bench::{Event, VERSION_PLAIN, VERSION_RAYS};
use candela_gputest::coverage::Sample;
use candela_gputest::matching::{Matched, VkDevice};
use candela_gputest::protocol::FailKind;
use record::Fresh;
use results::{On, PC_DOWN, State};
use std::collections::VecDeque;

struct App {
    s: Arc<AppState>,
    dir: PathBuf,
}

impl App {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("candela-gpubench-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut cfg = Config::default();
        cfg.ensure_profiles();
        crate::modules::set_installed(&mut cfg, gpu_test::MODULE_ID, true);
        let s = AppState::new(cfg, dir.join("config.json"), Overrides { demo: true, no_hid: true, ..Default::default() });
        Self { s, dir }
    }

    /// Runs `body` as a benchmark on the demo's card, to its end.
    fn run(&self, program: Option<&str>, body: impl FnOnce(run::Run) + Send + 'static) -> Option<Outcome> {
        let (card, _) = cards::list(&self.s).into_iter().find(|(c, _)| c.id == "demo:gpu0").unwrap();
        let limits = cards::limits(card.vendor);
        let named = program.and_then(installed::program).map(|p| Named { id: p.id.into(), name: p.name.into(), version: None });
        let id = begin(&self.s, card, limits, named, body).ok().unwrap().id;
        let until = Instant::now() + Duration::from_secs(30);
        while lock(&self.s.gpu_bench.running).is_some() {
            assert!(Instant::now() < until, "it never ended");
            std::thread::sleep(Duration::from_millis(2));
        }
        Store::of(&self.s).all(&self.s).into_iter().find(|r| r.id == id)
    }
}

impl Drop for App {
    fn drop(&mut self) {
        control::stop(&self.s.gpu_test);
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn card_at(watts: f64, temp: f64, load: f64) -> Sample {
    Sample {
        clock_mhz: Some(1800.0),
        voltage_mv: Some(900.0),
        power_w: Some(watts),
        temp_c: Some(temp),
        mem_temp_c: Some(90.0),
        load_pct: Some(load),
        power_limit_w: Some(350.0),
        pin_a: Some(watts / 72.0),
        ..Sample::default()
    }
}

/// A benchmark process that says `events`; `stop`: the user stops it after them.
struct Script {
    events: VecDeque<Event>,
    reading: Option<Sample>,
    stop: Option<Arc<AppState>>,
}

impl own::Source for Script {
    fn next(&mut self, _: Duration) -> Result<Option<Event>, String> {
        match (self.events.pop_front(), &self.stop) {
            (Some(e), _) => Ok(Some(e)),
            (None, Some(s)) => {
                control::stop(&s.gpu_test);
                Ok(None)
            }
            (None, None) => Err("exit code 1".into()),
        }
    }
    fn end(&mut self) {}
    fn reading(&mut self, _: &AppState, _: &Card) -> Option<Sample> {
        self.reading
    }
    // Every reading is due, and late enough in its part.
    fn pace(&self) -> f64 {
        1e9
    }
}

fn device() -> VkDevice {
    let card = Card {
        id: "demo:gpu0".into(),
        name: "Demo".into(),
        vendor: Some(candela_gputest::logs::Vendor::Nvidia),
        identity: Default::default(),
        from: cards::From::Service,
    };
    gpu_test::demo::device(&card).unwrap().0
}

fn ready(parts: &[Part]) -> Event {
    let no_rays = (!parts.contains(&Part::Rays)).then(|| "its driver has none".to_string());
    Event::Ready { device: device(), matched: Matched::Uuid, parts: parts.to_vec(), no_rays }
}

fn part(part: Part, times: f64) -> [Event; 2] {
    let reference = bench::REFERENCE.iter().find(|r| r.0 == part).unwrap().1;
    [Event::Tick { part: Some(part), t_ms: 0, value: 1.0 }, Event::Part { part, value: reference * times, seconds: 15.0 }]
}

use candela_gputest::bench;

fn own_run(app: &App, events: Vec<Event>, reading: Sample, stops: bool) -> Option<Outcome> {
    let stop = stops.then(|| Arc::clone(&app.s));
    app.run(None, move |run| own::drive(run, Box::new(Script { events: events.into(), reading: Some(reading), stop })))
}

#[test]
fn a_whole_run_has_a_score_and_what_the_card_did() {
    let app = App::new("whole");
    let mut events = vec![ready(&Part::ALL)];
    events.extend(Part::ALL.into_iter().flat_map(|p| part(p, 1.1)));
    events.push(Event::Done { stopped: false });
    let r = own_run(&app, events, card_at(345.0, 70.0, 99.0), false).unwrap();
    assert_eq!((r.state, r.why.as_deref(), r.version), (State::Done, None, VERSION_RAYS));
    let score = r.score.unwrap();
    assert!((score - 11_000.0).abs() <= 1.0, "{score}");
    assert_eq!(r.parts.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["render", "memory", "rays", "compute"]);
    assert!(r.parts.iter().all(|p| p.power_w == Some(345.0)));
    assert_eq!(r.fps, Some(r.parts[0].value));
    assert_eq!((r.seconds, r.power_w, r.clock_mhz, r.volt_mv), (60.0, Some(345.0), Some(1800.0), Some(900.0)));
    assert_eq!((r.temp_c, r.vram_c, r.pin_a, r.limited), (Some(70.0), Some(90.0), Some(4.8), true));
    assert_eq!(r.energy_wh, Some(5.75));
    assert!((r.score_per_w.unwrap() - score / 345.0).abs() < 0.01);
}

/// A pin of the power plug that carries too much ends a run, of a program too, as it
/// ends a test; the graph has the run's readings, and that it failed.
#[test]
fn a_pin_with_too_much_current_ends_the_run() {
    let app = App::new("pin");
    for pin in 1..=6 {
        let amps = if pin == 3 { 13.1 } else { 8.0 };
        let r = candela_core::SensorReading::new(format!("wireview/w1/pin{pin}_current"), "WireView", candela_core::SensorKind::Current, "Pin", amps);
        lock(&app.s.sensors).entries.insert(r.id.clone(), (crate::state::SensorEntry::new(r), 0));
    }
    let mut events = vec![ready(&Part::ALL)];
    events.extend(part(Part::Render, 1.0));
    let own = own_run(&app, events, card_at(345.0, 70.0, 99.0), false).unwrap();
    let player = Player { open: 160, test: (40, 120), ..Player::default() };
    let program = program_run(&app, "superposition", &player).unwrap();
    for r in [own, program] {
        assert_eq!((r.state, r.score), (State::Failed, None));
        assert!(r.why.as_deref().unwrap().starts_with("pin 3 of the power plug carried 13.1 A (it is rated for 9.5 A). Shut the PC down"), "{:?}", r.why);
    }
    let log = Arc::clone(&lock(&app.s.gpu_test.run).as_ref().unwrap().log);
    let view = serde_json::to_value(lock(&log).view("r", "demo:gpu0", 0)).unwrap();
    assert_eq!((&view["groups"][0]["kind"], &view["groups"][0]["state"]), (&json!("stock"), &json!("failed")));
}

#[test]
fn a_card_without_ray_tracing_has_a_score_of_its_own_kind() {
    let app = App::new("plain");
    let parts = [Part::Render, Part::Memory, Part::Compute];
    let mut events = vec![ready(&parts)];
    events.extend(parts.into_iter().flat_map(|p| part(p, 0.5)));
    events.push(Event::Done { stopped: false });
    let r = own_run(&app, events, card_at(200.0, 60.0, 99.0), false).unwrap();
    assert_eq!((r.state, r.version, r.score), (State::Done, VERSION_PLAIN, Some(5_000.0)));
    assert_eq!(r.why.as_deref(), Some("without ray tracing: its driver has none"));
    assert!(!r.limited);
}

#[test]
fn a_wrong_result_a_reset_and_heat_fail_without_a_score() {
    let app = App::new("fails");
    let begun = || {
        let mut events = vec![ready(&Part::ALL)];
        events.extend(part(Part::Render, 1.0));
        events
    };
    for (kind, says) in [(FailKind::WrongResults, "computed a wrong result: a bit"), (FailKind::DeviceLost, "the driver reset the card: a bit")] {
        let mut events = begun();
        events.push(Event::Failed { kind, message: "a bit".into() });
        let r = own_run(&app, events, card_at(300.0, 70.0, 99.0), false).unwrap();
        assert_eq!((r.state, r.score, r.score_per_w), (State::Failed, None, None));
        assert!(r.why.as_deref().unwrap().contains(says), "{:?}", r.why);
    }
    // Its process ended without a word.
    let r = own_run(&app, begun(), card_at(300.0, 70.0, 99.0), false).unwrap();
    assert_eq!((r.state, r.why.as_deref()), (State::Failed, Some("the benchmark ended by itself: exit code 1")));
    let r = own_run(&app, begun(), card_at(300.0, 95.0, 99.0), false).unwrap();
    assert!(r.state == State::Failed && r.why.as_deref().unwrap().starts_with("too hot: "), "{:?}", r.why);
}

#[test]
fn a_stopped_run_is_kept_only_when_it_has_something() {
    let app = App::new("stopped");
    assert_eq!(own_run(&app, vec![ready(&Part::ALL)], card_at(300.0, 70.0, 99.0), true), None);
    let mut events = vec![ready(&Part::ALL)];
    events.extend(part(Part::Render, 1.0));
    let r = own_run(&app, events, card_at(300.0, 70.0, 99.0), true).unwrap();
    assert_eq!((r.state, r.score, r.parts.len()), (State::Stopped, None, 1));
}

/// A program that is open for `open` looks (half a second each) and draws its test
/// from the first of `test` to the second.
#[derive(Clone, Default)]
struct Player {
    look: u32,
    started: bool,
    open: u32,
    test: (u32, u32),
    /// Its frames can't be counted.
    uncounted: bool,
    /// They can, but it isn't in front.
    behind: bool,
    asked_to_close: Arc<AtomicBool>,
    asked_for: Option<&'static str>,
    /// How many sizes of its test it refuses.
    refuses: usize,
    gone: bool,
    /// The user stops at this look.
    stop: Option<(u32, Arc<AppState>)>,
}

impl Player {
    fn tests(&self) -> bool {
        !self.gone && self.look >= self.test.0 && self.look < self.test.1
    }
}

impl program::Desk for Player {
    fn start(&mut self, smaller: Option<usize>) -> Result<(), String> {
        self.started = true;
        // A test too big for the screen: gone again at once.
        self.gone = self.refuses > smaller.map_or(0, |i| i + 1);
        self.look = 0;
        Ok(())
    }
    fn running(&mut self) -> bool {
        self.started && self.look >= 1 && self.look < if self.gone { 3 } else { self.open }
    }
    fn drawing(&mut self) -> bool {
        self.running()
    }
    fn close(&mut self) {
        self.asked_to_close.store(true, Ordering::Relaxed);
    }
    fn fresh(&mut self) -> Fresh {
        // The menu draws 60 frames a second, too, with a card that has little to do.
        let (n, ms) = if self.tests() { (50, 10.0) } else { (if self.gone { 0 } else { 30 }, 16.7) };
        Fresh { frames: if self.uncounted || self.behind { Vec::new() } else { vec![ms; n] }, ..Fresh::default() }
    }
    fn no_frames(&self) -> Option<String> {
        self.uncounted.then(|| "no administrator rights".into())
    }
    fn own_fps(&self) -> Option<f64> {
        (self.asked_for == Some("furmark2")).then_some(99.0)
    }
    fn reading(&mut self, _: &AppState, _: &Card) -> Option<Sample> {
        Some(if self.tests() { card_at(340.0, 75.0, 99.0) } else { card_at(60.0, 50.0, 12.0) })
    }
    fn wait(&mut self) -> f64 {
        self.look += 1;
        if let Some((at, s)) = &self.stop
            && self.look >= *at
        {
            control::stop(&s.gpu_test);
        }
        0.5
    }
}

fn program_run(app: &App, id: &'static str, player: &Player) -> Option<Outcome> {
    let desk = Box::new(Player { asked_for: Some(id), ..player.clone() });
    app.run(Some(id), move |run| program::drive(run, installed::program(id).unwrap(), desk))
}

#[test]
fn a_programs_menu_does_not_count_in_its_result() {
    let app = App::new("program");
    // Closed by the user after its test, and a menu before and after it.
    let player = Player { open: 160, test: (40, 120), ..Player::default() };
    let r = program_run(&app, "superposition", &player).unwrap();
    assert_eq!((r.state, r.why.as_deref(), r.kind), (State::Done, None, Kind::Program));
    assert_eq!((r.fps, r.low_1, r.score), (Some(100.0), Some(100.0), None));
    assert_eq!((r.power_w, r.temp_c, r.limited), (Some(340.0), Some(75.0), true));
    assert!((34.0..=38.0).contains(&r.seconds), "{}", r.seconds);
    assert_eq!(r.program.unwrap().id, "superposition");
    assert_eq!(r.version, PROGRAM_VERSION);
}

#[test]
fn stopping_ends_the_recording_of_a_test_the_user_started() {
    let app = App::new("program-stop");
    let player = Player { open: 900, test: (20, 900), stop: Some((80, Arc::clone(&app.s))), ..Player::default() };
    let r = program_run(&app, "superposition", &player).unwrap();
    assert_eq!((r.state, r.fps), (State::Done, Some(100.0)));
    assert!(!player.asked_to_close.load(Ordering::Relaxed), "the user's program stays open");
    // What Candela started itself is asked to end, and has no whole result.
    let r = program_run(&app, "furmark2", &player).unwrap();
    assert_eq!(r.state, State::Stopped);
    assert!(player.asked_to_close.load(Ordering::Relaxed));
}

#[test]
fn a_screen_too_small_for_the_test_gets_a_smaller_one() {
    let app = App::new("program-size");
    let player = Player { open: 122, test: (1, 120), refuses: 1, ..Player::default() };
    let r = program_run(&app, "furmark2", &player).unwrap();
    assert_eq!((r.state, r.fps, r.version), (State::Done, Some(100.0), PROGRAM_VERSION + 1));
    assert!(r.why.as_deref().unwrap().starts_with("measured at 1920 × 1080"));
    let r = program_run(&app, "furmark2", &Player { refuses: 9, ..player.clone() }).unwrap();
    assert_eq!((r.state, r.why.as_deref()), (State::Failed, Some("FurMark 2 didn't start its test")));
    // Its own count where Candela has none, in words after the size's.
    let r = program_run(&app, "furmark2", &Player { uncounted: true, ..player }).unwrap();
    assert_eq!((r.fps, r.low_1), (Some(99.0), None));
    assert!(r.why.as_deref().unwrap().ends_with(&format!("; {}", program::OWN_FPS)), "{:?}", r.why);
}

#[test]
fn a_program_without_a_test_or_frames_says_so() {
    let app = App::new("program-none");
    let r = program_run(&app, "superposition", &Player { open: 60, test: (900, 900), ..Player::default() }).unwrap();
    assert_eq!((r.state, r.why.as_deref()), (State::Failed, Some(program::CLOSED)));
    let r = program_run(&app, "superposition", &Player { open: 60, test: (20, 28), ..Player::default() }).unwrap();
    assert_eq!((r.state, r.why.as_deref()), (State::Failed, Some(program::TOO_SHORT)));
    let r = program_run(&app, "superposition", &Player { open: 160, test: (40, 120), uncounted: true, ..Player::default() }).unwrap();
    assert_eq!((r.state, r.fps, r.power_w), (State::Done, None, Some(340.0)));
    assert_eq!(r.why.as_deref(), Some("without a frame rate: no administrator rights"));
    let r = program_run(&app, "superposition", &Player { open: 160, test: (40, 120), behind: true, ..Player::default() }).unwrap();
    assert_eq!((r.state, r.fps, r.power_w, r.why.as_deref()), (State::Done, None, Some(340.0), Some(program::NO_FRAMES)));
}

#[test]
fn the_file_keeps_200_results_and_a_run_the_pc_went_down_in() {
    let app = App::new("file");
    let store = Store::Disk(app.dir.join("gpu-bench"));
    let one = |n: i64| Outcome { id: format!("20261225-{n:06}"), at: n, score: Some(1.0), ..Outcome::default() };
    let file = app.dir.join("gpu-bench/results.json");
    std::fs::create_dir_all(app.dir.join("gpu-bench")).unwrap();
    let full: Vec<Outcome> = (0..200).map(one).collect();
    std::fs::write(&file, serde_json::to_vec(&json!({ "v": 1, "results": full })).unwrap()).unwrap();
    // Left open by a run on another start of the PC.
    store.open(&one(500));
    let open = app.dir.join("gpu-bench/open.json");
    let mut v: Value = serde_json::from_slice(&std::fs::read(&open).unwrap()).unwrap();
    v["boot"] = json!(null);
    std::fs::write(&open, v.to_string()).unwrap();
    store.recover(&app.s);
    assert!(!open.exists());
    let all = store.all(&app.s);
    assert_eq!((all.len(), all[0].id.as_str(), all[0].state), (200, "20261225-000500", State::Failed));
    assert!(all[0].why.is_some() && all[0].why.as_deref() != Some(PC_DOWN), "which of the two isn't known");
    assert_eq!(all[199].id, "20261225-000001", "the oldest is gone");
    assert_eq!(store.rename(&app.s, &all[0].id, "Mine").unwrap().unwrap().name, "Mine");
    assert!(store.delete(&app.s, "20261225-000007").unwrap() && !store.delete(&app.s, "20261225-000007").unwrap());
    assert_eq!((store.all(&app.s)[0].name.as_str(), store.all(&app.s).len()), ("Mine", 199));
    // A newer version's file is left as it is.
    std::fs::write(&file, r#"{"v":2,"results":[]}"#).unwrap();
    assert!(store.add(&app.s, one(9)).is_err());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), r#"{"v":2,"results":[]}"#);
    assert_eq!(lock(&app.s.gpu_bench.unread).as_ref().map(|u| u.kind), Some("newer"));
}

#[test]
fn a_damaged_file_is_set_aside_and_a_new_one_begun_and_the_page_is_told() {
    let app = App::new("damaged");
    let store = Store::Disk(app.dir.join("gpu-bench"));
    let file = app.dir.join("gpu-bench/results.json");
    std::fs::create_dir_all(app.dir.join("gpu-bench")).unwrap();
    std::fs::write(&file, "{\"v\":1,\"results\":[").unwrap();
    assert!(store.all(&app.s).is_empty());
    assert_eq!(std::fs::read_to_string(app.dir.join("gpu-bench/results.json.bad")).unwrap(), "{\"v\":1,\"results\":[");
    let told = || view(&app.s)["results_unread"].clone();
    assert_eq!(told()["kind"], "set_aside", "{}", told());
    let one = Outcome { id: "20261225-000001".into(), at: 1, score: Some(1.0), ..Outcome::default() };
    store.add(&app.s, one).unwrap();
    assert_eq!(store.all(&app.s).len(), 1, "new results are kept again");
    assert_eq!(told()["kind"], "set_aside", "and the page still says where the old ones are");
}

#[test]
fn values_changed_while_it_ran_are_not_those_it_began_with() {
    let app = App::new("changed");
    let mut events = vec![ready(&Part::ALL)];
    events.extend(Part::ALL.into_iter().flat_map(|p| part(p, 1.0)));
    events.push(Event::Done { stopped: false });
    let script = Script { events: events.into(), reading: Some(card_at(300.0, 70.0, 99.0)), stop: None };
    let r = app.run(None, move |mut run| {
        run.result.values.text = "+90 MHz".into();
        own::drive(run, Box::new(script));
    });
    let r = r.unwrap();
    assert_eq!((r.state, r.values.kind, r.why.as_deref()), (State::Done, On::Other, Some(run::CHANGED)));
}

/// A benchmark writes nothing to a card: these files call none of the GPU
/// service's changes, no fan control and no driver tool.
#[test]
fn nothing_here_changes_a_card() {
    let files = [
        include_str!("../gpu_bench.rs"),
        include_str!("demo.rs"),
        include_str!("installed.rs"),
        include_str!("own.rs"),
        include_str!("program.rs"),
        include_str!("readings.rs"),
        include_str!("record.rs"),
        include_str!("results.rs"),
        include_str!("run.rs"),
    ];
    let forbidden =
        [".change(", ".reset(", "apply_saved", "crate::fans", "fans::", "nvidia-smi", "nvml_wrapper", "candela_smbus", "set_installed", "gpu::record", "undo_trials"];
    for text in files {
        let code: Vec<&str> = text.split("#[cfg(test)]\nmod tests").next().unwrap().lines().filter(|l| !l.trim_start().starts_with("//")).collect();
        for f in forbidden {
            assert!(!code.iter().any(|l| l.contains(f)), "{f} in the benchmark's code");
        }
    }
}
