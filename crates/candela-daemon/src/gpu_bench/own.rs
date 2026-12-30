//! Candela's own benchmark: starts its process (`candela gpu-bench-worker`,
//! `candela_gputest::bench`), reads the card beside it and makes the result of
//! what it says. The process does the same work on every card; this side only
//! listens, and ends it.

use super::Stage;
use super::readings::{Gathered, round};
use super::results::PartResult;
use super::run::{End, Run};
use crate::gpu_test::cards::{self, Card};
use crate::gpu_test::control::{SETUP_TIME, WATCHDOG, Worker};
use crate::state::{AppState, lock};
use candela_gputest::bench::{self, Event, PART_S, Part, SETTLE_S, WARM_S};
use candela_gputest::coverage::Sample;
use candela_gputest::protocol::FailKind;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long a run with every part takes, seconds.
pub const SECONDS: u32 = seconds(Part::ALL.len() as u32);
/// Readings of a part count from here on: the driver's power is an average over
/// the last second.
const READ_FROM: Duration = Duration::from_secs(SETTLE_S as u64 + 1);

pub const fn seconds(parts: u32) -> u32 {
    WARM_S + parts * (SETTLE_S + PART_S)
}

/// A part's name on the page (the website has it in its languages).
pub fn name(part: Part) -> &'static str {
    match part {
        Part::Render => "Rendering",
        Part::Rays => "Ray tracing",
        Part::Compute => "Computing",
        Part::Memory => "Memory",
    }
}

/// What the benchmark's process says; the demo and the tests have their own.
pub trait Source: Send {
    /// Its next word, `None` for none within `wait`; `Err`: it ended.
    fn next(&mut self, wait: Duration) -> Result<Option<Event>, String>;
    /// Ends it, whatever it does.
    fn end(&mut self);
    fn reading(&mut self, s: &AppState, card: &Card) -> Option<Sample> {
        cards::read(s, card)
    }
    /// How much faster than time it runs: the demo's does.
    fn pace(&self) -> f64 {
        1.0
    }
}

impl Source for Worker<Event> {
    fn next(&mut self, wait: Duration) -> Result<Option<Event>, String> {
        self.hear(wait)
    }
    fn end(&mut self) {
        self.finish("the benchmark ended");
    }
}

/// The benchmark's process for `card`.
pub fn spawn(s: &Arc<AppState>, card: &Card) -> Result<Box<dyn Source>, String> {
    let mut w = Worker::<Event>::start(s, bench::WORKER_ARG)?;
    let start = bench::Start { card: card.identity.clone(), cpu: false, spoil: None };
    w.tell(&serde_json::to_string(&start).map_err(|e| e.to_string())?)?;
    Ok(Box::new(w))
}

fn failed(kind: FailKind, message: &str) -> String {
    match kind {
        FailKind::WrongResults => format!("the card computed a wrong result: {message}"),
        FailKind::DeviceLost => format!("the driver reset the card: {message}"),
        FailKind::Hang => format!("the card stopped answering: {message}"),
        FailKind::Refused => format!("the card was refused: {message}"),
        FailKind::Setup => format!("the benchmark couldn't start: {message}"),
    }
}

/// Runs it to its end and keeps the result.
pub fn drive(mut run: Run, mut source: Box<dyn Source>) {
    let mut all = Gathered::default();
    let end = measure(&mut run, source.as_mut(), &mut all);
    source.end();
    let parts: Vec<(Part, f64)> = Part::ALL
        .into_iter()
        .filter_map(|p| Some((p, run.result.parts.iter().find(|r| r.id == p.id())?.value)))
        .collect();
    if end == End::Done {
        run.result.score = bench::score(&parts).map(f64::round);
    }
    run.result.fps = parts.iter().find(|p| p.0 == Part::Render).map(|p| p.1);
    run.result.seconds = round(run.result.seconds, 1);
    run.gathered(&all);
    run.finish(end);
}

fn measure(run: &mut Run, source: &mut dyn Source, all: &mut Gathered) -> End {
    let mut ready = false;
    let mut last_word = Instant::now();
    // The part that runs, since when, and its readings.
    let mut now: Option<(Part, Instant)> = None;
    let mut part = Gathered::default();
    loop {
        if run.stop_asked() {
            return End::Stopped;
        }
        match source.next(Duration::from_millis(100)) {
            Ok(None) => {}
            Err(why) => return End::Failed(format!("the benchmark ended by itself: {why}")),
            Ok(Some(event)) => {
                last_word = Instant::now();
                match event {
                    Event::Ready { device, matched, parts, no_rays } => {
                        ready = true;
                        run.log_board("before the benchmark");
                        run.result.version = if parts.contains(&Part::Rays) { bench::VERSION_RAYS } else { bench::VERSION_PLAIN };
                        run.result.why = no_rays.map(|why| format!("without ray tracing: {why}"));
                        {
                            let mut l = lock(&run.live);
                            l.state = "running";
                            l.device = Some(device.name);
                            l.matched = Some(matched);
                        }
                        let left = f64::from(seconds(parts.len() as u32)) / source.pace();
                        run.show(|r| {
                            r.state = Stage::Warming;
                            r.total_s = Some((r.elapsed_s + left).round());
                        });
                    }
                    Event::Tick { part: p, t_ms, value } => {
                        if let Some(p) = p
                            && now.is_none_or(|n| n.0 != p)
                        {
                            // Not before the PC's start: `Instant` can't go back that far.
                            let ago = Duration::from_millis(t_ms).div_f64(source.pace());
                            now = Some((p, Instant::now().checked_sub(ago).unwrap_or_else(Instant::now)));
                            part = Gathered::default();
                            run.show(|r| {
                                r.state = Stage::Running;
                                (r.part, r.part_name) = (Some(p), Some(name(p)));
                            });
                        }
                        run.show(|r| r.live.fps = (p.unwrap_or(Part::Render).unit() == "fps").then(|| round(value, 1)));
                    }
                    Event::Part { part: p, value, seconds } => {
                        run.log_board(&format!("after the benchmark's part '{}'", name(p)));
                        run.result.seconds += seconds;
                        run.result.parts.push(PartResult {
                            id: p.id().into(),
                            name: name(p).into(),
                            value: round(value, if value < 100.0 { 2 } else { 1 }),
                            unit: p.unit().into(),
                            power_w: part.power_w(),
                        });
                    }
                    Event::Done { stopped } => return if stopped { End::Stopped } else { End::Done },
                    Event::Failed { kind, message } => {
                        if kind == FailKind::DeviceLost {
                            lost(run, &message);
                        }
                        return End::Failed(failed(kind, &message));
                    }
                }
            }
        }
        if run.due(source.pace()) {
            let r = source.reading(&run.s, &run.card);
            let r = run.with_pins(r);
            if let Some(r) = &r {
                match now {
                    Some((_, since)) if since.elapsed().mul_f64(source.pace()) >= READ_FROM => {
                        part.add(r);
                        all.add(r);
                    }
                    _ => all.hot(r),
                }
            }
            if let Err(why) = run.take(r.as_ref()) {
                return End::Failed(why);
            }
        }
        if let Some(why) = run.fault() {
            return End::Failed(why);
        }
        if last_word.elapsed() > if ready { WATCHDOG } else { SETUP_TIME } {
            return End::Failed("the benchmark stopped answering".into());
        }
    }
}

/// A lost device: tuned values on the card go back to stock.
fn lost(run: &Run, message: &str) {
    use crate::gpu::stock_back::{Event, seen};
    seen(&run.s, Some(&run.card.id), Event::DeviceLost(format!("the benchmark lost the card: {message}")));
}
