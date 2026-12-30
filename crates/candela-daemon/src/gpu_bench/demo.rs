//! The demo's benchmark: made-up results from the start, a run of Candela's own that
//! takes a quarter of the real one's time, and programs that "open" and "draw".
//! Its numbers follow the values on the demo card, so an undervolt shows as one.
//! Nothing here touches a card, a program or a file.

use super::installed::{Found, Mode, PROGRAMS, Program};
use super::own::Source;
use super::program::Desk;
use super::readings::round;
use super::record::Fresh;
use super::results::{Kind, Named, On, OnCard, Outcome, PartResult, State};
use crate::gpu_test::cards::{Card, now_ms};
use crate::gpu_test::control::run_id;
use crate::gpu_test::demo::{self, AMD_CARD, AMD_TOP, DemoValues};
use crate::state::AppState;
use candela_gpu::Setting;
use candela_gputest::bench::{self, Event, Part};
use candela_gputest::coverage::Sample;
use std::time::{Duration, Instant};

/// The demo's time runs this much faster in Candela's own benchmark.
const FASTER: f64 = 4.0;
/// Programs of the list the demo doesn't have, to show what that looks like.
const NOT_HERE: [&str; 2] = ["valley", "cinebench"];
/// The clock the reference values below are meant at, MHz.
const CLOCK: f64 = 1905.0;

/// The programs the demo has.
pub fn found() -> Vec<Found> {
    let here = PROGRAMS.iter().filter(|p| !NOT_HERE.contains(&p.id));
    here.map(|p| Found { program: p, folder: Default::default(), path: Default::default(), args: String::new(), version: None }).collect()
}

/// The values on demo card `id`, as its load follows them.
fn values(s: &AppState, id: &str) -> DemoValues {
    let listing = s.gpu.list(crate::gpu::context(s));
    let g = listing.gpus.iter().find(|g| g.id == id);
    let value = |s: Setting| g.and_then(|g| g.control(s)?.range().map(|r| r.current));
    DemoValues {
        core_offset: value(Setting::CoreOffset).unwrap_or(0.0),
        clock_limit: value(Setting::CoreClockMax).filter(|v| !candela_gpu::is_no_limit(*v)),
        mem_offset: value(Setting::MemOffset).unwrap_or(0.0),
        volt_offset: 0.0,
        amd_top: (id == AMD_CARD).then_some(AMD_TOP),
        power_limit_w: (id != AMD_CARD).then_some(350.0),
    }
}

/// A demo card under load: its temperature follows.
struct Warm {
    card: String,
    temp: f64,
    last: Instant,
    n: u32,
    /// Its values, once read.
    values: Option<DemoValues>,
    clock: f64,
}

impl Warm {
    fn new(card: &str) -> Self {
        Self { card: card.into(), temp: 46.0, last: Instant::now(), n: 0, values: None, clock: CLOCK }
    }

    fn read(&mut self, s: &AppState, load: f64, intensity: f64) -> Sample {
        let v = *self.values.get_or_insert_with(|| values(s, &self.card));
        let dt = self.last.elapsed().as_secs_f64();
        self.last = Instant::now();
        self.temp += (38.0 + 38.0 * load * intensity - self.temp) * (dt / 5.0).min(1.0);
        self.n += 1;
        let jitter = f64::from(self.n * 7 % 11) - 5.0;
        let mut r = demo::reading(now_ms(), load, self.temp, 0.0, jitter, intensity, v);
        self.clock = r.clock_mhz.unwrap_or(CLOCK);
        r.pin_a = r.power_w.map(|w| round(w / 12.0 / 6.0 * 1.08, 1));
        r
    }
}

/// Candela's own benchmark, played.
pub struct Played {
    warm: Warm,
    t0: Option<Instant>,
    /// Parts already told, and when the last tick was.
    told: usize,
    tick: Instant,
}

/// What a part reaches on the demo card at [`CLOCK`], and how hard it works it.
fn reached(part: Part) -> (f64, f64) {
    match part {
        Part::Render => (172.4, 1.0),
        Part::Rays => (131.2, 0.95),
        Part::Compute => (19.9, 0.93),
        Part::Memory => (838.0, 1.02),
    }
}

impl Played {
    pub fn new(card: &str) -> Self {
        Self { warm: Warm::new(card), t0: None, told: 0, tick: Instant::now() }
    }

    /// The part that runs now (`None`: the warm-up) and its time so far, in the
    /// demo's own seconds; past the last part, the number of parts.
    fn at(&self) -> (usize, Option<Part>, f64) {
        let t = self.t0.map_or(0.0, |t| t.elapsed().as_secs_f64() * FASTER) - f64::from(bench::WARM_S);
        let each = f64::from(bench::SETTLE_S + bench::PART_S);
        if t < 0.0 { (0, None, t + f64::from(bench::WARM_S)) } else { ((t / each) as usize, Part::ALL.get((t / each) as usize).copied(), t % each) }
    }

    fn value(&self, part: Part) -> f64 {
        // Memory follows its own clock.
        let (v, k) = (reached(part).0, self.warm.clock / CLOCK);
        if part == Part::Memory { v * (1.0 + self.warm.values.map_or(0.0, |v| v.mem_offset) / 9751.0) } else { v * k }
    }
}

impl Source for Played {
    fn next(&mut self, wait: Duration) -> Result<Option<Event>, String> {
        std::thread::sleep(wait.min(Duration::from_millis(50)));
        if self.t0.is_none() {
            self.t0 = Some(Instant::now());
            let (device, matched) = demo::device(&Card {
                id: self.warm.card.clone(),
                name: "Demo".into(),
                vendor: Some(if self.warm.card == AMD_CARD { candela_gputest::logs::Vendor::Amd } else { candela_gputest::logs::Vendor::Nvidia }),
                identity: Default::default(),
                from: crate::gpu_test::cards::From::Service,
            })?;
            return Ok(Some(Event::Ready { device, matched, parts: Part::ALL.to_vec(), no_rays: None }));
        }
        let (n, part, t) = self.at();
        if n > self.told {
            let done = Part::ALL[self.told];
            self.told += 1;
            return Ok(Some(Event::Part { part: done, value: self.value(done), seconds: f64::from(bench::PART_S) }));
        }
        if self.told == Part::ALL.len() {
            return Ok(Some(Event::Done { stopped: false }));
        }
        if self.tick.elapsed() < Duration::from_millis(250) {
            return Ok(None);
        }
        self.tick = Instant::now();
        Ok(Some(Event::Tick { part, t_ms: (t * 1000.0) as u64, value: self.value(part.unwrap_or(Part::Render)) }))
    }

    fn end(&mut self) {}

    fn reading(&mut self, s: &AppState, _: &Card) -> Option<Sample> {
        let hard = self.at().1.map_or(1.0, |p| reached(p).1);
        Some(self.warm.read(s, if self.t0.is_some() { 1.0 } else { 0.1 }, hard))
    }

    fn pace(&self) -> f64 {
        FASTER
    }
}

/// An installed program, played: opened, its test begun after a moment, and closed.
pub struct Opened {
    warm: Warm,
    program: &'static Program,
    t0: Option<Instant>,
    last: Instant,
}

impl Opened {
    pub fn new(card: &str, program: &'static Program) -> Self {
        Self { warm: Warm::new(card), program, t0: None, last: Instant::now() }
    }

    /// Seconds since it was started; its test runs from `.1` to `.2`.
    fn at(&self) -> (f64, f64, f64) {
        let begins = if self.program.mode == Mode::Itself { 2.0 } else { 6.0 };
        (self.t0.map_or(-1.0, |t| t.elapsed().as_secs_f64()), begins, begins + 22.0)
    }

    fn draws(&self) -> bool {
        let (t, from, to) = self.at();
        (from..to).contains(&t)
    }
}

impl Desk for Opened {
    fn start(&mut self, _: Option<usize>) -> Result<(), String> {
        self.t0 = Some(Instant::now());
        Ok(())
    }
    fn running(&mut self) -> bool {
        let (t, _, to) = self.at();
        (1.0..to + 1.0).contains(&t)
    }
    fn drawing(&mut self) -> bool {
        self.draws()
    }
    fn close(&mut self) {}
    fn fresh(&mut self) -> Fresh {
        if !self.draws() {
            return Fresh::default();
        }
        let ms = 1000.0 / (134.0 * self.warm.clock / CLOCK);
        let one = |k: u32| (ms * if k.is_multiple_of(60) { 1.45 } else { 0.97 + f64::from(k % 7) * 0.01 }) as f32;
        Fresh { frames: (0..(500.0 / ms) as u32).map(one).collect(), ..Fresh::default() }
    }
    fn no_frames(&self) -> Option<String> {
        None
    }
    fn reading(&mut self, s: &AppState, _: &Card) -> Option<Sample> {
        let load = if self.draws() { 0.99 } else { 0.1 };
        Some(self.warm.read(s, load, 0.98))
    }
    fn wait(&mut self) -> f64 {
        std::thread::sleep(Duration::from_millis(500).saturating_sub(self.last.elapsed()));
        let passed = self.last.elapsed().as_secs_f64();
        self.last = Instant::now();
        passed
    }
}

/// The results the demo has from the start, one of each kind.
pub fn results() -> Vec<Outcome> {
    let hour = 3_600_000;
    let stock = OnCard { kind: On::Stock, ..OnCard::default() };
    let on = |kind, name: &str, text: &str| OnCard { kind, name: (!name.is_empty()).then(|| name.into()), text: text.into() };
    // Hours ago, the values, the clock, the watts, mV and °C.
    let own = |hours: i64, values: OnCard, clock: f64, watts: f64, volt: f64, temp: f64| {
        let values_of = |p: Part| if p == Part::Memory { reached(p).0 } else { reached(p).0 * clock / CLOCK };
        let score = bench::score(&Part::ALL.map(|p| (p, values_of(p)))).map(f64::round);
        Outcome {
            card: "demo:gpu0".into(),
            card_name: "Demo NVIDIA GPU".into(),
            version: bench::VERSION_RAYS,
            driver: Some("576.88".into()),
            values,
            score,
            parts: Part::ALL
                .iter()
                .map(|&p| PartResult {
                    id: p.id().into(),
                    name: super::own::name(p).into(),
                    value: round(values_of(p), 1),
                    unit: p.unit().into(),
                    power_w: Some(round(watts * reached(p).1, 1)),
                })
                .collect(),
            fps: Some(round(values_of(Part::Render), 1)),
            seconds: 60.0,
            power_w: Some(watts),
            score_per_w: score.map(|s| round(s / watts, 2)),
            clock_mhz: Some(clock),
            volt_mv: Some(volt),
            temp_c: Some(temp),
            vram_c: Some(temp + 14.0),
            pin_a: Some(round(watts / 12.0 / 6.0 * 1.12, 1)),
            limited: watts > 330.0,
            energy_wh: Some(round(watts / 60.0, 2)),
            at: now_ms() - hours * hour,
            ..Outcome::default()
        }
    };
    let furmark = |hours, values, clock: f64, watts: f64, volt, temp, fps: f64, low: f64| Outcome {
        kind: Kind::Program,
        program: Some(Named { id: "furmark2".into(), name: "FurMark 2".into(), version: Some("2.12.0".into()) }),
        version: super::PROGRAM_VERSION,
        score: None,
        score_per_w: None,
        parts: Vec::new(),
        fps: Some(fps),
        low_1: Some(low),
        seconds: 56.0,
        energy_wh: Some(round(watts * 56.0 / 3600.0, 2)),
        ..own(hours, values, clock, watts, volt, temp)
    };
    let mut out = vec![
        own(2, on(On::Tuning, "Efficient", "+90 MHz · 1950 MHz"), 1893.0, 291.4, 906.0, 68.0),
        furmark(3, on(On::Tuning, "Efficient", "+90 MHz · 1950 MHz"), 1770.0, 318.2, 868.0, 70.0, 141.2, 128.6),
        Outcome { name: "Before the undervolt".into(), ..own(26, stock.clone(), 1875.0, 342.7, 1018.0, 76.0) },
        furmark(27, stock.clone(), 1650.0, 349.6, 925.0, 77.0, 136.8, 122.9),
        own(50, on(On::Preset, "Quiet", "1755 MHz"), 1743.0, 262.9, 862.0, 64.0),
        Outcome {
            state: State::Failed,
            why: Some("the card computed a wrong result: rendered picture: 1 word wrong from word 2830417, bits 00000200".into()),
            score: None,
            score_per_w: None,
            parts: Vec::new(),
            fps: None,
            seconds: 0.0,
            energy_wh: None,
            ..own(74, on(On::Manual, "", "+165 MHz"), 2010.0, 344.0, 1012.0, 75.0)
        },
    ];
    out.push(Outcome { state: State::Stopped, score: None, score_per_w: None, seconds: 30.0, energy_wh: Some(2.85), ..own(75, stock, 1878.0, 341.8, 1019.0, 75.0) });
    if let Some(last) = out.last_mut() {
        last.parts.truncate(2);
    }
    for r in &mut out {
        r.id = run_id(r.at);
    }
    out
}
