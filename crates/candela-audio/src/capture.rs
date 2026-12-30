//! The capture thread: reads sound from a source, analyses it, hands the values to
//! the service and recovers from lost devices with backoff. Where the platform
//! has no backend, no thread starts at all.

use crate::analysis::{Analyzer, AudioValues};
pub use crate::backend::synthetic::Synthetic;
use crate::backend::{self, SoundError, Source, Waker};
use candela_core::audio::AudioSourceRef;
use serde::Serialize;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// First retry after a failure; doubles up to [`RETRY_MAX`].
const RETRY_MIN: Duration = Duration::from_millis(250);
const RETRY_MAX: Duration = Duration::from_secs(5);
/// Retry interval when the system can't capture at all.
const UNSUPPORTED_RETRY: Duration = Duration::from_secs(30);
/// How long a read waits while sound plays, and while all is quiet. Loopback
/// capture delivers nothing while nothing plays, so a read that times out is
/// silence; once the values have fallen to zero, the thread wakes only this
/// often (sound starting wakes it at once).
const READ_WAIT: Duration = Duration::from_millis(20);
const QUIET_WAIT: Duration = Duration::from_millis(250);
/// After this long without sound the state is `silent`.
const SILENT_AFTER: Duration = Duration::from_millis(500);
/// Sound missing for this long is silence (and analysed as such, so the lights
/// fall smoothly); shorter gaps are just a read that woke early.
const GAP_IS_SILENCE: Duration = Duration::from_millis(40);
/// The longest gap analysed as silence, sample by sample. A longer one (the PC
/// slept, or the thread was held up for long) starts the analysis over
/// instead: after a second of silence the lights are dark anyway, and eight
/// hours of zeros would be over a billion samples to work through on waking.
const MAX_GAP_FILL: Duration = Duration::from_secs(1);

/// What to do about `gap` without sound at `rate` Hz.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Gap {
    /// Too short to be silence: a read that woke early.
    Wait,
    /// Analyse this many frames of silence.
    Silence(usize),
    /// Longer than [`MAX_GAP_FILL`]: start the analysis over from silence.
    StartOver,
}

fn gap(gap: Duration, rate: u32) -> Gap {
    if gap < GAP_IS_SILENCE {
        Gap::Wait
    } else if gap > MAX_GAP_FILL {
        Gap::StartOver
    } else {
        Gap::Silence((gap.as_secs_f64() * f64::from(rate)) as usize)
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Where sound comes from.
#[derive(Clone, Debug)]
pub enum SoundSource {
    /// The system's devices and apps (Windows), mixed when there are several;
    /// devices that aren't there are stood in for by the default device.
    Native(Vec<AudioSourceRef>),
    /// A generated song, for demo mode and tests.
    Synthetic(Synthetic),
}

impl Default for SoundSource {
    /// What the PC plays: the default output device, following changes.
    fn default() -> Self {
        Self::Native(vec![AudioSourceRef::DefaultOutput])
    }
}

/// What to capture.
#[derive(Clone, Debug, Default)]
pub struct CaptureConfig {
    pub source: SoundSource,
    /// Show sound alike at any volume (see [`crate::analysis`]).
    pub auto_gain: bool,
}

/// `capture.state` in `GET /api/audio`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureState {
    /// Nothing uses sound, so nothing is captured.
    Idle,
    /// Sound is analysed.
    Ok,
    /// Capturing, but nothing plays.
    Silent,
    /// The device failed or went away; retrying.
    Lost,
    /// No sound backend on this platform.
    Unsupported,
}

/// The `capture` object of `GET /api/audio`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CaptureStatus {
    /// A capture thread runs.
    pub active: bool,
    pub state: CaptureState,
    /// `wasapi` or `synthetic`; `null` while none is open.
    pub backend: Option<String>,
    /// What is listened to (devices and app, joined with " + ").
    pub device: Option<String>,
    pub sample_rate: Option<u32>,
    pub channels: Option<u16>,
    pub error: Option<String>,
    /// What the user should know: a chosen device that isn't connected and what
    /// stands in for it, an app that isn't running.
    pub notes: Vec<String>,
}

impl CaptureStatus {
    /// The status while nothing is captured.
    pub fn idle() -> Self {
        Self {
            active: false,
            state: CaptureState::Idle,
            backend: None,
            device: None,
            sample_rate: None,
            channels: None,
            error: None,
            notes: Vec::new(),
        }
    }
}

/// Gets new values about every 10 ms while sound is analysed (zeros now and then
/// while all is quiet), and `None` when there are none any more: the capture
/// stopped, or the device was lost.
pub type Sink = Box<dyn FnMut(Option<&AudioValues>) + Send>;

/// State shared by an [`AudioCapture`] handle and its thread.
struct Shared {
    waker: Arc<Waker>,
    status: Mutex<CaptureStatus>,
}

/// A running capture on its own thread.
///
/// Every method returns at once, so the render thread can use it. Dropping it
/// stops the thread without waiting (it exits within one read, at most
/// [`QUIET_WAIT`]); [`AudioCapture::stop`] waits.
pub struct AudioCapture {
    shared: Option<Arc<Shared>>,
    status: CaptureStatus,
    thread: Option<JoinHandle<()>>,
}

impl AudioCapture {
    /// Starts capturing into `sink`. Where native capture isn't supported, no
    /// thread starts and the status says so.
    pub fn start(config: CaptureConfig, sink: Sink) -> Self {
        let idle = |state, error: String| Self {
            shared: None,
            status: CaptureStatus {
                state,
                error: Some(error),
                ..CaptureStatus::idle()
            },
            thread: None,
        };
        if matches!(config.source, SoundSource::Native(_)) && !backend::NATIVE_SUPPORTED {
            return idle(CaptureState::Unsupported, backend::unsupported());
        }
        let waker = match Waker::new() {
            Ok(w) => Arc::new(w),
            Err(e) => return idle(CaptureState::Lost, e),
        };
        let shared = Arc::new(Shared {
            waker,
            status: Mutex::new(CaptureStatus {
                active: true,
                state: CaptureState::Silent,
                ..CaptureStatus::idle()
            }),
        });
        let worker = Worker {
            shared: Arc::clone(&shared),
            config,
            sink,
        };
        match std::thread::Builder::new()
            .name("audio-capture".into())
            .spawn(move || worker.run())
        {
            Ok(thread) => Self {
                shared: Some(shared),
                status: CaptureStatus::idle(),
                thread: Some(thread),
            },
            Err(e) => idle(
                CaptureState::Lost,
                format!("starting the capture thread: {e}"),
            ),
        }
    }

    pub fn status(&self) -> CaptureStatus {
        match &self.shared {
            Some(s) => lock(&s.status).clone(),
            None => self.status.clone(),
        }
    }

    /// Stops and waits for the thread (normally within one read).
    pub fn stop(mut self) {
        if let Some(s) = &self.shared {
            s.waker.stop();
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for AudioCapture {
    fn drop(&mut self) {
        if let Some(s) = &self.shared {
            s.waker.stop();
        }
    }
}

/// Exponential retry delays.
#[derive(Default)]
struct Backoff {
    failures: u32,
}

impl Backoff {
    fn next(&mut self) -> Duration {
        let delay = RETRY_MIN * 2u32.pow(self.failures.min(10));
        self.failures = self.failures.saturating_add(1);
        delay.min(RETRY_MAX)
    }

    fn reset(&mut self) {
        self.failures = 0;
    }
}

struct Worker {
    shared: Arc<Shared>,
    config: CaptureConfig,
    sink: Sink,
}

/// An open source with its analyser.
struct Open {
    source: Box<dyn Source>,
    analyzer: Analyzer,
    channels: usize,
    /// Wall time up to which sound (or silence) has been analysed.
    fed: Instant,
    /// When sound last came.
    heard: Instant,
}

impl Worker {
    fn run(mut self) {
        // COM (Windows) for the thread's lifetime; dropped after the source.
        let _init = backend::thread_init();
        let waker = Arc::clone(&self.shared.waker);
        let mut open: Option<Open> = None;
        let mut backoff = Backoff::default();
        let mut buf = Vec::new();
        while !waker.stopped() {
            let Some(o) = open.as_mut() else {
                match backend::open(&self.config.source, &waker) {
                    Ok(source) => {
                        open = Some(self.opened(source));
                    }
                    Err(SoundError::Changed) => {}
                    Err(e) => {
                        let wait = if matches!(e, SoundError::Unsupported(_)) {
                            UNSUPPORTED_RETRY
                        } else {
                            backoff.next()
                        };
                        self.failed(e);
                        waker.sleep_until(Instant::now() + wait);
                    }
                }
                continue;
            };
            let quiet = o.analyzer.values().is_silent();
            buf.clear();
            match o
                .source
                .read(&mut buf, if quiet { QUIET_WAIT } else { READ_WAIT })
            {
                Ok(()) => {
                    let now = Instant::now();
                    let sink = &mut self.sink;
                    if !buf.is_empty() {
                        o.analyzer.push(&buf, o.channels, &mut |v| sink(Some(v)));
                        o.fed = now;
                        o.heard = now;
                        backoff.reset();
                    } else if quiet {
                        // All quiet: keep the zeros fresh, analyse nothing.
                        o.fed = now;
                        sink(Some(o.analyzer.values()));
                    } else {
                        // Nothing came: loopback sends nothing while nothing plays.
                        match gap(now.saturating_duration_since(o.fed), o.source.sample_rate()) {
                            Gap::Wait => {}
                            Gap::Silence(frames) => {
                                o.analyzer.push_silence(frames, &mut |v| sink(Some(v)));
                                o.fed = now;
                            }
                            Gap::StartOver => {
                                o.analyzer.reset();
                                sink(Some(o.analyzer.values()));
                                o.fed = now;
                            }
                        }
                    }
                    let state = if now.saturating_duration_since(o.heard) < SILENT_AFTER {
                        CaptureState::Ok
                    } else {
                        CaptureState::Silent
                    };
                    let mut status = lock(&self.shared.status);
                    if status.state != state {
                        status.state = state;
                    }
                }
                Err(SoundError::Changed) => {
                    tracing::info!("the sound devices changed; opening them again");
                    open = None;
                }
                Err(e) => {
                    open = None;
                    self.failed(e);
                    waker.sleep_until(Instant::now() + backoff.next());
                }
            }
        }
        // Release the device before saying the values are gone.
        drop(open);
        (self.sink)(None);
        lock(&self.shared.status).active = false;
    }

    fn opened(&mut self, source: Box<dyn Source>) -> Open {
        let (rate, channels) = (source.sample_rate(), source.channels());
        let mut status = lock(&self.shared.status);
        if status.error.take().is_some() {
            tracing::info!("listening to sound again");
        }
        status.backend = Some(source.backend().to_string());
        status.device = source.device();
        status.sample_rate = Some(rate);
        status.channels = Some(channels);
        status.notes = source.notes();
        for note in &status.notes {
            tracing::info!("sound capture: {note}");
        }
        status.state = CaptureState::Silent;
        tracing::info!(
            backend = source.backend(),
            rate,
            channels,
            "listening to {:?}",
            source
                .device()
                .as_deref()
                .unwrap_or("the default output device")
        );
        let now = Instant::now();
        Open {
            analyzer: Analyzer::new(rate, self.config.auto_gain),
            channels: usize::from(channels.max(1)),
            source,
            fed: now,
            heard: now.checked_sub(SILENT_AFTER).unwrap_or(now),
        }
    }

    fn failed(&mut self, e: SoundError) {
        let (state, message) = match e {
            SoundError::Unsupported(m) => (CaptureState::Unsupported, m),
            SoundError::Lost(m) => (CaptureState::Lost, m),
            SoundError::Changed => return,
        };
        // No values now: bindings fall back and audio layers go dark.
        (self.sink)(None);
        let mut status = lock(&self.shared.status);
        if status.error.as_deref() != Some(message.as_str()) {
            tracing::warn!("sound capture: {message}");
        }
        status.state = state;
        status.error = Some(message);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    fn song(quiet: Option<(u64, u64)>) -> SoundSource {
        SoundSource::Synthetic(Synthetic {
            quiet: quiet.map(|(c, q)| (Duration::from_millis(c), Duration::from_millis(q))),
            ..Synthetic::demo()
        })
    }

    #[test]
    fn status_serialises_like_the_api() {
        assert_eq!(
            serde_json::to_value(CaptureStatus::idle()).unwrap(),
            serde_json::json!({ "active": false, "state": "idle", "backend": null, "device": null,
                                "sample_rate": null, "channels": null, "error": null, "notes": [] })
        );
    }

    #[test]
    fn a_long_gap_starts_the_analysis_over_instead_of_being_filled() {
        assert_eq!(gap(Duration::from_millis(20), 48_000), Gap::Wait);
        assert_eq!(gap(Duration::from_millis(40), 48_000), Gap::Silence(1920));
        assert_eq!(gap(Duration::from_secs(1), 48_000), Gap::Silence(48_000));
        // A night's sleep: no billion samples of silence.
        assert_eq!(gap(Duration::from_millis(1001), 48_000), Gap::StartOver);
        assert_eq!(gap(Duration::from_secs(8 * 3600), 192_000), Gap::StartOver);
    }

    #[test]
    fn backoff_doubles_up_to_a_limit() {
        let mut b = Backoff::default();
        let delays: Vec<_> = (0..7).map(|_| b.next().as_millis()).collect();
        assert_eq!(delays, [250, 500, 1000, 2000, 4000, 5000, 5000]);
        b.reset();
        assert_eq!(b.next(), RETRY_MIN);
    }

    #[test]
    fn values_flow_until_stopped_then_go_away() {
        let (tx, rx) = mpsc::channel();
        let capture = AudioCapture::start(
            CaptureConfig {
                source: song(None),
                auto_gain: true,
            },
            Box::new(move |v: Option<&AudioValues>| {
                let _ = tx.send(v.copied());
            }),
        );
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut loud = 0;
        while loud < 20 {
            let v = rx
                .recv_timeout(Duration::from_secs(30))
                .expect("values keep coming");
            if v.is_some_and(|v| v.level > 0.3) {
                loud += 1;
            }
            assert!(Instant::now() < deadline, "the song never got loud");
        }
        // The status follows each read's values, so a slow machine may see them first.
        let mut status = capture.status();
        while status.state != CaptureState::Ok && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
            status = capture.status();
        }
        assert!(
            status.active && status.state == CaptureState::Ok,
            "{status:?}"
        );
        assert_eq!(status.backend.as_deref(), Some("synthetic"));
        assert_eq!(
            (status.sample_rate, status.channels),
            (Some(48_000), Some(2))
        );
        let t = Instant::now();
        capture.stop();
        assert!(t.elapsed() < Duration::from_millis(500), "stops promptly");
        // The last message says the values are gone.
        let rest: Vec<Option<AudioValues>> = rx.try_iter().collect();
        assert_eq!(rest.last(), Some(&None));
    }

    #[test]
    fn quiet_sound_falls_to_zero_and_wakes_rarely() {
        let (tx, rx) = mpsc::channel();
        // Plays for 300 ms of every 8 s, so it's quiet most of the time.
        let capture = AudioCapture::start(
            CaptureConfig {
                source: song(Some((8000, 7700))),
                auto_gain: false,
            },
            Box::new(move |v: Option<&AudioValues>| {
                let _ = tx.send((Instant::now(), v.copied()));
            }),
        );
        // Wait for a quiet stretch to settle, then count messages over a second of it.
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let (_, v) = rx.recv_timeout(Duration::from_secs(30)).unwrap();
            if v.is_some_and(|v| v.is_silent()) && capture.status().state == CaptureState::Silent {
                break;
            }
            assert!(Instant::now() < deadline, "never quiet");
        }
        let from = Instant::now();
        let to = from + Duration::from_millis(1000);
        let mut count = 0;
        while Instant::now() < to {
            if let Ok((at, Some(v))) = rx.recv_timeout(Duration::from_millis(1000)) {
                // Sent before the count began, and waiting while this thread was slow.
                if at < from {
                    continue;
                }
                // Sent after it: the wait for a message may go past the second.
                if at > to {
                    break;
                }
                if !v.is_silent() {
                    // The song came back: that's fine, it just can't be counted.
                    break;
                }
                count += 1;
            }
        }
        // (Four, and a few more when a slow computer catches up; many times that while sound plays.)
        assert!(count <= 20, "{count} messages a second while quiet");
        capture.stop();
    }

    #[cfg(not(windows))]
    #[test]
    fn native_capture_is_unsupported_here_and_runs_no_thread() {
        let capture =
            AudioCapture::start(CaptureConfig::default(), Box::new(|_| panic!("no values")));
        let status = capture.status();
        assert_eq!(status.state, CaptureState::Unsupported);
        assert!(!status.active && status.error.is_some(), "{status:?}");
        assert!(capture.thread.is_none());
        capture.stop();
    }
}
