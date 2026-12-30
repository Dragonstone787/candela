//! The COM side (Windows), shared by the capture and the playback objects: the
//! interfaces' tables, the class factory and the DLL's two exports, Dll Get Class
//! Object and Dll Can Unload Now (sections 3.7, 4.1, 4.2, 5 and 13.7 of
//! docs/protocols/windows-capture-apo.md; sections 3.2, 4.1 and 13.7 of
//! windows-render-apo.md).
//!
//! - Four classes: capture and playback, each for the endpoint and the stream
//!   slot. The capture object is `capture.rs`, the playback object `render.rs`;
//!   both answer the [`Apo`] calls, which the tables here forward to.
//! - Each implements I Audio Processing Object, its Configuration and RT
//!   interfaces, I Audio System Effects and I Audio System Effects 2 (the list of
//!   Candela's effect GUIDs). Nothing else: not the third system-effects
//!   interface (no app can switch Candela's effects off), not the notifications,
//!   not the custom-format or the preferred-format interface (render section 4.1).
//! - Both can be aggregated (`unknown.rs`). The capture description let the
//!   factory refuse an outer object (its section 3.7: Microsoft says custom
//!   system effects aren't expected to use aggregation); the render description
//!   found that the engine creates every system-effect object with one, and that
//!   an object refusing it never loads (its section 3.2, open question 1), so
//!   the capture object takes one now as well.
//! - No panic leaves it: every entry catches unwinding. A caught panic in a setup
//!   call answers E_FAIL; in the processing call it passes the sound through,
//!   untouched, for a while, then tries the effects again (`fault.rs`).

use crate::fault::{Fault, Turn};
use crate::host;
use crate::ids::{COPYRIGHT, Flow, MAJOR_VERSION, MINOR_VERSION, Slot};
use crate::playback::Format;
use crate::unknown::{self, Content, FACES, forwarding};
use crate::{capture, render};
use std::cell::UnsafeCell;
use std::ffi::c_void;
use std::marker::PhantomData;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::time::Duration;
use windows::Win32::Foundation::{
    CLASS_E_CLASSNOTAVAILABLE, CLASS_E_NOAGGREGATION, E_FAIL, E_INVALIDARG, E_NOINTERFACE, E_OUTOFMEMORY, E_POINTER, HANDLE, S_FALSE,
    S_OK,
};
use windows::Win32::Media::Audio::Apo::{
    APO_BUFFER_FLAGS, APO_CONNECTION_DESCRIPTOR, APO_CONNECTION_PROPERTY, APO_FLAG, APO_FLAG_DEFAULT, APO_FLAG_INPLACE,
    APO_REG_PROPERTIES, APOERR_INVALID_CONNECTION_FORMAT, APOERR_NUM_CONNECTIONS_INVALID, APOInitSystemEffects, APOInitSystemEffects2,
    APOInitSystemEffects3, AUDIO_MAX_CHANNELS, AUDIO_MAX_FRAMERATE, AUDIO_MIN_CHANNELS, AUDIO_MIN_FRAMERATE, BUFFER_SILENT,
    BUFFER_VALID, IAudioMediaType, IAudioProcessingObject, IAudioProcessingObject_Vtbl, IAudioProcessingObjectConfiguration,
    IAudioProcessingObjectConfiguration_Vtbl, IAudioProcessingObjectRT, IAudioProcessingObjectRT_Vtbl, IAudioSystemEffects,
    IAudioSystemEffects_Vtbl, IAudioSystemEffects2, IAudioSystemEffects2_Vtbl, UNCOMPRESSEDAUDIOFORMAT,
};
use windows::Win32::Media::Audio::{IMMDeviceCollection, PKEY_AudioEndpoint_GUID};
use windows::Win32::System::Com::StructuredStorage::{PropVariantClear, PropVariantToStringAlloc};
use windows::Win32::System::Com::{CoTaskMemAlloc, CoTaskMemFree, IClassFactory, IClassFactory_Impl};
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows_core::{BOOL, GUID, HRESULT, IUnknown, Interface, PWSTR, Ref, implement};

/// Objects of the DLL alive now (plugin objects and class factories).
pub static OBJECTS: AtomicUsize = AtomicUsize::new(0);
/// Server locks the class factories hold (Lock Server).
static LOCKS: AtomicUsize = AtomicUsize::new(0);

/// 32-bit float, the kernel-streaming IEEE float subtype (section 5.3).
const IEEE_FLOAT: GUID = GUID::from_u128(0x0000_0003_0000_0010_8000_00aa_0038_9b71);

// The init structures' sizes the description gives for 64-bit Windows (section
// 5.1); the object tells them apart by the exact size.
#[cfg(target_pointer_width = "64")]
const _: () = {
    assert!(size_of::<APOInitSystemEffects>() == 56);
    assert!(size_of::<APOInitSystemEffects2>() == 88);
    assert!(size_of::<APOInitSystemEffects3>() == 80);
    assert!(size_of::<APO_REG_PROPERTIES>() == 1092);
};

/// A setup call's answer, E_FAIL if it panicked.
pub fn guarded<T>(f: impl FnOnce() -> windows_core::Result<T>) -> windows_core::Result<T> {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or_else(|_| Err(E_FAIL.into()))
}

/// What a float format tells: rate, channels and mask; `None` for any other
/// format, compressed and integer ones included (the whole subtype GUID is
/// compared: render description, section 2.9).
pub fn float_format(format: &IAudioMediaType) -> Option<Format> {
    // SAFETY: a live media type the engine passed; the structure is ours.
    unsafe {
        if format.IsCompressedFormat().ok()?.as_bool() {
            return None;
        }
        let mut f = UNCOMPRESSEDAUDIOFORMAT::default();
        format.GetUncompressedAudioFormat(&mut f).ok()?;
        let rate = f64::from(f.fFramesPerSecond);
        let ok = f.guidFormatType == IEEE_FLOAT
            && f.dwBytesPerSampleContainer == 4
            && f.dwValidBitsPerSample == 32
            && (AUDIO_MIN_CHANNELS..=AUDIO_MAX_CHANNELS).contains(&f.dwSamplesPerFrame)
            && (AUDIO_MIN_FRAMERATE..=AUDIO_MAX_FRAMERATE).contains(&rate);
        ok.then(|| Format { rate: rate.round() as u32, channels: f.dwSamplesPerFrame, mask: f.dwChannelMask })
    }
}

/// `text` (a GUID in braces) if it is one, else "".
fn endpoint_guid(text: &str) -> String {
    let t = text.trim();
    let hex = t.len() == 38
        && t.starts_with('{')
        && t.ends_with('}')
        && t.char_indices().all(|(i, c)| match i {
            0 | 37 => true,
            9 | 14 | 19 | 24 => c == '-',
            _ => c.is_ascii_hexdigit(),
        });
    if hex { t.to_ascii_lowercase() } else { String::new() }
}

/// The endpoint GUID (EP,4) from the endpoint's property store.
fn guid_from_store(store: &IPropertyStore) -> Option<String> {
    // SAFETY: the engine's live store; the value is cleared and the text freed.
    unsafe {
        let mut value = store.GetValue(&PKEY_AudioEndpoint_GUID).ok()?;
        let text = PropVariantToStringAlloc(&value).ok().and_then(|p| {
            let s = p.to_string().ok();
            CoTaskMemFree(Some(p.0 as *const c_void));
            s
        });
        let _ = PropVariantClear(&mut value);
        text.map(|t| endpoint_guid(&t)).filter(|t| !t.is_empty())
    }
}

/// The endpoint GUID from the device collection, whose last item is the endpoint
/// itself (section 5.1): the part of its id after the last dot.
fn guid_from_devices(devices: &IMMDeviceCollection) -> Option<String> {
    // SAFETY: the engine's live collection; the id text is freed.
    unsafe {
        let count = devices.GetCount().ok()?;
        let device = devices.Item(count.checked_sub(1)?).ok()?;
        let id: PWSTR = device.GetId().ok()?;
        let text = id.to_string().ok();
        CoTaskMemFree(Some(id.0 as *const c_void));
        text.and_then(|t| t.rsplit('.').next().map(endpoint_guid)).filter(|t| !t.is_empty())
    }
}

/// What Initialize tells an object.
pub struct Init {
    /// The endpoint GUID in braces ("" if the engine didn't give it).
    pub endpoint: String,
    /// Made only to list the effects: no thread, no status.
    pub discovery: bool,
}

/// Reads Initialize's structure (section 5.1), by its exact size.
///
/// # Safety
/// Initialize's arguments: `size` bytes at `data`.
unsafe fn read_init(size: u32, data: *const u8) -> windows_core::Result<Init> {
    if data.is_null() {
        return Err(E_POINTER.into());
    }
    if !(data as usize).is_multiple_of(align_of::<APOInitSystemEffects2>()) {
        return Err(E_INVALIDARG.into());
    }
    // The structures borrow the engine's interfaces: read through references,
    // never moved out (no release of what the engine owns).
    // SAFETY: the engine passes `size` bytes holding the structure of that size.
    let (store, devices, discovery) = unsafe {
        match size as usize {
            n if n == size_of::<APOInitSystemEffects>() => {
                let s = &*data.cast::<APOInitSystemEffects>();
                (s.pAPOEndpointProperties.as_ref(), s.pDeviceCollection.as_ref(), false)
            }
            n if n == size_of::<APOInitSystemEffects2>() => {
                let s = &*data.cast::<APOInitSystemEffects2>();
                (s.pAPOEndpointProperties.as_ref(), s.pDeviceCollection.as_ref(), s.InitializeForDiscoveryOnly.as_bool())
            }
            n if n == size_of::<APOInitSystemEffects3>() => {
                let s = &*data.cast::<APOInitSystemEffects3>();
                (s.pAPOEndpointProperties.as_ref(), s.pDeviceCollection.as_ref(), s.InitializeForDiscoveryOnly.as_bool())
            }
            _ => return Err(E_INVALIDARG.into()),
        }
    };
    let endpoint = store.and_then(guid_from_store).or_else(|| devices.and_then(guid_from_devices)).unwrap_or_default();
    Ok(Init { endpoint, discovery })
}

/// One side of a lock: its format and its largest block.
#[derive(Clone, Copy)]
pub struct Connection {
    pub format: Format,
    pub max_frames: u32,
}

/// A lock descriptor's format, and its largest block.
///
/// # Safety
/// A descriptor pointer as Lock For Process receives it.
unsafe fn connection(d: *const APO_CONNECTION_DESCRIPTOR) -> windows_core::Result<Connection> {
    // SAFETY: the engine's descriptor, borrowed for the call.
    let d = unsafe { d.as_ref() }.ok_or(E_POINTER)?;
    let format = d.pFormat.as_ref().ok_or(APOERR_INVALID_CONNECTION_FORMAT)?;
    let format = float_format(format).ok_or(APOERR_INVALID_CONNECTION_FORMAT)?;
    Ok(Connection { format, max_frames: d.u32MaxFrameCount })
}

/// Lock For Process's one input and one output, read; the object checks its own
/// state first and answers this only then.
///
/// # Safety
/// Lock For Process's arguments.
unsafe fn connections(
    inputs: u32,
    input: *const *const APO_CONNECTION_DESCRIPTOR,
    outputs: u32,
    output: *const *const APO_CONNECTION_DESCRIPTOR,
) -> windows_core::Result<(Connection, Connection)> {
    if input.is_null() || output.is_null() {
        return Err(E_POINTER.into());
    }
    if inputs != 1 || outputs != 1 {
        return Err(APOERR_NUM_CONNECTIONS_INVALID.into());
    }
    // SAFETY: one descriptor each, as counted above.
    unsafe { Ok((connection(*input)?, connection(*output)?)) }
}

/// The processing call's state, shared by both objects. Only the processing call
/// touches `front`, and only while `on` is set and it holds `busy`: locking puts
/// the front in before setting `on`, unlocking clears `on` and waits until
/// `busy` is clear before taking it away. The engine orders the processing call
/// against locking and unlocking anyway (section 3.7); the flags keep it safe if
/// it didn't, without the processing call ever waiting.
pub struct Rt<T> {
    on: AtomicBool,
    busy: AtomicBool,
    /// A panic in the processing call: pass-through for a while (`fault.rs`).
    fault: Fault,
    channels: AtomicU32,
    max_frames: AtomicU32,
    front: UnsafeCell<Option<T>>,
}

// SAFETY: `front` is only reached under the protocol above.
unsafe impl<T: Send> Sync for Rt<T> {}

impl<T> Default for Rt<T> {
    fn default() -> Rt<T> {
        Rt {
            on: AtomicBool::new(false),
            busy: AtomicBool::new(false),
            fault: Fault::default(),
            channels: AtomicU32::new(0),
            max_frames: AtomicU32::new(0),
            front: UnsafeCell::new(None),
        }
    }
}

impl<T> Rt<T> {
    /// Waits (setup calls only) until the processing call is out.
    fn wait_out(&self) {
        while self.busy.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Gives the processing call `front` (or none: pass-through).
    pub fn install(&self, front: Option<T>, channels: u32, max_frames: u32) {
        self.on.store(false, Ordering::SeqCst);
        self.wait_out();
        // SAFETY: `on` is clear and the processing call is out (see above).
        unsafe {
            *self.front.get() = front;
        }
        self.channels.store(channels, Ordering::SeqCst);
        self.max_frames.store(max_frames, Ordering::SeqCst);
        self.fault.clear();
        self.on.store(true, Ordering::SeqCst);
    }

    /// Takes the front away from the processing call.
    pub fn remove(&self) -> Option<T> {
        self.on.store(false, Ordering::SeqCst);
        self.wait_out();
        self.channels.store(0, Ordering::SeqCst);
        // SAFETY: as in `install`.
        unsafe { (*self.front.get()).take() }
    }

    /// The locked channel count (0 unlocked) and largest block.
    pub fn layout(&self) -> (u32, u32) {
        (self.channels.load(Ordering::SeqCst), self.max_frames.load(Ordering::SeqCst))
    }

    /// A setup call's look at the front, skipped while the processing call is in.
    pub fn touch(&self, f: impl FnOnce(&T)) {
        if !self.on.load(Ordering::SeqCst) || self.busy.swap(true, Ordering::SeqCst) {
            return;
        }
        // SAFETY: we hold `busy`; the processing call skips its turn meanwhile.
        if let Some(front) = unsafe { (*self.front.get()).as_ref() } {
            f(front);
        }
        self.busy.store(false, Ordering::SeqCst);
    }

    /// The processing call's turn with the front: `f` gets it and whether a
    /// panic broke it before ([`Turn`]). Never waits: skipped while a setup call has it.
    pub fn enter(&self, f: impl FnOnce(&mut T, Turn)) {
        if !self.on.load(Ordering::SeqCst) || self.busy.swap(true, Ordering::SeqCst) {
            return;
        }
        if self.on.load(Ordering::SeqCst) {
            // SAFETY: `on` and `busy` (see above).
            if let Some(front) = unsafe { (*self.front.get()).as_mut() } {
                f(front, self.fault.turn());
            }
        }
        self.busy.store(false, Ordering::SeqCst);
    }

    /// After a panic in the processing call: pass-through for a while (twice as
    /// long after every panic, until the next lock), and the turn it held given
    /// back.
    pub fn break_down(&self) {
        self.fault.break_down();
        self.busy.store(false, Ordering::SeqCst);
    }
}

/// One processing call's buffer, made ready: the output buffer holds the input
/// (or zeros, for a silent input, which may hold anything: section 8.1), for the
/// frames to process.
pub struct Block<'a> {
    pub samples: &'a mut [f32],
    silent: bool,
    out: &'a mut APO_CONNECTION_PROPERTY,
}

impl Block<'_> {
    /// Marks the output: silent when a silent input came out as zeros, else
    /// valid.
    pub fn finish(self) {
        let quiet = self.silent && self.samples.iter().all(|v| *v == 0.0);
        self.out.u32BufferFlags = if quiet { BUFFER_SILENT } else { BUFFER_VALID };
    }
}

/// The processing call's buffers for a lock of `channels` channels and blocks of
/// at most `max_frames` frames; `None` (the output marked as the input) when
/// there is nothing to process. A block with 0 frames is one with nothing in
/// it: nothing is touched (render description, section 4.2).
///
/// # Safety
/// `APOProcess`'s arguments, with the channels and the largest block agreed at
/// locking.
pub unsafe fn block<'a>(
    inputs: u32,
    input: *const *const APO_CONNECTION_PROPERTY,
    outputs: u32,
    output: *mut *mut APO_CONNECTION_PROPERTY,
    channels: usize,
    max_frames: u32,
) -> Option<Block<'a>> {
    if inputs != 1 || outputs != 1 || input.is_null() || output.is_null() {
        return None;
    }
    // SAFETY: one input and one output property, as the engine passes them.
    let (Some(inp), Some(out)) = (unsafe { (*input).as_ref() }, unsafe { (*output).as_mut() }) else {
        return None;
    };
    let frames = inp.u32ValidFrameCount.min(max_frames);
    let flags: APO_BUFFER_FLAGS = inp.u32BufferFlags;
    let silent = flags == BUFFER_SILENT || flags.0 == 0;
    out.u32ValidFrameCount = frames;
    let samples = frames as usize * channels;
    let dst = out.pBuffer as *mut f32;
    if channels == 0 || dst.is_null() || !dst.is_aligned() {
        out.u32BufferFlags = flags;
        return None;
    }
    let src = inp.pBuffer as *const f32;
    // SAFETY: the engine's output buffer holds at least `frames` frames of
    // `channels` floats (the largest count agreed at locking); the input buffer
    // as many, and may be the same buffer (copy handles overlap).
    unsafe {
        if silent || src.is_null() || !src.is_aligned() {
            std::ptr::write_bytes(dst, 0, samples);
        } else if src != dst.cast_const() {
            std::ptr::copy(src, dst, samples);
        }
    }
    // SAFETY: as above, and nothing else refers to it during this call.
    let samples = unsafe { std::slice::from_raw_parts_mut(dst, samples) };
    Some(Block { samples, silent, out })
}

/// The registration structure (capture section 5.2 and 13.4, render 4.7 and
/// 13.4), as Get Registration Properties and the engine's list give it: in
/// place, and the rate, sample size and channel count the same on both sides
/// (flags 15).
fn registration(flow: Flow, slot: Slot) -> APO_REG_PROPERTIES {
    let mut r = APO_REG_PROPERTIES {
        clsid: GUID::from_u128(flow.class(slot)),
        Flags: APO_FLAG(APO_FLAG_DEFAULT.0 | APO_FLAG_INPLACE.0),
        u32MajorVersion: MAJOR_VERSION,
        u32MinorVersion: MINOR_VERSION,
        u32MinInputConnections: 1,
        u32MaxInputConnections: 1,
        u32MinOutputConnections: 1,
        u32MaxOutputConnections: 1,
        u32MaxInstances: u32::MAX,
        u32NumAPOInterfaces: 1,
        iidAPOInterfaceList: [IAudioProcessingObject::IID],
        ..Default::default()
    };
    for (to, text) in [(&mut r.szFriendlyName, flow.name(slot)), (&mut r.szCopyrightInfo, COPYRIGHT)] {
        for (slot, unit) in to.iter_mut().zip(text.encode_utf16().take(255)) {
            *slot = unit;
        }
    }
    r
}

/// What a plugin object does; the tables below call it, each call guarded.
pub trait Apo: Send + Sync + Sized + 'static {
    /// The flow and slot of the class it was made for.
    fn class(&self) -> (Flow, Slot);
    fn reset(&self) -> windows_core::Result<()>;
    fn latency(&self) -> windows_core::Result<i64>;
    fn initialize(&self, init: Init) -> windows_core::Result<()>;
    fn input_format(&self, opposite: Option<&IAudioMediaType>, requested: &IAudioMediaType) -> windows_core::Result<IAudioMediaType>;
    fn output_format(&self, opposite: Option<&IAudioMediaType>, requested: &IAudioMediaType) -> windows_core::Result<IAudioMediaType>;
    fn input_channels(&self) -> windows_core::Result<u32>;
    /// Lock For Process, with its connections read (or why they can't be).
    fn lock(&self, connections: windows_core::Result<(Connection, Connection)>) -> windows_core::Result<()>;
    fn unlock(&self) -> windows_core::Result<()>;
    /// One processing call.
    ///
    /// # Safety
    /// `APOProcess`'s arguments.
    unsafe fn process(
        &self,
        inputs: u32,
        input: *const *const APO_CONNECTION_PROPERTY,
        outputs: u32,
        output: *mut *mut APO_CONNECTION_PROPERTY,
    );
    /// A panic left the processing call: pass the sound untouched from now on.
    fn broken(&self);
}

// The faces, in the order of `unknown::Content::TABLES`.
const APO: usize = 0;
const CONFIGURATION: usize = 1;
const RT: usize = 2;
const EFFECTS: usize = 3;

/// The face answering for `iid`: I Audio System Effects 2's answers for I Audio
/// System Effects too, whose table it extends.
fn face(iid: &GUID) -> Option<usize> {
    [
        (IAudioProcessingObject::IID, APO),
        (IAudioProcessingObjectConfiguration::IID, CONFIGURATION),
        (IAudioProcessingObjectRT::IID, RT),
        (IAudioSystemEffects::IID, EFFECTS),
        (IAudioSystemEffects2::IID, EFFECTS),
    ]
    .into_iter()
    .find(|(id, _)| id == iid)
    .map(|(_, f)| f)
}

/// The interfaces' tables for objects holding a `T`.
struct Tables<T>(PhantomData<T>);

impl<T: Apo + Content> Tables<T> {
    const APO: IAudioProcessingObject_Vtbl = IAudioProcessingObject_Vtbl {
        base__: forwarding::<APO>(),
        Reset: reset::<T>,
        GetLatency: get_latency::<T>,
        GetRegistrationProperties: get_registration_properties::<T>,
        Initialize: initialize::<T>,
        IsInputFormatSupported: is_input_format_supported::<T>,
        IsOutputFormatSupported: is_output_format_supported::<T>,
        GetInputChannelCount: get_input_channel_count::<T>,
    };
    const CONFIGURATION: IAudioProcessingObjectConfiguration_Vtbl = IAudioProcessingObjectConfiguration_Vtbl {
        base__: forwarding::<CONFIGURATION>(),
        LockForProcess: lock_for_process::<T>,
        UnlockForProcess: unlock_for_process::<T>,
    };
    const RT: IAudioProcessingObjectRT_Vtbl = IAudioProcessingObjectRT_Vtbl {
        base__: forwarding::<RT>(),
        APOProcess: apo_process::<T>,
        CalcInputFrames: same_frames,
        CalcOutputFrames: same_frames,
    };
    const EFFECTS: IAudioSystemEffects2_Vtbl = IAudioSystemEffects2_Vtbl {
        base__: IAudioSystemEffects_Vtbl { base__: forwarding::<EFFECTS>() },
        GetEffectsList: get_effects_list::<T>,
    };
    const ALL: [*const c_void; FACES] = [
        &Self::APO as *const IAudioProcessingObject_Vtbl as *const c_void,
        &Self::CONFIGURATION as *const IAudioProcessingObjectConfiguration_Vtbl as *const c_void,
        &Self::RT as *const IAudioProcessingObjectRT_Vtbl as *const c_void,
        &Self::EFFECTS as *const IAudioSystemEffects2_Vtbl as *const c_void,
    ];
}

impl Content for capture::Plugin {
    const TABLES: [*const c_void; FACES] = Tables::<Self>::ALL;

    fn face(iid: &GUID) -> Option<usize> {
        face(iid)
    }
}

impl Content for render::Plugin {
    const TABLES: [*const c_void; FACES] = Tables::<Self>::ALL;

    fn face(iid: &GUID) -> Option<usize> {
        face(iid)
    }
}

/// The object behind face `I`.
///
/// # Safety
/// COM calls a table's entries with the address of that table's pointer in a
/// live object, here one holding a `T` (every entry below relies on this).
unsafe fn object<'a, T: Content, const I: usize>(this: *mut c_void) -> &'a T {
    // SAFETY: as above.
    unsafe { unknown::content::<T>(this, I) }
}

fn answer(r: windows_core::Result<()>) -> HRESULT {
    r.map_or_else(|e| e.code(), |()| S_OK)
}

unsafe extern "system" fn reset<T: Apo + Content>(this: *mut c_void) -> HRESULT {
    // SAFETY: see `object`.
    let o = unsafe { object::<T, APO>(this) };
    answer(guarded(|| o.reset()))
}

unsafe extern "system" fn get_latency<T: Apo + Content>(this: *mut c_void, time: *mut i64) -> HRESULT {
    if time.is_null() {
        return E_POINTER;
    }
    // SAFETY: see `object`; the caller's out pointer.
    unsafe {
        let o = object::<T, APO>(this);
        match guarded(|| o.latency()) {
            Ok(t) => {
                time.write(t);
                S_OK
            }
            Err(e) => {
                time.write(0);
                e.code()
            }
        }
    }
}

unsafe extern "system" fn get_registration_properties<T: Apo + Content>(this: *mut c_void, props: *mut *mut APO_REG_PROPERTIES) -> HRESULT {
    if props.is_null() {
        return E_POINTER;
    }
    // SAFETY: see `object`; the caller's out pointer.
    let o = unsafe { object::<T, APO>(this) };
    let made = guarded(|| {
        let (flow, slot) = o.class();
        // SAFETY: COM's task allocator, as the caller frees it; written whole.
        unsafe {
            let p = CoTaskMemAlloc(size_of::<APO_REG_PROPERTIES>()).cast::<APO_REG_PROPERTIES>();
            if p.is_null() {
                return Err(E_OUTOFMEMORY.into());
            }
            p.write(registration(flow, slot));
            Ok(p)
        }
    });
    // SAFETY: the caller's out pointer.
    unsafe {
        match made {
            Ok(p) => {
                props.write(p);
                S_OK
            }
            Err(e) => {
                props.write(null_mut());
                e.code()
            }
        }
    }
}

unsafe extern "system" fn initialize<T: Apo + Content>(this: *mut c_void, size: u32, data: *const u8) -> HRESULT {
    // SAFETY: see `object`; Initialize's arguments, passed on.
    let o = unsafe { object::<T, APO>(this) };
    answer(guarded(|| o.initialize(unsafe { read_init(size, data) }?)))
}

/// Is Input or Is Output Format Supported, by `ask`.
///
/// # Safety
/// The call's arguments.
unsafe fn format_supported(
    opposite: *mut c_void,
    requested: *mut c_void,
    out: *mut *mut c_void,
    ask: impl FnOnce(Option<&IAudioMediaType>, &IAudioMediaType) -> windows_core::Result<IAudioMediaType>,
) -> HRESULT {
    if out.is_null() {
        return E_POINTER;
    }
    // SAFETY: the caller's out pointer and media types, borrowed for the call.
    unsafe {
        *out = null_mut();
        let opposite = IAudioMediaType::from_raw_borrowed(&opposite);
        let Some(requested) = IAudioMediaType::from_raw_borrowed(&requested) else {
            return E_POINTER;
        };
        match guarded(|| ask(opposite, requested)) {
            Ok(format) => {
                *out = format.into_raw();
                S_OK
            }
            Err(e) => e.code(),
        }
    }
}

unsafe extern "system" fn is_input_format_supported<T: Apo + Content>(
    this: *mut c_void,
    opposite: *mut c_void,
    requested: *mut c_void,
    out: *mut *mut c_void,
) -> HRESULT {
    // SAFETY: see `object`; the call's arguments, passed on.
    unsafe {
        let o = object::<T, APO>(this);
        format_supported(opposite, requested, out, |a, b| o.input_format(a, b))
    }
}

unsafe extern "system" fn is_output_format_supported<T: Apo + Content>(
    this: *mut c_void,
    opposite: *mut c_void,
    requested: *mut c_void,
    out: *mut *mut c_void,
) -> HRESULT {
    // SAFETY: as above.
    unsafe {
        let o = object::<T, APO>(this);
        format_supported(opposite, requested, out, |a, b| o.output_format(a, b))
    }
}

unsafe extern "system" fn get_input_channel_count<T: Apo + Content>(this: *mut c_void, count: *mut u32) -> HRESULT {
    if count.is_null() {
        return E_POINTER;
    }
    // SAFETY: see `object`; the caller's out pointer.
    unsafe {
        let o = object::<T, APO>(this);
        match guarded(|| o.input_channels()) {
            Ok(n) => {
                count.write(n);
                S_OK
            }
            Err(e) => {
                count.write(0);
                e.code()
            }
        }
    }
}

unsafe extern "system" fn lock_for_process<T: Apo + Content>(
    this: *mut c_void,
    inputs: u32,
    input: *const *const APO_CONNECTION_DESCRIPTOR,
    outputs: u32,
    output: *const *const APO_CONNECTION_DESCRIPTOR,
) -> HRESULT {
    // SAFETY: see `object`; Lock For Process's arguments, read in the call.
    let o = unsafe { object::<T, CONFIGURATION>(this) };
    answer(guarded(|| o.lock(unsafe { connections(inputs, input, outputs, output) })))
}

unsafe extern "system" fn unlock_for_process<T: Apo + Content>(this: *mut c_void) -> HRESULT {
    // SAFETY: see `object`.
    let o = unsafe { object::<T, CONFIGURATION>(this) };
    answer(guarded(|| o.unlock()))
}

unsafe extern "system" fn apo_process<T: Apo + Content>(
    this: *mut c_void,
    inputs: u32,
    input: *const *const APO_CONNECTION_PROPERTY,
    outputs: u32,
    output: *mut *mut APO_CONNECTION_PROPERTY,
) {
    // SAFETY: see `object`; the engine's arguments, passed on unchanged.
    let o = unsafe { object::<T, RT>(this) };
    // SAFETY: as above.
    let ran = catch_unwind(AssertUnwindSafe(|| unsafe { o.process(inputs, input, outputs, output) }));
    if ran.is_err() {
        // Pass-through for a while (`Rt::break_down`), and this block again
        // without the effects.
        o.broken();
        // SAFETY: as above.
        let _ = catch_unwind(AssertUnwindSafe(|| unsafe { o.process(inputs, input, outputs, output) }));
    }
}

/// Calc Input Frames and Calc Output Frames: in place, as many out as in.
unsafe extern "system" fn same_frames(_this: *mut c_void, frames: u32) -> u32 {
    frames
}

unsafe extern "system" fn get_effects_list<T: Apo + Content>(this: *mut c_void, ids: *mut *mut GUID, count: *mut u32, _event: HANDLE) -> HRESULT {
    if ids.is_null() || count.is_null() {
        return E_POINTER;
    }
    // SAFETY: see `object`.
    let o = unsafe { object::<T, EFFECTS>(this) };
    answer(guarded(|| {
        let effects = o.class().0.effects();
        // SAFETY: COM's task allocator, as the caller frees it; written whole.
        // The list never changes, so the event is never signalled.
        unsafe {
            let list = CoTaskMemAlloc(effects.len() * size_of::<GUID>()).cast::<GUID>();
            if list.is_null() {
                return Err(E_OUTOFMEMORY.into());
            }
            for (i, (id, _)) in effects.iter().enumerate() {
                list.add(i).write(GUID::from_u128(*id));
            }
            *ids = list;
            *count = effects.len() as u32;
        }
        Ok(())
    }))
}

/// The class factory, one per class.
#[implement(IClassFactory)]
struct Factory {
    flow: Flow,
    slot: Slot,
}

impl Factory {
    fn new(flow: Flow, slot: Slot) -> Factory {
        OBJECTS.fetch_add(1, Ordering::SeqCst);
        Factory { flow, slot }
    }
}

impl Drop for Factory {
    fn drop(&mut self) {
        OBJECTS.fetch_sub(1, Ordering::SeqCst);
    }
}

impl IClassFactory_Impl for Factory_Impl {
    /// Makes an object, aggregated in `outer` when the engine gives one (it then
    /// asks for IUnknown and gets the inner unknown; any other id with an outer
    /// object answers CLASS E NOAGGREGATION: `unknown::create`).
    fn CreateInstance(&self, outer: Ref<IUnknown>, iid: *const GUID, object: *mut *mut c_void) -> windows_core::Result<()> {
        guarded(|| {
            let outer = outer.as_ref().map_or(null_mut(), |o| o.as_raw());
            // SAFETY: COM's arguments; the outer object, if any, owns the object.
            let made = unsafe {
                match self.flow {
                    Flow::Capture => unknown::create(capture::Plugin::new(self.slot), outer, iid, object),
                    Flow::Render => unknown::create(render::Plugin::new(self.slot), outer, iid, object),
                }
            };
            made.ok()
        })
    }

    fn LockServer(&self, lock: BOOL) -> windows_core::Result<()> {
        if lock.as_bool() {
            LOCKS.fetch_add(1, Ordering::SeqCst);
        } else {
            let _ = LOCKS.fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1));
        }
        Ok(())
    }
}

/// COM asks for the class factory of class `class`: one of Candela's four, or
/// CLASS E CLASSNOTAVAILABLE.
///
/// # Safety
/// COM's arguments: valid pointers to a class id, an interface id and an out
/// pointer.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DllGetClassObject(class: *const GUID, iid: *const GUID, object: *mut *mut c_void) -> HRESULT {
    // The plugin's level stays in the file, where the service reads it from a
    // plugin that never ran (`ids::level_in`).
    std::hint::black_box(crate::ids::LEVEL_MARK);
    catch_unwind(|| {
        if class.is_null() || iid.is_null() || object.is_null() {
            return E_POINTER;
        }
        // SAFETY: COM's pointers, checked above.
        unsafe {
            *object = null_mut();
            let Some((flow, slot)) = Flow::of_class((*class).to_u128()) else {
                return CLASS_E_CLASSNOTAVAILABLE;
            };
            let factory: IClassFactory = Factory::new(flow, slot).into();
            factory.query(iid, object)
        }
    })
    .unwrap_or(E_FAIL)
}

/// Whether COM may unload the DLL: no object alive, no server lock, and no thread
/// of the plugin's still running.
#[unsafe(no_mangle)]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    let idle = OBJECTS.load(Ordering::SeqCst) == 0
        && LOCKS.load(Ordering::SeqCst) == 0
        && host::THREADS.load(Ordering::SeqCst) == 0;
    if idle { S_OK } else { S_FALSE }
}

// The interfaces the objects answer for, from section 4.1 (the crate's ids), and
// the codes the aggregation layer answers with, as Windows defines them.
const _: () = {
    assert!(IAudioProcessingObject::IID.to_u128() == 0xfd7f2b29_24d0_4b5c_b177_592c39f9ca10);
    assert!(IAudioProcessingObjectConfiguration::IID.to_u128() == 0x0e5ed805_aba6_49c3_8f9a_2b8c889c4fa8);
    assert!(IAudioProcessingObjectRT::IID.to_u128() == 0x9e1d6a6d_ddbc_4e95_a4c7_ad64ba37846c);
    assert!(IAudioSystemEffects::IID.to_u128() == 0x5fa00f27_add6_499a_8a9d_6b98521fa75b);
    assert!(IAudioSystemEffects2::IID.to_u128() == 0xbafe99d2_7436_44ce_9e0e_4d89afbfff56);
    assert!(IUnknown::IID.to_u128() == unknown::IUNKNOWN);
    assert!(unknown::E_NOINTERFACE.0 == E_NOINTERFACE.0);
    assert!(unknown::E_POINTER.0 == E_POINTER.0);
    assert!(unknown::CLASS_E_NOAGGREGATION.0 == CLASS_E_NOAGGREGATION.0);
    assert!(unknown::S_OK.0 == S_OK.0);
};
