//! What both kinds of a benchmark share while it runs: the reading twice a second
//! with everything that ends a run (heat, a voltage above what the card used at
//! stock, a pin of the power plug that carries too much, a card that went away, a
//! fault of its driver in the logs), the views of it, and its result.

use super::readings::{self, Gathered, on_card};
use super::results::{On, Outcome, State, Store};
use super::{Running, Stage};
use crate::gpu_test::cards::{self, Card, Limits};
use crate::gpu_test::control::{self, Live, Watch};
use crate::gpu_test::pins::Plugs;
use crate::gpu_test::samples::{GroupState, Log};
use crate::state::{AppState, lock};
use candela_gputest::coverage::Sample;
use candela_gputest::logs::Concern;
use candela_gputest::pattern::StepKind;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Readings missing one after the other until the card counts as gone.
const MISSING: u32 = 6;
/// The card's name is held against the list this often.
const NAME_EVERY: Duration = Duration::from_secs(2);

/// How a run ended.
#[derive(Clone, Debug, PartialEq)]
pub enum End {
    Done,
    Stopped,
    /// Why, in words.
    Failed(String),
}

/// A benchmark that runs, on its own thread.
pub struct Run {
    pub s: Arc<AppState>,
    pub card: Card,
    /// What is known of the result so far.
    pub result: Outcome,
    pub store: Store,
    pub stop: Arc<AtomicBool>,
    /// The test's view of a run: one for everything that uses the card.
    pub live: Arc<Mutex<Live>>,
    /// Its readings for the page's graph.
    pub log: Arc<Mutex<Log>>,
    pub limits: Limits,
    /// The power plugs whose pins are read, and why one of them ends the run.
    pub plugs: Plugs,
    pub pin_stop: Option<String>,
    /// Values the automatic tuning found are on the card: their voltage watch.
    pub watch: Option<Watch>,
    pub t0: Instant,
    pub last_read: Option<Instant>,
    pub last_name: Instant,
    pub missing: u32,
}

impl Run {
    pub fn show(&self, f: impl FnOnce(&mut Running)) {
        if let Some(r) = lock(&self.s.gpu_bench.running).as_mut() {
            r.elapsed_s = readings::round(self.t0.elapsed().as_secs_f64(), 1);
            f(r);
        }
    }

    pub fn stage(&self, stage: Stage) {
        self.show(|r| r.state = stage);
    }

    pub fn stop_asked(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    /// Whether the next reading is due, in a run that is `pace` times faster than time.
    pub fn due(&mut self, pace: f64) -> bool {
        let due = self.last_read.is_none_or(|t| t.elapsed().mul_f64(pace) >= control::SAMPLE_EVERY);
        if due {
            self.last_read = Some(Instant::now());
        }
        due
    }

    /// A reading with the current of the card's plug. A pin that carries too much,
    /// or none, ends the run at the next [`Run::take`].
    pub fn with_pins(&mut self, r: Option<Sample>) -> Option<Sample> {
        let read = self.plugs.read(&self.s);
        let (highest, stop) = self.plugs.look(self.t0.elapsed().as_secs_f64(), &read);
        self.pin_stop = self.pin_stop.take().or(stop);
        r.map(|r| Sample { pin_a: highest.or(r.pin_a), ..r })
    }

    /// Takes a reading (`None`: the card wasn't there) into the views; why the
    /// run must end, if it must.
    pub fn take(&mut self, r: Option<&Sample>) -> Result<(), String> {
        if let Some(why) = &self.pin_stop {
            return Err(why.clone());
        }
        let Some(&s) = r else {
            self.missing += 1;
            return if self.missing < MISSING { Ok(()) } else { Err("the card isn't listed any more".into()) };
        };
        self.missing = 0;
        let t = self.t0.elapsed().as_secs_f64();
        {
            let mut l = lock(&self.live);
            l.run_elapsed_s = t;
            l.add(t, s);
        }
        lock(&self.log).add(&s, None);
        self.show(|v| {
            v.live.power_w = s.power_w;
            v.live.clock_mhz = s.clock_mhz;
            v.live.temp_c = s.temp_c;
        });
        if let Some(why) = cards::too_hot(&s, &self.limits) {
            return Err(format!("too hot: {why}"));
        }
        if let Some(why) = self.watch.as_mut().and_then(|w| w(StepKind::Heavy, &s)) {
            return Err(why);
        }
        if self.last_name.elapsed() >= NAME_EVERY {
            self.last_name = Instant::now();
            if let Some(n) = cards::listed_name(&self.s, &self.card).filter(|n| *n != self.card.name) {
                return Err(format!("another card ({n}) is listed in its place"));
            }
        }
        Ok(())
    }

    /// Writes the board's temperatures into the log, as the tests do around their steps.
    pub fn log_board(&self, when: &str) {
        if let Some(p) = self.card.identity.pci {
            crate::gpu_sensors::log_board_sensors(&self.s, p.bus, p.device, p.function.unwrap_or(0), when);
        }
    }

    /// A fault of this card in the logs since the last look.
    pub fn fault(&self) -> Option<String> {
        let events: Vec<_> = lock(&self.s.gpu_test.step_events).drain(..).collect();
        events
            .iter()
            .find(|e| e.is_fault() && control::whose(e, &self.card) == Concern::Card)
            .map(|e| format!("the graphics driver failed: {}", e.summary()))
    }

    /// The readings into the result.
    pub fn gathered(&mut self, g: &Gathered) {
        let one = |v: Option<f64>| v.map(|v| readings::round(v, 1));
        let r = &mut self.result;
        (r.power_w, r.clock_mhz, r.volt_mv) = (g.power_w(), g.clock_mhz(), g.volt_mv());
        (r.temp_c, r.hotspot_c, r.vram_c, r.pin_a) = (one(g.temp_c), one(g.hotspot_c), one(g.vram_c), one(g.pin_a));
        r.limited = g.limited();
        r.energy_wh = r.power_w.map(|w| readings::round(w * r.seconds / 3600.0, 2));
        r.score_per_w = r.score.zip(r.power_w).filter(|(_, w)| *w > 0.0).map(|(s, w)| readings::round(s / w, 2));
    }

    /// The end: the result is kept (not one that was stopped before it had
    /// anything), and nothing runs any more.
    pub fn finish(mut self, end: End) {
        self.stage(Stage::Finishing);
        lock(&self.log).end(match &end {
            End::Done => GroupState::Held,
            End::Stopped => GroupState::Stopped,
            End::Failed(_) => GroupState::Failed,
        });
        let (state, why) = match end {
            End::Done => (State::Done, None),
            End::Stopped => (State::Stopped, None),
            End::Failed(why) => (State::Failed, Some(why)),
        };
        self.result.state = state;
        if why.is_some() {
            self.result.why = why;
        }
        if state != State::Done {
            (self.result.score, self.result.score_per_w) = (None, None);
        }
        // The values are those of its start: a run they changed in is nobody's.
        let (_, now) = on_card(&self.s, &self.card.id);
        if state == State::Done && now != self.result.values {
            self.result.values.kind = On::Other;
            self.result.why = Some(CHANGED.into());
        }
        let r = &self.result;
        tracing::info!(
            "GPU benchmark on {}: {:?}, score {:?}, {:?} fps, {:?} W {}",
            r.card_name, r.state, r.score, r.fps, r.power_w,
            r.why.as_deref().unwrap_or("")
        );
        let empty = r.state == State::Stopped && r.parts.is_empty() && r.fps.is_none();
        if !empty && let Err(e) = self.store.add(&self.s, r.clone()) {
            tracing::warn!("GPU benchmark: the result couldn't be kept: {e}");
        }
        self.store.close();
        {
            let mut l = lock(&self.live);
            l.state = "done";
            l.phase = "done".into();
        }
        lock(&self.s.gpu_bench.running).take();
    }
}

pub const CHANGED: &str = "the card's values were changed while it ran";
