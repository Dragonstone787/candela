//! The worker process (`candela gpu-test-worker`): opens the card, sizes the
//! load, takes the references, then runs the steps the service sends, one at a
//! time, and reports as it goes (`protocol.rs`).
//!
//! **Sizing** (description 8.2): the number of steps per job is calibrated so a
//! full dispatch takes about [`FULL_MS`]; frames and partial loads use fewer jobs
//! (part of the chip) or several dispatches. The worker keeps measuring how long
//! dispatches take, with and without memory traffic, and sizes the next ones from
//! that. Full load keeps up to three dispatches queued so the card never waits.
//! No dispatch is meant to take more than tens of milliseconds, far below the 2 s
//! watchdogs; one that takes [`HANG_AFTER`] is a hang.
//!
//! **Checking**: every compute dispatch's results are compared whole with the
//! reference of its seed; every memory read-back counts the words that changed.
//! The errors are the step's; the service decides what they mean.
//!
//! **Rendered and traced steps** (`render.rs`): after the compute load, the
//! worker sets up the rendered load and, where the card traces rays, the traced
//! one; sizes a frame to about [`FRAME_MS`] (triangles per scene, rays per
//! pixel); and takes each picture's reference twice at the start (the card at
//! stock), keeping it only when both takes agree bit for bit and the picture
//! isn't nearly blank. A load that can't come up, or whose pictures don't
//! repeat, is left out with a note in the setup, and its steps run the compute
//! load with the same pattern instead (their result says so). In those steps
//! every unit of work is a frame: rendered (or traced) and checked whole against
//! its reference on the card.

use crate::check::{self, Errors};
use crate::engine::{Gpu, GpuError, Size};
use crate::kernel::{self, Push};
use crate::matching::CardIdentity;
use crate::pattern::{self, FramePlan, Phase, StepKind, Work};
use crate::power::{MIXES, MODE_POWER, UNREAD};
use crate::protocol::{Command, EXIT_LOST, EXIT_OK, EXIT_SETUP, EXIT_UNSTABLE, Event, FailKind, FrameSetup, PowerSetup, Setup};
use crate::render::{FrameJob, FramesPlan, RasterPlan, RaysPlan};
use crate::rng::Rng;
use crate::scene;
use std::io::{BufRead, Write};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

/// A full dispatch's aim, ms.
pub const FULL_MS: f64 = 4.0;
/// A dispatch that hasn't finished after this long is a hang.
pub const HANG_AFTER: Duration = Duration::from_secs(3);
/// How often the worker reports while a step runs.
pub const TICK: Duration = Duration::from_millis(250);
/// The trace's resolution.
pub const BUCKET_MS: u64 = 100;
/// The longest a single frame dispatch is aimed at, ms (a heavy frame is several).
const MAX_CHUNK_MS: f64 = 12.0;
/// The longest a full-load dispatch is aimed at, ms (three stay queued, so the
/// card never waits for the next).
const MAX_PUMP_MS: f64 = 24.0;
/// Dispatches queued at most.
const IN_FLIGHT: usize = 3;
/// The memory check's grid: invocations in a fill or verify dispatch at most.
const MEMORY_THREADS: u32 = 16_384 * kernel::GROUP;
/// How often an injected flip goes in (test only).
const INJECT_EVERY: Duration = Duration::from_secs(2);
/// A rendered or traced frame's aim with its check, ms: like a game's frame
/// at a few hundred frames per second, far below the watchdogs.
pub const FRAME_MS: f64 = 3.0;
/// A full-power dispatch's aim, ms: long enough that its end, where the card's
/// parts finish one by one, weighs little; far below the watchdogs, and short
/// enough for the desktop to draw between two.
const POWER_MS: f64 = 8.0;
/// Pictures per frame load, each with its reference.
const VARIANTS: u32 = 2;

/// Why the worker stops.
#[derive(Debug)]
enum Fatal {
    Lost(String),
    Hang(String),
    /// The setup's own work came out different twice: wrong results.
    Unstable(String),
    Other(String),
}

impl From<GpuError> for Fatal {
    fn from(e: GpuError) -> Self {
        match e {
            GpuError::Lost(w) => Fatal::Lost(w),
            GpuError::Timeout => Fatal::Hang("a dispatch didn't finish".into()),
            GpuError::Other(w) => Fatal::Other(w),
        }
    }
}

/// How long dispatches take, ms: a full one and a tiny one.
#[derive(Clone, Copy, Debug)]
struct Timing {
    full: f64,
    tiny: f64,
    /// The last dispatch took ten times what was known, and was left out.
    odd: bool,
}

impl Timing {
    /// Jobs for a dispatch of about `ms`.
    fn jobs_for(&self, ms: f64, capacity: u32) -> u32 {
        let span = (self.full - self.tiny).max(0.01);
        let share = ((ms - self.tiny) / span).clamp(0.0, 1.0);
        ((f64::from(capacity) * share).round() as u32).clamp(kernel::GROUP, capacity)
    }

    /// Learns from a dispatch of `jobs` that took `ms` (from when it could
    /// start): a tiny one for the tiny time, any larger one scaled to full size,
    /// so a time learned too long recovers from the smaller dispatches it
    /// causes. One that took ten times what is known is left out (the PC
    /// hitched); two in a row are the card's time now.
    fn learn(&mut self, jobs: u32, capacity: u32, ms: f64) {
        let share = f64::from(jobs.min(capacity)) / f64::from(capacity.max(1));
        let known = self.tiny + (self.full - self.tiny).max(0.0) * share;
        let odd = ms > 10.0 * known.max(0.01);
        if odd && !self.odd {
            self.odd = true;
            return;
        }
        self.odd = odd;
        if jobs <= capacity / 16 {
            self.tiny = 0.8 * self.tiny + 0.2 * ms;
        } else {
            let full = (self.tiny + (ms - self.tiny) / share).max(self.tiny);
            self.full = 0.8 * self.full + 0.2 * full;
        }
        self.tiny = self.tiny.min(self.full);
    }
}

/// A dispatch's own time: from its submission `took` ago, or from the end of
/// the one before (`before_ended`) when it waited behind that in the queue.
fn own_time(took: Duration, now: Instant, before_ended: Instant) -> Duration {
    now.saturating_duration_since(before_ended).min(took)
}

/// One mix of the full-power load, set up.
struct PowerMix {
    iters: u32,
    /// Seeds and their references.
    refs: Vec<(u32, Vec<u32>)>,
}

/// The load, set up.
pub struct Load {
    gpu: Gpu,
    /// Seeds and their references.
    refs: Vec<(u32, Vec<u32>)>,
    iters: u32,
    plain: Timing,
    gathering: Timing,
    tag: u32,
    /// The memory pattern's pass in the buffer now.
    pass: u32,
    rng: Rng,
    /// What the steps' frames are seeded from: all of a run's steps of a kind
    /// have the same frames, so two measurements of a card (stock and tuned)
    /// compare the card. Random ones are apart by a tenth of their work.
    frames: u64,
    inject: bool,
    last_inject: Instant,
    pub setup: Setup,
    /// Errors found while setting up (a reference that didn't repeat, memory that
    /// didn't hold): the first step's.
    pending: Errors,
    /// The full-power load's mixes, and the one that runs.
    power: Vec<PowerMix>,
    mix: usize,
    /// A rendered and a traced frame's time, ms, as last measured.
    scene_ms: f64,
    rays_ms: f64,
}

fn bounded_frame_wait(gpu: &mut Gpu, i: usize) -> Result<(FrameJob, Duration), Fatal> {
    let start = Instant::now();
    loop {
        match gpu.frame_wait(i, Duration::from_millis(100)) {
            Ok(done) => return Ok(done),
            Err(GpuError::Timeout) if start.elapsed() < HANG_AFTER => continue,
            Err(GpuError::Timeout) => {
                return Err(Fatal::Hang(format!("a frame didn't finish within {} s", HANG_AFTER.as_secs())));
            }
            Err(e) => return Err(e.into()),
        }
    }
}

/// The frame loads' sizes: small (the software renderer in the tests) or a
/// real card's (a full-HD picture; the traced one smaller, as games trace at
/// a lower resolution). The starting detail is calibrated afterwards.
fn frame_plans(small: bool) -> (RasterPlan, RaysPlan, (u32, u32), (u32, u32)) {
    if small {
        (
            RasterPlan { width: 96, height: 64, tris: 256, max_tris: 2048, variants: VARIANTS },
            RaysPlan { width: 64, height: 48, bounces: 2, mesh_tris: 64, instances: 9, variants: VARIANTS },
            (32, 2048),
            (1, 8),
        )
    } else {
        (
            RasterPlan { width: 1920, height: 1080, tris: 8192, max_tris: 200_000, variants: VARIANTS },
            RaysPlan { width: 1280, height: 720, bounces: 4, mesh_tris: 4096, instances: 64, variants: VARIANTS },
            (512, 200_000),
            (1, 32),
        )
    }
}

/// The detail that makes a frame of `detail` that took `ms` take about `aim`.
fn scaled_detail(detail: u32, ms: f64, aim: f64, range: (u32, u32)) -> u32 {
    let want = (f64::from(detail.max(1)) * aim / ms.max(0.05)).round();
    (want.clamp(0.0, f64::from(u32::MAX)) as u32).clamp(range.0, range.1)
}

fn bounded_wait(gpu: &mut Gpu, i: usize) -> Result<(Push, Duration), Fatal> {
    let start = Instant::now();
    loop {
        match gpu.wait(i, Duration::from_millis(100)) {
            Ok(done) => return Ok(done),
            Err(GpuError::Timeout) if start.elapsed() < HANG_AFTER => continue,
            Err(GpuError::Timeout) => {
                return Err(Fatal::Hang(format!("a dispatch didn't finish within {} s", HANG_AFTER.as_secs())));
            }
            Err(e) => return Err(e.into()),
        }
    }
}

impl Load {
    /// Opens the card and sets up the load: calibration, memory pattern,
    /// references.
    fn open(card: &CardIdentity, cpu: bool, small: bool, seed: u64, inject: bool) -> Result<Load, (FailKind, String)> {
        let size = if small {
            Size { capacity: 256, max_memory: 16 << 20, slots: IN_FLIGHT }
        } else {
            Size { capacity: 65_536, max_memory: 1 << 30, slots: IN_FLIGHT }
        };
        let gpu = Gpu::open(card, cpu, size).map_err(|(refused, e)| (if refused { FailKind::Refused } else { FailKind::Setup }, e))?;
        let mut load = Load {
            gpu,
            refs: Vec::new(),
            iters: if small { 64 } else { 256 },
            plain: Timing { full: FULL_MS, tiny: FULL_MS / 3.0, odd: false },
            gathering: Timing { full: FULL_MS, tiny: FULL_MS / 3.0, odd: false },
            tag: 1,
            pass: 0,
            rng: Rng::new(seed),
            frames: seed,
            inject,
            last_inject: Instant::now(),
            setup: Setup::default(),
            pending: Errors::default(),
            power: Vec::new(),
            mix: UNREAD,
            scene_ms: FRAME_MS,
            rays_ms: FRAME_MS,
        };
        match load.prepare(small) {
            Ok(()) => Ok(load),
            Err(Fatal::Lost(w)) => Err((FailKind::DeviceLost, w)),
            Err(Fatal::Hang(w)) => Err((FailKind::Hang, w)),
            Err(Fatal::Unstable(w)) => Err((FailKind::WrongResults, w)),
            // After a loss every call is refused: if the device is lost, that
            // is what happened.
            Err(Fatal::Other(w)) => Err((if load.gpu.is_lost() { FailKind::DeviceLost } else { FailKind::Setup }, w)),
        }
    }

    fn capacity(&self) -> u32 {
        self.gpu.capacity
    }

    /// Runs one dispatch to its end; the slot it used and how long it took.
    fn once(&mut self, push: Push) -> Result<(usize, Duration), Fatal> {
        let i = self.gpu.free_slot().ok_or_else(|| Fatal::Other("no free slot".into()))?;
        if push.mode == kernel::MODE_VERIFY {
            check::clear_counters(self.gpu.words_mut(i));
        }
        self.gpu.submit(i, push)?;
        Ok((i, bounded_wait(&mut self.gpu, i)?.1))
    }

    fn next_tag(&mut self) -> u32 {
        self.tag = self.tag.wrapping_add(1).max(1);
        self.tag
    }

    fn compute(&mut self, seed: u32, jobs: u32, gather: bool) -> Push {
        let tag = self.next_tag();
        Push {
            mode: kernel::MODE_COMPUTE,
            jobs: jobs.clamp(1, self.capacity()),
            capacity: self.capacity(),
            iters: self.iters,
            seed,
            tag,
            gather: u32::from(gather),
            pass: self.pass,
            mask: self.gpu.mem_words - 1,
            flip: 0,
            threads: 0,
            words: self.gpu.mem_words,
        }
    }

    fn memory(&self, mode: u32, pass: u32) -> Push {
        Push {
            mode,
            pass,
            mask: self.gpu.mem_words - 1,
            threads: MEMORY_THREADS.min(self.gpu.mem_words),
            words: self.gpu.mem_words,
            ..Push::default()
        }
    }

    fn prepare(&mut self, small: bool) -> Result<(), Fatal> {
        let cap = self.capacity();
        // The memory pattern first: the compute jobs read it.
        self.once(self.memory(kernel::MODE_FILL, 0))?;
        let (i, _) = self.once(self.memory(kernel::MODE_VERIFY, 0))?;
        let e = check::memory_counters(self.gpu.words(i));
        self.pending.add(&e);
        // Calibration: steps per job so a full dispatch takes about FULL_MS
        // (the first dispatch also warms the pipeline up).
        let max_iters = if small { 4096 } else { 1 << 20 };
        for _ in 0..4 {
            let p = self.compute(1, cap, false);
            let ms = self.once(p)?.1.as_secs_f64() * 1000.0;
            let scaled = (f64::from(self.iters) * FULL_MS / ms.max(0.05)).round();
            self.iters = (scaled as u32).clamp(32, max_iters);
        }
        // Both timings, measured.
        for gather in [false, true] {
            let mut t = Timing { full: 0.0, tiny: 0.0, odd: false };
            for _ in 0..3 {
                let p = self.compute(1, cap, gather);
                t.full += self.once(p)?.1.as_secs_f64() * 1000.0 / 3.0;
                let p = self.compute(1, kernel::GROUP, gather);
                t.tiny += self.once(p)?.1.as_secs_f64() * 1000.0 / 3.0;
            }
            t.tiny = t.tiny.min(t.full);
            if gather { self.gathering = t } else { self.plain = t }
        }
        // References: each seed's full grid twice, and the CPU's samples.
        let seeds = if small { 2 } else { 4 };
        for _ in 0..seeds {
            let seed = self.rng.next_u32();
            let a = self.compute(seed, cap, false);
            let (i, _) = self.once(a)?;
            let first = self.gpu.words(i).to_vec();
            let b = self.compute(seed, cap, true);
            let (i, _) = self.once(b)?;
            let second = self.gpu.words(i).to_vec();
            let cpu: Vec<(u32, u32)> = check::sample_jobs(cap, 4, &mut self.rng)
                .into_iter()
                .map(|j| (j, kernel::int_chain(j, seed, self.iters)))
                .collect();
            match check::take_reference(&first, a.tag, &second, b.tag, cap, &cpu) {
                Ok(r) => self.refs.push((seed, r)),
                Err(e) => self.pending.add(&e),
            }
        }
        if self.refs.is_empty() {
            return Err(Fatal::Unstable("no reference repeated: the card gives different results for the same work".into()));
        }
        self.setup = Setup {
            capacity: cap,
            iters: self.iters,
            full_ms: (self.plain.full * 100.0).round() / 100.0,
            gather_ms: (self.gathering.full * 100.0).round() / 100.0,
            memory_mib: self.gpu.memory_bytes() >> 20,
            seeds: self.refs.len(),
            in_flight: IN_FLIGHT,
            ..Setup::default()
        };
        self.prepare_power(small)?;
        self.prepare_frames(small)
    }

    /// The full-power load: every mix built, sized and its references taken.
    /// Only a lost device, a hang or results that don't repeat end the setup;
    /// anything else leaves the load out with a note.
    fn prepare_power(&mut self, small: bool) -> Result<(), Fatal> {
        match self.gpu.open_power() {
            Ok(()) => {}
            Err(GpuError::Other(w)) => {
                self.setup.power_note = Some(format!("the full-power load couldn't be set up: {w}"));
                return Ok(());
            }
            Err(e) => return Err(e.into()),
        }
        let cap = self.capacity();
        for mix in 0..MIXES.len() {
            let mut iters = if small { 4 } else { 64 };
            let mut ms = 0.0;
            for _ in 0..4 {
                let p = Push { iters, ..self.power_push(mix, 1, cap) };
                ms = self.once(p)?.1.as_secs_f64() * 1000.0;
                if small {
                    break;
                }
                iters = ((f64::from(iters) * POWER_MS / ms.max(0.05)).round() as u32).clamp(8, 1 << 18);
            }
            let mut refs = Vec::new();
            for _ in 0..2 {
                let seed = self.rng.next_u32();
                let cpu: Vec<(u32, u32)> = check::sample_jobs(cap, 4, &mut self.rng)
                    .into_iter()
                    .map(|j| (j, kernel::int_chain(j, seed, iters)))
                    .collect();
                let mut take = || -> Result<(u32, Vec<u32>), Fatal> {
                    let p = Push { iters, ..self.power_push(mix, seed, cap) };
                    let (i, took) = self.once(p)?;
                    ms = took.as_secs_f64() * 1000.0;
                    Ok((p.tag, self.gpu.words(i).to_vec()))
                };
                let (a, b) = (take()?, take()?);
                match check::take_reference(&a.1, a.0, &b.1, b.0, cap, &cpu) {
                    Ok(r) => refs.push((seed, r)),
                    Err(e) => self.pending.add(&e),
                }
            }
            if refs.is_empty() {
                return Err(Fatal::Unstable("no full-power reference repeated: the card gives different results for the same work".into()));
            }
            self.power.push(PowerMix { iters, refs });
            self.setup.power.push(PowerSetup { iters, ms: (ms * 100.0).round() / 100.0 });
        }
        Ok(())
    }

    /// A dispatch of `jobs` full-power jobs of mix `mix`; its rounds are the mix's once
    /// it is set up.
    fn power_push(&mut self, mix: usize, seed: u32, jobs: u32) -> Push {
        let iters = self.power.get(mix).map_or(0, |m| m.iters);
        Push { mode: MODE_POWER + mix as u32, iters, ..self.compute(seed, jobs, true) }
    }

    /// The next full-power dispatch, with an injected flip when one is due (test only).
    fn power_job(&mut self) -> Push {
        let seeds = self.power[self.mix].refs.len() as u64;
        let seed = self.power[self.mix].refs[self.rng.below(seeds) as usize].0;
        let mut p = self.power_push(self.mix, seed, self.capacity());
        if self.inject && self.last_inject.elapsed() >= INJECT_EVERY {
            self.last_inject = Instant::now();
            p.flip = p.jobs / 2 + 1;
        }
        p
    }

    /// The rendered and traced loads: set up, sized, their references taken.
    /// Only a lost device or a hang ends the setup; anything else leaves the
    /// load out with a note.
    fn prepare_frames(&mut self, small: bool) -> Result<(), Fatal> {
        let (raster, rays, raster_range, rays_range) = frame_plans(small);
        let plan = FramesPlan { slots: IN_FLIGHT, seed: self.rng.next_u64(), raster: Some(raster), rays: Some(rays) };
        let report = match self.gpu.open_frames(plan) {
            Ok(r) => r,
            Err(GpuError::Other(w)) => {
                let note = format!("the frame loads couldn't be set up: {w}");
                self.setup.scene_note = Some(note.clone());
                self.setup.rays_note = Some(note);
                return Ok(());
            }
            Err(e) => return Err(e.into()),
        };
        self.setup.scene_note = report.raster;
        self.setup.rays_note = report.rays;
        for (work, range) in [(Work::Scene, raster_range), (Work::Rays, rays_range)] {
            if !self.gpu.frames_ready(work) {
                continue;
            }
            match self.frame_setup(work, range)? {
                Ok(s) => {
                    if work == Work::Scene {
                        self.setup.scene = Some(s);
                    } else {
                        self.setup.rays = Some(s);
                    }
                }
                Err(why) => {
                    self.gpu.frames_drop(work);
                    let note = format!("{why}; its steps run the compute load instead");
                    if work == Work::Scene {
                        self.setup.scene_note = Some(note);
                    } else {
                        self.setup.rays_note = Some(note);
                    }
                }
            }
        }
        Ok(())
    }

    /// One frame of `work` (its check's result ignored: there may be no
    /// reference yet), and how long it took, ms.
    fn frame_time(&mut self, work: Work) -> Result<f64, Fatal> {
        let tag = self.next_tag();
        let i = self.gpu.frame_free_slot().ok_or_else(|| Fatal::Other("no free frame slot".into()))?;
        self.gpu.frame_submit(i, FrameJob { work, variant: 0, tag, flip: 0 })?;
        Ok(bounded_frame_wait(&mut self.gpu, i)?.1.as_secs_f64() * 1000.0)
    }

    /// Sizes `work`'s frame and takes its references: what it came to, or why
    /// it can't be used.
    fn frame_setup(&mut self, work: Work, range: (u32, u32)) -> Result<Result<FrameSetup, String>, Fatal> {
        let name = match work {
            Work::Rays => "the traced pictures",
            _ => "the rendered pictures",
        };
        // Calibration (the first frame also warms the pipelines up).
        for _ in 0..4 {
            let ms = self.frame_time(work)?;
            let detail = self.gpu.frame_detail(work);
            let want = scaled_detail(detail, ms, FRAME_MS, range);
            if want == detail {
                continue;
            }
            match work {
                Work::Scene => {
                    if let Err(e) = self.gpu.scene_triangles(want) {
                        if let GpuError::Other(w) = e {
                            return Ok(Err(format!("{name} couldn't be sized: {w}")));
                        }
                        return Err(e.into());
                    }
                }
                _ => self.gpu.ray_bounces(want),
            }
        }
        let mut ms = 0.0;
        for _ in 0..3 {
            ms += self.frame_time(work)? / 3.0;
        }
        // References: each picture twice, untagged, bit for bit the same.
        let words = self.gpu.frame_words(work) as usize;
        let (w, h) = self.gpu.frame_size(work);
        let tagged = match work {
            Work::Scene => (w * h) as usize..words,
            _ => 0..words,
        };
        for variant in 0..VARIANTS {
            let mut takes = Vec::new();
            for _ in 0..2 {
                let tag = self.next_tag();
                let mut words = self.gpu.frame_take(FrameJob { work, variant, tag, flip: 0 })?;
                scene::untag(&mut words, kernel::tag_word(tag), tagged.clone());
                takes.push(words);
            }
            let diff = scene::compare_takes(&takes[0], &takes[1], name);
            if diff.count() > 0 {
                let first = diff.first.unwrap_or_default();
                return Ok(Err(format!("{name} didn't come out the same twice at stock ({} words differ; {first})", diff.reference)));
            }
            if let Err(why) = scene::plausible(&takes[0][tagged.clone()]) {
                return Ok(Err(format!("{name} check nothing ({why})")));
            }
            if let Err(e) = self.gpu.frame_set_reference(work, variant, &takes[0]) {
                if let GpuError::Other(w) = e {
                    return Ok(Err(format!("{name}' references couldn't be stored: {w}")));
                }
                return Err(e.into());
            }
        }
        match work {
            Work::Rays => self.rays_ms = ms,
            _ => self.scene_ms = ms,
        }
        Ok(Ok(FrameSetup { width: w, height: h, detail: self.gpu.frame_detail(work), frame_ms: (ms * 100.0).round() / 100.0, references: VARIANTS as usize }))
    }

    fn frame_ms(&mut self, work: Work) -> &mut f64 {
        match work {
            Work::Rays => &mut self.rays_ms,
            _ => &mut self.scene_ms,
        }
    }

    /// A frame of `work`: one of its pictures, a fresh tag; with an injected
    /// flip (one bit of the middle pixel's word) when one is due (test only).
    fn frame_job(&mut self, work: Work) -> FrameJob {
        let variant = self.rng.below(u64::from(VARIANTS)) as u32;
        let tag = self.next_tag();
        let mut flip = 0;
        if self.inject && self.last_inject.elapsed() >= INJECT_EVERY {
            self.last_inject = Instant::now();
            let (w, h) = self.gpu.frame_size(work);
            flip = (h / 2) * w + w / 2 + 1;
        }
        FrameJob { work, variant, tag, flip }
    }

    fn reference(&self, seed: u32) -> Option<&[u32]> {
        self.refs.iter().find(|r| r.0 == seed).map(|r| r.1.as_slice())
    }

    /// A compute dispatch of `jobs` with one of the seeds; with an injected
    /// flip when one is due (test only).
    fn job(&mut self, jobs: u32, gather: bool) -> Push {
        let seed = self.refs[self.rng.below(self.refs.len() as u64) as usize].0;
        let mut p = self.compute(seed, jobs, gather);
        if self.inject && self.last_inject.elapsed() >= INJECT_EVERY {
            self.last_inject = Instant::now();
            p.flip = p.jobs / 2 + 1;
        }
        p
    }

    /// Checks a finished dispatch in slot `i`.
    fn check_slot(&self, i: usize, p: &Push) -> Errors {
        let words = self.gpu.words(i);
        match p.mode {
            kernel::MODE_COMPUTE => match self.reference(p.seed) {
                Some(r) => check::check(words, p.jobs, p.capacity, p.tag, r),
                None => Errors::default(),
            },
            kernel::MODE_VERIFY => check::memory_counters(words),
            m if m >= MODE_POWER => {
                let mix = self.power.get((m - MODE_POWER) as usize);
                match mix.and_then(|m| m.refs.iter().find(|r| r.0 == p.seed)) {
                    Some(r) => check::check(words, p.jobs, p.capacity, p.tag, &r.1),
                    None => Errors::default(),
                }
            }
            _ => Errors::default(),
        }
    }

    fn timing(&mut self, gather: bool) -> &mut Timing {
        if gather { &mut self.gathering } else { &mut self.plain }
    }
}

/// What ended a step early.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Halt {
    Stop,
    Quit,
}

/// One step as it runs.
struct StepRun<'a, W: Write> {
    load: &'a mut Load,
    cmds: &'a Receiver<Command>,
    out: &'a mut W,
    index: usize,
    start: Instant,
    end: Instant,
    errors: Errors,
    dispatches: u64,
    /// What this step's units of work are: compute dispatches or frames.
    load_work: Work,
    /// Rendered or traced frames done.
    frames: u64,
    /// Compute job steps done (jobs × steps per job).
    work: f64,
    /// Memory check bytes moved and the time their dispatches took, ms.
    mem_bytes: f64,
    mem_ms: f64,
    busy: Vec<f64>,
    sent: usize,
    last_done: Instant,
    last_tick: Instant,
    phase: &'static str,
    halt: Option<Halt>,
}

impl<W: Write> StepRun<'_, W> {
    fn over(&self) -> bool {
        self.halt.is_some() || Instant::now() >= self.end
    }

    /// Commands that came in, and a report when one is due.
    fn poll(&mut self) {
        loop {
            match self.cmds.try_recv() {
                Ok(Command::Stop) => self.halt = Some(Halt::Stop),
                Ok(Command::Quit) | Err(TryRecvError::Disconnected) => {
                    self.halt = Some(Halt::Quit);
                    break;
                }
                Ok(_) => {}
                Err(TryRecvError::Empty) => break,
            }
        }
        if self.last_tick.elapsed() >= TICK {
            self.tick();
        }
    }

    fn tick(&mut self) {
        self.last_tick = Instant::now();
        let now_bucket = (self.start.elapsed().as_millis() as u64 / BUCKET_MS) as usize;
        let upto = now_bucket.min(self.busy.len());
        let trace: Vec<u8> = (self.sent..upto)
            .map(|b| (self.busy.get(b).copied().unwrap_or(0.0) / BUCKET_MS as f64 * 100.0).round().clamp(0.0, 100.0) as u8)
            .collect();
        self.sent = self.sent.max(upto);
        let ev = Event::Tick {
            index: self.index,
            t_ms: self.start.elapsed().as_millis() as u64,
            phase: self.phase.into(),
            dispatches: self.dispatches,
            errors: self.errors.clone(),
            trace,
        };
        let _ = writeln!(self.out, "{}", ev.line());
        let _ = self.out.flush();
    }

    /// Counts a finished dispatch: its errors, and its busy time in the trace.
    fn done(&mut self, i: usize, p: Push, took: Duration) {
        let e = self.load.check_slot(i, &p);
        self.errors.add(&e);
        self.dispatches += 1;
        let ms = took.as_secs_f64() * 1000.0;
        let now = Instant::now();
        if p.mode == kernel::MODE_COMPUTE {
            let cap = self.load.capacity();
            // Its own time: from the end of the one before when it waited
            // behind it in the queue.
            let own = own_time(took, now, self.last_done).as_secs_f64() * 1000.0;
            self.load.timing(p.gather != 0).learn(p.jobs, cap, own);
            self.work += f64::from(p.jobs) * f64::from(p.iters);
        } else if p.mode >= MODE_POWER {
            // Multiply-adds, of both copies.
            let per_round = MIXES[(p.mode - MODE_POWER) as usize].fmas();
            self.work += 2.0 * f64::from(p.jobs) * f64::from(p.iters) * f64::from(per_round);
        } else {
            // A fill writes every word, a verify reads every word.
            self.mem_bytes += f64::from(p.words) * 4.0;
            self.mem_ms += ms;
        }
        // Busy from when it could start (the one before ended) to now.
        let from = (now - took).max(self.last_done).max(self.start);
        self.add_busy(from, now);
        self.last_done = now;
    }

    fn add_busy(&mut self, from: Instant, to: Instant) {
        let mut a = from.duration_since(self.start).as_secs_f64() * 1000.0;
        let b = to.duration_since(self.start).as_secs_f64() * 1000.0;
        while a < b {
            let bucket = (a / BUCKET_MS as f64) as usize;
            let edge = ((bucket + 1) as u64 * BUCKET_MS) as f64;
            let piece = b.min(edge) - a;
            if self.busy.len() <= bucket {
                self.busy.resize(bucket + 1, 0.0);
            }
            self.busy[bucket] += piece;
            a += piece;
        }
    }

    /// Counts a finished frame: its check's errors, and its busy time.
    fn frame_done(&mut self, i: usize, job: FrameJob, took: Duration) {
        let e = self.load.gpu.frame_errors(i, &job);
        self.errors.add(&e);
        self.dispatches += 1;
        self.frames += 1;
        let now = Instant::now();
        let from = (now - took).max(self.last_done).max(self.start);
        self.add_busy(from, now);
        self.last_done = now;
    }

    /// One frame, to its end; how long it took, ms.
    fn frame_one(&mut self) -> Result<f64, Fatal> {
        let i = self.load.gpu.frame_free_slot().ok_or_else(|| Fatal::Other("no free frame slot".into()))?;
        let job = self.load.frame_job(self.load_work);
        self.load.gpu.frame_submit(i, job)?;
        let (job, took) = bounded_frame_wait(&mut self.load.gpu, i)?;
        self.frame_done(i, job, took);
        let ms = took.as_secs_f64() * 1000.0;
        let avg = self.load.frame_ms(self.load_work);
        *avg = 0.8 * *avg + 0.2 * ms;
        Ok(ms)
    }

    /// Frames back to back until `until`, up to three queued.
    fn pump_frames(&mut self, until: Instant) -> Result<(), Fatal> {
        loop {
            while Instant::now() < until && self.halt.is_none() {
                let Some(i) = self.load.gpu.frame_free_slot() else { break };
                let job = self.load.frame_job(self.load_work);
                self.load.gpu.frame_submit(i, job)?;
            }
            let Some(i) = self.load.gpu.frame_oldest() else { break };
            let (job, took) = bounded_frame_wait(&mut self.load.gpu, i)?;
            self.frame_done(i, job, took);
            self.poll();
        }
        Ok(())
    }

    /// Frames, one after the other, for about `ms` (at least one).
    fn frames_for(&mut self, ms: f64) -> Result<(), Fatal> {
        let mut left = ms;
        loop {
            left -= self.frame_one()?;
            let per = *self.load.frame_ms(self.load_work);
            if left < per / 2.0 || self.halt.is_some() {
                return Ok(());
            }
        }
    }

    /// Submits `p` in a free slot and waits for it.
    fn run_one(&mut self, p: Push) -> Result<(), Fatal> {
        let i = self.load.gpu.free_slot().ok_or_else(|| Fatal::Other("no free slot".into()))?;
        if p.mode == kernel::MODE_VERIFY {
            check::clear_counters(self.load.gpu.words_mut(i));
        }
        self.load.gpu.submit(i, p)?;
        let (p, took) = bounded_wait(&mut self.load.gpu, i)?;
        self.done(i, p, took);
        Ok(())
    }

    /// Waits until `t`, still reading commands; sleeps most of the way and
    /// spins the last bit, so frames start on time (a 1 ms sleep on Windows
    /// rounds up to the timer's 10–15 ms, description 8.2).
    fn wait_until(&mut self, t: Instant) {
        loop {
            self.poll();
            let now = Instant::now();
            if now >= t || self.halt.is_some() {
                return;
            }
            let left = t - now;
            if left > Duration::from_millis(3) {
                std::thread::sleep((left - Duration::from_millis(2)).min(Duration::from_millis(50)));
            } else {
                std::thread::yield_now();
            }
        }
    }

    fn idle(&mut self, until: Instant) {
        self.phase = "idle";
        self.wait_until(until.min(self.end));
    }

    /// Back-to-back dispatches of `fraction` of the grid, up to three queued.
    /// None is aimed past [`MAX_PUMP_MS`]: reading memory makes a full grid many
    /// times slower (on an RTX 3090 about 56 ms instead of 4), and on a slow card
    /// that would grow towards the watchdogs.
    /// A rendered or traced step pumps whole frames (a frame can't use part of
    /// the chip).
    fn pump(&mut self, until: Instant, fraction: f32, gather: bool) -> Result<(), Fatal> {
        let until = until.min(self.end);
        if self.load_work != Work::Compute {
            return self.pump_frames(until);
        }
        let cap = self.load.capacity();
        let longest = self.load.timing(gather).jobs_for(MAX_PUMP_MS, cap);
        let jobs = ((cap as f32 * fraction).round() as u32).clamp(kernel::GROUP, longest.max(kernel::GROUP));
        loop {
            while Instant::now() < until && self.halt.is_none() {
                let Some(i) = self.load.gpu.free_slot() else { break };
                let p = self.load.job(jobs, gather);
                self.load.gpu.submit(i, p)?;
            }
            let Some(i) = self.load.gpu.oldest() else { break };
            let (p, took) = bounded_wait(&mut self.load.gpu, i)?;
            self.done(i, p, took);
            self.poll();
        }
        Ok(())
    }

    /// The full-power load back to back, up to three dispatches queued; where it
    /// couldn't be set up, the heavy load.
    fn full_power(&mut self, until: Instant) -> Result<(), Fatal> {
        self.phase = "full power";
        if self.load.power.is_empty() {
            return self.pump(until, 1.0, true);
        }
        let until = until.min(self.end);
        loop {
            while Instant::now() < until && self.halt.is_none() {
                let Some(i) = self.load.gpu.free_slot() else { break };
                let p = self.load.power_job();
                self.load.gpu.submit(i, p)?;
            }
            let Some(i) = self.load.gpu.oldest() else { break };
            let (p, took) = bounded_wait(&mut self.load.gpu, i)?;
            self.done(i, p, took);
            self.poll();
        }
        Ok(())
    }

    /// About `ms` of work, as one dispatch or several (or frames).
    fn busy_for(&mut self, ms: f64, gather: bool) -> Result<(), Fatal> {
        if self.load_work != Work::Compute {
            return self.frames_for(ms);
        }
        let mut left = ms;
        while left > 0.05 && self.halt.is_none() {
            let chunk = left.min(MAX_CHUNK_MS);
            let t = *self.load.timing(gather);
            let jobs = t.jobs_for(chunk, self.load.capacity());
            let p = self.load.job(jobs, gather);
            let before = Instant::now();
            self.run_one(p)?;
            left -= before.elapsed().as_secs_f64() * 1000.0;
        }
        Ok(())
    }

    fn steady(&mut self, until: Instant, duty: f32, window_ms: f32, gather: bool) -> Result<(), Fatal> {
        let until = until.min(self.end);
        if duty >= 1.0 {
            self.phase = "full load";
            return self.pump(until, 1.0, gather);
        }
        self.phase = "light load";
        let window = Duration::from_secs_f64(f64::from(window_ms) / 1000.0);
        let mut at = Instant::now();
        while at < until && self.halt.is_none() {
            let busy = f64::from(window_ms * duty);
            self.busy_for(busy, gather)?;
            at += window;
            self.wait_until(at.min(until));
        }
        Ok(())
    }

    fn frames(&mut self, until: Instant, phase: &Phase) -> Result<(), Fatal> {
        let until = until.min(self.end);
        self.phase = "frames";
        let Some(plan) = FramePlan::of(phase) else { return Ok(()) };
        let period = plan.period_ms();
        let mut origin = Instant::now();
        for f in plan {
            if Instant::now() >= until || self.halt.is_some() {
                break;
            }
            let at = origin + Duration::from_secs_f64(f.start_ms / 1000.0);
            let now = Instant::now();
            if at > now {
                self.wait_until(at.min(until));
            } else if (now - at).as_secs_f64() * 1000.0 > period {
                // A heavy frame overran: start now, as a game would, and keep the
                // cadence from here.
                origin += now - at;
            }
            if Instant::now() >= until || self.halt.is_some() {
                break;
            }
            self.busy_for(f.busy_ms, f.gather)?;
            self.poll();
        }
        Ok(())
    }

    /// The memory written with a new pass and read back, again and again, with
    /// frames that read memory between.
    fn memory(&mut self, until: Instant) -> Result<(), Fatal> {
        let until = until.min(self.end);
        while Instant::now() < until && self.halt.is_none() {
            self.phase = "memory";
            let pass = self.load.pass.wrapping_add(1);
            self.run_one(self.load.memory(kernel::MODE_FILL, pass))?;
            self.load.pass = pass;
            self.run_one(self.load.memory(kernel::MODE_VERIFY, pass))?;
            self.phase = "frames";
            let mut at = Instant::now();
            for _ in 0..15 {
                if Instant::now() >= until || self.halt.is_some() {
                    break;
                }
                self.busy_for(8.0, true)?;
                at += Duration::from_micros(16_667);
                self.wait_until(at.min(until));
            }
        }
        Ok(())
    }

    fn retention(&mut self) -> Result<(), Fatal> {
        self.phase = "memory check";
        let p = self.load.memory(kernel::MODE_VERIFY, self.load.pass);
        self.run_one(p)
    }

    fn run(&mut self, phases: &[Phase]) -> Result<(), Fatal> {
        for ph in phases {
            if self.over() {
                break;
            }
            let until = Instant::now() + Duration::from_millis(u64::from(ph.ms()));
            match ph {
                Phase::Idle { .. } => self.idle(until),
                Phase::Steady { duty, window_ms, gather, .. } => self.steady(until, *duty, *window_ms, *gather)?,
                Phase::Frames { .. } => self.frames(until, ph)?,
                Phase::Fraction { fraction, .. } => {
                    self.phase = "part of the chip";
                    self.pump(until, *fraction, false)?;
                }
                Phase::Memory { .. } => self.memory(until)?,
                Phase::Power { .. } => self.full_power(until)?,
                Phase::Retention => self.retention()?,
            }
            self.poll();
        }
        // Anything still queued, then the end check (description 7.1 step 6):
        // the queue drained and the memory read back once more.
        while let Some(i) = self.load.gpu.oldest() {
            let (p, took) = bounded_wait(&mut self.load.gpu, i)?;
            self.done(i, p, took);
        }
        while let Some(i) = self.load.gpu.frame_oldest() {
            let (job, took) = bounded_frame_wait(&mut self.load.gpu, i)?;
            self.frame_done(i, job, took);
        }
        if self.halt != Some(Halt::Quit) {
            self.retention()?;
        }
        Ok(())
    }
}

fn send<W: Write>(out: &mut W, e: &Event) {
    let _ = writeln!(out, "{}", e.line());
    let _ = out.flush();
}

fn exit_code(kind: FailKind) -> i32 {
    match kind {
        FailKind::DeviceLost | FailKind::Hang => EXIT_LOST,
        FailKind::WrongResults => EXIT_UNSTABLE,
        FailKind::Setup | FailKind::Refused => EXIT_SETUP,
    }
}

fn fail<W: Write>(out: &mut W, kind: FailKind, message: String) -> i32 {
    send(out, &Event::Failed { kind, message });
    exit_code(kind)
}

/// The one line a step that ended on a failure sends: the failure with what
/// the step counted (`done`, its `step_done` as it would have been). Sent as
/// two lines, the step's end first, the service would close the step as run
/// and read the failure as the next step's.
fn step_failed(done: Event, kind: FailKind, message: String) -> Event {
    match done {
        Event::StepDone { index, errors, dispatches, busy_pct, work, frames, note, .. } => {
            Event::StepFailed { index, kind, message, errors, dispatches, busy_pct, work, frames, note }
        }
        _ => Event::Failed { kind, message },
    }
}

/// The worker's main loop, reading commands from `input` and writing events to
/// `out`; returns the exit code.
pub fn serve<R: BufRead + Send + 'static, W: Write>(input: R, out: &mut W) -> i32 {
    let (tx, rx) = channel::<Command>();
    std::thread::spawn(move || {
        for line in input.lines() {
            let Ok(line) = line else { break };
            if line.trim().is_empty() {
                continue;
            }
            match serde_json::from_str::<Command>(&line) {
                Ok(c) => {
                    if tx.send(c).is_err() {
                        break;
                    }
                }
                Err(e) => tracing::warn!("gpu-test worker: a line it can't read: {e}"),
            }
        }
        // The service went away (its end of the pipe closed): quit.
        let _ = tx.send(Command::Quit);
    });
    let mut load: Option<Load> = None;
    let mut unstable = false;
    while let Ok(cmd) = rx.recv() {
        match cmd {
            Command::List => {
                return match crate::engine::list() {
                    Ok(devices) => {
                        send(out, &Event::Devices { devices });
                        EXIT_OK
                    }
                    Err(e) => fail(out, FailKind::Setup, e),
                };
            }
            Command::Start { card, cpu, seed, small, inject_flip } => match Load::open(&card, cpu, small, seed, inject_flip) {
                Ok(l) => {
                    send(out, &Event::Ready { device: l.gpu.info.clone(), matched: l.gpu.matched, setup: l.setup.clone() });
                    load = Some(l);
                }
                Err((kind, message)) => return fail(out, kind, message),
            },
            Command::Mix { mix } => {
                if let Some(l) = load.as_mut() {
                    l.mix = mix.min(l.power.len().saturating_sub(1));
                }
            }
            Command::Step { index, kind, seconds } => {
                let Some(l) = load.as_mut() else {
                    return fail(out, FailKind::Setup, "a step before the start".into());
                };
                let (result, done) = run_step(l, &rx, out, index, kind, seconds);
                unstable |= matches!(&done, Event::StepDone { errors, .. } if errors.any());
                let (kind, why) = match result {
                    Ok(halt) => {
                        send(out, &done);
                        match halt {
                            Halt2::Go => continue,
                            Halt2::Quit => break,
                        }
                    }
                    Err(Fatal::Lost(w)) => (FailKind::DeviceLost, w),
                    Err(Fatal::Hang(w)) => (FailKind::Hang, w),
                    Err(Fatal::Unstable(w)) => (FailKind::WrongResults, w),
                    Err(Fatal::Other(w)) => {
                        // A failure that isn't the card's (an allocation, a call
                        // refused) after a loss looks the same: if the device is
                        // lost, say so.
                        let lost = load.as_ref().is_some_and(|l| l.gpu.is_lost());
                        (if lost { FailKind::DeviceLost } else { FailKind::Setup }, w)
                    }
                };
                // The failure and the step's counts so far, in one line.
                send(out, &step_failed(done, kind, why));
                return exit_code(kind);
            }
            Command::Stop => {}
            Command::Quit => break,
        }
    }
    drop(load);
    if unstable { EXIT_UNSTABLE } else { EXIT_OK }
}

/// Whether the worker goes on after a step.
enum Halt2 {
    Go,
    Quit,
}

/// Runs one step: how it ended, and its `step_done` (for a step that ended on a
/// failure: what it counted until then, which goes out with the failure).
fn run_step<W: Write>(load: &mut Load, rx: &Receiver<Command>, out: &mut W, index: usize, kind: StepKind, seconds: u32) -> (Result<Halt2, Fatal>, Event) {
    let seconds = seconds.clamp(1, pattern::MAX_STEP_SECONDS);
    let phases = pattern::phases(kind, seconds, load.frames);
    // A rendered or traced step on a card where that load isn't there runs the
    // compute load with the same pattern, and says so.
    let mut load_work = kind.work();
    let mut note = None;
    if load_work != Work::Compute && !load.gpu.frames_ready(load_work) {
        let why = load.setup.missing(load_work).unwrap_or_else(|| "the load isn't set up".into());
        note = Some(format!("ran the compute load instead: {why}"));
        load_work = Work::Compute;
    }
    let start = Instant::now();
    let mut s = StepRun {
        errors: std::mem::take(&mut load.pending),
        load,
        cmds: rx,
        out,
        index,
        start,
        end: start + Duration::from_secs(u64::from(seconds)),
        dispatches: 0,
        load_work,
        frames: 0,
        work: 0.0,
        mem_bytes: 0.0,
        mem_ms: 0.0,
        busy: Vec::new(),
        sent: 0,
        last_done: start,
        last_tick: start,
        phase: "starting",
        halt: None,
    };
    let r = s.run(&phases);
    s.tick();
    let elapsed_ms = s.start.elapsed().as_secs_f64() * 1000.0;
    let busy_pct = (s.busy.iter().sum::<f64>() / elapsed_ms.max(1.0) * 100.0).clamp(0.0, 100.0);
    let done = Event::StepDone {
        index,
        errors: s.errors.clone(),
        dispatches: s.dispatches,
        busy_pct: (busy_pct * 10.0).round() / 10.0,
        stopped: s.halt.is_some(),
        work_per_s: s.work / 1e6 / (elapsed_ms / 1000.0).max(0.001),
        mem_gbps: (s.mem_ms > 0.0).then(|| s.mem_bytes / 1e9 / (s.mem_ms / 1000.0)),
        work: load_work,
        frames: s.frames,
        note,
    };
    let quit = s.halt == Some(Halt::Quit);
    (r.map(|()| if quit { Halt2::Quit } else { Halt2::Go }), done)
}

/// The worker's entry point: standard input and output.
pub fn main() -> i32 {
    let stdin = std::io::BufReader::new(std::io::stdin());
    let mut stdout = std::io::stdout().lock();
    serve(stdin, &mut stdout)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jobs_follow_the_measured_timing() {
        let t = Timing { full: 4.0, tiny: 1.0, odd: false };
        assert_eq!(t.jobs_for(4.0, 1000), 1000);
        assert_eq!(t.jobs_for(10.0, 1000), 1000);
        assert_eq!(t.jobs_for(0.5, 1000), kernel::GROUP);
        assert_eq!(t.jobs_for(2.5, 1000), 500);
        let mut l = t;
        l.learn(1000, 1000, 6.0);
        assert!(l.full > 4.0);
        l.learn(10, 1000, 0.5);
        assert!(l.tiny < 1.0);
    }

    #[test]
    fn a_hitch_of_the_pc_doesnt_cut_the_dispatches_for_the_rest_of_the_run() {
        // A card whose full dispatch takes 4 ms; dispatches aimed at 5 ms at most.
        let real = |jobs: u32| 1.0 + 3.0 * f64::from(jobs) / 1000.0;
        let mut t = Timing { full: 4.0, tiny: 1.0, odd: false };
        // A hitch of 0.3 s while one ran: left out.
        t.learn(1000, 1000, 300.0);
        assert_eq!(t.full, 4.0);
        // One of 40 ms is learned, and the dispatches are cut.
        t.learn(1000, 1000, 9.0);
        t.learn(1000, 1000, 40.0);
        assert!(t.jobs_for(5.0, 1000) < 500, "{t:?}");
        // The cut ones bring the full time back.
        for _ in 0..40 {
            let jobs = t.jobs_for(5.0, 1000);
            t.learn(jobs, 1000, real(jobs));
        }
        assert!((t.full - 4.0).abs() < 0.1, "{t:?}");
        assert_eq!(t.jobs_for(5.0, 1000), 1000);
        // A card that is ten times slower from now on is learned all the same.
        for _ in 0..30 {
            t.learn(1000, 1000, 45.0);
        }
        assert!(t.full > 40.0, "{t:?}");
    }

    #[test]
    fn a_dispatch_that_waited_in_the_queue_counts_from_the_end_of_the_one_before() {
        let now = Instant::now();
        let took = Duration::from_millis(12);
        assert_eq!(own_time(took, now, now - Duration::from_millis(4)), Duration::from_millis(4));
        // The one before ended before it was sent: from when it was sent.
        assert_eq!(own_time(took, now, now - Duration::from_millis(50)), took);
    }

    #[test]
    fn a_step_that_ends_on_a_failure_is_one_line_with_its_counts() {
        let done = Event::StepDone {
            index: 4,
            errors: Errors { wrong_words: 3, ..Errors::default() },
            dispatches: 120,
            busy_pct: 91.5,
            stopped: false,
            work_per_s: 10.0,
            mem_gbps: None,
            work: Work::Rays,
            frames: 120,
            note: Some("a note".into()),
        };
        let line = step_failed(done, FailKind::Hang, "a dispatch didn't finish within 3 s".into());
        match line {
            Event::StepFailed { index, kind, errors, dispatches, work, frames, note, .. } => {
                assert_eq!((index, kind, errors.wrong_words, dispatches, work, frames), (4, FailKind::Hang, 3, 120, Work::Rays, 120));
                assert_eq!(note.as_deref(), Some("a note"));
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(exit_code(FailKind::Hang), EXIT_LOST);
        assert_eq!(exit_code(FailKind::WrongResults), EXIT_UNSTABLE);
    }

    #[test]
    fn frames_are_sized_towards_the_aim_within_their_range() {
        assert_eq!(scaled_detail(1000, 6.0, 3.0, (10, 5000)), 500);
        assert_eq!(scaled_detail(1000, 1.0, 3.0, (10, 5000)), 3000);
        assert_eq!(scaled_detail(1000, 0.0, 3.0, (10, 5000)), 5000, "a frame too fast to measure grows to the most");
        assert_eq!(scaled_detail(4, 300.0, 3.0, (1, 32)), 1, "a slow card gets the least");
        let (r, t, rr, tr) = frame_plans(false);
        assert!((rr.0..=rr.1).contains(&r.tris) && (tr.0..=tr.1).contains(&t.bounces));
        assert!(r.max_tris >= rr.1);
        let (r, _, rr, _) = frame_plans(true);
        assert!(r.width * r.height <= 96 * 64 && r.max_tris >= rr.1);
    }
}
