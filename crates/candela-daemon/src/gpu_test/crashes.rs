//! The crash watcher's side in the service: while the module is installed, or
//! while Candela has tuned values on any card ([`crate::gpu::watch`]), it
//! keeps the last half minute of every card's readings (once a second, from the
//! GPU service's cached reading), follows the logs (`candela_gputest::watch`),
//! and turns each GPU event into a crash record: when, which card, where the card
//! was just before ("crashed at 1,845 MHz, 875 mV, 72 °C"), and the game or test
//! that ran (description 7.5). Only reads.

use super::cards;
use super::{Store, test_label};
use crate::state::{AppState, lock};
use candela_gputest::coverage::Sample;
use candela_gputest::journal::{CrashRecord, crash_summary};
use candela_gputest::logs::{self, LogEvent, PciAddr, Vendor};
use candela_gputest::watch::{self, Found, Source, SourceState, Watcher};
use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::sync::{Arc, Mutex, Weak};
use std::thread::JoinHandle;
use std::time::Duration;

/// Readings kept per card, seconds.
const RING_SECONDS: i64 = 30;
/// A crash record holds the readings of this long before the event (description
/// 7.5: at least 10 s).
pub const BEFORE_MS: i64 = 12_000;
/// Crash records kept at most.
pub const MAX_CRASHES: usize = 200;

/// One card in the ring.
#[derive(Clone, Debug, Default)]
pub struct CardRing {
    pub name: String,
    pub vendor: Option<Vendor>,
    pub pci: Option<PciAddr>,
    pub samples: VecDeque<Sample>,
}

pub type Ring = Arc<Mutex<BTreeMap<String, CardRing>>>;

/// The watcher and the ring, running.
pub struct Watching {
    watcher: Option<Watcher>,
    stop: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
}

impl Watching {
    pub fn states(&self) -> Vec<SourceState> {
        self.watcher.as_ref().map(Watcher::states).unwrap_or_default()
    }
}

impl Drop for Watching {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // The watcher's own threads first (they feed the recorder).
        self.watcher = None;
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

/// Starts the ring and the watcher.
pub fn start(s: &Arc<AppState>) -> Watching {
    let stop = Arc::new(AtomicBool::new(false));
    let ring: Ring = Arc::default();
    let mut threads = Vec::new();
    let weak = Arc::downgrade(s);
    {
        let (stop, ring, weak) = (Arc::clone(&stop), Arc::clone(&ring), weak.clone());
        threads.extend(
            std::thread::Builder::new()
                .name("gpu-test-ring".into())
                .spawn(move || fill_ring(&weak, &ring, &stop))
                .ok(),
        );
    }
    let (tx, rx) = channel::<Found>();
    let tx = Mutex::new(tx);
    let sink: watch::Sink = Arc::new(move |f| {
        if let Ok(t) = tx.lock() {
            let _ = t.send(f);
        }
    });
    // Tests never follow this PC's logs.
    let watcher = (!cfg!(test)).then(|| Watcher::start(sink));
    {
        let (stop, ring) = (Arc::clone(&stop), Arc::clone(&ring));
        threads.extend(
            std::thread::Builder::new()
                .name("gpu-test-crashes".into())
                .spawn(move || {
                    let mut recent: VecDeque<Found> = VecDeque::new();
                    while !stop.load(Ordering::Relaxed) {
                        let f = match rx.recv_timeout(Duration::from_millis(500)) {
                            Ok(f) => f,
                            Err(RecvTimeoutError::Timeout) => continue,
                            Err(RecvTimeoutError::Disconnected) => break,
                        };
                        if recent.iter().any(|r| watch::same_event(r, &f)) {
                            continue;
                        }
                        recent.push_back(f.clone());
                        if recent.len() > 50 {
                            recent.pop_front();
                        }
                        let Some(s) = weak.upgrade() else { break };
                        record(&s, &ring, f);
                    }
                })
                .ok(),
        );
    }
    Watching {
        watcher,
        stop,
        threads,
    }
}

fn fill_ring(weak: &Weak<AppState>, ring: &Ring, stop: &AtomicBool) {
    while !stop.load(Ordering::Relaxed) {
        let Some(s) = weak.upgrade() else { return };
        // Only for the module's crash records: while the watcher runs only
        // for tuned values, no extra readings (they can stall games). And no
        // more than NVML's: NVAPI's reads are the ones known to stall a game,
        // so the records go without the voltage.
        let installed = super::enabled(&lock(&s.config));
        let list = if installed { cards::list_light(&s) } else { Vec::new() };
        drop(s);
        {
            let mut r = lock(ring);
            for (card, sample) in list {
                let e = r.entry(card.id.clone()).or_default();
                e.name = card.name;
                e.vendor = card.vendor;
                e.pci = card.identity.pci;
                if let Some(x) = sample {
                    e.samples.push_back(x);
                }
                let newest = e.samples.back().map_or(0, |x| x.at_ms);
                while e.samples.front().is_some_and(|x| newest - x.at_ms > RING_SECONDS * 1000) {
                    e.samples.pop_front();
                }
            }
        }
        for _ in 0..10 {
            if stop.load(Ordering::Relaxed) {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

/// The card an event names: by its PCI address, else the only card of its
/// vendor.
pub fn card_of(ring: &BTreeMap<String, CardRing>, e: &LogEvent) -> Option<String> {
    if let Some(p) = e.pci() {
        return ring
            .iter()
            .find(|(_, c)| c.pci.is_some_and(|q| q.same(&p)))
            .map(|(id, _)| id.clone());
    }
    let v = e.vendor()?;
    let mut of: Vec<&String> = ring.iter().filter(|(_, c)| c.vendor == Some(v)).map(|(id, _)| id).collect();
    if of.len() == 1 { of.pop().cloned() } else { None }
}

/// The history's GPU readings (`gpu.*`, the main card's) around a moment: for
/// events the ring doesn't cover (read after a restart).
fn from_history(s: &AppState, at_ms: i64) -> Vec<Sample> {
    let ask = crate::history::Ask {
        names: ["gpu.clock", "gpu.temp", "gpu.power", "gpu.load"].map(String::from).to_vec(),
        from_ms: at_ms - BEFORE_MS,
        to_ms: at_ms,
        step_s: 1,
        fixed: true,
    };
    let a = s.history.query(&ask);
    let value = |i: usize, k: usize| {
        a.readings
            .get(i)
            .and_then(|r| r.cells.get(k))
            .filter(|c| c.n > 0.0)
            .map(|c| c.last)
    };
    a.times
        .iter()
        .enumerate()
        .map(|(k, t)| Sample {
            at_ms: *t,
            clock_mhz: value(0, k),
            temp_c: value(1, k),
            power_w: value(2, k),
            load_pct: value(3, k),
            ..Sample::default()
        })
        .filter(|x| x.clock_mhz.is_some() || x.temp_c.is_some())
        .collect()
}

/// An Xid 45 that names no process (the driver's own event channel gives the
/// number alone) is the test's own teardown when Candela ended a worker this
/// short a time before.
const TEARDOWN_MS: i64 = 10_000;

/// Whether a kernel message is the driver's word about Candela's own worker,
/// which Candela itself just ended (description 13.2). The same Xid 45 comes
/// from the driver's event channel without the process: there it is the
/// worker's when one was ended in the last seconds.
fn own_teardown(s: &AppState, e: &LogEvent) -> bool {
    let workers = lock(&s.gpu_test.workers).clone();
    own_teardown_of(e, &workers, cards::now_ms())
}

/// `workers`: pid and, once Candela ended it, when (ms since 1970).
fn own_teardown_of(e: &LogEvent, workers: &[(u32, Option<i64>)], now_ms: i64) -> bool {
    if let LogEvent::NvidiaXid { xid: 45, pid: None, .. } = e {
        return workers.iter().any(|w| w.1.is_some_and(|t| (now_ms - t).abs() < TEARDOWN_MS));
    }
    let ended: Vec<u32> = workers.iter().filter(|w| w.1.is_some()).map(|w| w.0).collect();
    logs::is_own_teardown(e, &ended)
}

/// Makes and keeps the crash record of one event.
pub fn record(s: &Arc<AppState>, ring: &Ring, f: Found) {
    if own_teardown(s, &f.event) {
        tracing::debug!("GPU test: {} is the driver ending Candela's own test process", f.raw);
        return;
    }
    // An error the hardware corrected is only counted: some PCs log thousands, and
    // they would push the real crashes out of the list.
    if let LogEvent::CorrectedHardwareError { .. } = f.event {
        if super::enabled(&lock(&s.config)) {
            Store::of(s).count_corrected(&s.gpu_test, f.at_ms as i64, cards::now_ms());
        }
        tracing::debug!("GPU event: {}", f.event.summary());
        return;
    }
    let (card, readings) = {
        let r = lock(ring);
        let card = card_of(&r, &f.event);
        let readings: Vec<Sample> = card
            .as_ref()
            .and_then(|id| r.get(id))
            .map(|c| {
                c.samples
                    .iter()
                    .filter(|x| x.at_ms >= f.at_ms as i64 - BEFORE_MS && x.at_ms <= f.at_ms as i64 + 1000)
                    .copied()
                    .collect()
            })
            .unwrap_or_default();
        let name = card.as_ref().and_then(|id| r.get(id)).map(|c| c.name.clone());
        let single = r.len() <= 1;
        (card.map(|id| (id, name)), if readings.is_empty() && single { None } else { Some(readings) })
    };
    let readings = readings.unwrap_or_else(|| from_history(s, f.at_ms as i64));
    // A driver install or a card added again is no crash: stock goes back on a
    // card with tuned values (the driver started it again), nothing is recorded.
    let crash = !matches!(f.event, LogEvent::DriverInstalled { .. } | LogEvent::DeviceAdded { .. });
    // Events during a test go to its step as well.
    if crash && lock(&s.gpu_test.run).as_ref().is_some_and(|h| !h.done()) {
        lock(&s.gpu_test.step_events).push(f.event.clone());
    }
    // A driver reset may have dropped a clock limit while an offset stays:
    // stock clocks go back on the card (every card with tuned values when the
    // event names none), and the GPU page asks.
    if let Some(event) = crate::gpu::stock_back::of_log(&f.event) {
        crate::gpu::stock_back::seen(s, card.as_ref().map(|c| c.0.as_str()), event);
    }
    // Without the module (the watcher runs for tuned values) nothing is kept.
    if !crash || !super::enabled(&lock(&s.config)) {
        tracing::warn!("GPU event: {}", f.event.summary());
        return;
    }

    let rec = make(s, f, card, readings);
    tracing::warn!("GPU event: {}", rec.summary);
    let store = Store::of(s);
    if let Err(e) = store.save_crash(&s.gpu_test, &rec) {
        tracing::warn!("GPU test: the crash record couldn't be written: {e}");
    }
}

fn make(s: &AppState, f: Found, card: Option<(String, Option<String>)>, readings: Vec<Sample>) -> CrashRecord {
    let last = readings.iter().rev().find(|x| x.at_ms <= f.at_ms as i64).or(readings.last()).copied();
    let game = cards::running_game(s);
    let test = test_label(s, card.as_ref().map(|c| c.0.as_str()));
    let summary = crash_summary(&f.event, last.as_ref(), game.as_deref());
    CrashRecord {
        // The store makes it unique.
        id: super::control::run_id(f.at_ms as i64),
        at_ms: f.at_ms as i64,
        source: source_words(f.source).into(),
        event: f.event,
        summary,
        card_id: card.as_ref().map(|c| c.0.clone()),
        card_name: card.and_then(|c| c.1),
        readings,
        last,
        game,
        test,
        text: f.raw,
        repeats: 0,
        last_ms: None,
    }
}

pub fn source_words(s: Source) -> &'static str {
    match s {
        Source::KernelLog => "kernel log",
        Source::Journal => "system journal",
        Source::NvmlXid => "NVIDIA driver",
        Source::Uevent => "device event",
        Source::WindowsSystem => "Windows System log",
        Source::WindowsApplication => "Windows Application log",
    }
}

/// After a restart during a test: the GPU events the logs kept from then (the
/// previous boot's kernel messages on Linux, the System log on Windows).
pub fn after_restart(since_ms: i64) -> Result<Vec<Found>, String> {
    #[cfg(target_os = "linux")]
    {
        Ok(watch::previous_boot()?
            .into_iter()
            .filter(|f| f.at_ms as i64 >= since_ms)
            .collect())
    }
    #[cfg(windows)]
    {
        watch::since(since_ms.max(0) as u64)
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        let _ = since_ms;
        Ok(Vec::new())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ring() -> BTreeMap<String, CardRing> {
        let mut r = BTreeMap::new();
        r.insert(
            "nvml:GPU-a".into(),
            CardRing {
                name: "RTX A".into(),
                vendor: Some(Vendor::Nvidia),
                pci: PciAddr::parse("0000:01:00.0"),
                samples: VecDeque::new(),
            },
        );
        r.insert(
            "nvml:GPU-b".into(),
            CardRing {
                name: "RTX B".into(),
                vendor: Some(Vendor::Nvidia),
                pci: PciAddr::parse("0000:21:00.0"),
                samples: VecDeque::new(),
            },
        );
        r
    }

    #[test]
    fn an_xid_from_ending_the_tests_own_worker_is_no_driver_reset() {
        let xid = |xid: u32, pid: Option<u32>| LogEvent::NvidiaXid { pci: PciAddr::parse("0000:01:00.0"), xid, pid, process: None };
        // Worker 5678 was ended at 100 s; 42 still runs.
        let workers = [(5678, Some(100_000)), (42, None)];
        // The kernel log names the process.
        assert!(own_teardown_of(&xid(45, Some(5678)), &workers, 101_000));
        assert!(!own_teardown_of(&xid(45, Some(42)), &workers, 101_000), "a worker Candela didn't end");
        assert!(!own_teardown_of(&xid(45, Some(99)), &workers, 101_000), "a game's teardown");
        // The driver's event channel gives the number alone: the worker's
        // when one was just ended, a fault at any other time.
        assert!(own_teardown_of(&xid(45, None), &workers, 101_000));
        assert!(!own_teardown_of(&xid(45, None), &workers, 130_000));
        assert!(!own_teardown_of(&xid(45, None), &[(42, None)], 101_000));
        // Any other Xid is a fault, whoever it names.
        assert!(!own_teardown_of(&xid(79, None), &workers, 101_000));
        assert!(!own_teardown_of(&xid(13, Some(5678)), &workers, 101_000));
    }

    #[test]
    fn events_find_their_card_by_address() {
        let r = ring();
        let xid = logs::classify_kernel_line("NVRM: Xid (PCI:0000:21:00): 79, pid=1234, name=game, GPU has fallen off the bus.").unwrap();
        assert_eq!(card_of(&r, &xid).as_deref(), Some("nvml:GPU-b"));
        // A Windows TDR names no card: with two NVIDIA cards, none is guessed.
        let tdr = LogEvent::Tdr {
            vendor: Some(Vendor::Nvidia),
            driver: Some("nvlddmkm".into()),
        };
        assert_eq!(card_of(&r, &tdr), None);
        let mut one = r.clone();
        one.remove("nvml:GPU-b");
        assert_eq!(card_of(&one, &tdr).as_deref(), Some("nvml:GPU-a"));
    }
}
