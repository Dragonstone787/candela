//! The load on a real Vulkan implementation: Mesa's CPU device (lavapipe), when
//! this machine has it; skipped otherwise. Only lavapipe's driver is loaded
//! (`VK_DRIVER_FILES`), so no graphics card is touched.
//!
//! What it shows: the shader the crate assembles is accepted and runs; the
//! GPU's integer results match the CPU's (the references are taken only when
//! they do); a clean step has no errors; an injected flip is caught. The same
//! for the rendered load (its pictures repeat bit for bit and are checked frame
//! by frame) and, where lavapipe traces rays, the traced one; where it doesn't,
//! the traced step runs the compute load and says why.

use candela_gputest::matching::CardIdentity;
use candela_gputest::pattern::{StepKind, Work};
use candela_gputest::power::MIXES;
use candela_gputest::protocol::{Command, EXIT_OK, EXIT_UNSTABLE, Event};
use candela_gputest::worker;
use std::io::Write;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

const LAVAPIPE: &[&str] = &["/usr/share/vulkan/icd.d/lvp_icd.json", "/usr/local/share/vulkan/icd.d/lvp_icd.json", "/etc/vulkan/icd.d/lvp_icd.json"];

/// The worker's output, line by line, into a channel.
struct Lines {
    tx: Sender<String>,
    part: Vec<u8>,
}

impl Write for Lines {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.part.extend_from_slice(buf);
        while let Some(n) = self.part.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = self.part.drain(..=n).collect();
            let _ = self.tx.send(String::from_utf8_lossy(&line).trim().to_string());
        }
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

struct Session {
    to: std::io::PipeWriter,
    from: Receiver<String>,
    worker: std::thread::JoinHandle<i32>,
}

impl Session {
    fn start() -> Session {
        let (reader, to) = std::io::pipe().unwrap();
        let (tx, from) = channel();
        let worker = std::thread::spawn(move || worker::serve(std::io::BufReader::new(reader), &mut Lines { tx, part: Vec::new() }));
        Session { to, from, worker }
    }

    fn send(&mut self, c: &Command) {
        writeln!(self.to, "{}", serde_json::to_string(c).unwrap()).unwrap();
    }

    fn next(&self) -> Event {
        let line = self.from.recv_timeout(Duration::from_secs(120)).expect("the worker answers");
        serde_json::from_str(&line).unwrap_or_else(|e| panic!("{line}: {e}"))
    }

    /// Runs a step and returns its ticks' count and its end.
    fn step(&mut self, index: usize, kind: StepKind, seconds: u32) -> (usize, Event) {
        self.send(&Command::Step { index, kind, seconds });
        let mut ticks = 0;
        loop {
            match self.next() {
                Event::Tick { .. } => ticks += 1,
                done @ Event::StepDone { .. } => return (ticks, done),
                other => panic!("unexpected {other:?}"),
            }
        }
    }

    fn quit(mut self) -> i32 {
        self.send(&Command::Quit);
        drop(self.to);
        self.worker.join().unwrap()
    }
}

#[test]
fn the_load_runs_and_checks_on_lavapipe() {
    let Some(icd) = LAVAPIPE.iter().find(|p| std::path::Path::new(p).exists()) else {
        eprintln!("skipped: no lavapipe");
        return;
    };
    // SAFETY: the only test in this binary, before any thread starts.
    unsafe {
        std::env::set_var("VK_DRIVER_FILES", icd);
        std::env::set_var("VK_ICD_FILENAMES", icd);
    }

    // A clean run: the references agree with the CPU, no errors.
    let mut s = Session::start();
    s.send(&Command::Start { card: CardIdentity::default(), cpu: true, seed: 7, small: true, inject_flip: false });
    let setup = match s.next() {
        Event::Ready { device, setup, .. } => {
            eprintln!("lavapipe: {} {setup:?}", device.name);
            assert!(setup.seeds >= 1);
            assert!(setup.iters >= 32);
            setup
        }
        Event::Failed { message, .. } if message.contains("Vulkan loader") => {
            eprintln!("skipped: {message}");
            return;
        }
        other => panic!("unexpected {other:?}"),
    };
    // Lavapipe renders: the rendered load must come up, its pictures repeat.
    let scene = setup.scene.clone().unwrap_or_else(|| panic!("no rendered load: {:?}", setup.scene_note));
    assert!(scene.detail >= 32 && scene.references == 2, "{scene:?}");
    let (_, done) = s.step(10, StepKind::Scene60, 2);
    let Event::StepDone { errors, work, frames, note, .. } = done else { unreachable!() };
    assert!(!errors.any(), "a clean rendered step has errors: {errors:?}");
    assert_eq!((work, note), (Work::Scene, None));
    assert!(frames >= 10, "{frames} frames");
    let (_, done) = s.step(11, StepKind::SceneFull, 2);
    let Event::StepDone { errors, frames, .. } = done else { unreachable!() };
    assert!(!errors.any() && frames >= 10, "{errors:?}, {frames} frames");
    let (_, done) = s.step(12, StepKind::RayTrace, 2);
    let Event::StepDone { errors, work, frames, note, .. } = done else { unreachable!() };
    assert!(!errors.any(), "a clean traced step has errors: {errors:?}");
    match &setup.rays {
        Some(r) => {
            eprintln!("lavapipe traces rays: {r:?}");
            assert_eq!((work, note), (Work::Rays, None));
            assert!(frames >= 5, "{frames} frames");
        }
        None => {
            eprintln!("lavapipe doesn't trace rays: {:?}", setup.rays_note);
            assert_eq!((work, frames), (Work::Compute, 0));
            assert!(note.is_some_and(|n| n.contains("compute")));
        }
    }
    let (ticks, done) = s.step(0, StepKind::Frames60, 2);
    let Event::StepDone { errors, dispatches, stopped, work_per_s, .. } = done else { unreachable!() };
    assert!(!errors.any(), "a clean step has errors: {errors:?}");
    assert!(dispatches > 10, "{dispatches} dispatches");
    assert!(work_per_s > 0.0, "the work done is counted: {work_per_s}");
    assert!(ticks >= 4, "{ticks} ticks");
    assert!(!stopped);
    let (_, done) = s.step(1, StepKind::Memory, 2);
    let Event::StepDone { errors, mem_gbps, .. } = done else { unreachable!() };
    assert!(!errors.any(), "the memory check has errors: {errors:?}");
    assert!(mem_gbps.is_some_and(|g| g > 0.0), "the memory check's speed: {mem_gbps:?}");
    // The full-power load, every mix: set up with its references, clean, and
    // its work counted.
    assert_eq!((setup.power.len(), setup.power_note), (MIXES.len(), None));
    for mix in 0..MIXES.len() {
        s.send(&Command::Mix { mix });
        let (_, done) = s.step(20 + mix, StepKind::Power, 1);
        let Event::StepDone { errors, dispatches, work_per_s, work, note, .. } = done else { unreachable!() };
        assert!(!errors.any(), "mix {mix} has errors: {errors:?}");
        assert!(dispatches > 3 && work_per_s > 0.0, "mix {mix}: {dispatches} dispatches, {work_per_s}");
        assert_eq!((work, note), (Work::Compute, None));
    }
    assert_eq!(s.quit(), EXIT_OK);

    // With a flip injected now and then, the checker catches it.
    let mut s = Session::start();
    s.send(&Command::Start { card: CardIdentity::default(), cpu: true, seed: 8, small: true, inject_flip: true });
    assert!(matches!(s.next(), Event::Ready { .. }));
    let (_, done) = s.step(0, StepKind::Heavy, 3);
    let Event::StepDone { errors, .. } = done else { unreachable!() };
    assert!(errors.wrong_words >= 1, "an injected flip went unseen: {errors:?}");
    assert_eq!(errors.bits, 1);
    let (_, done) = s.step(3, StepKind::Power, 3);
    let Event::StepDone { errors, .. } = done else { unreachable!() };
    assert!(errors.wrong_words >= 1 && errors.bits == 1, "an injected flip in the full-power load went unseen: {errors:?}");
    // In a rendered frame too: one word, one bit.
    let (_, done) = s.step(1, StepKind::SceneFull, 3);
    let Event::StepDone { errors, work, .. } = done else { unreachable!() };
    assert_eq!(work, Work::Scene);
    assert!(errors.frame_words >= 1 && errors.wrong_words == 0, "an injected flip in a frame went unseen: {errors:?}");
    assert_eq!(errors.bits, 1);
    assert!(errors.first.as_deref().is_some_and(|f| f.contains("rendered picture")), "{errors:?}");
    if setup.rays.is_some() {
        let (_, done) = s.step(2, StepKind::RayTrace, 3);
        let Event::StepDone { errors, .. } = done else { unreachable!() };
        assert!(errors.frame_words >= 1 && errors.bits == 1, "an injected flip in a traced frame went unseen: {errors:?}");
    }
    assert_eq!(s.quit(), EXIT_UNSTABLE);

    // A stop ends the step early, as stopped.
    let mut s = Session::start();
    s.send(&Command::Start { card: CardIdentity::default(), cpu: true, seed: 9, small: true, inject_flip: false });
    assert!(matches!(s.next(), Event::Ready { .. }));
    s.send(&Command::Step { index: 0, kind: StepKind::Medium, seconds: 60 });
    std::thread::sleep(Duration::from_millis(600));
    s.send(&Command::Stop);
    let started = std::time::Instant::now();
    loop {
        match s.next() {
            Event::Tick { .. } => {}
            Event::StepDone { stopped, .. } => {
                assert!(stopped);
                break;
            }
            other => panic!("unexpected {other:?}"),
        }
    }
    assert!(started.elapsed() < Duration::from_secs(10));
    assert_eq!(s.quit(), EXIT_OK);
}
