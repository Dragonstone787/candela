//! What a run did, step by step, as it is kept on disk: written **before** each
//! step starts and again when it ends (description 7.1 step 2, 7.3), so after a
//! crash, a frozen PC or a reboot the run still says which step was running, and
//! that step counts as unstable.
//!
//! The rules (description 5.3, 7.1 step 7):
//!
//! - wrong results, a lost device, a hang, a driver reset of this card the logs
//!   name, or a crash while the step ran (or while the load was set up):
//!   **fail**;
//! - stopped by the user, too hot, the card no longer the one expected, the load
//!   not running at all: **no verdict** (a wrong "fail" would blame the card for
//!   something that says nothing about it);
//! - otherwise **pass**.
//!
//! A run stops at its first failed step (description 7.2, B).

use crate::check::Errors;
use crate::coverage::{Coverage, Sample};
use crate::logs::{LogEvent, Vendor};
use crate::matching::{Matched, VkDevice};
use crate::pattern::{StepKind, Work};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// A step's or a run's state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// Not started yet.
    Waiting,
    /// Started and not ended: on disk, after a crash, this is the step that ran.
    Running,
    Pass,
    Fail,
    NoVerdict,
}

/// One step of a run.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StepRecord {
    pub kind: StepKind,
    pub seconds: u32,
    pub state: State,
    /// Why it failed or has no verdict, in words.
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub started_ms: Option<i64>,
    #[serde(default)]
    pub ended_ms: Option<i64>,
    /// The card as read just before the step started.
    #[serde(default)]
    pub start: Option<Sample>,
    #[serde(default)]
    pub errors: Errors,
    #[serde(default)]
    pub coverage: Coverage,
    /// Dispatches that ran.
    #[serde(default)]
    pub dispatches: u64,
    /// Share of the step the GPU spent on the load, %.
    #[serde(default)]
    pub busy_pct: Option<f64>,
    #[serde(default)]
    pub max_temp_c: Option<f64>,
    #[serde(default)]
    pub max_power_w: Option<f64>,
    /// The driver resets and faults of this card the logs named while it ran.
    #[serde(default)]
    pub events: Vec<LogEvent>,
    /// What else the logs named while it ran, tied to no card (a hardware
    /// error of some device, another driver's live dump): shown, and never a
    /// reason for the step to fail.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub other_events: Vec<LogEvent>,
    /// The automatic tuning: the values the card had for this step, in words
    /// ("core offset +45 MHz, clock limit 1950 MHz").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// What the step measured, for the tuning's comparisons: the compute work in
    /// millions of job steps per second (the full-power load's in millions of
    /// multiply-adds: only the same kind of step compares), the memory check's
    /// speed in GB/s, and the power, core clock and voltage averaged after its
    /// first seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub measured: Option<Measured>,
    /// The load that ran: compute, rendered frames or traced frames (a rendered
    /// or traced step on a card where that load couldn't run ran compute).
    #[serde(default = "compute_work")]
    pub work: Work,
    /// Rendered or traced frames drawn and checked.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub frames: u64,
    /// Why the step ran another load than its own, in words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

fn compute_work() -> Work {
    Work::Compute
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

/// A step's averages (see [`StepRecord::measured`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Measured {
    pub work_per_s: f64,
    #[serde(default)]
    pub mem_gbps: Option<f64>,
    #[serde(default)]
    pub power_w: Option<f64>,
    #[serde(default)]
    pub clock_mhz: Option<f64>,
    #[serde(default)]
    pub voltage_mv: Option<f64>,
    /// The card's power limit then, W, where it is stated in watts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub power_limit_w: Option<f64>,
    /// The card ran at its power limit (for most of the readings).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limited: Option<bool>,
}

/// Why a run ended, for what a page or a program must tell apart: `code` never
/// changes, `text` is for people.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Why {
    pub code: String,
    pub text: String,
}

impl Why {
    /// A pin of the power plug carried too much, or nothing.
    pub const PIN_CURRENT: &'static str = "pin_current";
}

impl StepRecord {
    pub fn new(kind: StepKind, seconds: u32) -> Self {
        Self {
            kind,
            seconds,
            state: State::Waiting,
            reason: None,
            started_ms: None,
            ended_ms: None,
            start: None,
            errors: Errors::default(),
            coverage: Coverage::default(),
            dispatches: 0,
            busy_pct: None,
            max_temp_c: None,
            max_power_w: None,
            events: Vec::new(),
            other_events: Vec::new(),
            label: None,
            measured: None,
            work: kind.work(),
            frames: 0,
            note: None,
        }
    }
}

/// How a step ended, as the run's controller saw it.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    /// The step ran its time.
    Done,
    /// The user stopped it.
    Stopped,
    /// A temperature limit: what and how hot.
    TooHot(String),
    /// The card is gone or another one is listed in its place.
    CardChanged(String),
    /// The load couldn't run (no Vulkan driver, setup failed): nothing learned.
    NotRun(String),
    /// The device was lost (Vulkan's lost-device result).
    DeviceLost(String),
    /// The worker stopped answering or a dispatch never finished.
    Hang(String),
    /// A rule of the automatic tuning stopped the step (the card ran at more
    /// voltage than it used at stock): why, in words. No verdict on stability.
    Guard(String),
    /// A pin of the power plug above its rating, or without current: which, and
    /// what to do. No verdict on the card.
    PinCurrent(String),
}

impl Outcome {
    /// The card was lost or stopped answering: the load is gone and no further
    /// step can run.
    pub fn is_lost(&self) -> bool {
        matches!(self, Outcome::DeviceLost(_) | Outcome::Hang(_))
    }
}

/// One run.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RunRecord {
    pub id: String,
    pub card_id: String,
    pub card_name: String,
    #[serde(default)]
    pub vendor: Option<Vendor>,
    /// `quick` or `thorough`, or none for a single step.
    #[serde(default)]
    pub preset: Option<String>,
    pub seed: u64,
    pub started_ms: i64,
    #[serde(default)]
    pub ended_ms: Option<i64>,
    /// The boot the run started in (Linux boot id, else the boot time), so a
    /// crash found later tells a reboot from a stopped service.
    #[serde(default)]
    pub boot: Option<String>,
    pub state: State,
    #[serde(default)]
    pub reason: Option<String>,
    /// Why it ended, where a page must know it by a code.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<Why>,
    pub steps: Vec<StepRecord>,
    #[serde(default)]
    pub device: Option<VkDevice>,
    #[serde(default)]
    pub matched: Option<Matched>,
    /// What Candela could read of the card's own settings when the run started
    /// (offsets, power limit): the results belong to them (description 12).
    #[serde(default)]
    pub settings: BTreeMap<String, f64>,
    #[serde(default)]
    pub notes: Vec<String>,
    /// The automatic tuning's goal (`efficient`, `balanced`, `faster`) when the
    /// run was one of its searches; its steps then fail on purpose at the edge.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tuning: Option<String>,
    /// The load is being set up on the card (calibration, memory, references):
    /// written before it starts and taken back once it is ready or gave up, so
    /// a PC that crashes meanwhile leaves it on disk ([`RunRecord::recover`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub preparing: bool,
}

impl RunRecord {
    pub fn new(id: String, card_id: String, card_name: String, preset: Option<String>, steps: Vec<StepRecord>, seed: u64, now_ms: i64) -> Self {
        Self {
            id,
            card_id,
            card_name,
            vendor: None,
            preset,
            seed,
            started_ms: now_ms,
            ended_ms: None,
            boot: None,
            state: State::Running,
            reason: None,
            why: None,
            steps,
            device: None,
            matched: None,
            settings: BTreeMap::new(),
            notes: Vec::new(),
            tuning: None,
            preparing: false,
        }
    }

    /// The load's setup failed on the card itself (`outcome`: the device lost,
    /// a hang) before any step ran: the first step that hasn't run takes it,
    /// and fails. Without steps (the automatic tuning adds its own later) the
    /// run's end says it. True when a step took it.
    pub fn fail_setup(&mut self, outcome: &Outcome, now_ms: i64) -> bool {
        let Some(i) = self.steps.iter().position(|s| s.state == State::Waiting) else { return false };
        self.open_step(i, now_ms, None);
        self.close_step(i, outcome, now_ms);
        true
    }

    /// Marks step `i` as running: save the record before the step's load starts.
    pub fn open_step(&mut self, i: usize, now_ms: i64, start: Option<Sample>) {
        let s = &mut self.steps[i];
        s.state = State::Running;
        s.started_ms = Some(now_ms);
        s.start = start;
    }

    /// The step running now.
    pub fn running_step(&self) -> Option<usize> {
        self.steps.iter().position(|s| s.state == State::Running)
    }

    /// Closes step `i` from how it ended and what was found; returns its state.
    pub fn close_step(&mut self, i: usize, outcome: &Outcome, now_ms: i64) -> State {
        let s = &mut self.steps[i];
        s.ended_ms = Some(now_ms);
        let faults: Vec<&LogEvent> = s.events.iter().filter(|e| e.is_fault()).collect();
        let (state, reason) = match outcome {
            Outcome::DeviceLost(why) => (State::Fail, Some(format!("the device was lost: {why}"))),
            Outcome::Hang(why) => (State::Fail, Some(format!("the card stopped answering: {why}"))),
            _ if s.errors.any() => (State::Fail, Some(errors_text(&s.errors))),
            _ if !faults.is_empty() => (State::Fail, Some(format!("the driver logged a fault: {}", faults[0].summary()))),
            Outcome::Done if s.dispatches == 0 && s.kind != StepKind::Game => (State::NoVerdict, Some("the load didn't run".into())),
            Outcome::Done => (State::Pass, None),
            Outcome::Stopped => (State::NoVerdict, Some("stopped".into())),
            Outcome::TooHot(what) => (State::NoVerdict, Some(format!("too hot: {what}"))),
            Outcome::CardChanged(what) => (State::NoVerdict, Some(what.clone())),
            Outcome::NotRun(what) | Outcome::Guard(what) | Outcome::PinCurrent(what) => (State::NoVerdict, Some(what.clone())),
        };
        s.state = state;
        s.reason = reason;
        state
    }

    /// Ends the run: failed if a step failed, passed if every step passed, else
    /// no verdict (with the passed steps kept).
    pub fn finish(&mut self, now_ms: i64) {
        self.ended_ms = Some(now_ms);
        if let Some(i) = self.running_step() {
            // Never left open by a clean end.
            self.steps[i].state = State::NoVerdict;
            self.steps[i].ended_ms = Some(now_ms);
        }
        let failed = self.steps.iter().find(|s| s.state == State::Fail);
        let passed = self.steps.iter().filter(|s| s.state == State::Pass).count();
        (self.state, self.reason) = if let Some(f) = failed {
            (State::Fail, Some(format!("{} failed: {}", f.kind.name(), f.reason.as_deref().unwrap_or("unstable"))))
        } else if passed == self.steps.len() {
            (State::Pass, None)
        } else {
            let why = self.steps.iter().find_map(|s| (s.state == State::NoVerdict).then_some(s.reason.clone()).flatten());
            (State::NoVerdict, Some(match why {
                Some(w) => format!("{passed} of {} steps passed, then: {w}", self.steps.len()),
                None => format!("{passed} of {} steps passed", self.steps.len()),
            }))
        };
    }

    /// After a start of the service: a run left open is over. Its step that was
    /// running (written before it started) failed, unstable: the PC restarted or
    /// Candela stopped while it ran (description 7.3; the marker could also come
    /// from a power cut or a forced kill, which the reason says). True when
    /// something changed.
    pub fn recover(&mut self, now_ms: i64, boot_now: Option<&str>) -> bool {
        if self.state != State::Running {
            return false;
        }
        let rebooted = match (self.boot.as_deref(), boot_now) {
            (Some(a), Some(b)) => a != b,
            _ => false,
        };
        // The setup runs the load too (calibration, the memory pattern, the
        // references): a PC that went down then is as unstable as in a step.
        let preparing = std::mem::take(&mut self.preparing) && self.running_step().is_none();
        let during_setup = if rebooted {
            "unstable: the PC restarted or froze while the load was being set up (or the power went off)"
        } else {
            "unstable: the test ended while the load was being set up (the graphics driver or Candela stopped)"
        };
        if preparing && let Some(i) = self.steps.iter().position(|s| s.state == State::Waiting) {
            let s = &mut self.steps[i];
            s.state = State::Fail;
            s.reason = Some(during_setup.into());
            s.ended_ms = Some(now_ms);
        } else if let Some(i) = self.running_step() {
            let s = &mut self.steps[i];
            s.state = State::Fail;
            s.reason = Some(if rebooted {
                "unstable: the PC restarted or froze while this step ran (or the power went off)".into()
            } else {
                "unstable: the test ended while this step ran (the graphics driver or Candela stopped)".into()
            });
            s.ended_ms = s.ended_ms.or(Some(now_ms));
        }
        self.finish(self.ended_ms.unwrap_or(now_ms));
        // A run without steps yet (the automatic tuning's, before its first).
        if preparing && self.state != State::Fail {
            self.state = State::Fail;
            self.reason = Some(during_setup.into());
        }
        true
    }

    /// The whole run's coverage: its steps' together.
    pub fn coverage(&self) -> Coverage {
        let mut c = Coverage::default();
        for s in &self.steps {
            c.merge(&s.coverage);
        }
        c
    }

    pub fn errors(&self) -> Errors {
        let mut e = Errors::default();
        for s in &self.steps {
            e.add(&s.errors);
        }
        e
    }

    /// The time each load ran (steps that ran, by the load they ran), the
    /// frames drawn, and the steps that ran another load than their own.
    pub fn loads(&self) -> Vec<LoadShare> {
        Work::ALL
            .iter()
            .map(|&work| {
                let ran = self.steps.iter().filter(|s| s.work == work && s.started_ms.is_some());
                LoadShare {
                    work,
                    name: work.name(),
                    seconds: ran.clone().map(|s| (s.ended_ms.unwrap_or(s.started_ms.unwrap_or(0)) - s.started_ms.unwrap_or(0)).max(0) as f64 / 1000.0).sum(),
                    frames: ran.clone().map(|s| s.frames).sum(),
                    steps: ran.count(),
                    instead: self.steps.iter().filter(|s| s.kind.work() == work && s.work != work).count(),
                }
            })
            .collect()
    }
}

/// One load's part of a run ([`RunRecord::loads`]).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct LoadShare {
    pub work: Work,
    pub name: &'static str,
    pub seconds: f64,
    pub frames: u64,
    pub steps: usize,
    /// Its steps that ran the compute load instead (the card can't run it).
    pub instead: usize,
}

/// Wrong results in words.
pub fn errors_text(e: &Errors) -> String {
    let mut parts = Vec::new();
    if e.wrong_words > 0 {
        parts.push(format!("{} wrong result{}", e.wrong_words, if e.wrong_words == 1 { "" } else { "s" }));
    }
    if e.memory_words > 0 {
        parts.push(format!("{} memory word{} changed", e.memory_words, if e.memory_words == 1 { "" } else { "s" }));
    }
    if e.frame_words > 0 {
        parts.push(format!("{} wrong word{} in a picture", e.frame_words, if e.frame_words == 1 { "" } else { "s" }));
    }
    if e.reference > 0 {
        parts.push("the reference didn't repeat".into());
    }
    if parts.is_empty() { "errors".into() } else { parts.join(", ") }
}

/// A number with thousands separators: 1,845.
pub fn thousands(v: f64) -> String {
    let n = v.round() as i64;
    let digits = n.unsigned_abs().to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    if n < 0 { format!("-{out}") } else { out }
}

/// "at 1,845 MHz, 875 mV, 72 °C": where the card was, from what was read.
pub fn where_words(s: &Sample) -> Option<String> {
    let mut parts = Vec::new();
    if let Some(c) = s.clock_mhz {
        parts.push(format!("{} MHz", thousands(c)));
    }
    if let Some(v) = s.voltage_mv {
        parts.push(format!("{} mV", v.round()));
    }
    if let Some(t) = s.temp_c {
        parts.push(format!("{} °C", t.round()));
    }
    if let Some(p) = s.power_w {
        parts.push(format!("{} W", p.round()));
    }
    (!parts.is_empty()).then(|| format!("at {}", parts.join(", ")))
}

/// A driver reset or GPU fault seen in normal use (or during a test), with where
/// the card was just before.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CrashRecord {
    pub id: String,
    /// When it was logged, ms since 1970.
    pub at_ms: i64,
    /// `kernel log`, `NVML`, `Windows event log`, `test`.
    pub source: String,
    pub event: LogEvent,
    /// One line: "Crashed at 1,845 MHz, 875 mV, 72 °C while War Thunder ran".
    pub summary: String,
    #[serde(default)]
    pub card_id: Option<String>,
    #[serde(default)]
    pub card_name: Option<String>,
    /// The readings of the seconds before (oldest first).
    #[serde(default)]
    pub readings: Vec<Sample>,
    /// The last reading before the event.
    #[serde(default)]
    pub last: Option<Sample>,
    /// The game Candela knew was running.
    #[serde(default)]
    pub game: Option<String>,
    /// A test run and step running then.
    #[serde(default)]
    pub test: Option<String>,
    /// The log's own text.
    #[serde(default)]
    pub text: String,
    /// How many more times the same event came on the same card, each within a
    /// minute of the one before: kept as this one record.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub repeats: u64,
    /// When it came last, once it came again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_ms: Option<i64>,
}

/// How long after an event the same one is joined to its record, ms.
pub const JOIN_MS: i64 = 60_000;

impl CrashRecord {
    /// Joins `next` to this record when it is the same event on the same card,
    /// within [`JOIN_MS`] of the last time it came. Whether it did.
    pub fn join(&mut self, next: &CrashRecord) -> bool {
        let since = next.at_ms - self.last_ms.unwrap_or(self.at_ms);
        if self.event != next.event || self.card_id != next.card_id || !(0..=JOIN_MS).contains(&since) {
            return false;
        }
        self.repeats = self.repeats.saturating_add(1);
        self.last_ms = Some(next.at_ms);
        true
    }
}

/// The crash record's one line.
pub fn crash_summary(event: &LogEvent, last: Option<&Sample>, game: Option<&str>) -> String {
    let lead = if event.is_fault() { "Crashed" } else { "Recovered" };
    let at = last.and_then(where_words).map(|w| format!(" {w}")).unwrap_or_default();
    let during = game.map(|g| format!(" while {g} ran")).unwrap_or_default();
    format!("{lead}{at}{during}: {}", event.summary())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(kinds: &[StepKind]) -> RunRecord {
        let steps = kinds.iter().map(|k| StepRecord::new(*k, 30)).collect();
        let mut r = RunRecord::new("r1".into(), "nvml:GPU-1".into(), "RTX".into(), Some("quick".into()), steps, 7, 1000);
        r.boot = Some("boot-a".into());
        r
    }

    #[test]
    fn a_crash_mid_step_makes_that_step_unstable() {
        let mut r = run(&[StepKind::WarmUp, StepKind::Frames60, StepKind::Heavy]);
        r.open_step(0, 1000, None);
        r.steps[0].dispatches = 10;
        assert_eq!(r.close_step(0, &Outcome::Done, 2000), State::Pass);
        r.open_step(1, 2000, None);
        // The service stops here (what's on disk is this record); the PC restarts.
        let on_disk: RunRecord = serde_json::from_str(&serde_json::to_string(&r).unwrap()).unwrap();
        let mut after = on_disk.clone();
        assert!(after.recover(9000, Some("boot-b")));
        assert_eq!(after.steps[0].state, State::Pass, "a passed step stays passed");
        assert_eq!(after.steps[1].state, State::Fail);
        assert!(after.steps[1].reason.as_deref().unwrap().contains("restarted"));
        assert_eq!(after.steps[2].state, State::Waiting);
        assert_eq!(after.state, State::Fail);
        assert!(after.reason.as_deref().unwrap().starts_with("Game at 60 fps failed: unstable"));
        // Same boot: the driver or Candela stopped.
        let mut same = on_disk.clone();
        assert!(same.recover(9000, Some("boot-a")));
        assert!(same.steps[1].reason.as_deref().unwrap().contains("the test ended"));
        // A finished run is left alone.
        assert!(!after.recover(10_000, Some("boot-c")));
    }

    #[test]
    fn a_crash_while_the_load_is_set_up_is_unstable_too() {
        let mut r = run(&[StepKind::WarmUp, StepKind::Heavy]);
        r.preparing = true;
        let on_disk: RunRecord = serde_json::from_str(&serde_json::to_string(&r).unwrap()).unwrap();
        assert!(on_disk.preparing, "the marker is kept on disk");
        let mut after = on_disk.clone();
        assert!(after.recover(9000, Some("boot-b")));
        assert_eq!((after.state, after.steps[0].state, after.steps[1].state), (State::Fail, State::Fail, State::Waiting));
        assert!(after.steps[0].reason.as_deref().unwrap().contains("restarted or froze while the load was being set up"));
        assert!(!after.preparing);
        // The automatic tuning's run has no steps yet.
        let mut bare = run(&[]);
        bare.preparing = true;
        assert!(bare.recover(9000, Some("boot-a")));
        assert_eq!(bare.state, State::Fail);
        assert!(bare.reason.as_deref().unwrap().contains("the test ended while the load was being set up"));
        // Without the marker (a run saved before its setup began) nothing is known.
        let mut early = run(&[StepKind::WarmUp]);
        assert!(early.recover(9000, Some("boot-b")));
        assert_eq!(early.state, State::NoVerdict);
        // A device lost during the setup fails the first step, the rest don't run.
        let mut lost = run(&[StepKind::WarmUp, StepKind::Heavy]);
        assert!(lost.fail_setup(&Outcome::DeviceLost("while the load was set up: vkQueueSubmit".into()), 5));
        lost.finish(6);
        assert_eq!((lost.state, lost.steps[0].state, lost.steps[1].state), (State::Fail, State::Fail, State::Waiting));
        assert!(!run(&[]).fail_setup(&Outcome::Hang("x".into()), 5));
    }

    #[test]
    fn a_wrong_picture_fails_and_the_loads_are_counted() {
        let mut r = run(&[StepKind::Scene60, StepKind::RayTrace, StepKind::Heavy, StepKind::SceneFull]);
        r.open_step(0, 0, None);
        r.steps[0].frames = 900;
        r.steps[0].errors.frame_words = 1;
        assert_eq!(r.close_step(0, &Outcome::Done, 30_000), State::Fail);
        assert_eq!(r.steps[0].reason.as_deref(), Some("1 wrong word in a picture"));
        // The traced step ran compute on a card without ray tracing.
        r.open_step(1, 30_000, None);
        r.steps[1].work = Work::Compute;
        r.steps[1].note = Some("ran the compute load instead: no ray queries".into());
        r.close_step(1, &Outcome::Done, 60_000);
        r.open_step(2, 60_000, None);
        r.close_step(2, &Outcome::Done, 90_000);
        let back: RunRecord = serde_json::from_str(&serde_json::to_string(&r).unwrap()).unwrap();
        assert_eq!(back, r, "the loads are kept in the journal");
        let loads = r.loads();
        let of = |w: Work| loads.iter().find(|l| l.work == w).unwrap().clone();
        assert_eq!((of(Work::Compute).seconds, of(Work::Compute).steps), (60.0, 2));
        assert_eq!((of(Work::Scene).seconds, of(Work::Scene).frames, of(Work::Scene).steps), (30.0, 900, 1));
        assert_eq!((of(Work::Rays).steps, of(Work::Rays).instead), (0, 1));
        // A step that hasn't run counts nowhere.
        assert_eq!(of(Work::Scene).instead, 0);
    }

    #[test]
    fn wrong_results_fail_and_a_stop_gives_no_verdict() {
        let mut r = run(&[StepKind::Frames60, StepKind::Frames144]);
        r.open_step(0, 0, None);
        r.steps[0].dispatches = 100;
        r.steps[0].errors.wrong_words = 2;
        assert_eq!(r.close_step(0, &Outcome::Done, 1), State::Fail);
        assert_eq!(r.steps[0].reason.as_deref(), Some("2 wrong results"));
        // Errors fail the step even when the user stopped it.
        let mut s = run(&[StepKind::Frames60]);
        s.open_step(0, 0, None);
        s.steps[0].errors.memory_words = 1;
        assert_eq!(s.close_step(0, &Outcome::Stopped, 1), State::Fail);
        let mut t = run(&[StepKind::Frames60, StepKind::Heavy]);
        t.open_step(0, 0, None);
        t.steps[0].dispatches = 5;
        assert_eq!(t.close_step(0, &Outcome::Done, 1), State::Pass);
        t.open_step(1, 1, None);
        t.steps[1].dispatches = 5;
        assert_eq!(t.close_step(1, &Outcome::Stopped, 2), State::NoVerdict);
        t.finish(3);
        assert_eq!(t.state, State::NoVerdict);
        assert_eq!(t.reason.as_deref(), Some("1 of 2 steps passed, then: stopped"));
        assert_eq!(t.running_step(), None);
    }

    #[test]
    fn things_that_say_nothing_about_the_card_give_no_verdict() {
        for (o, want) in [
            (Outcome::TooHot("GPU 88 °C".into()), "too hot: GPU 88 °C"),
            (Outcome::CardChanged("the card is gone".into()), "the card is gone"),
            (Outcome::NotRun("no Vulkan driver".into()), "no Vulkan driver"),
        ] {
            let mut r = run(&[StepKind::Heavy]);
            r.open_step(0, 0, None);
            assert_eq!(r.close_step(0, &o, 1), State::NoVerdict);
            assert_eq!(r.steps[0].reason.as_deref(), Some(want));
        }
        // A step that ran no work at all.
        let mut r = run(&[StepKind::Heavy]);
        r.open_step(0, 0, None);
        assert_eq!(r.close_step(0, &Outcome::Done, 1), State::NoVerdict);
        // Losing the device or a hang: fail.
        let mut r = run(&[StepKind::Heavy]);
        r.open_step(0, 0, None);
        assert_eq!(r.close_step(0, &Outcome::DeviceLost("vkQueueSubmit".into()), 1), State::Fail);
        let mut r = run(&[StepKind::Heavy]);
        r.open_step(0, 0, None);
        assert_eq!(r.close_step(0, &Outcome::Hang("8 s without progress".into()), 1), State::Fail);
    }

    #[test]
    fn a_driver_fault_in_the_logs_fails_the_step_but_a_recovery_marker_alone_doesnt() {
        let mut r = run(&[StepKind::Heavy]);
        r.open_step(0, 0, None);
        r.steps[0].dispatches = 9;
        r.steps[0].events.push(LogEvent::AmdResetDone { pci: None, ok: true });
        assert_eq!(r.close_step(0, &Outcome::Done, 1), State::Pass);
        let mut r = run(&[StepKind::Heavy]);
        r.open_step(0, 0, None);
        r.steps[0].dispatches = 9;
        r.steps[0].events.push(LogEvent::NvidiaXid { pci: None, xid: 13, pid: None, process: None });
        assert_eq!(r.close_step(0, &Outcome::Done, 1), State::Fail);
        assert!(r.steps[0].reason.as_deref().unwrap().contains("Xid 13"));
    }

    #[test]
    fn crash_records_say_where_the_card_was() {
        let last = Sample { clock_mhz: Some(1845.0), voltage_mv: Some(875.0), temp_c: Some(72.0), ..Sample::default() };
        let e = LogEvent::Tdr { vendor: Some(Vendor::Nvidia), driver: Some("nvlddmkm".into()) };
        assert_eq!(
            crash_summary(&e, Some(&last), Some("War Thunder")),
            "Crashed at 1,845 MHz, 875 mV, 72 °C while War Thunder ran: NVIDIA: the display driver stopped answering and was recovered (TDR)"
        );
        assert_eq!(crash_summary(&e, None, None), "Crashed: NVIDIA: the display driver stopped answering and was recovered (TDR)");
        assert_eq!(thousands(1234567.0), "1,234,567");
        assert_eq!(thousands(999.0), "999");
    }
}
