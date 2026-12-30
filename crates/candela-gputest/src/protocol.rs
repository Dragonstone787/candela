//! What the service and the worker process say to each other: one JSON object
//! per line, commands on the worker's standard input, events on its standard
//! output (description 3.2: the load runs in a process of its own, so a lost
//! device or a driver reset ends only the worker).
//!
//! The service drives step by step: it writes its journal line, then sends
//! `step`; the worker runs it, reports a `tick` about four times a second and
//! `step_done` at its end, and waits for the next. A step the card didn't get
//! through (the device lost, a dispatch that never finished) ends with
//! `step_failed` instead: the failure and the step's counts in one line, so the
//! failure can't be read as another step's.

use crate::check::Errors;
use crate::matching::{CardIdentity, Matched, VkDevice};
use crate::pattern::{StepKind, Work};
use serde::{Deserialize, Serialize};

/// The hidden command-line word that starts the worker (`candela gpu-test-worker`).
pub const WORKER_ARG: &str = "gpu-test-worker";

/// Exit codes (description 5.4, C's): 0 nothing wrong, 1 setup or driver error,
/// 3 wrong results, 4 the GPU stopped answering or was lost.
pub const EXIT_OK: i32 = 0;
pub const EXIT_SETUP: i32 = 1;
pub const EXIT_UNSTABLE: i32 = 3;
pub const EXIT_LOST: i32 = 4;

/// To the worker.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum Command {
    /// List the Vulkan devices and quit.
    List,
    /// Open the card, size and calibrate the load and take the references.
    Start {
        card: CardIdentity,
        /// Use the CPU device (lavapipe): tests only.
        #[serde(default)]
        cpu: bool,
        seed: u64,
        /// A small load (tests on the CPU device).
        #[serde(default)]
        small: bool,
        /// Test only: flip one bit of one result now and then, to show the
        /// checker catches it.
        #[serde(default)]
        inject_flip: bool,
    },
    /// The full-power load's mix from now on ([`crate::power::UNREAD`] until told).
    Mix { mix: usize },
    Step { index: usize, kind: StepKind, seconds: u32 },
    /// Stop the running step (it ends with `step_done`, `stopped: true`).
    Stop,
    Quit,
}

/// How the load was set up.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Setup {
    /// Jobs in a full dispatch.
    pub capacity: u32,
    /// Steps per job.
    pub iters: u32,
    /// A full dispatch's time, ms.
    pub full_ms: f64,
    /// A full dispatch's time while it reads memory, ms.
    #[serde(default)]
    pub gather_ms: f64,
    /// The memory buffer, MiB.
    pub memory_mib: u64,
    /// Seeds with a reference.
    pub seeds: usize,
    /// Dispatches queued at most.
    pub in_flight: usize,
    /// The rendered load (`scene.rs`); `None`: the card can't run it here, and
    /// rendered steps run the compute load instead (`scene_note` says why).
    #[serde(default)]
    pub scene: Option<FrameSetup>,
    #[serde(default)]
    pub scene_note: Option<String>,
    /// The ray-traced load; `None`: the card doesn't trace rays here (or its
    /// pictures didn't repeat), and the ray tracing step runs the compute load
    /// instead (`rays_note` says why).
    #[serde(default)]
    pub rays: Option<FrameSetup>,
    #[serde(default)]
    pub rays_note: Option<String>,
    /// The full-power load's mixes ([`Command::Mix`] picks one); empty: the card
    /// can't run it here, and its steps run the heavy load instead
    /// (`power_note` says why).
    #[serde(default)]
    pub power: Vec<PowerSetup>,
    #[serde(default)]
    pub power_note: Option<String>,
}

/// How a mix of the full-power load was set up (`power.rs`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PowerSetup {
    /// Rounds per job.
    pub iters: u32,
    /// A dispatch's time, ms.
    pub ms: f64,
}

/// How a rendered or traced load was set up.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FrameSetup {
    pub width: u32,
    pub height: u32,
    /// Triangles per scene (rendering) or rays per pixel (ray tracing).
    pub detail: u32,
    /// One frame's time with its check, ms.
    pub frame_ms: f64,
    /// Pictures with a reference (each taken twice and compared, bit for bit).
    pub references: usize,
}

impl Setup {
    /// Why `work` can't run on this card, or `None` when it can.
    pub fn missing(&self, work: Work) -> Option<String> {
        match work {
            Work::Compute => None,
            Work::Scene if self.scene.is_none() => {
                Some(self.scene_note.clone().unwrap_or_else(|| "the card can't run the rendered load here".into()))
            }
            Work::Rays if self.rays.is_none() => {
                Some(self.rays_note.clone().unwrap_or_else(|| "the card doesn't trace rays here".into()))
            }
            _ => None,
        }
    }
}

/// Why the worker can't go on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FailKind {
    /// No Vulkan, no matching device, an allocation refused: nothing learned.
    Setup,
    /// The card matched no Vulkan device for sure.
    Refused,
    /// The device was lost.
    DeviceLost,
    /// A dispatch didn't finish in time.
    Hang,
    /// While the load was set up, the card gave different results for the same
    /// work (no reference repeated): wrong results before the first step.
    WrongResults,
}

/// From the worker.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "ev", rename_all = "snake_case")]
// `Ready` (with the setup) is the big one and comes once per run: an event is
// read from a line and handled at once, never kept in numbers.
#[allow(clippy::large_enum_variant)]
pub enum Event {
    Devices { devices: Vec<VkDevice> },
    Ready { device: VkDevice, matched: Matched, setup: Setup },
    /// While a step runs.
    Tick {
        index: usize,
        /// Since the step started, ms.
        t_ms: u64,
        /// What the pattern does now ("frames", "idle").
        phase: String,
        dispatches: u64,
        /// This step's so far.
        errors: Errors,
        /// The GPU's busy share per 100 ms since the last tick, %.
        trace: Vec<u8>,
    },
    StepDone {
        index: usize,
        errors: Errors,
        dispatches: u64,
        /// Share of the step the GPU spent on the load, %.
        busy_pct: f64,
        stopped: bool,
        /// The compute work done, in millions of job steps per second of the
        /// step: under full load it grows with the clock, so the automatic
        /// tuning compares it between values.
        #[serde(default)]
        work_per_s: f64,
        /// The memory check's speed: bytes written and read back per second
        /// while it ran, GB/s; `None` without a memory pass.
        #[serde(default)]
        mem_gbps: Option<f64>,
        /// What did the step's busy time: the step's own load, or the compute
        /// load in its place (`note` says why).
        #[serde(default = "compute")]
        work: Work,
        /// Rendered or traced pictures checked.
        #[serde(default)]
        frames: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        note: Option<String>,
    },
    /// A step ended on a failure (a lost device, a hang, a call refused): why,
    /// and what the step had counted until then. The worker ends after it.
    StepFailed {
        index: usize,
        kind: FailKind,
        message: String,
        errors: Errors,
        dispatches: u64,
        busy_pct: f64,
        #[serde(default = "compute")]
        work: Work,
        #[serde(default)]
        frames: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        note: Option<String>,
    },
    /// The worker can't go on, outside a step (or from a load that sends a
    /// step's failure alone).
    Failed { kind: FailKind, message: String },
}

fn compute() -> Work {
    Work::Compute
}

impl Event {
    /// One line to write.
    pub fn line(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| "{}".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_round_trip() {
        let c: Command = serde_json::from_str(r#"{"cmd":"step","index":2,"kind":"frames_144","seconds":30}"#).unwrap();
        assert_eq!(c, Command::Step { index: 2, kind: StepKind::Frames144, seconds: 30 });
        let s: Command = serde_json::from_str(r#"{"cmd":"start","card":{"vendor":4318,"device_id":null,"nvml_uuid":null,"pci":null,"luid":null},"seed":5}"#).unwrap();
        assert!(matches!(s, Command::Start { cpu: false, small: false, inject_flip: false, seed: 5, .. }));
        let e = Event::Tick { index: 0, t_ms: 250, phase: "frames".into(), dispatches: 3, errors: Errors::default(), trace: vec![50, 60] };
        assert_eq!(serde_json::from_str::<Event>(&e.line()).unwrap(), e);
        assert!(e.line().starts_with(r#"{"ev":"tick""#));
        // A step's end from an older worker: compute, no pictures.
        let d: Event = serde_json::from_str(r#"{"ev":"step_done","index":1,"errors":{"wrong_words":0,"copies_differ":0,"memory_words":0,"bits":0,"reference":0},"dispatches":5,"busy_pct":90.0,"stopped":false}"#).unwrap();
        assert!(matches!(d, Event::StepDone { work: Work::Compute, frames: 0, note: None, .. }));
        // A step that lost the device: one line with the failure and the counts.
        let f = Event::StepFailed {
            index: 3,
            kind: FailKind::DeviceLost,
            message: "vkQueueSubmit".into(),
            errors: Errors { wrong_words: 2, ..Errors::default() },
            dispatches: 40,
            busy_pct: 80.0,
            work: Work::Scene,
            frames: 40,
            note: None,
        };
        assert!(f.line().starts_with(r#"{"ev":"step_failed","index":3,"kind":"device_lost""#), "{}", f.line());
        assert_eq!(serde_json::from_str::<Event>(&f.line()).unwrap(), f);
    }

    #[test]
    fn a_setup_says_which_loads_are_missing() {
        let mut s = Setup { scene_note: Some("no graphics queue".into()), ..Setup::default() };
        assert_eq!(s.missing(Work::Compute), None);
        assert_eq!(s.missing(Work::Scene).as_deref(), Some("no graphics queue"));
        assert!(s.missing(Work::Rays).is_some());
        s.scene = Some(FrameSetup::default());
        assert_eq!(s.missing(Work::Scene), None);
    }
}
