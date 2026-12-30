//! The playback object (Windows): an output's chain (`playback.rs`) run inside
//! the processing call, for one slot of one output
//! (docs/protocols/windows-render-apo.md, sections 4.2, 6, 8 and 13.7). Its COM
//! side is `com.rs`, shared with the capture object.
//!
//! - **Formats** (section 4.2): 32-bit float only. The two sides must match in
//!   rate, channel count and layout, in both slots (it declares that they must:
//!   flags 15), else APOERR FORMAT NOT SUPPORTED. It never changes a format and
//!   never suggests one. Within float it refuses no rate and no channel count:
//!   what the effects can't take passes through untouched (section 9).
//! - **Lock For Process** reads the output's settings at once (neutral when
//!   there are none or they can't be read), makes the chain, and starts the
//!   settings thread, the only thread it adds (section 6). Get Latency answers 0:
//!   nothing looks ahead, nothing is delayed.
//! - **The settings thread** watches the output's value in the `RenderEffects`
//!   settings key, named after its endpoint GUID: new settings go to the chain
//!   through its handle and glide; effects switched off bypass it, with a fade.
//!   Settings it can't read leave the last good ones running, and the status
//!   says so. It writes the status: the lock (format, rate, channels, latency),
//!   the blocks processed and when the last came, and any fault; every second
//!   for the first ten seconds of a lock, so the setup's check sees the count go
//!   up, then when something changes and at least every ten seconds.
//! - **Faults**: a panic in the processing call passes the sound untouched for
//!   the rest of the lock, and the status says so.

use crate::com::{Apo, Connection, Init, OBJECTS, Rt, block, float_format};
use crate::fault::Turn;
use crate::host::{self, Event, GAP, Host, Info, Key, QUIET, Value, Watched};
use crate::ids::{Flow, MAX_SETTINGS_BYTES, Slot, Status};
use crate::playback::{Output, Playback, Shared, settings_from};
use candela_micfx::OutputHandle;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::E_FAIL;
use windows::Win32::Media::Audio::Apo::{
    APO_CONNECTION_PROPERTY, APOERR_ALREADY_INITIALIZED, APOERR_ALREADY_UNLOCKED, APOERR_APO_LOCKED, APOERR_FORMAT_NOT_SUPPORTED,
    APOERR_INVALID_CONNECTION_FORMAT, APOERR_NOT_INITIALIZED, IAudioMediaType,
};
use windows::Win32::System::Registry::KEY_QUERY_VALUE;

/// How long after a lock the status is written every second.
const EAGER: Duration = Duration::from_secs(10);

/// What the setup calls keep.
#[derive(Default)]
struct Setup {
    initialized: bool,
    /// Made only to list the effects: no thread, no status.
    discovery: bool,
    endpoint: String,
    locks: u64,
    locked: Option<Locked>,
}

struct Locked {
    /// The settings thread; none for an instance made only for listing.
    host: Host,
    shared: Arc<Shared>,
}

/// Candela's playback object, for one slot.
pub struct Plugin {
    slot: Slot,
    setup: Mutex<Setup>,
    rt: Rt<Playback>,
    /// The input channel count the last accepted input format had.
    input_channels: AtomicU32,
}

impl Plugin {
    pub fn new(slot: Slot) -> Plugin {
        OBJECTS.fetch_add(1, Ordering::SeqCst);
        Plugin { slot, setup: Mutex::new(Setup::default()), rt: Rt::default(), input_channels: AtomicU32::new(0) }
    }

    fn setup(&self) -> windows_core::Result<std::sync::MutexGuard<'_, Setup>> {
        self.setup.lock().map_err(|_| E_FAIL.into())
    }

    /// Stops what a lock started; the chain is dropped here, never in the
    /// processing call.
    fn unlock_now(&self, setup: &mut Setup) -> bool {
        let Some(mut locked) = setup.locked.take() else {
            return false;
        };
        let front = self.rt.remove();
        locked.host.stop();
        drop(front);
        true
    }

    /// A format of either side, against the other side's if the engine gave it.
    fn format(opposite: Option<&IAudioMediaType>, requested: &IAudioMediaType) -> windows_core::Result<u32> {
        let format = float_format(requested).ok_or(APOERR_FORMAT_NOT_SUPPORTED)?;
        if let Some(other) = opposite {
            match float_format(other) {
                Some(other) if other.matches(format) => {}
                _ => return Err(APOERR_FORMAT_NOT_SUPPORTED.into()),
            }
        }
        Ok(format.channels)
    }
}

impl Drop for Plugin {
    fn drop(&mut self) {
        if let Ok(mut setup) = self.setup.lock() {
            self.unlock_now(&mut setup);
        }
        OBJECTS.fetch_sub(1, Ordering::SeqCst);
    }
}

/// The output's value as the lock reads it, and the settings to start from.
fn first_settings(endpoint: &str) -> (Option<Value>, Output, Option<String>) {
    let Some(key) = Key::open(Flow::Render.settings_key(), KEY_QUERY_VALUE) else {
        // Not there (yet): neutral, and the settings thread keeps looking.
        return (None, Output::neutral(), None);
    };
    let value = key.text(endpoint);
    let (output, error) = match &value {
        Ok(None) => (Output::neutral(), None),
        Ok(Some(text)) => match settings_from(text, endpoint) {
            Ok(o) => (o, None),
            Err(e) => (Output::neutral(), Some(format!("the settings couldn't be read ({e}); the effects start neutral"))),
        },
        Err(e) => (Output::neutral(), Some(format!("the settings couldn't be read ({e}); the effects start neutral"))),
    };
    (Some(value), output, error)
}

impl Apo for Plugin {
    fn class(&self) -> (Flow, Slot) {
        (Flow::Render, self.slot)
    }

    fn reset(&self) -> windows_core::Result<()> {
        if let Some(l) = &self.setup()?.locked {
            l.shared.reset.store(true, Ordering::Release);
        }
        Ok(())
    }

    fn latency(&self) -> windows_core::Result<i64> {
        // No look-ahead (section 8.3): nothing is delayed.
        Ok(0)
    }

    fn initialize(&self, init: Init) -> windows_core::Result<()> {
        let mut setup = self.setup()?;
        if setup.initialized {
            return Err(APOERR_ALREADY_INITIALIZED.into());
        }
        setup.initialized = true;
        setup.discovery = init.discovery;
        setup.endpoint = init.endpoint;
        if !setup.discovery {
            host::report_initialized(Flow::Render, self.slot, &setup.endpoint, setup.locks);
        }
        Ok(())
    }

    fn input_format(&self, opposite: Option<&IAudioMediaType>, requested: &IAudioMediaType) -> windows_core::Result<IAudioMediaType> {
        let channels = Self::format(opposite, requested)?;
        self.input_channels.store(channels, Ordering::SeqCst);
        Ok(requested.clone())
    }

    fn output_format(&self, opposite: Option<&IAudioMediaType>, requested: &IAudioMediaType) -> windows_core::Result<IAudioMediaType> {
        Self::format(opposite, requested)?;
        Ok(requested.clone())
    }

    fn input_channels(&self) -> windows_core::Result<u32> {
        let (locked, _) = self.rt.layout();
        Ok(if locked > 0 { locked } else { self.input_channels.load(Ordering::SeqCst) })
    }

    fn lock(&self, connections: windows_core::Result<(Connection, Connection)>) -> windows_core::Result<()> {
        let mut setup = self.setup()?;
        if !setup.initialized {
            return Err(APOERR_NOT_INITIALIZED.into());
        }
        if setup.locked.is_some() {
            return Err(APOERR_APO_LOCKED.into());
        }
        let (input, output) = connections?;
        if !input.format.matches(output.format) {
            return Err(APOERR_INVALID_CONNECTION_FORMAT.into());
        }
        let max_frames = input.max_frames.min(output.max_frames);
        if max_frames == 0 {
            return Err(APOERR_INVALID_CONNECTION_FORMAT.into());
        }
        setup.locks += 1;
        let format = input.format;
        let shared = Arc::new(Shared::default());
        if setup.discovery {
            // Made for listing: pass-through, no thread, no status.
            self.rt.install(None, format.channels, max_frames);
            setup.locked = Some(Locked { host: host::idle(), shared });
            return Ok(());
        }
        let endpoint = setup.endpoint.clone();
        let (read, first, error) = first_settings(&endpoint);
        let started = Playback::start(format, max_frames, &first, Arc::clone(&shared));
        let info = Info { flow: Flow::Render, slot: self.slot, endpoint: endpoint.clone(), rate: format.rate, channels: format.channels, max_frames, locks: setup.locks };
        let mut watched = Watch {
            report: Report::new(info, Arc::clone(&shared), started.why, error, !first.on),
            handle: started.handle,
        };
        let host = host::settings_thread("candela-apo playback settings", move |stop: &AtomicBool, wake: Option<&Event>| {
            host::watch(&mut watched, Flow::Render, &endpoint, read, stop, wake);
        });
        self.rt.install(Some(started.playback), format.channels, max_frames);
        setup.locked = Some(Locked { host, shared });
        Ok(())
    }

    fn unlock(&self) -> windows_core::Result<()> {
        let mut setup = self.setup()?;
        if self.unlock_now(&mut setup) { Ok(()) } else { Err(APOERR_ALREADY_UNLOCKED.into()) }
    }

    unsafe fn process(
        &self,
        inputs: u32,
        input: *const *const APO_CONNECTION_PROPERTY,
        outputs: u32,
        output: *mut *mut APO_CONNECTION_PROPERTY,
    ) {
        let (channels, max_frames) = self.rt.layout();
        // SAFETY: the engine's arguments, with the lock's layout.
        let Some(b) = (unsafe { block(inputs, input, outputs, output, channels as usize, max_frames) }) else {
            return;
        };
        self.rt.enter(|playback, turn| match turn {
            Turn::Broken => playback.passed(),
            Turn::Back => {
                playback.restart();
                playback.run(&mut *b.samples);
            }
            Turn::Run => playback.run(&mut *b.samples),
        });
        b.finish();
    }

    fn broken(&self) {
        self.rt.break_down();
    }
}

/// The status of one lock, as the settings thread keeps it.
struct Report {
    info: Info,
    shared: Arc<Shared>,
    /// Why the sound passes untouched, if the format is one the effects can't
    /// take.
    why: Option<String>,
    /// The last problem with the settings.
    error: Option<String>,
    bypass: bool,
    blocks: u64,
    last_block_ms: u64,
    locked_at: Instant,
    last_write: Option<Instant>,
    last_seen: String,
}

impl Report {
    fn new(info: Info, shared: Arc<Shared>, why: Option<String>, error: Option<String>, bypass: bool) -> Report {
        Report { info, shared, why, error, bypass, blocks: 0, last_block_ms: 0, locked_at: Instant::now(), last_write: None, last_seen: String::new() }
    }

    fn status(&self, stopped: bool) -> Status {
        let fallbacks = self.shared.fallbacks.load(Ordering::Relaxed);
        let passing = self.shared.passing.load(Ordering::Relaxed);
        let state = if stopped {
            "stopped"
        } else if self.why.is_some() || passing {
            "passthrough"
        } else if self.bypass {
            "bypassed"
        } else {
            "processing"
        };
        let error = match (&self.why, passing) {
            (Some(why), _) => why.clone(),
            (None, true) => "the effects failed, so the sound passes untouched until they are tried again".to_string(),
            (None, false) => self.error.clone().unwrap_or_default(),
        };
        Status { fallbacks, blocks: self.blocks, last_block_ms: self.last_block_ms, error, ..self.info.status(state) }
    }

    /// Writes the status when due: `force`; or changed and a second since the
    /// last write (the block count counting as a change for the first ten
    /// seconds of the lock); or ten seconds since it.
    fn write(&mut self, force: bool, stopped: bool) {
        let blocks = self.shared.blocks.load(Ordering::Relaxed);
        let counted = blocks != self.blocks;
        if counted {
            self.blocks = blocks;
            self.last_block_ms = host::now_ms();
        }
        let status = self.status(stopped);
        let seen = Status { written_ms: 0, last_block_ms: 0, blocks: 0, ..status.clone() }.to_json();
        let since = self.last_write.map(|t| t.elapsed());
        let changed = seen != self.last_seen || (counted && self.locked_at.elapsed() < EAGER);
        let due = force || since.is_none_or(|d| d >= QUIET) || (changed && since.is_some_and(|d| d >= GAP));
        if due {
            host::write_status(self.info.flow, &status);
            self.last_write = Some(Instant::now());
            self.last_seen = seen;
        }
    }
}

/// An output's settings thread's charge: its status and the chain's handle
/// (none when the effects don't run at the lock's format).
struct Watch {
    report: Report,
    handle: Option<OutputHandle>,
}

impl Watched for Watch {
    fn wants_settings(&self) -> bool {
        self.handle.is_some()
    }

    /// New settings go to the chain (they glide), the switch to the bypass (a
    /// fade); settings that can't be read leave the last good ones running.
    fn apply(&mut self, value: Value) {
        let output = match value {
            Ok(None) => Ok(Output::neutral()),
            Ok(Some(text)) if text.len() > MAX_SETTINGS_BYTES => Err(format!("the settings are too long ({} bytes)", text.len())),
            Ok(Some(text)) => settings_from(&text, &self.report.info.endpoint),
            Err(e) => Err(e),
        };
        match output {
            Ok(o) => {
                if let Some(h) = &mut self.handle {
                    h.set(&o.settings);
                }
                self.report.shared.bypass.store(!o.on, Ordering::SeqCst);
                self.report.bypass = !o.on;
                self.report.error = None;
            }
            Err(e) => self.report.error = Some(format!("the settings couldn't be read ({e}); the last ones stay")),
        }
    }

    fn write(&mut self, force: bool, stopped: bool) {
        self.report.write(force, stopped);
    }
}
