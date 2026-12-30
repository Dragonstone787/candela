//! Whole searches on the simulated cards ([`candela_gpu::sim`]): the session,
//! the guard and the GPU service as in demo mode, with a load that runs each
//! step's model in simulated time (the demo's step shapes, a real search's
//! steps and lengths), so a search takes seconds. Each step answers after two readings, which
//! carry the step's averages (the watches stop at two readings in a row).

use super::*;
use crate::config::{Config, Overrides};
use crate::gpu_test::control::{Load, Next};
use crate::gpu_test::demo::{SimLoad, buckets};
use crate::gpu_test::samples::GroupKind;
use candela_gpu::sim::{self, Trouble};
use candela_gputest::check::Errors;
use candela_gputest::coverage::Sample;
use candela_gputest::pattern::StepKind;
use candela_gputest::protocol::{Command, Event, Setup};
use search::Length;
use std::collections::VecDeque;
use std::sync::Arc;

/// Demo mode with the demo's cards and every simulated one.
fn app(name: &str) -> (Arc<AppState>, PathBuf) {
    let dir = std::env::temp_dir().join(format!("candela-gputune-sim-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut cfg = Config::default();
    cfg.ensure_profiles();
    crate::modules::set_installed(&mut cfg, gpu_test::MODULE_ID, true);
    let overrides = Overrides { demo: true, no_hid: true, ..Default::default() };
    let mut state = AppState::new(cfg, dir.join("config.json"), overrides);
    let opener: candela_gpu::Opener = Box::new(|_demo| candela_gpu::Opened {
        backends: vec![
            Box::new(candela_gpu::fake::FakeBackend::demo()),
            Box::new(sim::SimBackend::new(&sim::cards::PRESETS)),
        ],
        notes: Vec::new(),
    });
    Arc::get_mut(&mut state).expect("nothing else holds the state yet").gpu = candela_gpu::Service::new(opener);
    state.gpu_tune.real_pace.store(true, Ordering::Relaxed);
    (state, dir)
}

/// A step that ran: what it ends with, and its averages for the one reading.
struct Ran {
    done: Event,
    mean: Sample,
    /// Readings given so far.
    read: u8,
}

/// Every reading with load given, with the step's kind, shared with the test.
type Seen = Arc<Mutex<Vec<(StepKind, Sample)>>>;

/// What was on the card, shared with the test: every change of its values as
/// the driver reads them, and every failure.
type Told = Arc<Mutex<Vec<At>>>;

#[derive(Clone, Copy, Debug)]
struct At {
    set: sim::Settings,
    /// These values hang the card under the hardest load, sooner or later: they
    /// are beyond its hang point.
    hangs: bool,
    /// What failed with them (`None`: they were just written).
    trouble: Option<(StepKind, Trouble)>,
}

/// Takes a reading away.
type Without = fn(&mut Sample);

/// The simulated card's load in simulated time.
struct Virtual {
    sim: SimLoad,
    out: VecDeque<Next>,
    ran: Option<Ran>,
    seed: u64,
    seen: Seen,
    kind: StepKind,
    told: Told,
    /// Simulated time, ms.
    at_ms: i64,
    /// From this step on (by the steps asked for) the readings `.1` takes away
    /// are gone.
    gone: Option<(usize, Without)>,
    /// From this step on one pin of the power plug carries this much, A.
    hot_pin: Option<(usize, f64)>,
    sent: usize,
    /// What happens once the card is back at stock after other values.
    back_at_stock: Option<(Arc<AppState>, AtStock)>,
    /// The card idles in a game step (the program loads another one).
    idle_game: bool,
    /// The values at the first step, and whether others came since.
    first: Option<(sim::Settings, bool)>,
}

impl Virtual {
    fn new(card: &str, seed: u64) -> (Self, Seen) {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sim = SimLoad::of(card, seed).expect("a simulated card");
        let load = Self {
            sim,
            out: VecDeque::new(),
            ran: None,
            seed,
            seen: Arc::clone(&seen),
            kind: StepKind::WarmUp,
            told: Told::default(),
            at_ms: 0,
            gone: None,
            hot_pin: None,
            sent: 0,
            back_at_stock: None,
            first: None,
            idle_game: false,
        };
        (load, seen)
    }

    /// The values on the card, for the test: `trouble` came with them.
    fn tell(&self, trouble: Option<(StepKind, Trouble)>) {
        let (card, set) = (&self.sim.card, self.sim.settings);
        let kinds = [sim::LoadKind::Compute, sim::LoadKind::FullPower, sim::LoadKind::RayTracing];
        let hangs = kinds.into_iter().any(|k| card.read(&set, sim::Demand::full(k)).shortfall_mhz > card.chip.hang_from_mhz);
        lock(&self.told).push(At { set, hangs, trouble });
    }

    /// Runs step `index` of `kind` for `seconds` in steps of 0.1 s, the card
    /// seeing the busy share over the last second as the demo's does.
    fn run(&mut self, index: usize, kind: StepKind, seconds: u32) -> Ran {
        let shape = if kind == StepKind::Game { StepKind::Frames60 } else { kind };
        // The same frames for every step of a kind, as the worker has them.
        let b = buckets(shape, seconds, self.seed.wrapping_mul(6364136223846793005) >> 16);
        self.sim.begin(kind);
        let mut sums = [0.0f64; 3];
        // The power is the whole step's, the clock and the voltage are those of
        // its loaded parts: the mean with an idle card is no reading of a card.
        let (mut n, mut loaded) = (0.0, 0.0);
        let mut last = self.sim.sample(0);
        for k in 0..b.len() {
            let w = &b[k.saturating_sub(9)..=k];
            let busy = w.iter().map(|x| x.0).sum::<f64>() / w.len() as f64;
            let intensity = w.iter().map(|x| x.1).sum::<f64>() / w.len() as f64;
            self.sim.advance(0.1, busy, intensity, true);
            last = self.sim.sample(0);
            if k >= 30 {
                sums[1] += last.power_w.unwrap_or(0.0);
                n += 1.0;
                if busy >= 0.05 {
                    sums[0] += last.clock_mhz.unwrap_or(0.0);
                    sums[2] += last.voltage_mv.unwrap_or(0.0);
                    loaded += 1.0;
                }
            }
            if self.sim.trouble.is_some_and(|t| t != Trouble::WrongResults) {
                break;
            }
        }
        let mean = if loaded > 0.0 {
            Sample { clock_mhz: Some(sums[0] / loaded), power_w: Some(sums[1] / n), voltage_mv: Some(sums[2] / loaded), ..last }
        } else {
            last
        };
        if let Some(t) = self.sim.trouble {
            self.tell(Some((kind, t)));
        }
        let done = self.sim.failed().unwrap_or_else(|| {
            let mut errors = Errors::default();
            if self.sim.trouble == Some(Trouble::WrongResults) {
                errors.wrong_words = 1;
            }
            let busy_pct = b.iter().map(|x| x.0).sum::<f64>() / b.len().max(1) as f64 * 100.0;
            Event::StepDone {
                index,
                errors,
                dispatches: 100,
                busy_pct,
                stopped: false,
                work_per_s: self.sim.work_per_s(),
                mem_gbps: matches!(kind, StepKind::Memory | StepKind::Heavy).then(|| self.sim.mem_gbps()),
                work: kind.work(),
                frames: 0,
                note: None,
            }
        });
        Ran { done, mean, read: 0 }
    }
}

impl Load for Virtual {
    fn send(&mut self, c: &Command) -> Result<(), String> {
        match c {
            Command::Start { .. } => {
                let p = self.sim.card.preset();
                let vendor = if p.maker == sim::Maker::Amd { CardVendor::Amd } else { CardVendor::Nvidia };
                let card = cards::Card { id: self.sim.id.clone(), name: sim::backend::card_name(p), vendor: Some(vendor), identity: Default::default(), from: cards::From::Service };
                let (device, matched) = demo::device(&card)?;
                // It renders and traces, and has one mix of the full-power load.
                let (scene, rays) = demo::frame_setups();
                let setup = Setup { scene: Some(scene), rays: Some(rays), ..Setup::default() };
                self.out.push_back(Next::Event(Event::Ready { device, matched, setup }));
            }
            Command::Step { index, kind, seconds } => {
                self.kind = *kind;
                self.sent += 1;
                let (stock, moved) = self.first.get_or_insert((self.sim.settings, false));
                *moved |= self.sim.settings != *stock;
                if *moved
                    && self.sim.settings == *stock
                    && let Some((s, what)) = self.back_at_stock.take()
                {
                    match what {
                        AtStock::Stop => {
                            control::stop(&s.gpu_test);
                        }
                        AtStock::Pin => self.hot_pin = Some((0, 13.1)),
                        AtStock::Reset => super::upset(&s, None, &crate::gpu::stock_back::Event::DriverReset("made up".into())),
                    }
                }
                self.ran = Some(self.run(*index, *kind, *seconds));
                self.at_ms += i64::from(*seconds) * 1000;
            }
            _ => {}
        }
        Ok(())
    }

    fn next(&mut self, _wait: Duration) -> Next {
        if let Some(n) = self.out.pop_front() {
            return n;
        }
        if self.ran.as_ref().is_some_and(|r| r.read >= 2) {
            return Next::Event(self.ran.take().unwrap().done);
        }
        Next::Quiet
    }

    /// Nothing here takes real time: the readings follow one another at once.
    fn sample_every(&self) -> Duration {
        Duration::ZERO
    }

    fn end(&mut self, _why: &str) {}

    fn kill(&mut self) {}

    fn pins(&mut self, _s: &AppState, plugs: &crate::gpu_test::pins::Plugs) -> Vec<Option<crate::gpu_sensors::PinAmps>> {
        let mut amps = [6.0; 6];
        if let Some((_, a)) = self.hot_pin.filter(|(from, _)| self.sent >= *from) {
            amps[2] = a;
        }
        vec![Some(amps); plugs.plugs.len()]
    }

    fn reading(&mut self, s: &AppState, _card: &cards::Card) -> Option<Sample> {
        let before = self.sim.settings;
        self.sim.follow(s);
        if self.sim.settings != before {
            self.tell(None);
        }
        let mut r = match self.ran.as_mut() {
            Some(r) if r.read < 2 => {
                r.read += 1;
                if r.read == 1 {
                    lock(&self.seen).push((self.kind, r.mean));
                }
                // A second before the step's end, and at it.
                Sample { at_ms: self.at_ms - i64::from(2 - r.read) * 1000, ..r.mean }
            }
            // Between steps: the temperatures only, so the step's averages are
            // its own.
            _ => Sample { clock_mhz: None, power_w: None, voltage_mv: None, ..self.sim.sample(self.at_ms) },
        };
        if let Some((_, gone)) = self.gone.filter(|(from, _)| self.sent >= *from) {
            gone(&mut r);
        }
        if self.idle_game && self.kind == StepKind::Game {
            r.load_pct = Some(4.0);
        }
        Some(r)
    }
}

/// A search for `goal` on the simulated card `key`; the record and every
/// reading under load.
fn search(key: &str, goal: Goal, seed: u64) -> (TuneRecord, Vec<(StepKind, Sample)>) {
    search_with(key, goal, seed, |_| {})
}

/// The same, with the simulated card changed by `change` first.
fn search_with(key: &str, goal: Goal, seed: u64, change: impl FnOnce(&mut candela_gpu::sim::SimCard)) -> (TuneRecord, Vec<(StepKind, Sample)>) {
    let (s, dir) = app(&format!("{key}-{}-{seed}", goal.id()));
    let (mut load, seen) = Virtual::new(&format!("demo:sim-{key}"), seed);
    change(&mut load.sim.card);
    let rec = search_on(&s, key, goal, Length::Standard, load);
    let _ = std::fs::remove_dir_all(dir);
    let seen = lock(&seen).clone();
    (rec, seen)
}

/// A search with `load` in `s`, whose earlier searches it knows.
fn search_on(s: &Arc<AppState>, key: &str, goal: Goal, length: Length, load: Virtual) -> TuneRecord {
    let card = format!("demo:sim-{key}");
    let length = Some(length.id().to_string());
    let body = StartBody { card: card.clone(), goal: goal.id().into(), game_minutes: None, end_with: None, confirm: None, reset_first: false, length };
    start_tune(s, &body, goal, Some(Box::new(load))).unwrap();
    let t = lock(&s.gpu_test.run).as_mut().unwrap().thread.take().unwrap();
    t.join().unwrap();
    let id = lock(&s.gpu_test.run).as_ref().unwrap().run_id.clone();
    let rec = TuneStore::of(s).all(&s.gpu_tune).into_iter().find(|r| r.id == id).unwrap();
    assert!(!s.gpu.is_held(&card));
    // What the search found, for `--nocapture`.
    let found = rec.result.as_ref().map(|r| search::state_text(&rec.stock, r));
    eprintln!("{key} {}: {:?} {found:?}: {:?}", goal.id(), rec.state, rec.gain.as_ref().map(|g| g.text.clone()).or(rec.reason.clone()));
    // The steps that didn't pass, for the same.
    if let Some(run) = gpu_test::Store::of(s).run(&s.gpu_test, &rec.id) {
        for st in run.steps.iter().filter(|st| st.reason.is_some()) {
            eprintln!("  {key}: {:?} at {:?}: {:?}", st.kind, st.label, st.reason);
        }
    }
    rec
}

/// Whatever a search does, no reading under load is above the highest the
/// card read at stock (the baseline's steps come first).
fn never_above_stock(seen: &[(StepKind, Sample)], what: &str) {
    let stock = seen.iter().take(search::baseline_steps(search::Pace::Real).len()).filter_map(|(_, s)| s.voltage_mv).fold(0.0, f64::max);
    let top = seen.iter().filter_map(|(_, s)| s.voltage_mv).fold(0.0, f64::max);
    assert!(top <= stock + 0.5, "{what}: {top} mV above stock's {stock}");
}

fn value(rec: &TuneRecord, s: Setting) -> f64 {
    rec.result.as_ref().and_then(|r| r.get(&s).copied()).unwrap_or_else(|| panic!("no {s:?} in {rec:?}"))
}

fn gain(rec: &TuneRecord) -> &search::Gain {
    rec.gain.as_ref().unwrap_or_else(|| panic!("no gain: {:?} {:?}", rec.state, rec.reason))
}

/// "Efficient" on the heat-limited RTX 3090 (its slowdown starts at 79 °C, 5.2):
/// the heat budget holds the full load at the same power with and without the
/// undervolt, so it shows as speed there, and as watts in a game.
#[test]
fn efficient_on_the_rtx_3090_saves_a_little() {
    let (rec, seen) = search("rtx3090", Goal::Efficient, 4);
    assert_eq!(rec.state, TuneState::Found, "{:?}", rec.reason);
    never_above_stock(&seen, "efficient");
    let offset = value(&rec, Setting::CoreOffset);
    // Ampere's published headroom: +75 to +210 MHz (12.9), less one 15 MHz step.
    assert!((45.0..=195.0).contains(&offset), "{offset}");
    let g = gain(&rec);
    assert!((1.0..=6.0).contains(&g.speed_pct.unwrap()) && g.power_w.unwrap().abs() < 10.0, "{g:?}");
    assert!((5.0..=60.0).contains(&-g.game_power_w.unwrap()), "{g:?}");
    // Each measurement starts from the same warm card: the two of stock agree,
    // though a cold start came before the second.
    let (a, b) = (rec.baseline.unwrap(), rec.baseline_after.unwrap());
    let (a, b) = (a.work_per_s.unwrap(), b.work_per_s.unwrap());
    assert!((a - b).abs() / a < 0.03, "{a} and {b}");
}

/// "Balanced" on the RTX 3090: as above, or a lower clock for clearly less power.
#[test]
fn balanced_on_the_rtx_3090_saves_clearly() {
    let (rec, seen) = search("rtx3090", Goal::Balanced, 5);
    assert_eq!(rec.state, TuneState::Found, "{:?}", rec.reason);
    never_above_stock(&seen, "balanced");
    let g = gain(&rec);
    assert!(g.speed_pct.unwrap() >= 1.0 || -g.power_w.unwrap() >= 20.0, "{g:?}");
    assert!(-g.game_power_w.unwrap() >= 5.0, "{g:?}");
    assert!(value(&rec, Setting::CoreClockMax) <= 1980.0);
}

/// "Faster" on the RTX 3090: a small core gain at stock voltage, and memory.
#[test]
fn faster_on_the_rtx_3090() {
    let (rec, seen) = search("rtx3090", Goal::Faster, 3);
    assert!(matches!(rec.state, TuneState::Found | TuneState::Unconfirmed), "{:?} {:?}", rec.state, rec.reason);
    never_above_stock(&seen, "faster");
    if rec.state == TuneState::Found {
        let offset = value(&rec, Setting::CoreOffset);
        assert!((0.0..=135.0).contains(&offset), "{offset}");
        let g = gain(&rec);
        assert!(g.speed_pct.unwrap() < 8.0, "{g:?}");
    }
}

/// "Efficient" on the RTX 5070 gains a lot: Blackwell's curve is low at
/// 850–950 mV, so the offset reaches the search's +300 MHz reach and the card
/// runs its clock at far less voltage (6.1: 250 → 175–240 W).
#[test]
fn efficient_on_the_rtx_5070_gains_a_lot() {
    let (rec, seen) = search("rtx5070", Goal::Efficient, 4);
    assert_eq!(rec.state, TuneState::Found, "{:?}", rec.reason);
    never_above_stock(&seen, "efficient");
    assert!(value(&rec, Setting::CoreOffset) >= 255.0);
    let g = gain(&rec);
    assert!(g.speed_pct.unwrap() > -1.0, "{g:?}");
    assert!(-g.power_w.unwrap() >= 12.0 || g.speed_pct.unwrap() >= 2.0, "{g:?}");
}

/// "Efficient" on the RTX 5090 (6.1: −80 to −135 W on owners' cards).
#[test]
fn efficient_on_the_rtx_5090() {
    let (rec, seen) = search("rtx5090", Goal::Efficient, 5);
    assert_eq!(rec.state, TuneState::Found, "{:?}", rec.reason);
    never_above_stock(&seen, "efficient");
    let g = gain(&rec);
    assert!(g.speed_pct.unwrap() > -1.0 && (-g.power_w.unwrap() >= 20.0 || g.speed_pct.unwrap() >= 2.0), "{g:?}");
}

/// "Efficient" on the RX 9070 XT: a voltage offset within what owners found
/// (−35 to −125 mV, 12.11), and the power-limited card runs faster at the same
/// power (6.2).
#[test]
fn efficient_on_the_rx_9070_xt() {
    let (rec, seen) = search("rx9070xt", Goal::Efficient, 6);
    assert_eq!(rec.state, TuneState::Found, "{:?}", rec.reason);
    never_above_stock(&seen, "efficient");
    let v = value(&rec, Setting::Voltage);
    assert!((-170.0..=-30.0).contains(&v), "{v}");
    let g = gain(&rec);
    assert!(g.speed_pct.unwrap() >= 1.0 && g.power_w.unwrap() < 3.0, "{g:?}");
}

/// "Efficient" on the RX 6800 XT: the −100 mV Candela allows on RDNA 2 held
/// (−105 to −125 mV on real cards), less two steps; faster at the same power (D8).
#[test]
fn efficient_on_the_rx_6800_xt() {
    let (rec, seen) = search("rx6800xt", Goal::Efficient, 7);
    assert_eq!(rec.state, TuneState::Found, "{:?}", rec.reason);
    never_above_stock(&seen, "efficient");
    assert_eq!(value(&rec, Setting::Voltage), -80.0);
    let g = gain(&rec);
    assert!(g.speed_pct.unwrap() >= 2.0, "{g:?}");
}

/// A search that ends the way a search may (a result, nothing, or a result the
/// confirmation didn't finish), never above stock voltage.
fn sane(key: &str, goal: Goal, seed: u64) {
    let (rec, seen) = search(key, goal, seed);
    assert!(matches!(rec.state, TuneState::Found | TuneState::Nothing | TuneState::Unconfirmed), "{key} {goal:?}: {:?} {:?}", rec.state, rec.reason);
    never_above_stock(&seen, key);
    if rec.state == TuneState::Found {
        assert!(!gain(&rec).nothing, "{key} {goal:?}");
    }
}

#[test]
fn every_goal_on_the_rtx_3080() {
    for (goal, seed) in [(Goal::Efficient, 11), (Goal::Balanced, 12), (Goal::Faster, 13)] {
        sane("rtx3080", goal, seed);
    }
}

#[test]
fn every_goal_on_the_estimated_rtx_4090() {
    for (goal, seed) in [(Goal::Efficient, 21), (Goal::Balanced, 22), (Goal::Faster, 23)] {
        sane("rtx4090", goal, seed);
    }
}

#[test]
fn every_goal_on_the_rtx_5060_ti() {
    for (goal, seed) in [(Goal::Efficient, 31), (Goal::Balanced, 32), (Goal::Faster, 33)] {
        sane("rtx5060ti", goal, seed);
    }
}

#[test]
fn the_other_goals_on_the_rtx_5070_and_5090() {
    for (key, goal, seed) in [("rtx5070", Goal::Balanced, 41), ("rtx5070", Goal::Faster, 42), ("rtx5090", Goal::Balanced, 51), ("rtx5090", Goal::Faster, 52)] {
        sane(key, goal, seed);
    }
}

#[test]
fn the_other_goals_on_the_amd_cards() {
    for (key, goal, seed) in [
        ("rx9070xt", Goal::Balanced, 61),
        ("rx9070xt", Goal::Faster, 62),
        ("rx6800xt", Goal::Balanced, 71),
        ("rx6800xt", Goal::Faster, 72),
        ("rx7900xtx", Goal::Efficient, 81),
        ("rx7900xtx", Goal::Balanced, 82),
        ("rx7900xtx", Goal::Faster, 83),
    ] {
        sane(key, goal, seed);
    }
}

/// A driver that ignores NVIDIA's clock limit: with the offset on, the card
/// runs above the limit instead of at less voltage. The search notices, puts
/// stock back and offers nothing.
#[test]
fn a_driver_that_ignores_the_clock_limit_ends_the_search() {
    let (rec, seen) = search_with("rtx5070", Goal::Efficient, 91, |card| card.ignores_clock_limit = true);
    assert_eq!(rec.state, TuneState::Failed, "{:?}", rec.reason);
    let why = rec.reason.clone().unwrap();
    assert!(why.starts_with("the card ran above its clock limit: "), "{why}");
    assert!(why.contains("nothing from this search is offered"), "{why}");
    assert!(rec.result.is_none() && !rec.confirmed);
    assert_eq!(rec.tried.len(), 1, "the first value was the last: {:?}", rec.tried);
    // The card did run faster than at stock: that is what was noticed.
    let stock = seen.iter().take(search::baseline_steps(search::Pace::Real).len()).filter_map(|(_, s)| s.clock_mhz).fold(0.0, f64::max);
    let top = seen.iter().filter_map(|(_, s)| s.clock_mhz).fold(0.0, f64::max);
    assert!(top > stock + 15.0, "{top} against {stock} at stock");
}

/// A search ends with the program it was given: opened by Candela, which says what
/// the user does, or the game the user starts, as before.
#[test]
fn a_search_ends_with_a_benchmark_or_the_game() {
    for (end_with, says) in [
        (Some("furmark2"), "FurMark 2 runs: Candela records the card for 1 minutes"),
        (Some("superposition"), "Start the test in Unigine Superposition, or play: Candela records the card for 1 minutes"),
        (None, "Start Quake II RTX now and play: Candela records the card for 1 minutes"),
    ] {
        let (s, dir) = app(&format!("end-{}", end_with.unwrap_or("game")));
        let card = "demo:sim-rtx3090".to_string();
        let end = game::End::new(&s, true, end_with, 1).unwrap();
        assert_eq!(end.begin(&s, true), says);
        let (load, _) = Virtual::new(&card, 1);
        let body = StartBody {
            card,
            goal: "efficient".into(),
            game_minutes: Some(1),
            end_with: end_with.map(Into::into),
            confirm: None,
            reset_first: false,
            length: None,
        };
        start_tune(&s, &body, Goal::Efficient, Some(Box::new(load))).unwrap();
        lock(&s.gpu_test.run).as_mut().unwrap().thread.take().unwrap().join().unwrap();
        let rec = TuneStore::of(&s).all(&s.gpu_tune).into_iter().next().unwrap();
        assert_eq!((rec.state, rec.game_minutes), (TuneState::Found, Some(1)), "{:?}", rec.reason);
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// What happens while stock is measured again after the confirmation.
#[derive(Clone, Copy, Debug, PartialEq)]
enum AtStock {
    Stop,
    Pin,
    Reset,
}

/// A stop, a pin of the power plug or a driver reset while stock is measured
/// again after the confirmation: nothing goes on the card after it and the
/// program isn't started. The Stop keeps the confirmed result; the pin ends the
/// search with its words; the reset takes the values with it, as in the
/// confirmation.
#[test]
fn a_stop_while_stock_is_measured_again_starts_no_program() {
    let (s, dir) = app("stock-again");
    let card = "demo:sim-rtx3090".to_string();
    let first = search_on(&s, "rtx3090", Goal::Efficient, Length::Quick, Virtual::new(&card, 1).0);
    assert_eq!(first.state, TuneState::Found, "{:?}", first.reason);
    // A WireView on the card's cable: its pins are read ([`Virtual::pins`]).
    for pin in 1..=6 {
        let r = candela_core::SensorReading::new(format!("wireview/w1/pin{pin}_current"), "WireView", candela_core::SensorKind::Current, "Pin", 6.0);
        lock(&s.sensors).entries.insert(r.id.clone(), (crate::state::SensorEntry::new(r), 0));
    }
    for what in [AtStock::Stop, AtStock::Pin, AtStock::Reset] {
        let (mut load, _) = Virtual::new(&card, 2);
        load.back_at_stock = Some((Arc::clone(&s), what));
        let body = StartBody {
            card: card.clone(),
            goal: "efficient".into(),
            game_minutes: Some(1),
            end_with: Some("furmark2".into()),
            confirm: Some(first.id.clone()),
            reset_first: false,
            length: Some(Length::Quick.id().into()),
        };
        start_tune(&s, &body, Goal::Efficient, Some(Box::new(load))).unwrap();
        let t = lock(&s.gpu_test.run).as_mut().unwrap().thread.take().unwrap();
        t.join().unwrap();
        let (id, log) = lock(&s.gpu_test.run).as_ref().map(|h| (h.run_id.clone(), Arc::clone(&h.log))).unwrap();
        let rec = TuneStore::of(&s).get(&s.gpu_tune, &id).unwrap();
        let last = lock(&log).view("", "", 0).groups.last().map(|g| g.kind);
        assert_eq!(last, Some(GroupKind::Stock), "{what:?}: the found values went on the card again: {:?} {:?} {:?}", rec.state, rec.reason, rec.notes);
        assert_eq!(rec.game_minutes, None, "{what:?}");
        match what {
            AtStock::Stop => assert_eq!((rec.state, rec.confirmed), (TuneState::Found, true), "{:?}", rec.reason),
            AtStock::Pin => {
                assert_eq!(rec.state, TuneState::Unconfirmed);
                assert_eq!(rec.reason, rec.why.map(|w| w.text));
            }
            AtStock::Reset => {
                assert_eq!((rec.state, rec.result.as_ref()), (TuneState::Failed, None), "{:?}", rec.reason);
                assert!(failed::all(&TuneStore::of(&s), &s.gpu_tune).iter().any(|f| f.record_id == id), "the values are noted as failed");
            }
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// A program that leaves the tuned card idle (the user never starts its test, or
/// it loads another card): its minutes don't count, and the result says so.
#[test]
fn a_game_step_counts_only_while_the_card_is_busy() {
    let (s, dir) = app("end-idle");
    let card = "demo:sim-rtx3090".to_string();
    let (mut load, _) = Virtual::new(&card, 1);
    load.idle_game = true;
    let body = StartBody { card, goal: "efficient".into(), game_minutes: Some(1), end_with: Some("superposition".into()), confirm: None, reset_first: false, length: None };
    start_tune(&s, &body, Goal::Efficient, Some(Box::new(load))).unwrap();
    let t = lock(&s.gpu_test.run).as_mut().unwrap().thread.take().unwrap();
    t.join().unwrap();
    let rec = TuneStore::of(&s).all(&s.gpu_tune).into_iter().next().unwrap();
    assert_eq!((rec.state, rec.game_minutes), (TuneState::Found, None), "{:?}", rec.reason);
    assert!(rec.notes.iter().any(|n| n == "Unigine Superposition kept the card busy for only 0 of 60 s."), "{:?}", rec.notes);
    let _ = std::fs::remove_dir_all(dir);
}

/// One card (`key`, changed by `change`) searched once for each of `runs`, one
/// after the other: the records, and all that was on the card. Each leaves the
/// card at stock.
fn searches(name: &str, key: &str, runs: &[(Goal, Length, u64)], change: impl Fn(&mut Virtual)) -> (Vec<TuneRecord>, Vec<At>) {
    let (s, dir) = app(name);
    let told = Told::default();
    let mut recs = Vec::new();
    for (goal, length, seed) in runs {
        let (mut load, _) = Virtual::new(&format!("demo:sim-{key}"), *seed);
        load.told = Arc::clone(&told);
        change(&mut load);
        // A WireView on the card's cable: its pins are read ([`Virtual::pins`]).
        for pin in 1..=6 {
            let r = candela_core::SensorReading::new(format!("wireview/w1/pin{pin}_current"), "WireView", candela_core::SensorKind::Current, "Pin", 6.0);
            lock(&s.sensors).entries.insert(r.id.clone(), (crate::state::SensorEntry::new(r), 0));
        }
        let rec = search_on(&s, key, *goal, *length, load);
        let listing = s.gpu.list(crate::gpu::context(&s));
        let end = Stock::of(listing.gpus.iter().find(|g| g.id == rec.card_id).unwrap()).unwrap();
        let guard = guard::Guard::new(*goal, rec.stock.clone());
        let now = guard.state_of(listing.gpus.iter().find(|g| g.id == rec.card_id).unwrap());
        assert_eq!((now, end.state()), (rec.stock.state(), rec.stock.state()), "{name}: stock at the end");
        recs.push(rec);
    }
    let _ = std::fs::remove_dir_all(dir);
    let told = lock(&told).clone();
    (recs, told)
}

/// The failures in turn, each held against what was written after it. After one
/// below the card's hang point nothing past that point is written; after a hang
/// nothing within a tenth of its offset, or three fine steps, below it.
fn never_past_the_hang(told: &[At], what: &str) -> Vec<(StepKind, Trouble)> {
    let mut out = Vec::new();
    for (i, f) in told.iter().enumerate() {
        let Some((kind, trouble)) = f.trouble else { continue };
        out.push((kind, trouble));
        let at = f.set.core_offset;
        let below = if trouble == Trouble::WrongResults { at } else { at - (at * 0.1).max(45.0) + 0.5 };
        for w in told[i + 1..].iter().filter(|a| a.trouble.is_none() && a.set.core_offset > 0.0) {
            assert!(f.hangs || !w.hangs, "{what}: {w:?} was written after {f:?}");
            assert!(at == 0.0 || w.set.core_offset < below, "{what}: {w:?} was written after {f:?}");
        }
    }
    out
}

/// A chip that holds `mhz` above the stock curve at every voltage.
fn holds(chip: &mut sim::Chip, mhz: f64) {
    chip.headroom.iter_mut().for_each(|h| h.1 = mhz);
}

fn offset(rec: &TuneRecord) -> f64 {
    value(rec, Setting::CoreOffset)
}

/// 2026-12-25: an RTX 5090 held every value of a walk under a load that neither
/// reached its power limit nor traced rays, and hung at the first ray-traced
/// step of the confirmation. An edge that only a hard step shows ends the walk.
#[test]
fn an_edge_only_a_hard_step_shows_ends_the_walk_and_not_the_confirmation() {
    for (name, kind, set) in [
        ("only-rays", StepKind::RayTrace, (|c| c.rt_cut_mhz = 600.0) as fn(&mut sim::Chip)),
        ("only-power", StepKind::Power, |c| c.full_cut_mhz = 600.0),
    ] {
        for goal in [Goal::Efficient, Goal::Balanced] {
            let (recs, told) = searches(&format!("{name}-{}", goal.id()), "rtx5090", &[(goal, Length::Standard, 5)], |l| {
                holds(&mut l.sim.card.chip, 1000.0);
                set(&mut l.sim.card.chip);
            });
            let rec = &recs[0];
            let failed = never_past_the_hang(&told, name);
            assert!(!failed.is_empty() && failed.iter().all(|f| f.0 == kind), "{name}: {failed:?}");
            assert_eq!(rec.state, TuneState::Found, "{name}: {:?}", rec.reason);
            let edge = rec.tried.iter().filter(|t| !t.held).map(|t| t.value).fold(f64::MAX, f64::min);
            assert!(offset(rec) <= edge - 30.0, "{name}: {} of {edge}", offset(rec));
        }
    }
}

/// A card that hangs right past its edge, with no wrong results before: the
/// search ends there, what it offers is well below, and the next search goes
/// nowhere near.
#[test]
fn a_card_that_hangs_past_its_edge_hangs_once() {
    let hangs = |l: &mut Virtual| {
        holds(&mut l.sim.card.chip, 1000.0);
        l.sim.card.chip.rt_cut_mhz = 600.0;
        l.sim.card.chip.hang_from_mhz = 0.0;
    };
    let runs = [(Goal::Balanced, Length::Standard, 5), (Goal::Balanced, Length::Standard, 6), (Goal::Efficient, Length::Quick, 7)];
    let (recs, told) = searches("hangs", "rtx5090", &runs, hangs);
    let failed = never_past_the_hang(&told, "hangs");
    assert_eq!(failed.len(), 1, "{failed:?}");
    let at = recs[0].tried.iter().find(|t| !t.held).unwrap().value;
    assert_eq!(recs[0].state, TuneState::Unconfirmed, "{:?}", recs[0].reason);
    for rec in &recs {
        assert!(offset(rec) <= at * 0.9 && offset(rec) < at - 45.0, "{} of {at}", offset(rec));
    }
    for rec in &recs[1..] {
        assert_eq!(rec.state, TuneState::Found, "{:?}", rec.reason);
        assert!(rec.tried.iter().filter(|t| t.setting == Setting::CoreOffset).all(|t| !t.held || t.value < at * 0.9), "{:?}", rec.tried);
    }
}

/// No value fails in reach. With its voltage read the walk ends 15 % below
/// stock's or at the driver's end, without it at the +300 MHz of any card; the
/// result is a usual undervolt, and the record says the edge wasn't found.
#[test]
fn a_card_with_no_edge_in_reach_gets_a_usual_undervolt_and_a_note() {
    let strong = |l: &mut Virtual| holds(&mut l.sim.card.chip, 3000.0);
    let blind = |l: &mut Virtual| {
        strong(l);
        l.gone = Some((0, |r| r.voltage_mv = None));
    };
    for (key, change, place, far, most) in [
        ("rtx5070", &strong as &dyn Fn(&mut Virtual), "% below stock's", 300.0..1000.0, 400.0),
        ("rtx5090", &strong, "the end of the driver's range", 1000.0..1001.0, 600.0),
        ("rtx5090", &blind, "as far as this search goes", 300.0..301.0, 150.0),
    ] {
        let (recs, told) = searches(&format!("no-edge-{key}-{most}"), key, &[(Goal::Efficient, Length::Standard, 5)], change);
        let rec = &recs[0];
        assert_eq!(rec.state, TuneState::Found, "{:?}", rec.reason);
        assert!(told.iter().all(|a| a.trouble.is_none()));
        let went = told.iter().map(|a| a.set.core_offset).fold(0.0, f64::max);
        assert!(far.contains(&went), "{key}: {went}");
        assert!(offset(rec) >= 150.0 && offset(rec) <= most, "{key}: {}", offset(rec));
        let note = &rec.notes[0];
        assert!(note.contains(&format!("{place}, with nothing failed: this card's edge wasn't found")), "{note}");
    }
}

/// The edge found, far down the curve: what held for a minute or two just before
/// it is no result either, and the record says so.
#[test]
fn a_far_edge_leaves_the_result_at_a_usual_undervolt() {
    let run = |name: &str, holds_to: f64| {
        let (recs, told) = searches(name, "rtx5070", &[(Goal::Efficient, Length::Standard, 5)], |l| holds(&mut l.sim.card.chip, holds_to));
        let went = told.iter().map(|a| a.set.core_offset).fold(0.0, f64::max);
        (recs.into_iter().next().unwrap(), went)
    };
    let (free, floor) = run("far-edge-none", 3000.0);
    let (rec, went) = run("far-edge", floor - 40.0);
    assert_eq!((free.state, rec.state), (TuneState::Found, TuneState::Found), "{:?}", rec.reason);
    let held = rec.tried.iter().filter(|t| t.held && t.setting == Setting::CoreOffset).map(|t| t.value).fold(0.0, f64::max);
    assert!(rec.tried.iter().any(|t| !t.held) && went > held, "the edge was found: {:?}", rec.tried);
    assert_eq!(offset(&rec), offset(&free), "the same as without an edge, not {held} less the margin");
    assert!(held - offset(&rec) > 45.0, "{held}");
    assert!(rec.notes.iter().any(|n| n.starts_with("The short checks passed up to core clock offset +") && n.ends_with("at most 10 % less voltage than stock.")), "{:?}", rec.notes);
}

/// Readings that vanish midway end the search with stock back, and with what
/// had held before, unconfirmed.
#[test]
fn readings_that_vanish_midway_end_the_search_at_stock() {
    let gone: [(&str, Without); 3] = [("power", |r| r.power_w = None), ("voltage", |r| r.voltage_mv = None), ("clock", |r| r.clock_mhz = None)];
    for (what, take) in gone {
        let from = search::baseline_steps(search::Pace::Real).len() + 3 * search::check_steps(search::Check::Core, search::Pace::Real, Length::Standard).len();
        let (recs, told) = searches(&format!("gone-{what}"), "rtx5090", &[(Goal::Balanced, Length::Standard, 5)], |l| l.gone = Some((from, take)));
        let rec = &recs[0];
        assert_eq!(rec.state, TuneState::Unconfirmed, "{what}: {:?}", rec.reason);
        assert_eq!(rec.reason.as_deref(), Some(&*format!("the card's {what} couldn't be read for 10 s, and a search needs it")));
        assert!(offset(rec) <= 90.0 - 30.0, "{what}: {}", offset(rec));
        assert!(told.iter().all(|a| a.set.core_offset <= 120.0), "{what}: nothing further was written");
    }
}

/// A pin of the power plug over what it takes: stock back first, and the
/// record says what to do.
#[test]
fn a_hot_pin_ends_the_search_at_stock() {
    let from = search::baseline_steps(search::Pace::Real).len() + 8;
    let (recs, _) = searches("pin", "rtx5090", &[(Goal::Efficient, Length::Standard, 5)], |l| l.hot_pin = Some((from, 13.1)));
    let rec = &recs[0];
    let why = rec.why.clone().expect("a reason the page knows");
    assert_eq!(why.code, candela_gputest::journal::Why::PIN_CURRENT);
    assert!(why.text.contains("13.1 A"), "{}", why.text);
    assert!(matches!(rec.state, TuneState::Unconfirmed | TuneState::Failed) && !rec.confirmed, "{:?}", rec.state);
}

/// Whatever the chip, the goal and the length, on cards that hang without a
/// wrong result before.
#[test]
fn no_search_goes_past_a_hang() {
    for seed in 1..=6u64 {
        let runs = [(Goal::Balanced, Length::Quick, seed), (Goal::Efficient, Length::Standard, seed + 100), (Goal::Faster, Length::Quick, seed + 200)];
        for key in ["rtx5090", "rtx4090"] {
            let (_, told) = searches(&format!("any-{key}-{seed}"), key, &runs, |l| {
                let p = l.sim.card.preset();
                l.sim.card.chip = sim::Chip::at(p, seed as f64 / 6.0, seed);
                l.sim.card.chip.hang_from_mhz = 0.0;
            });
            never_past_the_hang(&told, &format!("{key}, chip {seed}"));
        }
    }
}
