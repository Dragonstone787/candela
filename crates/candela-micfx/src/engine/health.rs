//! Whether noise removal really works, not only whether it is switched on: an
//! effect that shows "on" while it does nothing (after start-up, wake or a
//! format change) is the worst kind of fault, because nothing tells the user.
//!
//! The host keeps one [`NoiseWatch`] per engine and asks it now and then (about
//! once a second) with the engine's [`Handle`]. It looks at what the handle and
//! the engine's noise stage report and finds:
//!
//! - a remover the build doesn't have ([`Problem::NotBuilt`]) or a rate it can't
//!   run at ([`Problem::WrongRate`]): said, nothing to rebuild;
//! - a remover whose model didn't load ([`Problem::LoadFailed`]) or that was
//!   never made ([`Problem::NotLoaded`]);
//! - a remover that never runs although the stage has sound
//!   ([`Problem::NotCalled`], after [`NOT_CALLED_FRAMES`]);
//! - a remover the stage took out of the sound because its output wasn't
//!   numbers ([`Problem::NotANumber`]) or was silence while the microphone had
//!   sound ([`Problem::SilentOutput`]);
//! - an engine that gets no sound while the host says sound comes
//!   ([`Problem::NoAudio`], after [`NO_AUDIO_MS`]).
//!
//! It rebuilds the remover itself (a new one, made on the host's settings
//! thread, replaces the old in the engine) and asks the host to rebuild the
//! engine for [`Problem::NoAudio`] (and for the host's own
//! [`Problem::EffectsFailed`], through [`NoiseWatch::engine_failed`]). Restarts
//! wait for each other: the first comes at once, the next after
//! [`FIRST_BACKOFF_MS`], each wait doubling to [`MAX_BACKOFF_MS`], and a minute
//! of working noise removal starts the waits over. It counts them and keeps the
//! last with its reason, which outlives the engine (the host keeps the watch).

use super::Handle;
use crate::engine::NoiseStatus;
pub use crate::health::{Action, Health, NoiseReport, Problem, Restart};
use crate::noise::{FRAME, Fault, RATE};
use crate::settings::NoiseMode;

/// Frames the stage gathers without the wanted remover running before it
/// counts as not called: 3 seconds.
pub const NOT_CALLED_FRAMES: u64 = 3 * (RATE as u64 / FRAME as u64);
/// Frames a new remover runs before it counts as working (its warm-up).
const STARTING_FRAMES: u64 = 10;
/// How long the engine may get no sound while the host says sound comes.
pub const NO_AUDIO_MS: u64 = 3000;
/// The wait after the first restart, and the longest.
pub const FIRST_BACKOFF_MS: u64 = 2000;
pub const MAX_BACKOFF_MS: u64 = 60_000;
/// How long noise removal must work before the waits start over.
pub const HEALTHY_RESET_MS: u64 = 60_000;

/// What the watch looks at, from the handle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Probe {
    /// The remover the settings ask for (`Off` for none).
    pub(crate) want: NoiseMode,
    pub(crate) status: NoiseStatus,
    /// The handle made it.
    pub(crate) made: bool,
    /// An update waits for the engine to pick it up.
    pub(crate) waiting: bool,
    /// Frames the noise stage gathered; frames the wanted remover ran; why the
    /// stage took it out, if it did.
    pub(crate) frames: u64,
    pub(crate) runs: u64,
    pub(crate) broken: Option<Fault>,
    /// Samples the engine processed.
    pub(crate) processed: u64,
}

/// What the watch decided, before acting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Decision {
    Report(Health, Option<Problem>),
    /// Restart for this problem: the remover, or the engine.
    Remover(Problem),
    Engine(Problem),
}

/// Watches one engine's noise removal; kept by the host across engines.
#[derive(Clone, Debug, Default)]
pub struct NoiseWatch {
    restarts: u32,
    last_restart: Option<Restart>,
    /// The wait after the next restart; no restart before `next_ms`.
    backoff_ms: u64,
    next_ms: u64,
    /// Since when noise removal has worked without a break.
    working_since: Option<u64>,
    /// The remover watched, and the stage's frames and its runs when the watch
    /// started on it (a new setting, a new remover, a new engine).
    base: Option<(NoiseMode, u64, u64)>,
    /// The engine's samples at the last check, and since when they haven't
    /// moved while sound was due.
    processed: Option<u64>,
    quiet_since: Option<u64>,
    last: Option<(Health, Option<Problem>)>,
}

impl NoiseWatch {
    pub fn new() -> NoiseWatch {
        NoiseWatch::default()
    }

    /// Looks at the engine behind `handle` at `now_ms` (`audio_due`: the host
    /// had sound for it since the last check), rebuilds its remover when that
    /// is the fix and the backoff allows, and says what it found and what the
    /// host should do.
    pub fn check(&mut self, handle: &mut Handle, now_ms: u64, audio_due: bool) -> (NoiseReport, Action) {
        let action = match self.decide(handle.probe(), now_ms, audio_due) {
            Decision::Report(..) => Action::None,
            Decision::Remover(p) => {
                self.restarted(now_ms, p);
                handle.rebuild_remover();
                Action::RebuiltRemover
            }
            Decision::Engine(p) => {
                self.restarted(now_ms, p);
                Action::RebuildEngine
            }
        };
        (self.report(), action)
    }

    /// The host's effects failed ([`Problem::EffectsFailed`]): whether to
    /// rebuild the engine now (counted as a restart), or wait.
    pub fn engine_failed(&mut self, now_ms: u64) -> bool {
        self.last = Some((Health::NotWorking, Some(Problem::EffectsFailed)));
        self.working_since = None;
        if now_ms < self.next_ms {
            return false;
        }
        self.restarted(now_ms, Problem::EffectsFailed);
        true
    }

    /// The host made a new engine: the watch starts over on it (its restarts
    /// and backoff stay).
    pub fn engine_replaced(&mut self) {
        self.base = None;
        self.processed = None;
        self.quiet_since = None;
    }

    /// The last findings.
    pub fn report(&self) -> NoiseReport {
        let (health, problem) = self.last.unwrap_or((Health::Off, None));
        NoiseReport { health, problem, restarts: self.restarts, last_restart: self.last_restart }
    }

    fn restarted(&mut self, now_ms: u64, problem: Problem) {
        self.restarts += 1;
        self.last_restart = Some(Restart { at_ms: now_ms, problem });
        self.backoff_ms = if self.backoff_ms == 0 { FIRST_BACKOFF_MS } else { (self.backoff_ms * 2).min(MAX_BACKOFF_MS) };
        self.next_ms = now_ms + self.backoff_ms;
        self.base = None;
        self.working_since = None;
    }

    /// A restart for `problem` if the backoff allows, else the report of it.
    fn restart(&self, problem: Problem, now_ms: u64, engine: bool) -> Decision {
        if now_ms < self.next_ms {
            Decision::Report(Health::NotWorking, Some(problem))
        } else if engine {
            Decision::Engine(problem)
        } else {
            Decision::Remover(problem)
        }
    }

    fn decide(&mut self, p: Probe, now_ms: u64, audio_due: bool) -> Decision {
        let decision = self.find(p, now_ms, audio_due);
        let found = match decision {
            Decision::Report(h, problem) => (h, problem),
            Decision::Remover(problem) | Decision::Engine(problem) => (Health::NotWorking, Some(problem)),
        };
        self.last = Some(found);
        if found.0 == Health::Working {
            let since = *self.working_since.get_or_insert(now_ms);
            if now_ms.saturating_sub(since) >= HEALTHY_RESET_MS {
                self.backoff_ms = 0;
            }
        } else if found.0 != Health::Starting {
            self.working_since = None;
        }
        decision
    }

    fn find(&mut self, p: Probe, now_ms: u64, audio_due: bool) -> Decision {
        // The engine's sound: still coming while the host had some for it?
        let moved = self.processed.is_none_or(|last| p.processed != last);
        self.processed = Some(p.processed);
        if moved || !audio_due {
            self.quiet_since = None;
        } else if self.quiet_since.is_none() {
            self.quiet_since = Some(now_ms);
        }
        if p.want == NoiseMode::Off {
            self.base = None;
            return Decision::Report(Health::Off, None);
        }
        match p.status {
            NoiseStatus::NotBuilt => return Decision::Report(Health::NotWorking, Some(Problem::NotBuilt)),
            NoiseStatus::WrongRate => return Decision::Report(Health::NotWorking, Some(Problem::WrongRate)),
            NoiseStatus::Failed => return self.restart(Problem::LoadFailed, now_ms, false),
            _ => {}
        }
        if !p.made {
            return self.restart(Problem::NotLoaded, now_ms, false);
        }
        if self.quiet_since.is_some_and(|since| now_ms.saturating_sub(since) >= NO_AUDIO_MS) {
            return self.restart(Problem::NoAudio, now_ms, true);
        }
        if p.waiting {
            // A new setting or remover on its way: look once the engine has it.
            self.base = None;
            return Decision::Report(Health::Starting, None);
        }
        match p.broken {
            Some(Fault::NotANumber) => return self.restart(Problem::NotANumber, now_ms, false),
            Some(Fault::Silent) => return self.restart(Problem::SilentOutput, now_ms, false),
            None => {}
        }
        let (frames0, runs0) = match self.base {
            Some((mode, f, r)) if mode == p.want && p.frames >= f && p.runs >= r => (f, r),
            _ => {
                self.base = Some((p.want, p.frames, p.runs));
                (p.frames, p.runs)
            }
        };
        let (frames, runs) = (p.frames - frames0, p.runs - runs0);
        if runs == 0 && frames >= NOT_CALLED_FRAMES {
            return self.restart(Problem::NotCalled, now_ms, false);
        }
        // Working: it has run past its warm-up, and runs on whatever sound came
        // since the watch started on it.
        if p.runs >= STARTING_FRAMES && (runs > 0 || frames == 0) {
            Decision::Report(Health::Working, None)
        } else {
            Decision::Report(Health::Starting, None)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn probe(want: NoiseMode) -> Probe {
        Probe {
            want,
            status: NoiseStatus::Running(want),
            made: true,
            waiting: false,
            frames: 0,
            runs: 0,
            broken: None,
            processed: 0,
        }
    }

    /// The probe after `frames` more frames of sound, the remover running on
    /// `runs` of them.
    fn after(p: Probe, frames: u64, runs: u64) -> Probe {
        Probe { frames: p.frames + frames, runs: p.runs + runs, processed: p.processed + frames * FRAME as u64, ..p }
    }

    #[test]
    fn a_remover_that_runs_works_and_one_that_is_off_is_off() {
        let mut w = NoiseWatch::new();
        let p = probe(NoiseMode::Strong);
        assert_eq!(w.decide(p, 0, false), Decision::Report(Health::Starting, None), "ready, no sound yet");
        let p = after(p, 5, 5);
        assert_eq!(w.decide(p, 1000, true), Decision::Report(Health::Starting, None), "warming up");
        let p = after(p, 100, 100);
        assert_eq!(w.decide(p, 2000, true), Decision::Report(Health::Working, None));
        // No sound for a while (no app records): still working.
        assert_eq!(w.decide(p, 60_000, false), Decision::Report(Health::Working, None));
        assert_eq!(w.decide(probe(NoiseMode::Off), 61_000, false), Decision::Report(Health::Off, None));
        assert_eq!(w.report().restarts, 0);
    }

    #[test]
    fn what_a_restart_cant_fix_is_only_said() {
        let mut w = NoiseWatch::new();
        for (status, problem) in [(NoiseStatus::NotBuilt, Problem::NotBuilt), (NoiseStatus::WrongRate, Problem::WrongRate)] {
            let p = Probe { status, ..probe(NoiseMode::Light) };
            assert_eq!(w.decide(p, 0, true), Decision::Report(Health::NotWorking, Some(problem)));
            assert!(!problem.restartable());
        }
        assert_eq!(w.report().restarts, 0);
    }

    #[test]
    fn a_broken_or_missing_remover_is_rebuilt_with_a_growing_wait() {
        let mut w = NoiseWatch::new();
        let failed = Probe { status: NoiseStatus::Failed, made: false, ..probe(NoiseMode::Strong) };
        // At once the first time, then after 2, 4, 8 … seconds, at most a minute.
        assert_eq!(w.decide(failed, 1000, true), Decision::Remover(Problem::LoadFailed));
        w.restarted(1000, Problem::LoadFailed);
        assert_eq!(w.decide(failed, 2000, true), Decision::Report(Health::NotWorking, Some(Problem::LoadFailed)));
        assert_eq!(w.decide(failed, 3000, true), Decision::Remover(Problem::LoadFailed));
        w.restarted(3000, Problem::LoadFailed);
        assert_eq!(w.decide(failed, 6999, true), Decision::Report(Health::NotWorking, Some(Problem::LoadFailed)));
        assert_eq!(w.decide(failed, 7000, true), Decision::Remover(Problem::LoadFailed));
        for _ in 0..10 {
            w.restarted(7000, Problem::LoadFailed);
        }
        assert_eq!(w.backoff_ms, MAX_BACKOFF_MS);
        let r = w.report();
        assert_eq!((r.restarts, r.last_restart), (12, Some(Restart { at_ms: 7000, problem: Problem::LoadFailed })));
        assert_eq!(r.health, Health::NotWorking);

        // Each fault of the stage, and a remover never made.
        let mut w = NoiseWatch::new();
        let p = after(probe(NoiseMode::Light), 200, 200);
        assert_eq!(w.decide(Probe { broken: Some(Fault::NotANumber), ..p }, 0, true), Decision::Remover(Problem::NotANumber));
        let mut w = NoiseWatch::new();
        assert_eq!(w.decide(Probe { broken: Some(Fault::Silent), ..p }, 0, true), Decision::Remover(Problem::SilentOutput));
        let mut w = NoiseWatch::new();
        assert_eq!(w.decide(Probe { made: false, ..p }, 0, true), Decision::Remover(Problem::NotLoaded));
        // While the new one is on its way, it's starting.
        assert_eq!(w.decide(Probe { waiting: true, broken: Some(Fault::Silent), ..p }, 10, true), Decision::Report(Health::Starting, None));
    }

    #[test]
    fn a_remover_that_never_runs_on_sound_is_not_called() {
        let mut w = NoiseWatch::new();
        let mut p = probe(NoiseMode::Strong);
        assert_eq!(w.decide(p, 0, true), Decision::Report(Health::Starting, None));
        p = after(p, NOT_CALLED_FRAMES - 1, 0);
        assert_eq!(w.decide(p, 2900, true), Decision::Report(Health::Starting, None));
        p = after(p, 1, 0);
        assert_eq!(w.decide(p, 3000, true), Decision::Remover(Problem::NotCalled));
        // Without sound the stage gathers no frames: never not called.
        let mut w = NoiseWatch::new();
        let p = probe(NoiseMode::Strong);
        for t in 0..100 {
            assert_eq!(w.decide(p, t * 1000, false), Decision::Report(Health::Starting, None));
        }
    }

    #[test]
    fn an_engine_without_sound_while_sound_comes_is_rebuilt() {
        let mut w = NoiseWatch::new();
        let p = after(probe(NoiseMode::Light), 300, 300);
        assert_eq!(w.decide(p, 0, true), Decision::Report(Health::Working, None));
        // The host has sound for it, the engine gets none (after a wake, say).
        assert_eq!(w.decide(p, 1000, true), Decision::Report(Health::Working, None));
        assert_eq!(w.decide(p, 3999, true), Decision::Report(Health::Working, None));
        assert_eq!(w.decide(p, 4000, true), Decision::Engine(Problem::NoAudio));
        w.restarted(4000, Problem::NoAudio);
        w.engine_replaced();
        // The new engine gets sound: working again.
        let fresh = after(probe(NoiseMode::Light), 50, 50);
        assert_eq!(w.decide(fresh, 5000, true), Decision::Report(Health::Working, None));
        // No sound and none due (nobody records): nothing wrong.
        let mut w = NoiseWatch::new();
        for t in 0..10 {
            assert_eq!(w.decide(p, t * 1000, false), Decision::Report(Health::Working, None));
        }
    }

    #[test]
    fn a_minute_of_working_starts_the_waits_over() {
        let mut w = NoiseWatch::new();
        let mut p = probe(NoiseMode::Strong);
        w.restarted(0, Problem::NotANumber);
        w.restarted(0, Problem::NotANumber);
        assert_eq!(w.backoff_ms, 2 * FIRST_BACKOFF_MS);
        for t in 1..=61 {
            p = after(p, 100, 100);
            assert_eq!(w.decide(p, t * 1000 + 10_000, true), Decision::Report(Health::Working, None));
        }
        assert_eq!(w.backoff_ms, 0);
        // The host's own failure goes through the same waits.
        assert!(w.engine_failed(100_000));
        assert!(!w.engine_failed(101_000));
        assert!(w.engine_failed(102_000));
        let r = w.report();
        assert_eq!((r.health, r.problem, r.restarts), (Health::NotWorking, Some(Problem::EffectsFailed), 4));
    }
}
