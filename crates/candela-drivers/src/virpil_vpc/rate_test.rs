//! The rate test of section 14, question 6: how many of the reports a device
//! takes become visible. Every slot of the device's first LED group (the grip on
//! a stick base) goes white and off (0x80) in turn at 5, 10, 12.5, 16.7, 20 and
//! 25 reports a second, three seconds each, the same frame pattern at every step
//! (question 6: "alternating two colours on one grip"). Every slot, because which
//! slot of a grip of several LEDs is lit isn't known (questions 2 and 15): a test
//! of slot 1 alone left an owner's grip dark. Each step is announced in the log,
//! with the reports that went out and how long their writes took; at the end the
//! LEDs get back the colours the lighting wants for them. Or one of those rates,
//! held until the user picks another or ends it: the steps go by too quickly to
//! tell apart by eye, two held rates side by side don't.
//!
//! It runs on a thread of its own, so the device's thread goes on taking frames
//! and options, and it writes through the same [`Port`] (the allow-list and the
//! only write) under the same lock. Never faster than one report every 40 ms
//! (section 8): the fastest step is that rate, and every report waits for the gap
//! from the one before, whatever the step.
//!
//! Section 8's power limit (a Control Panel #2 restarted with 13 or 14 LEDs at
//! full white): a group of one slot blinks full white (0xBF), a group of several
//! quarter white (0x95), so 20 slots draw about what five full-white LEDs do.
//! Where slot 1 of the group stands for every LED (0x65 on newer firmware,
//! section 4) and a panel is chained, the driver doesn't start it
//! ([`super::Vpc`]).

use super::{Clock, Port, Report, hand_back, led_report};
use crate::hid_util::HidIo;
use candela_core::{DeviceError, DeviceResult};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// The time between two reports at each step, slowest first: 5, 10, 12.5, 16.7,
/// 20 and 25 a second (question 6 d, and section 8's 25).
pub(super) const STEPS: [Duration; 6] = [
    Duration::from_millis(200),
    Duration::from_millis(100),
    Duration::from_millis(80),
    Duration::from_millis(60),
    Duration::from_millis(50),
    Duration::from_millis(40),
];
/// How long each step lasts.
pub(super) const STEP_LENGTH: Duration = Duration::from_secs(3);
/// Full white, quarter white and off (section 5).
pub(super) const WHITE: u8 = 0xBF;
pub(super) const QUARTER: u8 = 0x95;
pub(super) const OFF: u8 = 0x80;

/// The test's two reports for the group: every slot lit, every slot off.
pub(super) fn blinks(group: u8, slots: usize) -> (Report, Report) {
    let slots = slots.max(1);
    let lit = if slots == 1 { WHITE } else { QUARTER };
    (
        led_report(group, &vec![lit; slots]),
        led_report(group, &vec![OFF; slots]),
    )
}

pub(super) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What the test needs to know of the lane it blinks.
pub(super) struct Plan {
    /// The device's name, for the log.
    pub name: String,
    /// The lane's index and group.
    pub lane: usize,
    pub group: u8,
    /// The colour byte each slot of the lane showed when the test began.
    pub before: Vec<Option<u8>>,
    /// When the lane's last report went out, for the 40 ms gap.
    pub last_sent: Option<Instant>,
    /// Section 8's gap (zero in some tests).
    pub min_gap: Duration,
    /// The time between two reports at each step: [`STEPS`] for the whole test,
    /// one of them to hold a rate.
    pub steps: Vec<Duration>,
    /// Hold the one step until the test is ended, rather than for
    /// [`STEP_LENGTH`]: the user compares rates by eye, switching between them.
    pub hold: bool,
}

/// How the lane stands once the test is over.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Ended {
    /// What each slot shows now (`None`: unknown, sent with the next frame).
    pub shown: Vec<Option<u8>>,
    /// When the lane's last report went out.
    pub last_sent: Option<Instant>,
    /// The LED's colour wasn't known: the device got its own colours back, every
    /// lane's.
    pub handed_back: bool,
}

/// What the device's thread and the test share.
#[derive(Default)]
pub(super) struct Shared {
    /// The colour bytes the lighting wants for the lane, from the frames that came
    /// during the test (they don't go out while it runs).
    pub wanted: Vec<Option<u8>>,
    /// Set by the test when it is over.
    pub ended: Option<Ended>,
}

/// A running test.
pub(super) struct RateTest {
    pub lane: usize,
    pub shared: Arc<Mutex<Shared>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl RateTest {
    /// Starts the test on a thread of its own.
    pub(super) fn start<I: HidIo + 'static>(
        port: Arc<Mutex<Port<I>>>,
        clock: Arc<dyn Clock>,
        plan: Plan,
    ) -> DeviceResult<RateTest> {
        let lane = plan.lane;
        let shared = Arc::new(Mutex::new(Shared {
            wanted: plan.before.clone(),
            ended: None,
        }));
        let stop = Arc::new(AtomicBool::new(false));
        let (s, halt) = (Arc::clone(&shared), Arc::clone(&stop));
        let thread = std::thread::Builder::new()
            .name("virpil rate test".into())
            .spawn(move || {
                let ended = run(&port, clock.as_ref(), &plan, &s, &halt);
                lock(&s).ended = Some(ended);
            })
            .map_err(|e| DeviceError::Io(format!("the rate test didn't start: {e}")))?;
        Ok(RateTest {
            lane,
            shared,
            stop,
            thread: Some(thread),
        })
    }

    /// Whether it is over.
    pub(super) fn is_over(&self) -> bool {
        lock(&self.shared).ended.is_some()
    }

    /// Ends it now (the LED gets its colour back first) and says how the lane
    /// stands; `None` if the test went wrong.
    pub(super) fn finish(mut self) -> Option<Ended> {
        self.stop.store(true, Ordering::Relaxed);
        self.join()
    }

    /// Waits until it is over by itself.
    #[cfg(test)]
    pub(super) fn wait(mut self) -> Option<Ended> {
        self.join()
    }

    fn join(&mut self) -> Option<Ended> {
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        lock(&self.shared).ended.take()
    }
}

/// The steps, then the LED's colour back.
fn run<I: HidIo>(
    port: &Mutex<Port<I>>,
    clock: &dyn Clock,
    plan: &Plan,
    shared: &Mutex<Shared>,
    stop: &AtomicBool,
) -> Ended {
    let name = &plan.name;
    let mut last = plan.last_sent;
    let mut failed = false;
    let slots = plan.before.len().max(1);
    let (lit, dark) = blinks(plan.group, slots);
    // Reports are paced start to start: within a step, the step's time after the
    // one before (a write that took longer than that delays the next, and none
    // catch up); the first of a step as soon as section 8's 40 ms allow.
    let wait_for = |at: Instant| {
        let now = clock.now();
        if at > now {
            clock.sleep(at - now);
        }
    };
    'steps: for &period in &plan.steps {
        let rate = 1.0 / period.as_secs_f64();
        tracing::info!(
            "{name}: rate test: {rate:.1} reports a second {}, {} of group {:02X} \
             {} and off in turn",
            if plan.hold {
                "until it is ended".to_string()
            } else {
                format!("for {} s", STEP_LENGTH.as_secs())
            },
            if slots == 1 { "slot 1".to_string() } else { format!("slots 1 to {slots}") },
            plan.group,
            if slots == 1 { "full white" } else { "quarter white" },
        );
        let start = clock.now();
        let end = (!plan.hold).then(|| start + STEP_LENGTH);
        let (mut sent, mut writing, mut longest) = (0u32, Duration::ZERO, Duration::ZERO);
        let mut white = true;
        let mut stopped = false;
        loop {
            if stop.load(Ordering::Relaxed) {
                stopped = true;
                break;
            }
            let gap = if sent == 0 {
                plan.min_gap
            } else {
                period.max(plan.min_gap)
            };
            let at = last.map_or(start, |l| start.max(l + gap));
            if let Some(end) = end.filter(|&e| at >= e) {
                wait_for(end);
                break;
            }
            wait_for(at);
            let started = clock.now();
            let result = lock(port).send(if white { &lit } else { &dark });
            let took = clock.now().saturating_duration_since(started);
            last = Some(started);
            if let Err(e) = result {
                tracing::warn!("{name}: rate test ended: a write failed: {e}");
                failed = true;
                break 'steps;
            }
            sent += 1;
            writing += took;
            longest = longest.max(took);
            white = !white;
        }
        // A step cut short says nothing; a held rate is only ever ended.
        if stopped && !plan.hold {
            break;
        }
        let secs = if plan.hold {
            clock.now().saturating_duration_since(start).as_secs_f64()
        } else {
            STEP_LENGTH.as_secs_f64()
        };
        tracing::info!(
            "{name}: rate test at {rate:.1} a second: {sent} reports in {secs:.0} s \
             ({:.1} a second), writes {:.1} ms on average, {:.1} ms at most",
            f64::from(sent) / secs.max(0.001),
            writing.as_secs_f64() * 1000.0 / f64::from(sent.max(1)),
            longest.as_secs_f64() * 1000.0,
        );
        if stopped {
            break;
        }
    }
    // What the LEDs show now isn't known any more.
    let mut ended = Ended {
        shown: vec![None; plan.before.len()],
        last_sent: last,
        handed_back: false,
    };
    if failed {
        return ended;
    }
    let (report, shown, handed_back) = put_back(plan, &lock(shared).wanted);
    if let Some(l) = last {
        wait_for(l + plan.min_gap);
    }
    let started = clock.now();
    match lock(port).send(&report) {
        Ok(()) => {
            ended = Ended {
                shown,
                last_sent: Some(started),
                handed_back,
            };
            tracing::info!("{name}: rate test over; the LEDs have their colours back");
        }
        Err(e) => tracing::warn!("{name}: rate test over; its colour didn't go back: {e}"),
    }
    ended
}

/// The report that puts the lane back as the lighting wants it: every slot, as
/// the test blinked them all. If a slot's colour was never known (no frame yet),
/// the device gets its own colours back instead (the hand-back, section 6). With
/// what each slot then shows.
pub(super) fn put_back(plan: &Plan, wanted: &[Option<u8>]) -> (Report, Vec<Option<u8>>, bool) {
    let known: Option<Vec<u8>> = wanted.iter().copied().collect();
    match known {
        Some(slots) if !slots.is_empty() => {
            let shown = slots.iter().map(|&s| Some(s)).collect();
            (led_report(plan.group, &slots), shown, false)
        }
        _ => (hand_back(), vec![None; plan.before.len()], true),
    }
}
