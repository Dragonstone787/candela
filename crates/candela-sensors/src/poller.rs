//! Runs a source whose reads block (USB and serial devices, HTTP, NVML) on its
//! own thread, so the daemon's once-a-second `read()` over all sources only
//! copies the latest values and takes microseconds.
//!
//! A worker that hangs (a device that stops answering) cannot stall the other
//! sources: `read()` reports an error once its data is older than
//! [`STALE_AFTER`].
//!
//! A poll that panics doesn't end its worker: it counts as a failed poll, and
//! the next one is tried after the usual wait.

use candela_core::{Kept, SensorReading, SensorSource};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Values older than this are reported as an error instead of being returned.
pub(crate) const STALE_AFTER: Duration = Duration::from_secs(5);

/// A source that does blocking I/O. Each implementation bounds its own I/O with
/// timeouts; the poller adds the staleness check on top.
pub(crate) trait BlockingSource: Send + 'static {
    /// Short name shown in the UI.
    fn name(&self) -> &str;
    /// Reads all current values; may block for up to a few hundred milliseconds.
    fn poll(&mut self) -> anyhow::Result<Vec<SensorReading>>;
    /// Time between the starts of two polls.
    fn interval(&self) -> Duration {
        Duration::from_secs(1)
    }
    /// The readings of the last poll that were given again as read earlier, not
    /// read anew ([`Kept`]).
    fn kept(&self) -> Kept {
        Vec::new()
    }
}

/// A source that is opened again after it has failed for a while (a driver update
/// ends every handle it had), and that may open later than at the start.
pub(crate) struct Reopened<S> {
    name: &'static str,
    open: Box<dyn FnMut() -> Result<S, String> + Send>,
    source: Option<S>,
    /// Opened again after failing for this long.
    patience: Duration,
    failing_since: Option<Instant>,
    /// The last open that failed: when, and why.
    failed: Option<(Instant, String)>,
    retry_every: Duration,
    /// Opens since the last poll that worked.
    opens: u32,
    /// Each of them makes the next wait longer ([`Reopened::waiting_longer`]).
    longer: bool,
}

/// The longest wait of [`Reopened::waiting_longer`], as long as a lost bus's.
const LONGEST_WAIT: Duration = Duration::from_secs(600);

impl<S: BlockingSource> Reopened<S> {
    /// `first`: what the first open gave; its failure is tried again after 30 s.
    pub(crate) fn new(
        name: &'static str,
        patience: Duration,
        first: Result<S, String>,
        open: impl FnMut() -> Result<S, String> + Send + 'static,
    ) -> Self {
        let (source, failed) = match first {
            Ok(s) => (Some(s), None),
            Err(why) => (None, Some((Instant::now(), why))),
        };
        Self {
            name,
            open: Box::new(open),
            source,
            patience,
            failing_since: None,
            opens: u32::from(failed.is_some()),
            failed,
            retry_every: Duration::from_secs(30),
            longer: false,
        }
    }

    /// Waits twice as long after each open that didn't help, up to
    /// [`LONGEST_WAIT`]: for an open that costs something.
    pub(crate) fn waiting_longer(mut self) -> Self {
        self.longer = true;
        self
    }

    /// `wait`, longer after `opens` that didn't help.
    fn longer(&self, wait: Duration, opens: u32) -> Duration {
        if !self.longer {
            return wait;
        }
        (wait * (1 << opens.min(8))).min(LONGEST_WAIT.max(wait))
    }
}

impl<S: BlockingSource> BlockingSource for Reopened<S> {
    fn name(&self) -> &str {
        self.name
    }

    fn kept(&self) -> Kept {
        self.source.as_ref().map(BlockingSource::kept).unwrap_or_default()
    }

    fn poll(&mut self) -> anyhow::Result<Vec<SensorReading>> {
        if self.source.is_none() {
            if let Some((at, why)) = &self.failed
                && at.elapsed() < self.longer(self.retry_every, self.opens.saturating_sub(1))
            {
                anyhow::bail!("{why}");
            }
            self.opens = self.opens.saturating_add(1);
            match (self.open)() {
                Ok(s) => {
                    self.source = Some(s);
                    self.failed = None;
                    tracing::info!("{}: opened again", self.name);
                }
                Err(why) => {
                    self.failed = Some((Instant::now(), why.clone()));
                    anyhow::bail!("{why}");
                }
            }
        }
        let patience = self.longer(self.patience, self.opens);
        let Some(source) = &mut self.source else {
            return Ok(Vec::new());
        };
        let result = source.poll();
        if result.is_ok() {
            self.failing_since = None;
            self.opens = 0;
        } else if self.failing_since.get_or_insert_with(Instant::now).elapsed() >= patience {
            // Closed before it is opened again, at the next poll.
            self.source = None;
            self.failing_since = None;
        }
        result
    }
}

/// The latest result of the worker thread.
#[derive(Default)]
struct Latest {
    readings: Vec<SensorReading>,
    /// Those of them given again as read earlier.
    kept: Kept,
    /// When the last poll that succeeded finished.
    ok_at: Option<Instant>,
    /// Error of the most recent poll, if it failed.
    error: Option<String>,
    /// When the worker started its current poll (for the staleness check).
    started_at: Option<Instant>,
}

fn lock(latest: &Mutex<Latest>) -> MutexGuard<'_, Latest> {
    latest
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// A [`SensorSource`] that returns what a [`BlockingSource`] last read on its
/// worker thread. Dropping it stops the worker after its current poll.
pub(crate) struct Polled {
    name: String,
    latest: Arc<Mutex<Latest>>,
    created: Instant,
    /// Dropping the sender wakes the worker and tells it to exit.
    _stop: mpsc::Sender<()>,
}

impl Polled {
    /// Starts the worker thread. If the thread cannot be created the source
    /// reports that as its error.
    pub(crate) fn spawn<S: BlockingSource>(source: S) -> Self {
        let name = source.name().to_string();
        let latest = Arc::new(Mutex::new(Latest::default()));
        let (stop_tx, stop_rx) = mpsc::channel::<()>();
        let shared = Arc::clone(&latest);
        let spawned = std::thread::Builder::new()
            .name(format!(
                "sensors-{}",
                name.to_ascii_lowercase().replace(' ', "-")
            ))
            .spawn(move || worker(source, shared, stop_rx));
        if let Err(e) = spawned {
            lock(&latest).error = Some(format!("cannot start the {name} thread: {e}"));
        }
        Self {
            name,
            latest,
            created: Instant::now(),
            _stop: stop_tx,
        }
    }
}

fn worker<S: BlockingSource>(mut source: S, latest: Arc<Mutex<Latest>>, stop: mpsc::Receiver<()>) {
    loop {
        let started = Instant::now();
        lock(&latest).started_at = Some(started);
        // A panic in a source (a reply it didn't expect) must not end the thread:
        // its values would be gone until the service is started again.
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| source.poll()))
            .unwrap_or_else(|panic| {
                let why = panic
                    .downcast_ref::<&str>()
                    .map(|s| s.to_string())
                    .or_else(|| panic.downcast_ref::<String>().cloned())
                    .unwrap_or_else(|| "unknown reason".to_string());
                Err(anyhow::anyhow!("reading it failed unexpectedly ({why}); trying again"))
            });
        {
            let mut l = lock(&latest);
            match result {
                Ok(readings) => {
                    l.readings = readings;
                    l.kept = source.kept();
                    l.ok_at = Some(Instant::now());
                    l.error = None;
                }
                Err(e) => l.error = Some(format!("{e:#}")),
            }
            l.started_at = None;
        }
        let wait = source.interval().saturating_sub(started.elapsed());
        match stop.recv_timeout(wait) {
            Err(RecvTimeoutError::Timeout) => continue,
            // Disconnected: the `Polled` was dropped. A message never comes.
            Ok(()) | Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    tracing::debug!("sensor worker {} stopped", source.name());
}

impl SensorSource for Polled {
    fn name(&self) -> &str {
        &self.name
    }

    fn read(&mut self) -> anyhow::Result<Vec<SensorReading>> {
        self.read_kept().map(|(readings, _)| readings)
    }

    fn read_kept(&mut self) -> anyhow::Result<(Vec<SensorReading>, Kept)> {
        let l = lock(&self.latest);
        // A poll that has been running for too long means the device hangs.
        if let Some(started) = l.started_at
            && started.elapsed() > STALE_AFTER
        {
            anyhow::bail!(
                "no answer for {} s (the device or program is not responding)",
                started.elapsed().as_secs()
            );
        }
        if let Some(error) = &l.error {
            anyhow::bail!("{error}");
        }
        match l.ok_at {
            Some(at) if at.elapsed() > STALE_AFTER => {
                anyhow::bail!("no new values for {} s", at.elapsed().as_secs())
            }
            Some(_) => Ok((l.readings.clone(), l.kept.clone())),
            // The first poll is still running.
            None if self.created.elapsed() > STALE_AFTER => {
                anyhow::bail!("no values yet after {} s", self.created.elapsed().as_secs())
            }
            None => Ok((Vec::new(), Vec::new())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use candela_core::SensorKind;
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

    struct Counter {
        polls: Arc<AtomicU32>,
        stopped: Arc<AtomicBool>,
        fail_every_other: bool,
    }

    impl Drop for Counter {
        fn drop(&mut self) {
            self.stopped.store(true, Ordering::SeqCst);
        }
    }

    impl BlockingSource for Counter {
        fn name(&self) -> &str {
            "counter"
        }
        fn poll(&mut self) -> anyhow::Result<Vec<SensorReading>> {
            let n = self.polls.fetch_add(1, Ordering::SeqCst) + 1;
            if self.fail_every_other && n.is_multiple_of(2) {
                anyhow::bail!("poll {n} failed");
            }
            Ok(vec![SensorReading::new(
                "test/n",
                "Test",
                SensorKind::Other,
                "n",
                f64::from(n),
            )])
        }
        fn interval(&self) -> Duration {
            Duration::from_millis(20)
        }
    }

    fn wait_until(mut f: impl FnMut() -> bool) -> bool {
        let deadline = Instant::now() + Duration::from_secs(30);
        while Instant::now() < deadline {
            if f() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        false
    }

    #[test]
    fn returns_latest_values_and_stops_on_drop() {
        let polls = Arc::new(AtomicU32::new(0));
        let stopped = Arc::new(AtomicBool::new(false));
        let mut src = Polled::spawn(Counter {
            polls: Arc::clone(&polls),
            stopped: Arc::clone(&stopped),
            fail_every_other: false,
        });
        assert_eq!(src.name(), "counter");
        assert!(wait_until(|| polls.load(Ordering::SeqCst) >= 3));
        let r = src.read().expect("values");
        assert_eq!(r.len(), 1);
        assert!(r[0].value >= 1.0);
        drop(src);
        assert!(
            wait_until(|| stopped.load(Ordering::SeqCst)),
            "worker did not stop"
        );
    }

    /// Fails from its second poll on, as after a driver update.
    struct Dies(u32);

    impl BlockingSource for Dies {
        fn name(&self) -> &str {
            "dies"
        }
        fn poll(&mut self) -> anyhow::Result<Vec<SensorReading>> {
            self.0 += 1;
            if self.0 > 1 {
                anyhow::bail!("the driver is gone");
            }
            Ok(Vec::new())
        }
    }

    #[test]
    fn a_source_that_keeps_failing_is_opened_again() {
        let opens = Arc::new(AtomicU32::new(0));
        let n = Arc::clone(&opens);
        // The first try to open it again fails, as in the middle of the update.
        let mut src = Reopened::new("dies", Duration::ZERO, Ok(Dies(0)), move || {
            match n.fetch_add(1, Ordering::SeqCst) {
                0 => Err("not yet".into()),
                _ => Ok(Dies(0)),
            }
        });
        src.retry_every = Duration::ZERO;
        assert!(src.poll().is_ok());
        assert!(src.poll().unwrap_err().to_string().contains("is gone"));
        assert!(src.poll().unwrap_err().to_string().contains("not yet"));
        assert!(src.poll().is_ok(), "works again");
        assert_eq!(opens.load(Ordering::SeqCst), 2);
        // Not opened again for one failed poll.
        src.patience = Duration::from_secs(60);
        assert!(src.poll().is_err());
        assert!(src.poll().is_err());
        assert_eq!(opens.load(Ordering::SeqCst), 2);
    }

    /// The driver wasn't ready when the service started.
    #[test]
    fn a_source_may_open_later() {
        let mut src = Reopened::new("dies", Duration::ZERO, Err("no card yet".into()), || Ok(Dies(0)));
        assert!(src.poll().unwrap_err().to_string().contains("no card yet"), "not at once");
        src.retry_every = Duration::ZERO;
        assert!(src.poll().is_ok());
    }

    /// An open that costs something isn't repeated every half a minute for hours,
    /// whether it fails or what it opened does.
    #[test]
    fn an_open_that_does_not_help_waits_longer_each_time() {
        let opens = Arc::new(AtomicU32::new(0));
        let counted = Arc::clone(&opens);
        let half_a_minute = Duration::from_secs(30);
        let mut src = Reopened::new("dies", half_a_minute, Err("no card".into()), move || {
            match counted.fetch_add(1, Ordering::SeqCst) {
                0..=6 => Err("no card".to_string()),
                // Found, but its polls fail.
                7 => Ok(Dies(1)),
                _ => Ok(Dies(0)),
            }
        })
        .waiting_longer();
        let ago = |secs: u64| Instant::now().checked_sub(Duration::from_secs(secs)).unwrap();
        for (n, wait) in [30, 60, 120, 240, 480, 600, 600].into_iter().enumerate() {
            src.failed = Some((ago(wait - 2), "no card".into()));
            assert!(src.poll().is_err());
            assert_eq!(opens.load(Ordering::SeqCst), n as u32, "not before {wait} s");
            src.failed = Some((ago(wait), "no card".into()));
            assert!(src.poll().is_err());
            assert_eq!(opens.load(Ordering::SeqCst), n as u32 + 1, "after {wait} s");
        }
        src.failed = Some((ago(600), "no card".into()));
        assert!(src.poll().is_err() && src.source.is_some(), "opened, its poll fails");
        src.failing_since = Some(ago(598));
        assert!(src.poll().is_err() && src.source.is_some());
        src.failing_since = Some(ago(600));
        assert!(src.poll().is_err() && src.source.is_none(), "given up after as long a wait");
        assert!(src.poll().is_ok());
        assert_eq!((opens.load(Ordering::SeqCst), src.opens), (9, 0), "it works: from the start again");
        // Others keep their pace.
        let plain = Reopened::new("dies", half_a_minute, Err("no card".into()), || Ok(Dies(0)));
        assert_eq!(plain.longer(half_a_minute, 5), half_a_minute);
    }

    struct PanicsOnce(Arc<AtomicU32>);

    impl BlockingSource for PanicsOnce {
        fn name(&self) -> &str {
            "panics once"
        }
        fn poll(&mut self) -> anyhow::Result<Vec<SensorReading>> {
            if self.0.fetch_add(1, Ordering::SeqCst) == 0 {
                panic!("a reply nobody expected");
            }
            Ok(vec![SensorReading::new("test/n", "Test", SensorKind::Other, "n", 1.0)])
        }
        fn interval(&self) -> Duration {
            Duration::from_millis(20)
        }
    }

    #[test]
    fn a_poll_that_panics_is_an_error_and_the_next_one_runs() {
        let polls = Arc::new(AtomicU32::new(0));
        let mut src = Polled::spawn(PanicsOnce(Arc::clone(&polls)));
        let mut saw_error = false;
        assert!(wait_until(|| match src.read() {
            Ok(r) => !r.is_empty(),
            Err(e) => {
                assert!(e.to_string().contains("a reply nobody expected"), "{e}");
                saw_error = true;
                false
            }
        }));
        assert!(polls.load(Ordering::SeqCst) >= 2, "the worker carried on");
        let _ = saw_error;
    }

    #[test]
    fn reports_the_latest_error() {
        let polls = Arc::new(AtomicU32::new(0));
        let stopped = Arc::new(AtomicBool::new(false));
        let mut src = Polled::spawn(Counter {
            polls: Arc::clone(&polls),
            stopped: Arc::clone(&stopped),
            fail_every_other: true,
        });
        let mut saw_error = false;
        let mut saw_ok = false;
        assert!(wait_until(|| {
            match src.read() {
                Ok(r) if !r.is_empty() => saw_ok = true,
                Ok(_) => {}
                Err(e) => {
                    assert!(e.to_string().contains("failed"));
                    saw_error = true;
                }
            }
            saw_ok && saw_error
        }));
        drop(src);
        assert!(wait_until(|| stopped.load(Ordering::SeqCst)));
    }
}
