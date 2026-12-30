//! The load's shapes over time: each **step** is a short test with one pattern;
//! a **run** is a sequence of steps (a preset, or one step on demand).
//!
//! Without writing to the card the test can't hold a clock (description 9.4); it
//! can only shape the load so that the card's own power management moves it
//! through its curve, and record where it went (`coverage.rs`). The patterns:
//!
//! | step | shape | why (description) |
//! |---|---|---|
//! | Warm-up | full power | 7.1 step 3: comparable results, some errors only show warm |
//! | Game at 60, 144, 240 fps | one frame of work per 16.7, 6.9 or 4.2 ms, the work varying from frame to frame (a slow drift with scene cuts, jitter, rare heavy frames that overrun) | 9.3: the frame cadence is Candela's own design |
//! | Medium load | 40–60 % of each 60 fps frame | 9.3: medium loads give the highest boost |
//! | Sudden spikes | 250 ms full, 1250 ms idle (B's excursions); 4 s full, 3 s at 12.5 % (C's pulses) | 9.2, 13.3 |
//! | Partial-load ramp | 12.5 %, 25 %, 50 % of the grid, then full | 9.2: C's occupancy ramp, errors at partial current |
//! | Bursts after idle | 15 s idle (low P-states), a 3 s burst, then the memory read back without new writes | 9.2–9.4: B's overshoot, F's pause |
//! | Loading screens | play 10, 8, 14, 9, 12 s; idle 14, 18, 12, 20, 16 s (B's transitions); memory read back after each pause | 9.2, 13.3 |
//! | Heavy load | full load with memory traffic | 9.1 |
//! | Memory traffic | the whole memory buffer written and read back, passes alternating, frames with memory reads between | 5.1, 9.3 |
//! | Cold start | idle to cool down, 6 s at 35 %, then full | 7.2: A's cold check |
//! | Rendered game at 60, 144, 240 fps | the frames above, each frame's work a rendered scene (rasterizer, textures, depth test, blending, two render targets) | 9.3: owner's addition, what games stress beyond compute |
//! | Rendered spikes, rendered full load | the spikes and the heavy load above, rendered | 9.2, 9.3 |
//! | Ray tracing | 6 s of traced frames back to back, then 6 s at 60 fps, repeated (where the card traces rays) | 9.3, 9.2: C's path-traced run |
//! | Heat soak | full power until the card's temperature stops rising (the run's controller ends it) | 7.2, 9.4: hot results |
//! | Full power | the load meant to reach the card's power limit (`power.rs`), back to back | 9.5: where a demanding game runs |
//!
//! [`StepKind::work`] says what does a step's busy time: the compute load, the
//! rendered scene or the traced rays ([`Work`]); the pattern is the same.
//!
//! Every frame's work is drawn from a seeded generator ([`FramePlan`]), so a run
//! with the same seed does the same again.

use crate::rng::Rng;
use serde::{Deserialize, Serialize};

/// A step's pattern.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepKind {
    WarmUp,
    #[serde(rename = "frames_60")]
    Frames60,
    #[serde(rename = "frames_144")]
    Frames144,
    #[serde(rename = "frames_240")]
    Frames240,
    Medium,
    Spikes,
    Ramp,
    BurstAfterIdle,
    Loading,
    Heavy,
    Memory,
    ColdStart,
    /// The user plays a real game (Quake II RTX) while the readings and the crash
    /// watcher record; the worker runs no load of its own. Only the automatic
    /// tuning offers it, so it isn't in [`StepKind::ALL`].
    Game,
    #[serde(rename = "scene_60")]
    Scene60,
    #[serde(rename = "scene_144")]
    Scene144,
    #[serde(rename = "scene_240")]
    Scene240,
    SceneSpikes,
    SceneFull,
    RayTrace,
    /// Full power until the card's temperature stops rising: the run's
    /// controller ends it when it has settled; its length is the most it runs.
    HeatSoak,
    /// The full-power load (`power.rs`): the one meant to reach the card's power
    /// limit. The automatic tuning measures work and power with it.
    Power,
}

/// What does a step's busy time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Work {
    /// The self-checking compute jobs (and the memory check where the pattern has it).
    Compute,
    /// The rendered scene: the graphics pipeline, checked frame by frame.
    Scene,
    /// Rays traced through a fixed scene (ray queries), checked frame by frame.
    Rays,
}

impl Work {
    pub const ALL: [Work; 3] = [Work::Compute, Work::Scene, Work::Rays];

    pub fn id(self) -> &'static str {
        match self {
            Work::Compute => "compute",
            Work::Scene => "scene",
            Work::Rays => "rays",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Work::Compute => "Compute",
            Work::Scene => "Rendering",
            Work::Rays => "Ray tracing",
        }
    }
}

impl StepKind {
    pub const ALL: [StepKind; 20] = [
        StepKind::WarmUp,
        StepKind::Frames60,
        StepKind::Frames144,
        StepKind::Frames240,
        StepKind::Medium,
        StepKind::Spikes,
        StepKind::Ramp,
        StepKind::BurstAfterIdle,
        StepKind::Loading,
        StepKind::Heavy,
        StepKind::Memory,
        StepKind::ColdStart,
        StepKind::Scene60,
        StepKind::Scene144,
        StepKind::Scene240,
        StepKind::SceneSpikes,
        StepKind::SceneFull,
        StepKind::RayTrace,
        StepKind::HeatSoak,
        StepKind::Power,
    ];

    /// What does its busy time.
    pub fn work(self) -> Work {
        match self {
            StepKind::Scene60
            | StepKind::Scene144
            | StepKind::Scene240
            | StepKind::SceneSpikes
            | StepKind::SceneFull => Work::Scene,
            StepKind::RayTrace => Work::Rays,
            _ => Work::Compute,
        }
    }

    /// Whether it runs the full-power load (`power.rs`).
    pub fn full_power(self) -> bool {
        matches!(self, StepKind::WarmUp | StepKind::HeatSoak | StepKind::Power)
    }

    /// The compute step whose pattern a rendered step follows (itself for the others).
    pub fn shape(self) -> StepKind {
        match self {
            StepKind::Scene60 => StepKind::Frames60,
            StepKind::Scene144 => StepKind::Frames144,
            StepKind::Scene240 => StepKind::Frames240,
            StepKind::SceneSpikes => StepKind::Spikes,
            StepKind::SceneFull => StepKind::Heavy,
            k => k,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            StepKind::WarmUp => "warm_up",
            StepKind::Frames60 => "frames_60",
            StepKind::Frames144 => "frames_144",
            StepKind::Frames240 => "frames_240",
            StepKind::Medium => "medium",
            StepKind::Spikes => "spikes",
            StepKind::Ramp => "ramp",
            StepKind::BurstAfterIdle => "burst_after_idle",
            StepKind::Loading => "loading",
            StepKind::Heavy => "heavy",
            StepKind::Memory => "memory",
            StepKind::ColdStart => "cold_start",
            StepKind::Game => "game",
            StepKind::Scene60 => "scene_60",
            StepKind::Scene144 => "scene_144",
            StepKind::Scene240 => "scene_240",
            StepKind::SceneSpikes => "scene_spikes",
            StepKind::SceneFull => "scene_full",
            StepKind::RayTrace => "ray_trace",
            StepKind::HeatSoak => "heat_soak",
            StepKind::Power => "power",
        }
    }

    pub fn parse(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.id() == id)
    }

    /// Its name on the page.
    pub fn name(self) -> &'static str {
        match self {
            StepKind::WarmUp => "Warm-up",
            StepKind::Frames60 => "Game at 60 fps",
            StepKind::Frames144 => "Game at 144 fps",
            StepKind::Frames240 => "Game at 240 fps",
            StepKind::Medium => "Medium load",
            StepKind::Spikes => "Sudden spikes",
            StepKind::Ramp => "Partial-load ramp",
            StepKind::BurstAfterIdle => "Bursts after idle",
            StepKind::Loading => "Loading screens",
            StepKind::Heavy => "Heavy load",
            StepKind::Memory => "Memory traffic",
            StepKind::ColdStart => "Cold start",
            StepKind::Game => "Real game",
            StepKind::Scene60 => "Rendered game at 60 fps",
            StepKind::Scene144 => "Rendered game at 144 fps",
            StepKind::Scene240 => "Rendered game at 240 fps",
            StepKind::SceneSpikes => "Rendered spikes",
            StepKind::SceneFull => "Rendering at full load",
            StepKind::RayTrace => "Ray tracing",
            StepKind::HeatSoak => "Heat soak",
            StepKind::Power => "Full power",
        }
    }

    /// What it does, in a sentence.
    pub fn about(self) -> &'static str {
        match self {
            StepKind::WarmUp => "Full power, so the card is warm and its clocks have settled before the other steps.",
            StepKind::Frames60 => "One frame of work every 16.7 ms, more in some frames and less in others, with now and then a heavy frame, like a game capped at 60 fps.",
            StepKind::Frames144 => "Frames every 6.9 ms with work that changes from frame to frame, like a game at 144 fps.",
            StepKind::Frames240 => "Short frames every 4.2 ms, like a fast shooter at 240 fps.",
            StepKind::Medium => "40 to 60 % load, where cards often boost highest.",
            StepKind::Spikes => "Short full-load spikes after pauses, then longer pulses between full and light load.",
            StepKind::Ramp => "Part of the chip, then more of it, then all: errors can show while only part of the chip draws current.",
            StepKind::BurstAfterIdle => "15 s idle so the card drops to its low clocks, then a sudden burst, which runs at the top clocks for a moment.",
            StepKind::Loading => "Play, then pause as on a loading screen, long enough for the card to drop its clocks, then play again; memory is read back after each pause.",
            StepKind::Heavy => "Steady full load with memory traffic.",
            StepKind::Memory => "The test's video memory written and read back over and over, with frames that read memory between.",
            StepKind::ColdStart => "The load stops so the card cools down, then starts light and goes to full: a cool card runs higher clocks.",
            StepKind::Game => "You play a real game while Candela records the card's clocks, voltage and any driver reset; the test runs no load of its own.",
            StepKind::Scene60 => "A rendered scene like a game's (many textured triangles, depth test, blending, two render targets) every 16.7 ms, the work changing from frame to frame; every frame is checked against the card's own picture at the start.",
            StepKind::Scene144 => "Rendered frames every 6.9 ms, like a game at 144 fps, each one checked.",
            StepKind::Scene240 => "Short rendered frames every 4.2 ms, like a fast shooter at 240 fps, each one checked.",
            StepKind::SceneSpikes => "Short bursts of rendering after pauses, then longer pulses between full and light rendering.",
            StepKind::SceneFull => "Rendering as fast as the card can, like a game without a frame cap: rasterizer, texture units and blending all at work.",
            StepKind::RayTrace => "Rays traced through a fixed scene, back to back and then at 60 fps, every picture checked; on cards without ray tracing the compute load runs instead.",
            StepKind::HeatSoak => "Full power until the card's temperature stops rising, so the steps after it test a card as hot as a long game makes it.",
            StepKind::Power => "The heaviest load: it takes the card to its power limit, as a demanding game does, so the clock settles where such a game runs.",
        }
    }

    /// Its length when run on its own, seconds.
    pub fn default_seconds(self) -> u32 {
        match self {
            StepKind::WarmUp => 30,
            StepKind::BurstAfterIdle => 72,
            StepKind::Loading => 90,
            StepKind::ColdStart => 45,
            StepKind::HeatSoak => 480,
            _ => 60,
        }
    }

    /// The shortest it may run, seconds: room for one whole cycle of its pattern.
    pub fn min_seconds(self) -> u32 {
        match self {
            StepKind::BurstAfterIdle => 19,
            StepKind::Loading => 25,
            StepKind::ColdStart => 35,
            StepKind::Spikes | StepKind::SceneSpikes => 15,
            StepKind::RayTrace => 12,
            StepKind::HeatSoak => 60,
            _ => 5,
        }
    }
}

/// The longest a single step may run, seconds.
pub const MAX_STEP_SECONDS: u32 = 900;

/// A run of several steps.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Preset {
    Quick,
    Thorough,
}

impl Preset {
    pub const ALL: [Preset; 2] = [Preset::Quick, Preset::Thorough];

    pub fn id(self) -> &'static str {
        match self {
            Preset::Quick => "quick",
            Preset::Thorough => "thorough",
        }
    }

    pub fn parse(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.id() == id)
    }

    pub fn name(self) -> &'static str {
        match self {
            Preset::Quick => "Quick",
            Preset::Thorough => "Thorough",
        }
    }

    /// Its steps and their lengths in seconds.
    pub fn steps(self) -> Vec<(StepKind, u32)> {
        use StepKind::*;
        match self {
            Preset::Quick => vec![
                (WarmUp, 20),
                (Frames60, 30),
                (Frames144, 25),
                (Frames240, 25),
                (Medium, 30),
                (Spikes, 30),
                (BurstAfterIdle, 36),
                (Loading, 40),
                (Heavy, 25),
                (Power, 30),
                (Memory, 20),
            ],
            Preset::Thorough => vec![
                (WarmUp, 60),
                (Frames60, 120),
                (Frames144, 120),
                (Frames240, 120),
                (Medium, 150),
                (Spikes, 120),
                (Ramp, 90),
                (BurstAfterIdle, 150),
                (Loading, 180),
                (Heavy, 90),
                (Power, 120),
                (Memory, 120),
                (Scene60, 120),
                (Scene144, 90),
                (Scene240, 60),
                (SceneSpikes, 90),
                (SceneFull, 120),
                (RayTrace, 90),
                (ColdStart, 60),
            ],
        }
    }

    /// Seconds of load (setup and the reference come on top).
    pub fn seconds(self) -> u32 {
        self.steps().iter().map(|s| s.1).sum()
    }
}

/// One stretch of a step.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Phase {
    /// No work at all (not even a 5 % floor, which kept a GPU near 40 W instead
    /// of idle: description 9.2, A).
    Idle { ms: u32 },
    /// `duty` of each `window_ms` busy; `duty` 1 is full load with several
    /// dispatches queued so the card never waits.
    Steady { ms: u32, duty: f32, window_ms: f32, gather: bool },
    /// Frames at `fps`: each frame's work is a share of its period between
    /// `busy_lo` and `busy_hi`, or now and then a heavy frame of `spike_scale`
    /// periods; `gather_chance` of frames read memory.
    Frames {
        ms: u32,
        fps: f32,
        busy_lo: f32,
        busy_hi: f32,
        spike_chance: f32,
        spike_scale: f32,
        gather_chance: f32,
        seed: u64,
    },
    /// Dispatches over `fraction` of the grid, back to back.
    Fraction { ms: u32, fraction: f32 },
    /// The full-power load, back to back.
    Power { ms: u32 },
    /// The memory buffer written with a new pass and read back, over and over,
    /// with frames that read memory between.
    Memory { ms: u32 },
    /// The memory read back against the pattern already there, with nothing
    /// written since (after a pause: did it hold while the clocks dropped?).
    Retention,
}

impl Phase {
    pub fn ms(&self) -> u32 {
        match self {
            Phase::Idle { ms }
            | Phase::Steady { ms, .. }
            | Phase::Frames { ms, .. }
            | Phase::Fraction { ms, .. }
            | Phase::Power { ms }
            | Phase::Memory { ms } => *ms,
            Phase::Retention => 0,
        }
    }

    fn with_ms(&self, ms: u32) -> Phase {
        let mut p = self.clone();
        match &mut p {
            Phase::Idle { ms: m }
            | Phase::Steady { ms: m, .. }
            | Phase::Frames { ms: m, .. }
            | Phase::Fraction { ms: m, .. }
            | Phase::Power { ms: m }
            | Phase::Memory { ms: m } => *m = ms,
            Phase::Retention => {}
        }
        p
    }

    /// A word for the live view.
    pub fn word(&self) -> &'static str {
        match self {
            Phase::Idle { .. } => "idle",
            Phase::Steady { duty, .. } if *duty >= 1.0 => "full load",
            Phase::Steady { .. } => "light load",
            Phase::Frames { .. } => "frames",
            Phase::Fraction { .. } => "part of the chip",
            Phase::Power { .. } => "full power",
            Phase::Memory { .. } => "memory",
            Phase::Retention => "memory check",
        }
    }
}

/// B's transitions (description 9.2, 13.3): play, then idle, seconds.
pub const TRANSITIONS_ON_S: [u32; 5] = [10, 8, 14, 9, 12];
pub const TRANSITIONS_OFF_S: [u32; 5] = [14, 18, 12, 20, 16];
/// B's excursions: ms full, ms idle.
pub const EXCURSION_MS: (u32, u32) = (250, 1250);
/// C's pulses: ms full, ms at [`PULSE_LOW`] of the grid.
pub const PULSE_MS: (u32, u32) = (4000, 3000);
pub const PULSE_LOW: f32 = 0.125;
/// A's light level and cold-check start.
pub const LIGHT: f32 = 0.35;
/// The idle before a burst (F's pause after pre-heat).
pub const BURST_IDLE_MS: u32 = 15_000;
pub const BURST_MS: u32 = 3_000;
/// Ray tracing: traced frames back to back, then at 60 fps, ms.
pub const RAYS_FULL_MS: u32 = 6_000;
pub const RAYS_FRAMES_MS: u32 = 6_000;

fn full(ms: u32, gather: bool) -> Phase {
    Phase::Steady { ms, duty: 1.0, window_ms: 100.0, gather }
}

fn frames(ms: u32, fps: f32, lo: f32, hi: f32, spike: f32, scale: f32, seed: u64) -> Phase {
    Phase::Frames {
        ms,
        fps,
        busy_lo: lo,
        busy_hi: hi,
        spike_chance: spike,
        spike_scale: scale,
        gather_chance: 0.5,
        seed,
    }
}

/// Repeats `cycle` until `total` ms, cutting the last phase short; a
/// [`Phase::Retention`] right after a phase that was cut stays.
fn fill_to(total: u32, cycle: &[Phase]) -> Vec<Phase> {
    let mut out = Vec::new();
    let mut at = 0u32;
    if cycle.iter().all(|p| p.ms() == 0) {
        return out;
    }
    'outer: loop {
        for p in cycle {
            if at >= total {
                break 'outer;
            }
            let ms = p.ms().min(total - at);
            if p.ms() == 0 {
                out.push(p.clone());
                continue;
            }
            out.push(p.with_ms(ms));
            at += ms;
        }
    }
    out
}

/// The phases of step `kind` over `seconds`, its frames seeded from `seed`:
/// the same for the same seed, and a longer step begins with a shorter one's.
pub fn phases(kind: StepKind, seconds: u32, seed: u64) -> Vec<Phase> {
    let total = seconds.saturating_mul(1000);
    let mut rng = Rng::new(seed ^ 0x5EED_0000 ^ kind as u64);
    let mut next_seed = || rng.next_u64();
    match kind.shape() {
        StepKind::RayTrace => fill_to(
            total,
            &[full(RAYS_FULL_MS, false), frames(RAYS_FRAMES_MS, 60.0, 0.5, 0.9, 0.03, 2.2, next_seed())],
        ),
        StepKind::Heavy => vec![full(total, true)],
        StepKind::Frames60 => vec![frames(total, 60.0, 0.35, 0.85, 0.03, 2.2, next_seed())],
        StepKind::Frames144 => vec![frames(total, 144.0, 0.4, 0.9, 0.03, 2.5, next_seed())],
        StepKind::Frames240 => vec![frames(total, 240.0, 0.45, 0.95, 0.02, 3.0, next_seed())],
        StepKind::Medium => {
            vec![Phase::Frames {
                ms: total,
                fps: 60.0,
                busy_lo: 0.4,
                busy_hi: 0.6,
                spike_chance: 0.0,
                spike_scale: 1.0,
                gather_chance: 0.3,
                seed: next_seed(),
            }]
        }
        StepKind::Spikes => {
            // Half the time B's excursions, half C's pulses, in blocks.
            let mut cycle = Vec::new();
            for _ in 0..10 {
                cycle.push(full(EXCURSION_MS.0, false));
                cycle.push(Phase::Idle { ms: EXCURSION_MS.1 });
            }
            for _ in 0..2 {
                cycle.push(full(PULSE_MS.0, true));
                cycle.push(Phase::Fraction { ms: PULSE_MS.1, fraction: PULSE_LOW });
            }
            fill_to(total, &cycle)
        }
        StepKind::Ramp => fill_to(
            total,
            &[
                Phase::Fraction { ms: 1000, fraction: 0.125 },
                Phase::Fraction { ms: 1000, fraction: 0.25 },
                Phase::Fraction { ms: 1000, fraction: 0.5 },
                full(3000, false),
            ],
        ),
        StepKind::BurstAfterIdle => fill_to(
            total,
            &[Phase::Idle { ms: BURST_IDLE_MS }, Phase::Retention, full(BURST_MS, true)],
        ),
        StepKind::Loading => {
            let mut cycle = Vec::new();
            for (on, off) in TRANSITIONS_ON_S.iter().zip(TRANSITIONS_OFF_S) {
                cycle.push(frames(on * 1000, 60.0, 0.6, 0.95, 0.03, 2.2, next_seed()));
                cycle.push(Phase::Idle { ms: off * 1000 });
                cycle.push(Phase::Retention);
            }
            fill_to(total, &cycle)
        }
        StepKind::Memory => vec![Phase::Memory { ms: total }],
        StepKind::WarmUp | StepKind::HeatSoak | StepKind::Power => vec![Phase::Power { ms: total }],
        StepKind::Game => vec![Phase::Idle { ms: total }],
        // `shape` maps every rendered step to the compute step it follows.
        StepKind::Scene60 | StepKind::Scene144 | StepKind::Scene240 | StepKind::SceneSpikes | StepKind::SceneFull => {
            vec![full(total, false)]
        }
        StepKind::ColdStart => {
            let light = 6000.min(total);
            let cool = total.saturating_sub(light + 4000).min(30_000);
            let rest = total.saturating_sub(cool + light);
            let mut out = vec![Phase::Idle { ms: cool }, Phase::Retention];
            out.push(Phase::Steady { ms: light, duty: LIGHT, window_ms: 100.0, gather: false });
            if rest > 0 {
                out.push(full(rest, true));
            }
            out
        }
    }
}

/// One frame of a [`Phase::Frames`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    /// When it should start, ms from the phase's start (a frame that starts late
    /// because the one before overran starts as soon as it can).
    pub start_ms: f64,
    /// GPU time it should take, ms.
    pub busy_ms: f64,
    pub gather: bool,
    /// A heavy frame that overruns its period (a hitch).
    pub spike: bool,
}

/// The frames of a [`Phase::Frames`], reproducible from its seed. The work drifts
/// slowly between the bounds, jumps now and then (a new scene, about every two
/// seconds), jitters from frame to frame, and has a rare heavy frame.
#[derive(Clone, Debug)]
pub struct FramePlan {
    period_ms: f64,
    lo: f64,
    hi: f64,
    spike_chance: f64,
    spike_scale: f64,
    gather_chance: f64,
    level: f64,
    rng: Rng,
    i: u64,
}

impl FramePlan {
    /// The plan of `phase`, or `None` when it isn't frames.
    pub fn of(phase: &Phase) -> Option<Self> {
        let Phase::Frames { fps, busy_lo, busy_hi, spike_chance, spike_scale, gather_chance, seed, .. } = phase else {
            return None;
        };
        let mut rng = Rng::new(*seed);
        let (lo, hi) = (f64::from(*busy_lo), f64::from(*busy_hi));
        let level = rng.range(lo, hi);
        Some(Self {
            period_ms: 1000.0 / f64::from(fps.max(1.0)),
            lo,
            hi,
            spike_chance: f64::from(*spike_chance),
            spike_scale: f64::from(*spike_scale),
            gather_chance: f64::from(*gather_chance),
            level,
            rng,
            i: 0,
        })
    }

    pub fn period_ms(&self) -> f64 {
        self.period_ms
    }
}

impl Iterator for FramePlan {
    type Item = Frame;

    fn next(&mut self) -> Option<Frame> {
        let fps = 1000.0 / self.period_ms;
        // A new scene about every two seconds; else a slow drift.
        if self.rng.chance(1.0 / (2.0 * fps)) {
            self.level = self.rng.range(self.lo, self.hi);
        } else {
            self.level = (self.level + self.rng.range(-0.02, 0.02)).clamp(self.lo, self.hi);
        }
        let spike = self.spike_chance > 0.0 && self.rng.chance(self.spike_chance);
        let share = if spike {
            self.spike_scale
        } else {
            (self.level * self.rng.range(0.9, 1.1)).clamp(self.lo, self.hi)
        };
        let gather = self.rng.chance(self.gather_chance);
        let frame = Frame {
            start_ms: self.i as f64 * self.period_ms,
            busy_ms: share * self.period_ms,
            gather,
            spike,
        };
        self.i += 1;
        Some(frame)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn total_ms(p: &[Phase]) -> u32 {
        p.iter().map(Phase::ms).sum()
    }

    #[test]
    fn every_step_fills_its_time_and_repeats_from_its_seed() {
        for kind in StepKind::ALL {
            for s in [kind.min_seconds(), 30, kind.default_seconds(), 181] {
                let p = phases(kind, s, 42);
                assert_eq!(total_ms(&p), s * 1000, "{kind:?} {s}");
                assert_eq!(p, phases(kind, s, 42));
                assert!(p.iter().all(|x| x.ms() > 0 || *x == Phase::Retention), "{kind:?}");
            }
            assert_eq!(StepKind::parse(kind.id()), Some(kind));
            assert_eq!(serde_json::to_value(kind).unwrap(), kind.id());
            assert!(!kind.name().is_empty() && kind.about().ends_with('.'));
            assert!(kind.min_seconds() <= kind.default_seconds());
        }
        // Frames differ by seed.
        assert_ne!(phases(StepKind::Frames60, 30, 1), phases(StepKind::Frames60, 30, 2));
    }

    #[test]
    fn rendered_steps_follow_the_compute_steps_patterns() {
        for (scene, compute) in [
            (StepKind::Scene60, StepKind::Frames60),
            (StepKind::Scene144, StepKind::Frames144),
            (StepKind::Scene240, StepKind::Frames240),
            (StepKind::SceneSpikes, StepKind::Spikes),
            (StepKind::SceneFull, StepKind::Heavy),
        ] {
            assert_eq!((scene.work(), scene.shape(), compute.work()), (Work::Scene, compute, Work::Compute));
            let a = phases(scene, 20, 5);
            let b = phases(compute, 20, 5);
            // The same shape (the frames' seeds differ by kind).
            assert_eq!(a.len(), b.len());
            assert!(a.iter().zip(&b).all(|(x, y)| x.ms() == y.ms() && x.word() == y.word()), "{scene:?}");
        }
        assert_eq!(StepKind::RayTrace.work(), Work::Rays);
        let r = phases(StepKind::RayTrace, 24, 1);
        assert!(matches!(r[0], Phase::Steady { ms: RAYS_FULL_MS, duty, .. } if duty == 1.0));
        assert!(matches!(r[1], Phase::Frames { ms: RAYS_FRAMES_MS, fps, .. } if fps == 60.0));
        for w in Work::ALL {
            assert!(!w.id().is_empty() && !w.name().is_empty());
        }
    }

    #[test]
    fn the_card_is_warmed_and_measured_at_full_power() {
        for k in StepKind::ALL {
            let all = phases(k, 90, 1).iter().all(|p| matches!(p, Phase::Power { .. }));
            assert_eq!(k.full_power(), all, "{k:?}");
            assert!(!all || k.work() == Work::Compute);
        }
        assert_eq!(phases(StepKind::HeatSoak, 90, 1), vec![Phase::Power { ms: 90_000 }]);
        for p in Preset::ALL {
            assert!(p.steps().iter().any(|(k, s)| *k == StepKind::Power && *s >= 30), "{p:?}");
        }
    }

    #[test]
    fn presets_last_about_five_and_thirty_five_minutes() {
        let q = Preset::Quick.seconds();
        let t = Preset::Thorough.seconds();
        assert!((270..=330).contains(&q), "{q}");
        assert!((1900..=2100).contains(&t), "{t}");
        // The thorough one renders and traces rays too (owner's addition, 9.3).
        let thorough: Vec<StepKind> = Preset::Thorough.steps().into_iter().map(|s| s.0).collect();
        for w in [Work::Scene, Work::Rays] {
            assert!(thorough.iter().any(|k| k.work() == w), "{w:?}");
        }
        for p in Preset::ALL {
            assert_eq!(Preset::parse(p.id()), Some(p));
            for (k, s) in p.steps() {
                assert!(s >= k.min_seconds() && s <= MAX_STEP_SECONDS, "{p:?} {k:?}");
            }
        }
        // The quick one has every game-like shape the owner asked for.
        let quick: Vec<StepKind> = Preset::Quick.steps().into_iter().map(|s| s.0).collect();
        for k in [StepKind::Frames60, StepKind::Frames144, StepKind::Frames240, StepKind::Spikes, StepKind::Loading, StepKind::Medium, StepKind::Heavy, StepKind::BurstAfterIdle, StepKind::Memory] {
            assert!(quick.contains(&k), "{k:?}");
        }
    }

    #[test]
    fn frame_periods_are_right() {
        for (kind, fps, period) in [
            (StepKind::Frames60, 60.0, 16.667),
            (StepKind::Frames144, 144.0, 6.944),
            (StepKind::Frames240, 240.0, 4.167),
        ] {
            let p = phases(kind, 10, 7);
            let plan = FramePlan::of(&p[0]).unwrap();
            assert!((plan.period_ms() - period).abs() < 0.001, "{kind:?}");
            let frames: Vec<Frame> = plan.take(fps as usize * 10).collect();
            for (i, f) in frames.iter().enumerate() {
                assert!((f.start_ms - i as f64 * 1000.0 / fps).abs() < 1e-6);
                let Phase::Frames { busy_lo, busy_hi, spike_scale, .. } = p[0] else { unreachable!() };
                if f.spike {
                    assert!((f.busy_ms - f64::from(spike_scale) * period).abs() < 0.01);
                    assert!(f.busy_ms > period, "a heavy frame overruns its period");
                } else {
                    assert!(f.busy_ms >= f64::from(busy_lo) * period - 1e-3 && f.busy_ms <= f64::from(busy_hi) * period + 1e-3);
                }
            }
            // The work really varies from frame to frame, and spikes happen.
            let distinct: std::collections::BTreeSet<u64> = frames.iter().map(|f| (f.busy_ms * 1000.0) as u64).collect();
            assert!(distinct.len() > frames.len() / 2);
            assert!(frames.iter().any(|f| f.spike));
            assert!(frames.iter().any(|f| f.gather) && frames.iter().any(|f| !f.gather));
        }
    }

    #[test]
    fn frames_repeat_from_the_seed() {
        let a: Vec<Frame> = FramePlan::of(&phases(StepKind::Frames144, 5, 3)[0]).unwrap().take(500).collect();
        let b: Vec<Frame> = FramePlan::of(&phases(StepKind::Frames144, 5, 3)[0]).unwrap().take(500).collect();
        let c: Vec<Frame> = FramePlan::of(&phases(StepKind::Frames144, 5, 4)[0]).unwrap().take(500).collect();
        assert_eq!(a, b);
        assert_ne!(a, c);
        let long: Vec<Frame> = FramePlan::of(&phases(StepKind::Frames144, 20, 3)[0]).unwrap().take(500).collect();
        assert_eq!(a, long, "a longer step begins with the same frames");
    }

    #[test]
    fn spikes_and_transitions_have_the_described_timings() {
        let p = phases(StepKind::Spikes, 29, 1);
        assert_eq!(p[0], Phase::Steady { ms: 250, duty: 1.0, window_ms: 100.0, gather: false });
        assert_eq!(p[1], Phase::Idle { ms: 1250 });
        assert!(p.contains(&Phase::Fraction { ms: 3000, fraction: 0.125 }));
        assert!(p.iter().any(|x| matches!(x, Phase::Steady { ms: 4000, .. })));
        let l = phases(StepKind::Loading, 500, 1);
        let on: Vec<u32> = l.iter().filter(|x| matches!(x, Phase::Frames { .. })).map(Phase::ms).take(5).collect();
        let off: Vec<u32> = l.iter().filter(|x| matches!(x, Phase::Idle { .. })).map(Phase::ms).take(5).collect();
        assert_eq!(on, vec![10_000, 8_000, 14_000, 9_000, 12_000]);
        assert_eq!(off, vec![14_000, 18_000, 12_000, 20_000, 16_000]);
        // Memory is read back after every pause, with nothing written between.
        for (i, x) in l.iter().enumerate() {
            if matches!(x, Phase::Idle { .. }) && i + 1 < l.len() {
                assert_eq!(l[i + 1], Phase::Retention);
            }
        }
        let b = phases(StepKind::BurstAfterIdle, 36, 1);
        assert_eq!(b[0], Phase::Idle { ms: 15_000 });
        assert_eq!(b[1], Phase::Retention);
        assert!(matches!(b[2], Phase::Steady { ms: 3000, duty, .. } if duty == 1.0));
        let c = phases(StepKind::ColdStart, 45, 1);
        assert!(matches!(c[0], Phase::Idle { ms } if ms >= 25_000));
        assert!(matches!(c[2], Phase::Steady { duty, .. } if duty == LIGHT));
    }
}
