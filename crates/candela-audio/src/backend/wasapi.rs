//! Windows: WASAPI capture of the sources chosen, with the operating system's own
//! interfaces for recording sound (OBS and Discord use the same ones). Nothing is
//! injected into other processes.
//!
//! - Output devices: loopback capture of what one plays; the default output
//!   follows a change of default.
//! - Input devices (microphones, line-in): plain capture; the default input
//!   follows a change of default too.
//! - One app: process loopback capture (`ActivateAudioInterfaceAsync` with
//!   `AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK`, Windows 10 2004 and later) of
//!   its process and the processes it started, found by its program file.
//! - Shared mode with the engine's mix format (usually 32-bit float), so the
//!   sound plays on untouched; event driven (the engine signals when a packet is
//!   ready; loopback streams from Windows 10 on, before that the reads' timeouts
//!   drain the buffer, and a stream that can't be event driven at all is read
//!   every 10 ms). While nothing plays, loopback delivers nothing and the thread
//!   only wakes when sound starts, or now and then to keep the values fresh.
//! - Several sources are mixed (see [`crate::mix`]).
//! - Devices come and go: an `IMMNotificationClient` wakes the thread when a
//!   default device it follows changes, or a device it uses (or stands in for)
//!   goes or comes back, and it opens the sources again. A chosen device that
//!   isn't there is stood in for by the default device of its kind, and the
//!   status says so; an app that isn't running is looked for every few seconds.

use super::{Retry, SampleFormat, SoundError, Source, Waker, decode, sample_format};
use crate::mix::Mixer;
use candela_core::audio::AudioSourceRef;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::{CloseHandle, HANDLE, PROPERTYKEY};
use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_E_DEVICE_INVALIDATED, AUDCLNT_SHAREMODE_SHARED,
    AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
    AUDCLNT_STREAMFLAGS_LOOPBACK, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
    AUDIOCLIENT_ACTIVATION_PARAMS, AUDIOCLIENT_ACTIVATION_PARAMS_0,
    AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK, AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS,
    ActivateAudioInterfaceAsync, DEVICE_STATE, DEVICE_STATE_ACTIVE, EDataFlow, ERole,
    IActivateAudioInterfaceAsyncOperation, IActivateAudioInterfaceCompletionHandler,
    IActivateAudioInterfaceCompletionHandler_Impl, IAudioCaptureClient, IAudioClient, IMMDevice,
    IMMDeviceEnumerator, IMMNotificationClient, IMMNotificationClient_Impl, MMDeviceEnumerator,
    PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE, VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
    WAVE_FORMAT_PCM, WAVEFORMATEX, WAVEFORMATEXTENSIBLE, WAVEFORMATEXTENSIBLE_0, eCapture,
    eConsole, eRender,
};
use windows::Win32::Media::KernelStreaming::{KSDATAFORMAT_SUBTYPE_PCM, WAVE_FORMAT_EXTENSIBLE};
use windows::Win32::Media::Multimedia::{KSDATAFORMAT_SUBTYPE_IEEE_FLOAT, WAVE_FORMAT_IEEE_FLOAT};
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{
    BLOB, CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
    CoUninitialize, STGM_READ,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    CreateEventW, SetEvent, WaitForMultipleObjects, WaitForSingleObject,
};
use windows::Win32::System::Variant::VT_BLOB;
use windows::core::{Interface, PCWSTR, PWSTR, implement};

/// Without engine signals, the buffer the engine keeps for us (100 ns units): room
/// for the reads in between. Event-driven shared mode takes the engine's own size
/// (the documentation asks for 0 there).
const POLL_BUFFER_HNS: i64 = 2_000_000;
/// Without engine signals, read this often.
const POLL: Duration = Duration::from_millis(10);
/// An app's processes are looked at this often: one that wasn't running may have
/// started, one listened to may have quit.
const APP_CHECK: Duration = Duration::from_secs(4);
/// How long activating an app's capture may take.
const APP_ACTIVATE_WAIT_MS: u32 = 5_000;
/// The format asked for an app's sound (process loopback has no mix format of its
/// own; the engine converts): 48 kHz, stereo, 16-bit PCM.
const APP_RATE: u32 = 48_000;
/// The flags of an app's capture for the mixes (docs/protocols/windows-audio-mixes.md,
/// 13.1): loopback, event driven, converted by the engine with its better rate
/// conversion; 0x88060000.
pub(crate) const MIX_APP_FLAGS: u32 = AUDCLNT_STREAMFLAGS_LOOPBACK
    | AUDCLNT_STREAMFLAGS_EVENTCALLBACK
    | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
    | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;

/// COM for the capture thread, in the multithreaded apartment.
pub(crate) struct Com;

impl Com {
    pub(crate) fn init() -> Option<Self> {
        keep_mta();
        // SAFETY: plain call on this thread; balanced in Drop when it succeeded
        // (S_FALSE, "already initialised", counts too).
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }
            .is_ok()
            .then_some(Self)
    }
}

/// Keeps the multithreaded apartment alive for the rest of the process, once.
/// The `windows` crate caches Windows Runtime activation factories (the media
/// session manager's) for the whole process; when the last thread in the
/// apartment uninitialises COM, Windows tears the apartment down and a cached
/// factory points at freed memory, so the next thread that asks for one crashes
/// (seen on the beta.19 test VM, a watcher restarted while the on-screen display
/// was edited). The usage this takes is never given back.
fn keep_mta() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        // SAFETY: plain call; the cookie is deliberately never passed to
        // CoDecrementMTAUsage.
        if let Err(e) = unsafe { windows::Win32::System::Com::CoIncrementMTAUsage() } {
            tracing::warn!("couldn't keep COM's multithreaded apartment alive: {e}");
        }
    });
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: balances the successful CoInitializeEx on this thread.
        unsafe { CoUninitialize() };
    }
}

/// An auto-reset Win32 event.
pub(crate) struct Event(HANDLE);

// SAFETY: an event handle may be used from any thread.
unsafe impl Send for Event {}
// SAFETY: as above; SetEvent and waits are thread safe.
unsafe impl Sync for Event {}

impl Event {
    pub(crate) fn new() -> windows::core::Result<Self> {
        // SAFETY: an unnamed auto-reset event, closed in Drop.
        unsafe { CreateEventW(None, false, false, PCWSTR::null()) }.map(Self)
    }

    pub(crate) fn set(&self) {
        // SAFETY: a valid event handle owned by self.
        let _ = unsafe { SetEvent(self.0) };
    }

    pub(crate) fn handle(&self) -> HANDLE {
        self.0
    }
}

impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: closes the handle created in `new`.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What device changes concern the sources open now.
#[derive(Default)]
struct Watching {
    /// Still opening: every change counts.
    opening: bool,
    /// A default device is used (chosen, or standing in).
    default_output: bool,
    default_input: bool,
    /// Devices used, and chosen ones that aren't there (coming back counts).
    ids: Vec<String>,
}

impl Watching {
    fn concerns_default(&self, flow: EDataFlow) -> bool {
        self.opening
            || (flow == eRender && self.default_output)
            || (flow == eCapture && self.default_input)
    }

    fn concerns(&self, id: &str) -> bool {
        self.opening || self.ids.iter().any(|i| i.eq_ignore_ascii_case(id))
    }
}

/// Wakes the capture thread when a device change concerns it.
#[implement(IMMNotificationClient)]
struct DeviceWatch {
    changed: Arc<AtomicBool>,
    watching: Arc<Mutex<Watching>>,
    waker: Arc<Waker>,
}

impl DeviceWatch_Impl {
    /// Called on a system thread: only flag it and wake the capture thread.
    fn change(&self) {
        self.changed.store(true, Ordering::Release);
        self.waker.ring();
    }

    fn device(&self, id: &PCWSTR) {
        // SAFETY: Windows passes a valid string (or null) for the call's duration.
        let id = if id.is_null() {
            String::new()
        } else {
            unsafe { id.to_string() }.unwrap_or_default()
        };
        if lock(&self.watching).concerns(&id) {
            self.change();
        }
    }
}

impl IMMNotificationClient_Impl for DeviceWatch_Impl {
    fn OnDeviceStateChanged(&self, id: &PCWSTR, _state: DEVICE_STATE) -> windows::core::Result<()> {
        self.device(id);
        Ok(())
    }

    fn OnDeviceAdded(&self, id: &PCWSTR) -> windows::core::Result<()> {
        self.device(id);
        Ok(())
    }

    fn OnDeviceRemoved(&self, id: &PCWSTR) -> windows::core::Result<()> {
        self.device(id);
        Ok(())
    }

    fn OnDefaultDeviceChanged(
        &self,
        flow: EDataFlow,
        role: ERole,
        _id: &PCWSTR,
    ) -> windows::core::Result<()> {
        if role == eConsole && lock(&self.watching).concerns_default(flow) {
            self.change();
        }
        Ok(())
    }

    fn OnPropertyValueChanged(
        &self,
        _id: &PCWSTR,
        _key: &PROPERTYKEY,
    ) -> windows::core::Result<()> {
        Ok(())
    }
}

/// The registered [`DeviceWatch`]; unregistered when dropped.
struct Watch {
    enumerator: IMMDeviceEnumerator,
    client: IMMNotificationClient,
}

impl Drop for Watch {
    fn drop(&mut self) {
        // SAFETY: unregisters the callback registered when this was made.
        let _ = unsafe {
            self.enumerator
                .UnregisterEndpointNotificationCallback(&self.client)
        };
    }
}

fn lost(what: &str, e: &windows::core::Error) -> SoundError {
    if e.code() == AUDCLNT_E_DEVICE_INVALIDATED {
        SoundError::Lost("a sound device went away".into())
    } else {
        SoundError::Lost(format!("{what}: {e}"))
    }
}

/// The device's name as Windows shows it ("Speakers (Realtek(R) Audio)").
pub(crate) fn device_name(device: &IMMDevice) -> Option<String> {
    // SAFETY: COM calls on valid interfaces; the PROPVARIANT frees itself.
    unsafe {
        let store = device.OpenPropertyStore(STGM_READ).ok()?;
        let value = store.GetValue(&PKEY_Device_FriendlyName).ok()?;
        Some(value.to_string()).filter(|n| !n.is_empty())
    }
}

/// A string COM allocated, copied out and freed.
pub(crate) fn take_pwstr(p: PWSTR) -> Option<String> {
    if p.is_null() {
        return None;
    }
    // SAFETY: a valid, CoTaskMemAlloc'd, nul-terminated string handed to us.
    unsafe {
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0.cast_const().cast()));
        s
    }
}

/// The device's id ("{0.0.0.00000000}.{...}").
pub(crate) fn device_id(device: &IMMDevice) -> Option<String> {
    // SAFETY: a COM call on a valid interface; the string is ours to free.
    take_pwstr(unsafe { device.GetId() }.ok()?)
}

/// The mix format, copied out of the engine's allocation.
#[derive(Clone, Copy)]
pub(crate) struct MixFormat {
    base: WAVEFORMATEX,
    ext: Option<WAVEFORMATEXTENSIBLE>,
}

impl MixFormat {
    fn read(client: &IAudioClient) -> Result<Self, SoundError> {
        // SAFETY: GetMixFormat returns a CoTaskMemAlloc'd WAVEFORMATEX followed by
        // `cbSize` more bytes (a WAVEFORMATEXTENSIBLE when tagged so); it is read
        // unaligned (the structs are packed) and freed here.
        unsafe {
            let mix = client
                .GetMixFormat()
                .map_err(|e| lost("reading the mix format", &e))?;
            let base: WAVEFORMATEX = std::ptr::read_unaligned(mix);
            let ext = (u32::from(base.wFormatTag) == WAVE_FORMAT_EXTENSIBLE && { base.cbSize }
                >= 22)
                .then(|| std::ptr::read_unaligned(mix.cast::<WAVEFORMATEXTENSIBLE>()));
            CoTaskMemFree(Some(mix.cast()));
            Ok(Self { base, ext })
        }
    }

    /// 16-bit PCM stereo at `rate`, for an app's sound.
    fn pcm16(rate: u32) -> Self {
        let channels = 2u16;
        let block = channels * 2;
        Self {
            base: WAVEFORMATEX {
                wFormatTag: WAVE_FORMAT_PCM as u16,
                nChannels: channels,
                nSamplesPerSec: rate,
                nAvgBytesPerSec: rate * u32::from(block),
                nBlockAlign: block,
                wBitsPerSample: 16,
                cbSize: 0,
            },
            ext: None,
        }
    }

    /// 32-bit float stereo at 48 kHz, in the extensible form (front left and
    /// right), for an app's sound in the mixes (13.1's 40 bytes).
    pub(crate) fn float48() -> Self {
        let base = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_EXTENSIBLE as u16,
            nChannels: 2,
            nSamplesPerSec: 48_000,
            nAvgBytesPerSec: 48_000 * 8,
            nBlockAlign: 8,
            wBitsPerSample: 32,
            cbSize: 22,
        };
        Self {
            base,
            ext: Some(WAVEFORMATEXTENSIBLE {
                Format: base,
                Samples: WAVEFORMATEXTENSIBLE_0 {
                    wValidBitsPerSample: 32,
                },
                dwChannelMask: 3,
                SubFormat: KSDATAFORMAT_SUBTYPE_IEEE_FLOAT,
            }),
        }
    }

    /// The channel mask (0 without the extensible form).
    fn mask(&self) -> u32 {
        self.ext.map_or(0, |e| e.dwChannelMask)
    }

    fn ptr(&self) -> *const WAVEFORMATEX {
        match &self.ext {
            Some(e) => std::ptr::from_ref(e).cast(),
            None => &self.base,
        }
    }

    fn sample(&self) -> Option<SampleFormat> {
        let tag = u32::from(self.base.wFormatTag);
        let sub = self.ext.map(|e| e.SubFormat);
        let float = tag == WAVE_FORMAT_IEEE_FLOAT || sub == Some(KSDATAFORMAT_SUBTYPE_IEEE_FLOAT);
        let pcm = tag == WAVE_FORMAT_PCM || sub == Some(KSDATAFORMAT_SUBTYPE_PCM);
        sample_format(float, pcm, self.base.wBitsPerSample)
    }
}

/// One open capture stream: a device, or an app's sound.
pub(crate) struct Stream {
    client: IAudioClient,
    capture: IAudioCaptureClient,
    /// Signalled by the engine when a packet is ready; `None`: read every [`POLL`].
    ready: Option<Event>,
    pub(crate) rate: u32,
    pub(crate) channels: u16,
    /// Which speaker each channel is (the format's channel mask; 0: none).
    pub(crate) mask: u32,
    block: usize,
    sample: SampleFormat,
    /// What it is called in the status.
    pub(crate) name: String,
}

impl Stream {
    /// Opens a device: loopback of an output device, or an input device. With
    /// `events`, the engine signals packets where it can.
    pub(crate) fn open_device(
        device: &IMMDevice,
        loopback: bool,
        events: bool,
        name: String,
    ) -> Result<Self, SoundError> {
        let activate = || -> Result<IAudioClient, SoundError> {
            // SAFETY: a COM call on a valid interface.
            unsafe { device.Activate(CLSCTX_ALL, None) }
                .map_err(|e| lost(&format!("opening {name:?}"), &e))
        };
        let mut audio = activate()?;
        let format = MixFormat::read(&audio)?;
        let sample = format.sample().ok_or_else(|| {
            SoundError::Unsupported(format!(
                "the format of {name:?} (tag {}, {} bits) can't be read",
                { format.base.wFormatTag },
                { format.base.wBitsPerSample }
            ))
        })?;
        let base = if loopback {
            AUDCLNT_STREAMFLAGS_LOOPBACK
        } else {
            0
        };
        let mut ready = None;
        if events {
            let event = Event::new().map_err(|e| lost("creating an event", &e))?;
            // SAFETY: the format pointer stays valid through the call.
            let init = unsafe {
                audio.Initialize(
                    AUDCLNT_SHAREMODE_SHARED,
                    base | AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
                    0,
                    0,
                    format.ptr(),
                    None,
                )
            };
            match init {
                // SAFETY: a valid event handle, kept as long as the client.
                Ok(()) => match unsafe { audio.SetEventHandle(event.handle()) } {
                    Ok(()) => ready = Some(event),
                    Err(e) => return Err(lost("setting the capture event", &e)),
                },
                Err(e) => {
                    // A stream that can't be event driven: a fresh client (one can
                    // be initialised only once), read on a timer.
                    tracing::debug!("event-driven capture unavailable ({e}); reading every 10 ms");
                    audio = activate()?;
                }
            }
        }
        if ready.is_none() {
            // SAFETY: as above.
            unsafe {
                audio.Initialize(
                    AUDCLNT_SHAREMODE_SHARED,
                    base,
                    POLL_BUFFER_HNS,
                    0,
                    format.ptr(),
                    None,
                )
            }
            .map_err(|e| lost(&format!("starting capture of {name:?}"), &e))?;
        }
        Self::start(audio, ready, format, sample, name)
    }

    /// Opens the sound of process `pid` and the processes it started.
    fn open_app(pid: u32, name: String) -> Result<Self, SoundError> {
        let audio = activate_process_loopback(pid)?;
        let format = MixFormat::pcm16(APP_RATE);
        let event = Event::new().map_err(|e| lost("creating an event", &e))?;
        // SAFETY: COM calls on a valid client; the format outlives the call.
        unsafe {
            audio
                .Initialize(
                    AUDCLNT_SHAREMODE_SHARED,
                    AUDCLNT_STREAMFLAGS_LOOPBACK
                        | AUDCLNT_STREAMFLAGS_EVENTCALLBACK
                        | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
                    POLL_BUFFER_HNS,
                    0,
                    format.ptr(),
                    None,
                )
                .map_err(|e| lost(&format!("starting capture of {name:?}"), &e))?;
            audio
                .SetEventHandle(event.handle())
                .map_err(|e| lost("setting the capture event", &e))?;
        }
        Self::start(audio, Some(event), format, SampleFormat::I16, name)
    }

    /// Opens the sound of process `pid` and its tree for the mixes: 32-bit float
    /// at 48 kHz with 13.1's flags, or, when Windows refuses that, 16-bit PCM
    /// (then "stream only" can't use the near-silent level). Whether it is float
    /// comes back with it.
    pub(crate) fn open_app_for_mix(pid: u32, name: String) -> Result<(Self, bool), SoundError> {
        let float = MixFormat::float48();
        let refused = match Self::init_app(activate_process_loopback(pid)?, float, &name) {
            Ok(audio) => {
                let event = Event::new().map_err(|e| lost("creating an event", &e))?;
                // SAFETY: a COM call on an initialised client; the event outlives it.
                unsafe { audio.SetEventHandle(event.handle()) }
                    .map_err(|e| lost("setting the capture event", &e))?;
                return Self::start(audio, Some(event), float, SampleFormat::F32, name)
                    .map(|s| (s, true));
            }
            Err(e) => e,
        };
        tracing::info!(
            "capturing {name:?} as 32-bit float was refused ({refused:?}); trying 16-bit"
        );
        let pcm = MixFormat::pcm16(APP_RATE);
        let audio = Self::init_app(activate_process_loopback(pid)?, pcm, &name)?;
        let event = Event::new().map_err(|e| lost("creating an event", &e))?;
        // SAFETY: as above.
        unsafe { audio.SetEventHandle(event.handle()) }
            .map_err(|e| lost("setting the capture event", &e))?;
        Self::start(audio, Some(event), pcm, SampleFormat::I16, name).map(|s| (s, false))
    }

    /// Initialises a process loopback client in `format` with [`MIX_APP_FLAGS`]
    /// and a 200 ms buffer.
    fn init_app(audio: IAudioClient, format: MixFormat, name: &str) -> Result<IAudioClient, SoundError> {
        // SAFETY: a COM call on a fresh client; the format outlives the call.
        unsafe {
            audio.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                MIX_APP_FLAGS,
                POLL_BUFFER_HNS,
                0,
                format.ptr(),
                None,
            )
        }
        .map_err(|e| lost(&format!("starting capture of {name:?}"), &e))?;
        Ok(audio)
    }

    /// The event the engine signals when a packet is ready.
    pub(crate) fn ready_handle(&self) -> Option<HANDLE> {
        self.ready.as_ref().map(Event::handle)
    }

    fn start(
        audio: IAudioClient,
        ready: Option<Event>,
        format: MixFormat,
        sample: SampleFormat,
        name: String,
    ) -> Result<Self, SoundError> {
        // SAFETY: COM calls on an initialised client.
        let capture: IAudioCaptureClient = unsafe { audio.GetService() }
            .map_err(|e| lost(&format!("starting capture of {name:?}"), &e))?;
        // SAFETY: as above.
        unsafe { audio.Start() }.map_err(|e| lost(&format!("starting capture of {name:?}"), &e))?;
        Ok(Self {
            client: audio,
            capture,
            ready,
            rate: { format.base.nSamplesPerSec },
            channels: { format.base.nChannels }.max(1),
            mask: format.mask(),
            block: usize::from(format.base.nBlockAlign),
            sample,
            name,
        })
    }

    /// Takes every packet the engine has ready, as interleaved samples.
    pub(crate) fn drain(&mut self, buf: &mut Vec<f32>) -> Result<(), SoundError> {
        let channels = usize::from(self.channels);
        loop {
            // SAFETY: COM calls on valid interfaces; the buffer GetBuffer hands out
            // holds `frames * block` bytes until ReleaseBuffer.
            unsafe {
                let frames = self
                    .capture
                    .GetNextPacketSize()
                    .map_err(|e| lost("reading sound", &e))?;
                if frames == 0 {
                    return Ok(());
                }
                let (mut data, mut frames, mut flags) = (std::ptr::null_mut(), 0u32, 0u32);
                self.capture
                    .GetBuffer(&mut data, &mut frames, &mut flags, None, None)
                    .map_err(|e| lost("reading sound", &e))?;
                let n = frames as usize;
                if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() {
                    buf.resize(buf.len() + n * channels, 0.0);
                } else {
                    decode(
                        std::slice::from_raw_parts(data, n * self.block),
                        self.sample,
                        buf,
                    );
                }
                self.capture
                    .ReleaseBuffer(frames)
                    .map_err(|e| lost("reading sound", &e))?;
            }
        }
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        // SAFETY: stops the stream started in `start`.
        let _ = unsafe { self.client.Stop() };
    }
}

/// Tells the capture thread that activating an app's capture finished. (Windows
/// asks for an agile handler; objects made with `implement` are agile.)
#[implement(IActivateAudioInterfaceCompletionHandler)]
struct Activated {
    done: Arc<Event>,
}

impl IActivateAudioInterfaceCompletionHandler_Impl for Activated_Impl {
    fn ActivateCompleted(
        &self,
        _operation: windows_core::Ref<IActivateAudioInterfaceAsyncOperation>,
    ) -> windows::core::Result<()> {
        self.done.set();
        Ok(())
    }
}

/// What activating process loopback capture of `pid`'s tree asks for (13.1:
/// type 1, the process, include mode 0).
pub(crate) fn activation_params(pid: u32) -> AUDIOCLIENT_ACTIVATION_PARAMS {
    AUDIOCLIENT_ACTIVATION_PARAMS {
        ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
            ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                TargetProcessId: pid,
                ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
            },
        },
    }
}

/// An audio client for process loopback capture of `pid` and its children.
fn activate_process_loopback(pid: u32) -> Result<IAudioClient, SoundError> {
    let old = |e: &windows::core::Error| {
        SoundError::Unsupported(format!(
            "listening to one app needs Windows 10 version 2004 or later ({e})"
        ))
    };
    // On the heap, so that if Windows never answers, they can be left behind
    // (Windows may still read them) rather than freed under it.
    let mut params = Box::new(activation_params(pid));
    let mut prop = Box::new(std::mem::ManuallyDrop::new(PROPVARIANT::default()));
    // SAFETY: a VT_BLOB PROPVARIANT pointing at `params`, which outlives the
    // activation; nothing is freed through it (a PROPVARIANT clears itself when it
    // is dropped, which would free `params` as if Windows had made it: hence the
    // `ManuallyDrop`, and dropping the box frees only the box).
    unsafe {
        let inner = &mut *prop.Anonymous.Anonymous;
        inner.vt = VT_BLOB;
        inner.Anonymous.blob = BLOB {
            cbSize: std::mem::size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>() as u32,
            pBlobData: std::ptr::from_mut(&mut *params).cast(),
        };
    }
    let done = Arc::new(Event::new().map_err(|e| lost("creating an event", &e))?);
    let handler: IActivateAudioInterfaceCompletionHandler = Activated {
        done: Arc::clone(&done),
    }
    .into();
    // SAFETY: valid arguments; the PROPVARIANT and its blob live through the wait.
    let operation = unsafe {
        ActivateAudioInterfaceAsync(
            VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
            &IAudioClient::IID,
            Some(std::ptr::from_ref(&**prop)),
            &handler,
        )
    }
    .map_err(|e| old(&e))?;
    // SAFETY: a valid event handle.
    let waited = unsafe { WaitForSingleObject(done.handle(), APP_ACTIVATE_WAIT_MS) };
    if waited.0 != 0 {
        // Still pending: leave the parameters to it (a few bytes, rarely).
        std::mem::forget(params);
        std::mem::forget(prop);
        return Err(SoundError::Lost(
            "Windows took too long to open the app's sound".into(),
        ));
    }
    let mut result = windows::core::HRESULT(0);
    let mut unknown = None;
    // SAFETY: the operation completed; both out-pointers are valid.
    unsafe { operation.GetActivateResult(&mut result, &mut unknown) }.map_err(|e| old(&e))?;
    result.ok().map_err(|e| old(&e))?;
    unknown
        .ok_or_else(|| SoundError::Lost("Windows gave no client for the app's sound".into()))?
        .cast::<IAudioClient>()
        .map_err(|e| lost("opening the app's sound", &e))
}

/// A running process: its id, its parent's and its program file (lower case).
pub(crate) struct Process {
    pub(crate) pid: u32,
    pub(crate) parent: u32,
    pub(crate) exe: String,
}

/// Every running process.
pub(crate) fn processes() -> Vec<Process> {
    let mut out = Vec::new();
    // SAFETY: a process snapshot, walked with a correctly sized entry and closed.
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return out;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut ok = Process32FirstW(snap, &mut entry).is_ok();
        while ok {
            let len = entry
                .szExeFile
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(entry.szExeFile.len());
            out.push(Process {
                pid: entry.th32ProcessID,
                parent: entry.th32ParentProcessID,
                exe: String::from_utf16_lossy(&entry.szExeFile[..len]).to_lowercase(),
            });
            ok = Process32NextW(snap, &mut entry).is_ok();
        }
        let _ = CloseHandle(snap);
    }
    out
}

/// The first process of program `exe` whose parent isn't the same program: its
/// tree holds the app's other processes (a browser's, Spotify's).
pub(crate) fn app_root(procs: &[Process], exe: &str) -> Option<u32> {
    let exe = exe.to_lowercase();
    let mine: Vec<&Process> = procs.iter().filter(|p| p.exe == exe).collect();
    mine.iter()
        .find(|p| !mine.iter().any(|q| q.pid == p.parent))
        .or(mine.first())
        .map(|p| p.pid)
}

/// What a source opened as: a device's stream, standing in or not.
#[derive(Default)]
struct Plan {
    streams: Vec<Stream>,
    ids: Vec<String>,
    notes: Vec<String>,
    /// Apps chosen, with the process listened to (`None`: not running).
    apps: Vec<(String, Option<u32>)>,
    errors: Vec<SoundError>,
}

/// Loopback capture of the chosen sources, mixed when there are several.
struct Wasapi {
    streams: Vec<Stream>,
    /// Several streams: mixed to mono.
    mixer: Option<Mixer>,
    scratch: Vec<f32>,
    waker: Arc<Waker>,
    changed: Arc<AtomicBool>,
    apps: Vec<(String, Option<u32>)>,
    apps_checked: Instant,
    notes: Vec<String>,
    /// Sources that couldn't be opened while others were, and when to try
    /// them again.
    failed: Vec<AudioSourceRef>,
    retry: Retry,
    // Dropped last: unregisters the device watch.
    _watch: Watch,
}

/// Opens the sources. The thread must have joined COM ([`Com::init`]).
pub(crate) fn open(
    sources: &[AudioSourceRef],
    waker: &Arc<Waker>,
) -> Result<Box<dyn Source>, SoundError> {
    // SAFETY: COM calls on this thread with valid interfaces and arguments.
    let enumerator: IMMDeviceEnumerator =
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
            .map_err(|e| lost("opening the audio devices", &e))?;
    // Watch first, so a change while opening isn't missed.
    let changed = Arc::new(AtomicBool::new(false));
    let watching = Arc::new(Mutex::new(Watching {
        opening: true,
        ..Watching::default()
    }));
    let client: IMMNotificationClient = DeviceWatch {
        changed: Arc::clone(&changed),
        watching: Arc::clone(&watching),
        waker: Arc::clone(waker),
    }
    .into();
    // SAFETY: as above.
    unsafe { enumerator.RegisterEndpointNotificationCallback(&client) }
        .map_err(|e| lost("watching the audio devices", &e))?;
    let watch = Watch { enumerator, client };
    let mut plan = Plan::default();
    let mut procs = None;
    let mut failed = Vec::new();
    {
        let mut w = Watching::default();
        for source in sources {
            let errors = plan.errors.len();
            open_one(&watch.enumerator, source, &mut plan, &mut w, &mut procs);
            if plan.errors.len() > errors {
                failed.push(source.clone());
            }
        }
        w.ids.extend(plan.ids.iter().cloned());
        *lock(&watching) = w;
    }
    if plan.streams.is_empty() {
        // Nothing to listen to: say why (a device's error before an app that
        // isn't running).
        return Err(plan.errors.into_iter().next().unwrap_or_else(|| {
            SoundError::Lost(
                plan.notes
                    .first()
                    .cloned()
                    .unwrap_or_else(|| "nothing to listen to".into()),
            )
        }));
    }
    for e in &plan.errors {
        let (SoundError::Lost(m) | SoundError::Unsupported(m)) = e else {
            continue;
        };
        plan.notes.push(m.clone());
    }
    let mixer = (plan.streams.len() > 1).then(|| {
        let rates: Vec<u32> = plan.streams.iter().map(|s| s.rate).collect();
        Mixer::new(rates.iter().copied().max().unwrap_or(APP_RATE), &rates)
    });
    Ok(Box::new(Wasapi {
        streams: plan.streams,
        mixer,
        scratch: Vec::new(),
        waker: Arc::clone(waker),
        changed,
        apps: plan.apps,
        apps_checked: Instant::now(),
        notes: plan.notes,
        failed,
        retry: Retry::new(Instant::now()),
        _watch: watch,
    }))
}

impl Wasapi {
    /// Whether one of the sources that failed opens now. What it opens is
    /// closed again at once: the streams that work go on until all are opened
    /// anew, and only then.
    fn missing_opens(&self) -> bool {
        let mut plan = Plan::default();
        let mut w = Watching::default();
        let mut procs = None;
        for source in &self.failed {
            open_one(&self._watch.enumerator, source, &mut plan, &mut w, &mut procs);
        }
        !plan.streams.is_empty()
    }
}

/// Opens one source into `plan`, standing in for a device that isn't there.
fn open_one(
    enumerator: &IMMDeviceEnumerator,
    source: &AudioSourceRef,
    plan: &mut Plan,
    w: &mut Watching,
    procs: &mut Option<Vec<Process>>,
) {
    let default = |flow: EDataFlow, w: &mut Watching| {
        if flow == eRender {
            w.default_output = true;
        } else {
            w.default_input = true;
        }
        // SAFETY: a COM call on a valid enumerator.
        unsafe { enumerator.GetDefaultAudioEndpoint(flow, eConsole) }.map_err(|e| {
            SoundError::Lost(if flow == eRender {
                format!("there is no output device ({e})")
            } else {
                format!("there is no input device ({e})")
            })
        })
    };
    let chosen = |id: &str| -> Option<IMMDevice> {
        let wide: Vec<u16> = id.encode_utf16().chain([0]).collect();
        // SAFETY: a nul-terminated id that outlives the calls.
        unsafe {
            let d = enumerator.GetDevice(PCWSTR(wide.as_ptr())).ok()?;
            (d.GetState().ok()? == DEVICE_STATE_ACTIVE).then_some(d)
        }
    };
    let device = match source {
        AudioSourceRef::DefaultOutput => default(eRender, w).map(|d| (d, true)),
        AudioSourceRef::DefaultInput => default(eCapture, w).map(|d| (d, false)),
        AudioSourceRef::Output { id, .. } | AudioSourceRef::Input { id, .. } => {
            let output = matches!(source, AudioSourceRef::Output { .. });
            match chosen(id) {
                Some(d) => Ok((d, output)),
                None => {
                    // Watched, so it is opened again when it comes back.
                    w.ids.push(id.clone());
                    plan.notes.push(format!(
                        "{:?} isn’t connected; listening to the default {} until it is back",
                        source.label(),
                        if output { "output" } else { "input" }
                    ));
                    default(if output { eRender } else { eCapture }, w).map(|d| (d, output))
                }
            }
        }
        AudioSourceRef::App { exe, .. } => {
            let procs = procs.get_or_insert_with(processes);
            let pid = app_root(procs, exe);
            plan.apps.push((exe.to_lowercase(), pid));
            let Some(pid) = pid else {
                plan.notes
                    .push(format!("{:?} isn’t running; waiting for it", source.label()));
                return;
            };
            match Stream::open_app(pid, source.label()) {
                Ok(s) => plan.streams.push(s),
                Err(e) => plan.errors.push(e),
            }
            return;
        }
    };
    let (device, output) = match device {
        Ok(d) => d,
        Err(e) => {
            plan.errors.push(e);
            return;
        }
    };
    let id = device_id(&device).unwrap_or_default();
    if !id.is_empty() && plan.ids.iter().any(|i| i.eq_ignore_ascii_case(&id)) {
        // Already listened to (a stand-in that is also chosen): once is enough.
        return;
    }
    let name = device_name(&device).unwrap_or_else(|| source.label());
    match Stream::open_device(&device, output, true, name) {
        Ok(s) => {
            plan.ids.push(id);
            plan.streams.push(s);
        }
        Err(e) => plan.errors.push(e),
    }
}

impl Source for Wasapi {
    fn backend(&self) -> &'static str {
        "wasapi"
    }

    fn device(&self) -> Option<String> {
        let names: Vec<&str> = self.streams.iter().map(|s| s.name.as_str()).collect();
        Some(names.join(" + ")).filter(|n| !n.is_empty())
    }

    fn sample_rate(&self) -> u32 {
        match &self.mixer {
            Some(m) => m.rate(),
            None => self.streams[0].rate,
        }
    }

    fn channels(&self) -> u16 {
        match &self.mixer {
            Some(_) => 1,
            None => self.streams[0].channels,
        }
    }

    fn notes(&self) -> Vec<String> {
        self.notes.clone()
    }

    fn read(&mut self, buf: &mut Vec<f32>, timeout: Duration) -> Result<(), SoundError> {
        let mut handles: Vec<HANDLE> = self
            .streams
            .iter()
            .filter_map(|s| s.ready.as_ref().map(Event::handle))
            .collect();
        handles.push(self.waker.event.handle());
        let polled = self.streams.iter().any(|s| s.ready.is_none());
        let wait = if polled { timeout.min(POLL) } else { timeout };
        let ms = u32::try_from(wait.as_millis()).unwrap_or(u32::MAX);
        // SAFETY: valid event handles owned by self and the waker (at most 64).
        let _ = unsafe { WaitForMultipleObjects(&handles, false, ms) };
        if self.waker.stopped() {
            return Ok(());
        }
        if self.changed.swap(false, Ordering::AcqRel) {
            return Err(SoundError::Changed);
        }
        if !self.apps.is_empty() && self.apps_checked.elapsed() >= APP_CHECK {
            self.apps_checked = Instant::now();
            let procs = processes();
            if self
                .apps
                .iter()
                .any(|(exe, pid)| app_root(&procs, exe) != *pid)
            {
                return Err(SoundError::Changed);
            }
        }
        // A source that failed (another program held it) opens now: all anew.
        if !self.failed.is_empty() && self.retry.due(Instant::now()) && self.missing_opens() {
            return Err(SoundError::Changed);
        }
        let Some(mixer) = &mut self.mixer else {
            return self.streams[0].drain(buf);
        };
        for (i, s) in self.streams.iter_mut().enumerate() {
            self.scratch.clear();
            s.drain(&mut self.scratch)?;
            mixer.push(i, &self.scratch, usize::from(s.channels));
        }
        mixer.take(buf);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(pid: u32, parent: u32, exe: &str) -> Process {
        Process {
            pid,
            parent,
            exe: exe.into(),
        }
    }

    /// The bytes of a plain value.
    fn bytes_of<T>(v: &T) -> Vec<u8> {
        // SAFETY: reads the value's own bytes, within its size.
        unsafe { std::slice::from_raw_parts(std::ptr::from_ref(v).cast::<u8>(), size_of::<T>()) }
            .to_vec()
    }

    #[test]
    fn the_mixes_app_capture_matches_the_golden_values() {
        // docs/protocols/windows-audio-mixes.md, 13.1.
        assert_eq!(
            bytes_of(&activation_params(4660)),
            [1, 0, 0, 0, 0x34, 0x12, 0, 0, 0, 0, 0, 0]
        );
        let format = MixFormat::float48();
        assert_eq!(
            bytes_of(&format.ext.unwrap()),
            [
                0xFE, 0xFF, 0x02, 0x00, 0x80, 0xBB, 0x00, 0x00, 0x00, 0xDC, 0x05, 0x00, 0x08, 0x00,
                0x20, 0x00, 0x16, 0x00, 0x20, 0x00, 0x03, 0x00, 0x00, 0x00, 0x03, 0x00, 0x00, 0x00,
                0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0xAA, 0x00, 0x38, 0x9B, 0x71
            ]
        );
        assert_eq!(format.sample(), Some(SampleFormat::F32));
        assert_eq!(MIX_APP_FLAGS, 0x8806_0000);
    }

    #[test]
    fn an_apps_root_process_is_found() {
        let procs = [
            p(4, 0, "system"),
            p(100, 50, "explorer.exe"),
            p(210, 205, "spotify.exe"),
            p(200, 100, "spotify.exe"),
            p(205, 200, "spotify.exe"),
        ];
        assert_eq!(app_root(&procs, "Spotify.exe"), Some(200));
        assert_eq!(app_root(&procs, "aces.exe"), None);
    }

    /// Opening a program's sound frees each of its values once: a second free
    /// makes Windows end this test program. Whether Windows opens the sound here
    /// doesn't matter; a wait for Windows (5 s) ends the rounds.
    #[test]
    fn opening_a_programs_sound_frees_nothing_twice() {
        let _com = Com::init();
        for _ in 0..20 {
            if let Err(SoundError::Lost(_)) = activate_process_loopback(std::process::id()) {
                break;
            }
        }
    }
}
