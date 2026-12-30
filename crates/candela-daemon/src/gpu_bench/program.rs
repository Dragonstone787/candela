//! A run of an installed benchmark: Candela has Explorer start the program, waits
//! until its test draws, records until its process is gone or the user stops it,
//! and reads the card meanwhile. The programs: `installed.rs`; the frames and
//! which moments count: `record.rs`.

use super::Stage;
use super::installed::{Found, Mode, Program};
use super::readings::round;
use super::record::{BUSY, Fresh, LEAST_S, Recorder};
use super::run::{End, Run};
use crate::gpu_test::cards::{self, Card};
use crate::state::AppState;
use candela_gputest::coverage::Sample;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

/// A look at the program and the card this often.
const EVERY: Duration = Duration::from_millis(500);
/// How long the program may take until its process is there, seconds. (Steam may
/// have to start first.)
const START_S: f64 = 120.0;
/// The same for a program that starts its test itself, without Steam.
const START_ITSELF_S: f64 = 15.0;
/// A program that ended this soon without a frame refused its test, seconds.
const REFUSED_S: f64 = 10.0;
/// Looks in a row with its frames (and a busy card) until it is recorded.
const DRAWS: u32 = 3;
/// A recording ends by itself after this long, seconds.
const LONGEST_S: f64 = 30.0 * 60.0;
/// A test that ends by itself has this long for it, seconds.
const ITSELF_S: f64 = 180.0;
/// Its test keeps the card busy this long without a frame that is seen (its window
/// isn't in front): it is recorded without them, seconds.
const UNSEEN_S: f64 = 8.0;
/// All of its processes gone for this long: it was closed, seconds.
const CLOSED_S: f64 = 2.0;

/// What the PC does for a run; the demo and the tests have their own.
pub trait Desk: Send {
    /// Has it started: its test, or its `smaller`th smaller one.
    fn start(&mut self, smaller: Option<usize>) -> Result<(), String>;
    /// Whether any process of the program runs.
    fn running(&mut self) -> bool;
    /// Whether the one that draws its test does.
    fn drawing(&mut self) -> bool;
    /// Asks it to close.
    fn close(&mut self);
    /// Its frames since the last look.
    fn fresh(&mut self) -> Fresh;
    /// Why its frames can't be counted.
    fn no_frames(&self) -> Option<String>;
    /// The frame rate it wrote down itself in this run.
    fn own_fps(&self) -> Option<f64> {
        None
    }
    fn reading(&mut self, s: &AppState, card: &Card) -> Option<Sample>;
    /// Waits until the next look; the seconds that passed since the last one.
    fn wait(&mut self) -> f64;
}

/// This PC.
pub struct Pc {
    s: Arc<AppState>,
    found: Found,
    /// What is added to its arguments.
    more: String,
    last: Instant,
    since: SystemTime,
}

impl Pc {
    /// `index`: the card's number among Vulkan's devices, where there are several.
    pub fn new(s: &Arc<AppState>, found: Found, index: Option<u32>) -> Self {
        let more = found.device_arg(index);
        s.gpu_bench.frames.begin(found.program);
        crate::osd::measure_frames(s);
        Self { s: Arc::clone(s), found, more, last: Instant::now(), since: SystemTime::now() }
    }
}

impl Desk for Pc {
    fn start(&mut self, smaller: Option<usize>) -> Result<(), String> {
        let args = smaller.and_then(|i| self.found.program.smaller.get(i)).map_or(self.found.args.as_str(), |s| s.0);
        self.found.start(&self.s, &format!("{args}{}", self.more))
    }
    fn running(&mut self) -> bool {
        self.found.runs(&self.s)
    }
    fn drawing(&mut self) -> bool {
        self.s.game_ctx.processes.running().iter().any(|n| self.found.program.draws(n))
    }
    fn close(&mut self) {
        self.found.close(&self.s);
    }
    fn fresh(&mut self) -> Fresh {
        self.s.gpu_bench.frames.take()
    }
    fn no_frames(&self) -> Option<String> {
        crate::osd::frames_problem(&self.s)
    }
    fn own_fps(&self) -> Option<f64> {
        self.found.own_fps(self.since)
    }
    fn reading(&mut self, s: &AppState, card: &Card) -> Option<Sample> {
        cards::read(s, card)
    }
    fn wait(&mut self) -> f64 {
        std::thread::sleep(EVERY.saturating_sub(self.last.elapsed()));
        let passed = self.last.elapsed().as_secs_f64();
        self.last = Instant::now();
        passed
    }
}

impl Drop for Pc {
    fn drop(&mut self) {
        self.s.gpu_bench.frames.end();
    }
}

/// Runs it to its end and keeps the result.
pub fn drive(mut run: Run, p: &'static Program, mut desk: Box<dyn Desk>) {
    let mut rec = Recorder::new(p.mode == Mode::Itself);
    let mut end = tests(&mut run, p, desk.as_mut(), &mut rec);
    // What Candela started, and what still loads the card, is asked to end.
    if end != End::Done && p.mode == Mode::Itself {
        desk.close();
    }
    let mut c = rec.counted();
    if end == End::Done && c.seconds < LEAST_S {
        end = End::Failed(TOO_SHORT.into());
    }
    if end == End::Done && c.fps.is_none() && !p.blind {
        c.fps = desk.own_fps();
        let why = match (c.fps, desk.no_frames()) {
            (Some(_), _) => OWN_FPS.into(),
            (None, None) => NO_FRAMES.into(),
            (None, Some(why)) => format!("without a frame rate: {why}"),
        };
        run.result.why = Some(run.result.why.take().map_or_else(|| why.clone(), |first| format!("{first}; {why}")));
    }
    drop(desk);
    (run.result.fps, run.result.low_1, run.result.seconds) = (c.fps, c.low_1, c.seconds);
    run.gathered(&c.card);
    run.finish(end);
}

pub const TOO_SHORT: &str = "its test was too short to record";
pub const NO_FRAMES: &str = "without a frame rate: Candela saw none of its frames";
pub const OWN_FPS: &str = "the frame rate is the program's own count";

/// Its test, or a smaller one where the screen is too small for it: such a result is
/// of another version.
fn tests(run: &mut Run, p: &'static Program, desk: &mut dyn Desk, rec: &mut Recorder) -> End {
    if let Some(end) = watch(run, p, desk, rec, None) {
        return end;
    }
    for (i, (_, why)) in p.smaller.iter().enumerate() {
        if let Some(end) = watch(run, p, desk, rec, Some(i)) {
            run.result.version = super::PROGRAM_VERSION + i as u32 + 1;
            run.result.why = Some((*why).into());
            return end;
        }
    }
    End::Failed(format!("{} didn't start its test", p.name))
}

/// One start of the program to its end; `None`: it refused its test.
fn watch(run: &mut Run, p: &'static Program, desk: &mut dyn Desk, rec: &mut Recorder, smaller: Option<usize>) -> Option<End> {
    let itself = p.mode == Mode::Itself;
    if (itself || !desk.running())
        && let Err(why) = desk.start(smaller)
    {
        return Some(End::Failed(format!("{} didn't start: {why}", p.name)));
    }
    let mut waited = 0.0;
    while !desk.running() {
        waited += desk.wait();
        if run.stop_asked() {
            return Some(End::Stopped);
        }
        if itself && waited > START_ITSELF_S {
            // It may have come and gone between two looks.
            return None;
        }
        if waited > START_S {
            return Some(End::Failed(format!("{} didn't start", p.name)));
        }
        let r = run.with_pins(desk.reading(&run.s, &run.card));
        if let Err(why) = run.take(r.as_ref()) {
            return Some(End::Failed(why));
        }
    }
    if p.mode == Mode::You {
        run.stage(Stage::Waiting);
    }
    desk.fresh();
    let (mut recording, mut drew, mut elsewhere, mut unseen) = (false, 0u32, 0.0, 0.0);
    let (mut total, mut recorded, mut paused, mut closed) = (0.0, 0.0, 0.0, 0.0);
    loop {
        let dt = desk.wait();
        total += dt;
        if run.stop_asked() {
            // The user ends the recording of what they started themselves.
            return Some(if recording && !itself { End::Done } else { End::Stopped });
        }
        let r = run.with_pins(desk.reading(&run.s, &run.card));
        if let Err(why) = run.take(r.as_ref()) {
            return Some(End::Failed(why));
        }
        if let Some(why) = run.fault() {
            return Some(End::Failed(why));
        }
        let fresh = desk.fresh();
        let load = r.and_then(|r| r.load_pct);
        // Without frames to go by (its test draws none, or they can't be counted),
        // the card's load says that it runs.
        let by_load = p.blind || desk.no_frames().is_some();
        let busy = load.is_some_and(|l| l >= BUSY);
        let there = if by_load { desk.running() } else { desk.drawing() };
        unseen = if there && busy && !fresh.any() { unseen + dt } else { 0.0 };
        let draws = if by_load { busy } else { (fresh.any() && (itself || load.is_none_or(|l| l >= BUSY))) || unseen >= UNSEEN_S };
        if !recording {
            drew = if draws { drew + 1 } else { 0 };
            if drew >= DRAWS {
                recording = true;
                run.stage(Stage::Recording);
                run.log_board(&format!("as {} begins its test", p.name));
            }
            // Its frames come, but another card draws them.
            elsewhere = if fresh.any() && !busy { elsewhere + dt } else { 0.0 };
            if elsewhere > 5.0
                && let Some(other) = other_card(run)
            {
                return Some(End::Failed(format!("{} runs on another graphics card ({other})", p.name)));
            }
        }
        if recording && there {
            let fps = fresh.fps().map(|v| round(v, 1));
            run.show(|v| v.live.fps = fps);
            rec.add(dt, r, fresh);
            recorded += dt;
        }
        closed = if desk.running() { 0.0 } else { closed + dt };
        paused = if there { 0.0 } else { paused + dt };
        if closed >= CLOSED_S || (recording && paused >= f64::from(p.gap_s)) || recorded >= LONGEST_S {
            if recording {
                run.log_board(&format!("after {}", p.name));
                return Some(End::Done);
            }
            return if itself && waited + total < REFUSED_S { None } else { Some(End::Failed(CLOSED.into())) };
        }
        if itself && total > ITSELF_S {
            desk.close();
            return Some(if recording { End::Done } else { End::Failed(format!("{} didn't start its test", p.name)) });
        }
    }
}

pub const CLOSED: &str = "it was closed before its test began";

/// Another card that is busy while this one isn't.
fn other_card(run: &Run) -> Option<String> {
    let all = run.s.gpu.last_read(Duration::from_secs(3))?;
    let load = |g: &candela_gpu::GpuReading| g.live.load_pct.unwrap_or(0.0);
    all.iter().find(|g| g.id == run.card.id).filter(|g| load(g) < 20.0)?;
    all.iter().find(|g| g.id != run.card.id && load(g) >= 80.0).map(|g| g.name.clone())
}
