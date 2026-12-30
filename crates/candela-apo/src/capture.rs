//! The capture object (Windows): Candela's microphone effects behind the pipe
//! (`pipe.rs`, with the worker and settings threads of `host.rs`), for one slot
//! of one microphone (docs/protocols/windows-capture-apo.md, sections 4.2, 5 and
//! 13.7). Its COM side is `com.rs`, shared with the playback object.
//!
//! - It accepts every 32-bit float format, at any channel count and rate, and
//!   never suggests another; it refuses other formats, and a lock whose input
//!   and output differ in rate or channels. Every refusal counts towards the 10
//!   after which Windows turns off all of the microphone's effects (section 3.5),
//!   so whatever it can't process it passes through rather than refuse.
//! - After the effects, the stream mix (`mixin.rs`): the service's mix of the
//!   inputs the user chose, added from its ring of shared memory, which the mix
//!   thread (`mixmap.rs`) opens; without a ring the sound passes as the effects
//!   left it (docs/protocols/windows-audio-mixes.md).

use crate::com::{Apo, Block, Connection, Init, OBJECTS, Rt, block, float_format};
use crate::fault::Turn;
use crate::host::{self, Host, Info};
use crate::ids::{Flow, Slot};
use crate::mixin::{self, MixIn};
use crate::pipe::Front;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use windows::Win32::Foundation::E_FAIL;
use windows::Win32::Media::Audio::Apo::{
    APO_CONNECTION_PROPERTY, APOERR_ALREADY_INITIALIZED, APOERR_ALREADY_UNLOCKED, APOERR_APO_LOCKED, APOERR_FORMAT_NOT_SUPPORTED,
    APOERR_INVALID_CONNECTION_FORMAT, APOERR_NOT_INITIALIZED, IAudioMediaType,
};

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
    host: Host,
    latency_100ns: i64,
    /// Counts this instance among the locked ones (`streams.rs`) until it is
    /// dropped, after its threads have stopped and written their last status.
    _counted: crate::streams::Locked,
}

/// Candela's capture object, for one slot.
pub struct Plugin {
    slot: Slot,
    setup: Mutex<Setup>,
    rt: Rt<Front>,
    /// The stream mix, added after the effects (none for a discovery instance).
    mix: Rt<MixIn>,
    /// The input channel count the last accepted input format had.
    input_channels: AtomicU32,
}

impl Plugin {
    pub fn new(slot: Slot) -> Plugin {
        OBJECTS.fetch_add(1, Ordering::SeqCst);
        Plugin { slot, setup: Mutex::new(Setup::default()), rt: Rt::default(), mix: Rt::default(), input_channels: AtomicU32::new(0) }
    }

    fn setup(&self) -> windows_core::Result<std::sync::MutexGuard<'_, Setup>> {
        self.setup.lock().map_err(|_| E_FAIL.into())
    }

    /// Stops what a lock started.
    fn unlock_now(&self, setup: &mut Setup) -> bool {
        let Some(mut locked) = setup.locked.take() else {
            return false;
        };
        let front = self.rt.remove();
        let mix = self.mix.remove();
        locked.host.stop();
        drop(front);
        drop(mix);
        true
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

impl Apo for Plugin {
    fn class(&self) -> (Flow, Slot) {
        (Flow::Capture, self.slot)
    }

    fn reset(&self) -> windows_core::Result<()> {
        self.rt.touch(|front| front.shared().reset.store(true, Ordering::Release));
        Ok(())
    }

    fn latency(&self) -> windows_core::Result<i64> {
        Ok(self.setup()?.locked.as_ref().map_or(0, |l| l.latency_100ns))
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
            host::report_initialized(Flow::Capture, self.slot, &setup.endpoint, setup.locks);
        }
        Ok(())
    }

    fn input_format(&self, _opposite: Option<&IAudioMediaType>, requested: &IAudioMediaType) -> windows_core::Result<IAudioMediaType> {
        let format = float_format(requested).ok_or(APOERR_FORMAT_NOT_SUPPORTED)?;
        self.input_channels.store(format.channels, Ordering::SeqCst);
        Ok(requested.clone())
    }

    fn output_format(&self, _opposite: Option<&IAudioMediaType>, requested: &IAudioMediaType) -> windows_core::Result<IAudioMediaType> {
        float_format(requested).ok_or(APOERR_FORMAT_NOT_SUPPORTED)?;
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
        let (rate, channels) = (input.format.rate, input.format.channels);
        if rate != output.format.rate || channels != output.format.channels {
            return Err(APOERR_INVALID_CONNECTION_FORMAT.into());
        }
        let max_frames = input.max_frames.min(output.max_frames);
        if max_frames == 0 {
            return Err(APOERR_INVALID_CONNECTION_FORMAT.into());
        }
        setup.locks += 1;
        let info = Info { flow: Flow::Capture, slot: self.slot, endpoint: setup.endpoint.clone(), rate, channels, max_frames, locks: setup.locks };
        let counted = crate::streams::Locked::new(Flow::Capture, self.slot, &setup.endpoint);
        // An instance made only for listing never processes: pass-through, no
        // threads, should it be locked anyway.
        let mix = (!setup.discovery).then(|| mixin::Shared::new(mixin::token()));
        let (front, host) = if setup.discovery { (None, host::idle()) } else { host::start(info, mix.clone()) };
        let latency_100ns = front.as_ref().map_or(0, |f| f.shared().layout().latency_100ns());
        self.rt.install(front, channels, max_frames);
        self.mix.install(mix.map(|m| MixIn::new(m, rate, channels as usize)), channels, max_frames);
        setup.locked = Some(Locked { host, latency_100ns, _counted: counted });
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
        let Some(b): Option<Block<'_>> = (unsafe { block(inputs, input, outputs, output, channels as usize, max_frames) }) else {
            return;
        };
        self.rt.enter(|front, turn| {
            if turn == Turn::Back {
                // Tried again after a panic: from silence.
                front.shared().reset.store(true, Ordering::Release);
            }
            if turn != Turn::Broken {
                front.run(&mut *b.samples);
            }
        });
        self.mix.enter(|mix, turn| {
            if turn != Turn::Broken {
                mix.run(&mut *b.samples);
            }
        });
        b.finish();
    }

    fn broken(&self) {
        self.rt.break_down();
        self.mix.break_down();
    }
}
