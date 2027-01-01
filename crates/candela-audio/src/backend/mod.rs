//! Where sound comes from. A backend opens a [`Source`]; the capture thread then
//! reads from it.
//!
//! - `wasapi` (Windows): loopback capture of output devices, capture of input
//!   devices and of one app's sound, mixed when there are several.
//! - `synthetic` (everywhere): a generated song, for demo mode and tests.
//! - Linux: none yet (PulseAudio or PipeWire monitor sources could be added as
//!   another [`Source`]); capture reports `unsupported` and runs no thread.

pub(crate) mod synthetic;
#[cfg(windows)]
pub(crate) mod wasapi;
#[cfg(windows)]
pub(crate) mod wasapi_devices;

use crate::capture::SoundSource;
use crate::devices::{DemoLister, DeviceSource, Lister};
use candela_core::audio::AudioSourceRef;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// Why a source could not be opened or stopped working.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) enum SoundError {
    /// This system can't capture sound at all.
    Unsupported(String),
    /// The device failed or went away; worth retrying after a pause.
    Lost(String),
    /// The devices changed (a default device, or one chosen went or came back):
    /// open them again at once.
    Changed,
}

/// An open sound source, used only on the capture thread.
pub(crate) trait Source {
    /// The backend name shown in the status.
    fn backend(&self) -> &'static str;
    /// The device listened to, if it has a name.
    fn device(&self) -> Option<String>;
    fn sample_rate(&self) -> u32;
    fn channels(&self) -> u16;
    /// Waits up to `timeout` for sound and appends it to `buf` as interleaved
    /// samples (full scale ±1). Returns early, possibly with nothing, when the
    /// [`Waker`] rings. Nothing after the timeout means nothing is playing.
    fn read(&mut self, buf: &mut Vec<f32>, timeout: Duration) -> Result<(), SoundError>;
    /// What the user should know about the sources: one that isn't there and what
    /// stands in for it.
    fn notes(&self) -> Vec<String> {
        Vec::new()
    }
}

/// When to try again the sources that couldn't be opened while others were
/// (several sources on Windows: a microphone another program held for itself
/// at the start): [`Retry::FIRST`] after opening, then every [`Retry::THEN`].
/// A device that comes, goes or becomes the default opens them all at once
/// anyway.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) struct Retry {
    next: Instant,
}

#[cfg_attr(not(windows), allow(dead_code))]
impl Retry {
    pub(crate) const FIRST: Duration = Duration::from_secs(30);
    pub(crate) const THEN: Duration = Duration::from_secs(300);

    /// For sources opened at `now`.
    pub(crate) fn new(now: Instant) -> Self {
        Self { next: now + Self::FIRST }
    }

    /// Whether a try is due at `now`; when it is, the next one comes
    /// [`Retry::THEN`] later.
    pub(crate) fn due(&mut self, now: Instant) -> bool {
        if now < self.next {
            return false;
        }
        self.next = now + Self::THEN;
        true
    }
}

/// Whether this platform has a native sound backend.
pub(crate) const NATIVE_SUPPORTED: bool = cfg!(windows);

/// What the capture thread needs to do before opening sources (Windows: join
/// COM's multithreaded apartment); undone when dropped.
pub(crate) struct ThreadInit {
    #[cfg(windows)]
    _com: Option<wasapi::Com>,
}

pub(crate) fn thread_init() -> ThreadInit {
    ThreadInit {
        #[cfg(windows)]
        _com: wasapi::Com::init(),
    }
}

/// Opens `source` (on the capture thread).
pub(crate) fn open(
    source: &SoundSource,
    waker: &Arc<Waker>,
) -> Result<Box<dyn Source>, SoundError> {
    match source {
        SoundSource::Native(sources) => open_native(sources, waker),
        SoundSource::Synthetic(song) => Ok(Box::new(synthetic::SyntheticSource::new(
            song.clone(),
            Arc::clone(waker),
        ))),
    }
}

#[cfg(windows)]
fn open_native(
    sources: &[AudioSourceRef],
    waker: &Arc<Waker>,
) -> Result<Box<dyn Source>, SoundError> {
    wasapi::open(sources, waker)
}

#[cfg(not(windows))]
fn open_native(
    _sources: &[AudioSourceRef],
    _waker: &Arc<Waker>,
) -> Result<Box<dyn Source>, SoundError> {
    Err(SoundError::Unsupported(unsupported()))
}

/// Lists the devices (on the device monitor's thread).
pub(crate) fn lister(source: DeviceSource) -> Box<dyn Lister> {
    match source {
        DeviceSource::Demo => Box::new(DemoLister::new()),
        DeviceSource::Native => native_lister(),
    }
}

#[cfg(windows)]
fn native_lister() -> Box<dyn Lister> {
    Box::new(wasapi_devices::WasapiLister::new())
}

#[cfg(not(windows))]
fn native_lister() -> Box<dyn Lister> {
    use crate::devices::{DeviceList, Inputs};
    use std::collections::BTreeMap;
    struct Unsupported;
    impl Lister for Unsupported {
        fn list(&mut self) -> Result<DeviceList, String> {
            Err(format!(
                "choosing sound devices is not supported on {} yet",
                std::env::consts::OS
            ))
        }
        fn levels(&mut self, _inputs: &Inputs, _out: &mut BTreeMap<String, f32>) {}
    }
    Box::new(Unsupported)
}

/// How samples are stored in a device's buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) enum SampleFormat {
    F32,
    I16,
    I24,
    I32,
}

/// The sample format for a buffer of `bits`-bit samples that are float or PCM
/// (integer); `None` for anything else.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn sample_format(float: bool, pcm: bool, bits: u16) -> Option<SampleFormat> {
    match (float, pcm, bits) {
        (true, _, 32) => Some(SampleFormat::F32),
        (false, true, 16) => Some(SampleFormat::I16),
        (false, true, 24) => Some(SampleFormat::I24),
        (false, true, 32) => Some(SampleFormat::I32),
        _ => None,
    }
}

/// Appends the little-endian samples in `bytes` to `out`, scaled to ±1.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn decode(bytes: &[u8], format: SampleFormat, out: &mut Vec<f32>) {
    match format {
        SampleFormat::F32 => out.extend(
            bytes
                .chunks_exact(4)
                .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])),
        ),
        SampleFormat::I16 => out.extend(
            bytes
                .chunks_exact(2)
                .map(|b| f32::from(i16::from_le_bytes([b[0], b[1]])) / 32_768.0),
        ),
        SampleFormat::I24 => out.extend(
            bytes
                .chunks_exact(3)
                .map(|b| (i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8) as f32 / 8_388_608.0),
        ),
        SampleFormat::I32 => out.extend(
            bytes
                .chunks_exact(4)
                .map(|b| i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f32 / 2_147_483_648.0),
        ),
    }
}

/// What the status says where there is no native backend.
pub(crate) fn unsupported() -> String {
    format!(
        "listening to the sound played is not supported on {} yet",
        std::env::consts::OS
    )
}

/// Wakes the capture thread early: to stop it, or (Windows) when the devices
/// change.
pub(crate) struct Waker {
    stop: AtomicBool,
    sleep: Mutex<()>,
    wake: Condvar,
    /// The event WASAPI reads wait on besides the device's.
    #[cfg(windows)]
    pub(crate) event: wasapi::Event,
}

impl Waker {
    pub(crate) fn new() -> Result<Self, String> {
        Ok(Self {
            stop: AtomicBool::new(false),
            sleep: Mutex::new(()),
            wake: Condvar::new(),
            #[cfg(windows)]
            event: wasapi::Event::new().map_err(|e| format!("creating an event: {e}"))?,
        })
    }

    /// Asks the thread to stop, waking it.
    pub(crate) fn stop(&self) {
        self.stop.store(true, Ordering::Release);
        self.ring();
    }

    pub(crate) fn stopped(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }

    /// Wakes a sleep or read without stopping.
    pub(crate) fn ring(&self) {
        let _guard = self.sleep.lock().unwrap_or_else(PoisonError::into_inner);
        self.wake.notify_all();
        #[cfg(windows)]
        self.event.set();
    }

    /// Sleeps until `deadline`; returns early when stopped.
    pub(crate) fn sleep_until(&self, deadline: Instant) {
        let mut guard = self.sleep.lock().unwrap_or_else(PoisonError::into_inner);
        while !self.stopped() {
            let now = Instant::now();
            if now >= deadline {
                break;
            }
            guard = self
                .wake
                .wait_timeout(guard, deadline - now)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sources_that_failed_are_tried_after_30_s_then_every_5_minutes() {
        let start = Instant::now();
        let mut retry = Retry::new(start);
        let at = |s: u64| start + Duration::from_secs(s);
        assert!(!retry.due(at(29)), "not before 30 s");
        assert!(retry.due(at(30)));
        assert!(!retry.due(at(31)) && !retry.due(at(329)), "then not for five minutes");
        assert!(retry.due(at(330)));
        assert!(!retry.due(at(600)) && retry.due(at(630)));
    }

    #[test]
    fn sample_formats_and_decoding() {
        assert_eq!(sample_format(true, false, 32), Some(SampleFormat::F32));
        assert_eq!(sample_format(false, true, 24), Some(SampleFormat::I24));
        assert_eq!(
            sample_format(true, false, 64),
            None,
            "doubles aren't a mix format"
        );
        assert_eq!(sample_format(false, false, 16), None);
        let mut out = Vec::new();
        decode(
            &[0.5f32.to_le_bytes(), (-1.0f32).to_le_bytes()].concat(),
            SampleFormat::F32,
            &mut out,
        );
        decode(&[0x00, 0x40, 0x00, 0x80], SampleFormat::I16, &mut out);
        decode(
            &[0x00, 0x00, 0x40, 0xff, 0xff, 0xff],
            SampleFormat::I24,
            &mut out,
        );
        decode(&i32::MIN.to_le_bytes(), SampleFormat::I32, &mut out);
        assert_eq!(out, [0.5, -1.0, 0.5, -1.0, 0.5, -1.0 / 8_388_608.0, -1.0]);
        // A partial sample at the end is left out.
        let mut short = Vec::new();
        decode(&[1, 2, 3], SampleFormat::I16, &mut short);
        assert_eq!(short.len(), 1);
    }

    #[test]
    fn the_waker_cuts_sleeps_short() {
        let waker = Arc::new(Waker::new().unwrap());
        let w = Arc::clone(&waker);
        let t = Instant::now();
        let stopper = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            w.stop();
        });
        waker.sleep_until(Instant::now() + Duration::from_secs(10));
        assert!(waker.stopped() && t.elapsed() < Duration::from_secs(2));
        stopper.join().unwrap();
    }
}
