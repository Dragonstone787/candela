//! Candela's graphics card benchmark: the same fixed work on every card and
//! every day, as fast as the card can, so two runs can be compared: the same
//! card at stock and undervolted, before and after a driver, one card and
//! another.
//!
//! **Nothing is fitted to the card.** The stability test sizes its load by the
//! card's speed (`worker.rs`); here every size, seed and shader is a constant
//! ([`Plan::FULL`], `bench/shader.rs`), and what is measured is how many of
//! the same units of work the card finishes in a second. [`VERSION_RAYS`] and
//! [`VERSION_PLAIN`] number the work: results are only compared within one
//! number, and a test holds a fingerprint of everything the card is given, so
//! the work can't change without a new number.
//!
//! **The run**: about [`WARM_S`] seconds of rendering that count for nothing
//! (clocks and temperatures settle), then the parts ([`Part`]) one after the
//! other: rendering, memory, ray tracing (where the card has it), arithmetic.
//! Each runs [`SETTLE_S`] seconds until the card has settled into it and is
//! measured for the next [`PART_S`]. Three units stay queued, each some
//! milliseconds long on a fast card, so the card never waits for the processor.
//!
//! **Checked like the stability test**: a picture or an arithmetic result is
//! compared bit for bit with the card's own reference, taken twice at the
//! start; every memory word is read back and compared. The first wrong result
//! ends the run: a card that computes wrongly has no score.
//!
//! **The score** ([`score`]) is the geometric mean of the parts, each divided by
//! what the reference card did (an RTX 3090 at stock: [`REFERENCE`]), times
//! 10,000: a part twice as fast raises it by the same factor whichever it is.
//!
//! Like the rest of the crate it writes nothing to the card.

pub mod shader;

use crate::check::{self, Errors};
use crate::engine::{Gpu, GpuError, Shaders, Size};
use crate::kernel::{self, Push};
use crate::matching::{CardIdentity, Matched, VkDevice};
use crate::pattern::Work;
use crate::protocol::{EXIT_LOST, EXIT_OK, EXIT_SETUP, EXIT_UNSTABLE, FailKind};
use crate::render::{FrameJob, FramesPlan, RasterPlan, RaysPlan};
use crate::scene;
use serde::{Deserialize, Serialize};
use std::io::{BufRead, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// The hidden command-line word that starts the benchmark's process.
pub const WORKER_ARG: &str = "gpu-bench-worker";
/// The number of the work with ray tracing, and of the work without it (a card
/// that can't trace rays). Results of different numbers aren't compared.
/// Whoever changes the work takes the next two numbers and measures
/// [`REFERENCE`] again.
pub const VERSION_RAYS: u32 = 1;
pub const VERSION_PLAIN: u32 = 2;
/// Seconds of warm-up, and of each part's measurement.
pub const WARM_S: u32 = 20;
pub const PART_S: u32 = 12;
/// The reference card's score.
pub const REFERENCE_SCORE: f64 = 10_000.0;

/// Units queued at most.
const IN_FLIGHT: usize = 3;
/// A unit that hasn't finished after this long is a hang.
const HANG_AFTER: Duration = Duration::from_secs(3);
/// A card that would need longer than this for one unit isn't measured: the
/// system takes a card that works on one thing for 2 s for hung.
const SLOWEST_UNIT_MS: f64 = 700.0;
/// The start of each part isn't measured: the card's power control needs a few
/// seconds with a new load (an RTX 3090 falls to a third of its speed for a
/// second, three to five seconds after a part begins).
pub const SETTLE_S: u32 = 7;
const TICK: Duration = Duration::from_millis(250);
/// Pictures per frame load, each with its reference.
const PICTURES: u32 = 2;
const SEED: u64 = 0x0043_414E_4445_4C41;

/// What is measured, in this order. Memory comes right after rendering: after the
/// computing part an RTX 3090 stays at a lower memory speed for a minute (a sixth
/// less), in one run and not in the next.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Part {
    /// Rendering: textured, blended triangles.
    Render,
    /// Memory reads and writes.
    Memory,
    /// Ray tracing.
    Rays,
    /// Arithmetic on floats.
    Compute,
}

impl Part {
    pub const ALL: [Part; 4] = [Part::Render, Part::Memory, Part::Rays, Part::Compute];

    pub fn id(self) -> &'static str {
        match self {
            Part::Render => "render",
            Part::Rays => "rays",
            Part::Compute => "compute",
            Part::Memory => "memory",
        }
    }

    /// What its value counts per second.
    pub fn unit(self) -> &'static str {
        match self {
            Part::Render | Part::Rays => "fps",
            Part::Compute => "TFLOPS",
            Part::Memory => "GB/s",
        }
    }

    fn work(self) -> Work {
        match self {
            Part::Render => Work::Scene,
            Part::Rays => Work::Rays,
            Part::Compute | Part::Memory => Work::Compute,
        }
    }
}

/// What the reference card, an RTX 3090 at stock (350 W, driver 621.47, Windows 11),
/// does: the averages of five runs, whose scores were 0.3 % apart.
pub const REFERENCE: [(Part, f64); 4] = [(Part::Render, 174.4), (Part::Memory, 839.1), (Part::Rays, 133.1), (Part::Compute, 20.42)];

/// The score of these parts, or `None` when a part has no value (or there is
/// none).
pub fn score(parts: &[(Part, f64)]) -> Option<f64> {
    if parts.is_empty() {
        return None;
    }
    let mut sum = 0.0;
    for (part, value) in parts {
        let (_, reference) = REFERENCE.iter().find(|r| r.0 == *part)?;
        if !value.is_finite() || *value <= 0.0 {
            return None;
        }
        sum += (value / reference).ln();
    }
    Some((sum / parts.len() as f64).exp() * REFERENCE_SCORE)
}

/// The sizes of the work.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plan {
    pub warm: Duration,
    pub part: Duration,
    pub settle: Duration,
    /// The rendered picture, its triangles, and the rounds of colour math per
    /// fragment.
    pub picture: (u32, u32),
    pub triangles: u32,
    pub rounds: u32,
    /// The traced picture, its rays per pixel, the mesh's triangles, its placements.
    pub traced: (u32, u32),
    pub bounces: u32,
    pub mesh: u32,
    pub placements: u32,
    /// Jobs of a dispatch (each done twice) and turns of the loop per job.
    pub jobs: u32,
    pub turns: u32,
    /// The memory read and written, bytes (a power of two), and the invocations
    /// that sweep it side by side.
    pub memory: u64,
    pub sweeps: u32,
}

impl Plan {
    /// The benchmark's.
    pub const FULL: Plan = Plan {
        warm: Duration::from_secs(WARM_S as u64),
        part: Duration::from_secs(PART_S as u64),
        settle: Duration::from_secs(SETTLE_S as u64),
        picture: (3840, 2160),
        triangles: 36_000,
        rounds: 64,
        traced: (1920, 1080),
        bounces: 8,
        mesh: 4096,
        placements: 64,
        jobs: 65_536,
        turns: 16_000,
        memory: 512 << 20,
        sweeps: 1 << 20,
    };
    /// For a test on the processor's Vulkan device.
    pub const SMALL: Plan = Plan {
        warm: Duration::from_millis(300),
        part: Duration::from_millis(400),
        settle: Duration::ZERO,
        picture: (96, 64),
        triangles: 128,
        rounds: 4,
        traced: (64, 48),
        bounces: 2,
        mesh: 64,
        placements: 9,
        jobs: 256,
        turns: 8,
        memory: 4 << 20,
        sweeps: 1 << 14,
    };

    /// Operations on floats in a dispatch.
    fn flops(&self) -> f64 {
        let per_job = u64::from(self.turns) * u64::from(shader::STEPS * shader::CHAINS * shader::FLOPS_PER_STEP);
        (2 * u64::from(self.jobs) * per_job) as f64
    }

    /// Bytes read and written in a memory dispatch.
    fn traffic(&self) -> f64 {
        (2 * self.memory) as f64
    }

    /// What `units` units of `part` in a second are worth in its unit.
    fn value(&self, part: Part, units: f64) -> f64 {
        match part {
            Part::Render | Part::Rays => units,
            Part::Compute => units * self.flops() / 1e12,
            Part::Memory => units * self.traffic() / 1e9,
        }
    }
}

/// The one line that starts a run; any other line, or the end of the input,
/// stops it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Start {
    pub card: CardIdentity,
    /// The processor's Vulkan device and the small plan: tests only.
    #[serde(default)]
    pub cpu: bool,
    /// Test only: one wrong bit in this part.
    #[serde(default)]
    pub spoil: Option<Part>,
}

/// From the benchmark's process, a line each.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "ev", rename_all = "snake_case")]
#[allow(clippy::large_enum_variant)] // `Ready` comes once per run.
pub enum Event {
    /// The card is open, its references are taken.
    Ready {
        device: VkDevice,
        matched: Matched,
        parts: Vec<Part>,
        /// Why there is no ray tracing part.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        no_rays: Option<String>,
    },
    /// Four times a second: the part (`None`: the warm-up), its time so far and
    /// its value over the last moments.
    Tick { part: Option<Part>, t_ms: u64, value: f64 },
    /// A part is done: its value, and the seconds it was measured over.
    Part { part: Part, value: f64, seconds: f64 },
    /// Every part is done, or (`stopped`) the run was stopped.
    Done { stopped: bool },
    Failed { kind: FailKind, message: String },
}

impl Event {
    /// One line to write.
    pub fn line(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| "{}".into())
    }
}

/// Why a run ended without its result.
#[derive(Debug)]
pub struct Fatal(pub FailKind, pub String);

fn wrong(e: &Errors) -> Fatal {
    let first = e.first.clone().unwrap_or_else(|| "a result differs".into());
    Fatal(FailKind::WrongResults, first)
}

struct Bench {
    gpu: Gpu,
    plan: Plan,
    tag: u32,
    /// The memory pattern's pass in the buffer now.
    pass: u32,
    /// The arithmetic's right results.
    reference: Vec<u32>,
    no_rays: Option<String>,
    spoil: Option<Part>,
}

impl Bench {
    fn open(plan: Plan, start: &Start) -> Result<Bench, Fatal> {
        let size = Size { capacity: plan.jobs, max_memory: plan.memory, slots: IN_FLIGHT };
        let shaders = Shaders { compute: shader::compute(), fragment: shader::fragment(plan.rounds) };
        let gpu = Gpu::open_with(&start.card, start.cpu, size, shaders)
            .map_err(|(refused, why)| Fatal(if refused { FailKind::Refused } else { FailKind::Setup }, why))?;
        if gpu.memory_bytes() != plan.memory {
            let why = format!("the benchmark needs {} MB of free video memory at once; close other programs that use the card", (plan.memory >> 20) + 400);
            return Err(Fatal(FailKind::Setup, why));
        }
        let mut b = Bench { gpu, plan, tag: 0, pass: 0, reference: Vec::new(), no_rays: None, spoil: None };
        b.prepare()?;
        b.spoil = start.spoil;
        Ok(b)
    }

    fn fatal(&self, e: GpuError) -> Fatal {
        match e {
            GpuError::Lost(w) => Fatal(FailKind::DeviceLost, w),
            GpuError::Timeout => Fatal(FailKind::Hang, "the card didn't finish its work in time".into()),
            // After a loss every call is refused.
            GpuError::Other(w) if self.gpu.is_lost() => Fatal(FailKind::DeviceLost, w),
            GpuError::Other(w) => Fatal(FailKind::Setup, w),
        }
    }

    fn next_tag(&mut self) -> u32 {
        self.tag = self.tag.wrapping_add(1).max(1);
        self.tag
    }

    fn arithmetic(&mut self, turns: u32) -> Push {
        Push {
            mode: kernel::MODE_COMPUTE,
            jobs: self.plan.jobs,
            capacity: self.plan.jobs,
            iters: turns,
            seed: SEED as u32,
            tag: self.next_tag(),
            flip: if self.spoil == Some(Part::Compute) { self.plan.jobs / 2 } else { 0 },
            ..Push::default()
        }
    }

    fn memory(&mut self, mode: u32) -> Push {
        let words = self.gpu.mem_words;
        let pass = self.pass;
        if mode == shader::MODE_MEMORY {
            self.pass = pass.wrapping_add(1);
        }
        Push { mode, pass, threads: words.min(self.plan.sweeps), words, flip: u32::from(self.spoil == Some(Part::Memory)), ..Push::default() }
    }

    fn submit(&mut self, push: Push) -> Result<usize, Fatal> {
        let i = self.gpu.free_slot().ok_or_else(|| Fatal(FailKind::Setup, "no free slot".into()))?;
        if push.mode != kernel::MODE_COMPUTE {
            check::clear_counters(self.gpu.words_mut(i));
        }
        self.gpu.submit(i, push).map_err(|e| self.fatal(e))?;
        Ok(i)
    }

    fn finish(&mut self, i: usize) -> Result<(Push, f64), Fatal> {
        let (push, took) = self.gpu.wait(i, HANG_AFTER).map_err(|e| self.fatal(e))?;
        Ok((push, took.as_secs_f64() * 1000.0))
    }

    /// One dispatch from start to end; its slot and milliseconds.
    fn once(&mut self, push: Push) -> Result<(usize, f64), Fatal> {
        let i = self.submit(push)?;
        Ok((i, self.finish(i)?.1))
    }

    /// Refuses a card that would need too long for a unit: `ms` is what a
    /// `1/share` of one took.
    fn fast_enough(ms: f64, share: u32) -> Result<(), Fatal> {
        if ms * f64::from(share) > SLOWEST_UNIT_MS {
            return Err(Fatal(FailKind::Setup, "this graphics card is too slow for the benchmark".into()));
        }
        Ok(())
    }

    fn prepare(&mut self) -> Result<(), Fatal> {
        // The memory's first pattern, then the arithmetic's right results: the
        // same dispatch twice, both copies of every job alike.
        let fill = self.memory(kernel::MODE_FILL);
        let ms = self.once(fill)?.1;
        Self::fast_enough(ms, 2)?;
        let push = self.arithmetic((self.plan.turns / 16).max(1));
        self.once(push)?;
        let push = self.arithmetic((self.plan.turns / 16).max(1));
        let ms = self.once(push)?.1;
        Self::fast_enough(ms, 16)?;
        let mut takes = Vec::new();
        for _ in 0..2 {
            let push = self.arithmetic(self.plan.turns);
            let i = self.once(push)?.0;
            takes.push((push.tag, self.gpu.words(i).to_vec()));
        }
        self.reference = check::take_reference(&takes[0].1, takes[0].0, &takes[1].1, takes[1].0, self.plan.jobs, &[])
            .map_err(|e| wrong(&e))?;
        self.prepare_frames()
    }

    fn prepare_frames(&mut self) -> Result<(), Fatal> {
        let p = self.plan;
        let few = (p.triangles / 16).max(2);
        let plan = FramesPlan {
            slots: IN_FLIGHT,
            seed: SEED,
            raster: Some(RasterPlan { width: p.picture.0, height: p.picture.1, tris: few, max_tris: p.triangles, variants: PICTURES }),
            rays: Some(RaysPlan { width: p.traced.0, height: p.traced.1, bounces: 1, mesh_tris: p.mesh, instances: p.placements, variants: PICTURES }),
        };
        let report = self.gpu.open_frames(plan).map_err(|e| self.fatal(e))?;
        if let Some(why) = report.raster {
            return Err(Fatal(FailKind::Setup, why));
        }
        self.no_rays = report.rays;
        for part in [Part::Render, Part::Rays] {
            if !self.gpu.frames_ready(part.work()) {
                continue;
            }
            // A small one first (it also builds what the driver builds late).
            self.frame_once(part)?;
            let ms = self.frame_once(part)?;
            if part == Part::Render {
                Self::fast_enough(ms, p.triangles / few)?;
                self.gpu.scene_triangles(p.triangles).map_err(|e| self.fatal(e))?;
            } else {
                Self::fast_enough(ms, p.bounces)?;
                self.gpu.ray_bounces(p.bounces);
            }
            self.pictures(part)?;
        }
        Ok(())
    }

    fn frame_once(&mut self, part: Part) -> Result<f64, Fatal> {
        let tag = self.next_tag();
        let i = self.gpu.frame_free_slot().ok_or_else(|| Fatal(FailKind::Setup, "no free slot".into()))?;
        self.gpu.frame_submit(i, FrameJob { work: part.work(), variant: 0, tag, flip: 0 }).map_err(|e| self.fatal(e))?;
        let (_, took) = self.gpu.frame_wait(i, HANG_AFTER).map_err(|e| self.fatal(e))?;
        Ok(took.as_secs_f64() * 1000.0)
    }

    /// Takes each picture twice; both must be the same bit for bit.
    fn pictures(&mut self, part: Part) -> Result<(), Fatal> {
        let work = part.work();
        let words = self.gpu.frame_words(work) as usize;
        let (w, h) = self.gpu.frame_size(work);
        // Where the frame's tag is: a rendered frame's second half.
        let tagged = if part == Part::Render { (w * h) as usize..words } else { 0..words };
        for variant in 0..PICTURES {
            let mut takes = Vec::new();
            for _ in 0..2 {
                let tag = self.next_tag();
                let mut words = self.gpu.frame_take(FrameJob { work, variant, tag, flip: 0 }).map_err(|e| self.fatal(e))?;
                scene::untag(&mut words, kernel::tag_word(tag), tagged.clone());
                takes.push(words);
            }
            let differ = scene::compare_takes(&takes[0], &takes[1], "the same picture twice");
            if differ.any() {
                return Err(wrong(&differ));
            }
            scene::plausible(&takes[0][tagged.clone()]).map_err(|why| Fatal(FailKind::Setup, why))?;
            self.gpu.frame_set_reference(work, variant, &takes[0]).map_err(|e| self.fatal(e))?;
        }
        Ok(())
    }

    fn parts(&self) -> Vec<Part> {
        Part::ALL.into_iter().filter(|p| p.work() == Work::Compute || self.gpu.frames_ready(p.work())).collect()
    }

    /// Queues units of `part` until every slot is taken.
    fn queue(&mut self, part: Part) -> Result<(), Fatal> {
        if part.work() == Work::Compute {
            while self.gpu.free_slot().is_some() {
                let push = if part == Part::Compute { self.arithmetic(self.plan.turns) } else { self.memory(shader::MODE_MEMORY) };
                self.submit(push)?;
            }
            return Ok(());
        }
        while let Some(i) = self.gpu.frame_free_slot() {
            let tag = self.next_tag();
            let flip = if self.spoil == Some(part) { self.gpu.frame_size(part.work()).0 / 2 } else { 0 };
            let job = FrameJob { work: part.work(), variant: tag % PICTURES, tag, flip };
            self.gpu.frame_submit(i, job).map_err(|e| self.fatal(e))?;
        }
        Ok(())
    }

    /// Waits for the oldest unit; when it ended, `None` when none is queued.
    /// A wrong result is an error.
    fn collect(&mut self, part: Part) -> Result<Option<Instant>, Fatal> {
        let (at, errors) = if part.work() == Work::Compute {
            let Some(i) = self.gpu.oldest() else { return Ok(None) };
            let (push, _) = self.finish(i)?;
            let at = Instant::now();
            let words = self.gpu.words(i);
            let errors = if push.mode == kernel::MODE_COMPUTE {
                check::check(words, push.jobs, push.capacity, push.tag, &self.reference)
            } else {
                check::memory_counters(words)
            };
            (at, errors)
        } else {
            let Some(i) = self.gpu.frame_oldest() else { return Ok(None) };
            let (job, _) = self.gpu.frame_wait(i, HANG_AFTER).map_err(|e| self.fatal(e))?;
            (Instant::now(), self.gpu.frame_errors(i, &job))
        };
        if errors.any() { Err(wrong(&errors)) } else { Ok(Some(at)) }
    }

    /// Runs `part` for `time`; its units per second and the seconds measured,
    /// `None` when stopped. `shown`: the part to name in the ticks.
    fn run(
        &mut self,
        part: Part,
        shown: Option<Part>,
        settle: Duration,
        time: Duration,
        stop: &dyn Fn() -> bool,
        say: &mut dyn FnMut(Event),
    ) -> Result<Option<(f64, f64)>, Fatal> {
        let begin = Instant::now();
        // From the end of one unit to the end of another: whole units only.
        let (mut first, mut last, mut units) = (None::<Instant>, begin, 0u64);
        let (mut told, mut since) = (begin, 0u64);
        loop {
            if stop() {
                while self.collect(part)?.is_some() {}
                return Ok(None);
            }
            self.queue(part)?;
            let Some(at) = self.collect(part)? else { break };
            since += 1;
            if first.is_some() {
                units += 1;
                last = at;
            } else if at - begin >= settle {
                first = Some(at);
            }
            if at - told >= TICK {
                let value = self.plan.value(part, since as f64 / (at - told).as_secs_f64());
                say(Event::Tick { part: shown, t_ms: (at - begin).as_millis() as u64, value });
                (told, since) = (at, 0);
            }
            if first.is_some_and(|f| at - f >= time) && units > 0 {
                break;
            }
        }
        while self.collect(part)?.is_some() {}
        let seconds = first.map_or(0.0, |f| (last - f).as_secs_f64());
        Ok(Some((if seconds > 0.0 { units as f64 / seconds } else { 0.0 }, seconds)))
    }
}

/// The whole benchmark with `plan`: whether it was stopped.
pub fn run(plan: Plan, start: &Start, stop: &dyn Fn() -> bool, say: &mut dyn FnMut(Event)) -> Result<bool, Fatal> {
    let mut b = Bench::open(plan, start)?;
    let parts = b.parts();
    say(Event::Ready { device: b.gpu.info.clone(), matched: b.gpu.matched, parts: parts.clone(), no_rays: b.no_rays.clone() });
    if b.run(Part::Render, None, Duration::ZERO, plan.warm, stop, say)?.is_none() {
        return Ok(true);
    }
    for part in parts {
        let Some((units, seconds)) = b.run(part, Some(part), plan.settle, plan.part, stop, say)? else { return Ok(true) };
        say(Event::Part { part, value: plan.value(part, units), seconds });
    }
    Ok(false)
}

/// The process's main loop: reads the start, runs, writes events to `out`;
/// returns the exit code.
pub fn serve<R: BufRead + Send + 'static, W: Write>(mut input: R, out: &mut W) -> i32 {
    let mut say = |e: Event| {
        let _ = writeln!(out, "{}", e.line());
        let _ = out.flush();
    };
    let mut line = String::new();
    let start = match input.read_line(&mut line).map_err(|e| e.to_string()).and_then(|_| serde_json::from_str::<Start>(&line).map_err(|e| e.to_string())) {
        Ok(s) => s,
        Err(e) => {
            say(Event::Failed { kind: FailKind::Setup, message: format!("no start: {e}") });
            return EXIT_SETUP;
        }
    };
    let halt = Arc::new(AtomicBool::new(false));
    let seen = Arc::clone(&halt);
    std::thread::spawn(move || {
        // Any line, or the service gone (its end of the pipe closed).
        let _ = input.read_line(&mut String::new());
        seen.store(true, Ordering::Relaxed);
    });
    let plan = if start.cpu { Plan::SMALL } else { Plan::FULL };
    match run(plan, &start, &|| halt.load(Ordering::Relaxed), &mut say) {
        Ok(stopped) => {
            say(Event::Done { stopped });
            EXIT_OK
        }
        Err(Fatal(kind, message)) => {
            say(Event::Failed { kind, message });
            match kind {
                FailKind::DeviceLost | FailKind::Hang => EXIT_LOST,
                FailKind::WrongResults => EXIT_UNSTABLE,
                FailKind::Setup | FailKind::Refused => EXIT_SETUP,
            }
        }
    }
}

/// The benchmark process's entry point: standard input and output.
pub fn main() -> i32 {
    serve(std::io::BufReader::new(std::io::stdin()), &mut std::io::stdout().lock())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene_shader;

    /// 64-bit FNV-1a.
    fn digest(words: impl IntoIterator<Item = u32>) -> u64 {
        words.into_iter().flat_map(u32::to_le_bytes).fold(0xCBF2_9CE4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01B3))
    }

    /// Floats to a thousandth: systems differ in a sine's last bit.
    fn floats(list: &[f32]) -> Vec<u32> {
        list.iter().map(|f| (f * 1000.0).round() as i32 as u32).collect()
    }

    /// Everything the card is given for a full run. **This fails when the work
    /// changes, also by a change to the stability test's own scene or shaders**
    /// (`scene.rs`, `scene_shader.rs`), which the benchmark shares: results from
    /// before and after can't be compared then. Keep the old work for the benchmark,
    /// or take new numbers for [`VERSION_RAYS`] and [`VERSION_PLAIN`] and measure
    /// [`REFERENCE`] again.
    #[test]
    fn the_work_is_the_one_its_version_number_stands_for() {
        let p = Plan::FULL;
        let picture = |v: u32| scene::scene(SEED.wrapping_add(u64::from(v) * 0x9E37), p.triangles);
        let given = [
            ("sizes", digest(format!("{p:?} {SEED} {PICTURES} {IN_FLIGHT}").bytes().map(u32::from))),
            ("compute shader", digest(shader::compute())),
            ("fragment shader", digest(shader::fragment(p.rounds))),
            ("vertex shader", digest(scene_shader::scene_vertex())),
            ("ray shader", digest(scene_shader::rays())),
            ("comparing shader", digest(scene_shader::compare())),
            ("triangles", digest((0..PICTURES).flat_map(|v| floats(&picture(v).vertices)))),
            ("texture", digest(scene::texture(SEED as u32, scene::TEXTURE_LOG2).concat())),
            ("mesh", digest(floats(&scene::ray_mesh(SEED, p.mesh)))),
            ("placements", digest(scene::ray_instances(SEED, p.placements).iter().flat_map(|i| floats(&i.transform)))),
        ];
        assert_eq!((VERSION_RAYS, VERSION_PLAIN), (1, 2));
        assert_eq!(given, GIVEN);
    }

    const GIVEN: [(&str, u64); 10] = [
        ("sizes", 15446360625584277647),
        ("compute shader", 13343596338710475880),
        ("fragment shader", 3665915627442580694),
        ("vertex shader", 17277234527551329376),
        ("ray shader", 17500724138990802136),
        ("comparing shader", 6164100025002309838),
        ("triangles", 4068919192451504708),
        ("texture", 5774297264311229053),
        ("mesh", 5043232637808512189),
        ("placements", 9353867444605179761),
    ];

    #[test]
    fn the_score_is_the_mean_of_how_much_faster_each_part_is() {
        assert_eq!(score(&REFERENCE).map(f64::round), Some(REFERENCE_SCORE));
        let times = |k: [f64; 4]| -> Vec<(Part, f64)> { REFERENCE.iter().zip(k).map(|(r, k)| (r.0, r.1 * k)).collect() };
        // Twice as fast in one of four: the fourth root of two, whichever it is.
        for one in 0..4 {
            let mut k = [1.0; 4];
            k[one] = 2.0;
            assert_eq!(score(&times(k)).map(f64::round), Some(11892.0));
        }
        assert_eq!(score(&times([1.1; 4])).map(f64::round), Some(11000.0));
        // Without ray tracing: of the parts there are.
        assert_eq!(score(&times([0.5; 4])[..3]).map(f64::round), Some(5000.0));
        assert_eq!(score(&[]), None);
        assert_eq!(score(&[(Part::Render, 0.0)]), None);
    }
}
