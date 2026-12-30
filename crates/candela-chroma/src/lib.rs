//! Candela's Chroma library: a stand-in for Razer's Chroma SDK library
//! (`RzChromaSDK64.dll`, 32-bit `RzChromaSDK.dll`). Games that support Razer Chroma
//! load it and call its functions; every effect they show becomes a UDP datagram for
//! the Candela service (the format is candela-games' `chroma/wire.rs`), which plays it
//! on the user's lighting. Built as `candela-chroma64.dll` and `candela-chroma32.dll`;
//! the service puts copies under Razer's names where games look for them.
//!
//! It runs inside games, so the functions never block (a non-blocking socket, errors
//! ignored: the service may not run), never unwind into the game (a panic returns
//! `RZRESULT_FAILED`), allocate only bounded amounts and are safe to call from any
//! thread. Nothing happens when the library loads (there is no `DllMain`): the socket
//! is made on the first message.
//!
//! The exports are Razer's (`RzChromaSDK.h`), with the same undecorated names and C
//! calling convention, all of them, as Razer's loader refuses a library missing
//! one, plus [`CandelaChromaBridge`].

// The exports carry Razer's names.
#![allow(non_snake_case)]

use std::ffi::c_void;
use std::panic::{self, AssertUnwindSafe};
use std::ptr;
use std::time::Instant;

mod effects;
pub mod razer;
mod send;
mod store;
#[cfg(test)]
mod tests;
// Shared with the service, which decodes what this library encodes.
#[allow(dead_code)]
#[path = "../../candela-games/src/chroma/wire.rs"]
mod wire;

use effects::Effect;
use razer::{AppInfo, DeviceInfo, Guid, RzResult};
use razer::{DEVICE_NOT_CONNECTED, FAILED, INVALID_PARAMETER, NOT_FOUND, SUCCESS};

// With panic = "abort", a panic would end the game instead of being caught.
#[cfg(panic = "abort")]
compile_error!("candela-chroma runs inside games: it must be built with panic = \"unwind\"");

/// Runs an export's body: a panic returns `RZRESULT_FAILED` instead of unwinding into
/// the game.
fn guard(body: impl FnOnce() -> RzResult) -> RzResult {
    panic::catch_unwind(AssertUnwindSafe(body)).unwrap_or(FAILED)
}

fn show(effect: &Effect) {
    if let Effect::Frame(frame) = effect {
        send::sender().frame(frame, Instant::now());
    }
}

/// The `Create*Effect` functions: shows the effect now (a null `effect_id`) or keeps
/// it for [`SetEffect`] under a new id written to `*effect_id`.
///
/// # Safety
///
/// `effect_id` is null or writable.
unsafe fn create(effect: Result<Effect, RzResult>, effect_id: *mut Guid) -> RzResult {
    let effect = match effect {
        Ok(effect) => effect,
        Err(code) => return code,
    };
    if effect_id.is_null() {
        show(&effect);
    } else {
        let id = store::store().insert(effect);
        // SAFETY: the caller's promise.
        unsafe { effect_id.write_unaligned(id) };
    }
    SUCCESS
}

/// A NUL-terminated UTF-16 string, decoded lossily, of at most `wire::MAX_NAME` units:
/// each becomes at least one byte of UTF-8, so the rest wouldn't fit in a message.
///
/// # Safety
///
/// `text` points to a NUL-terminated string (or at least `wire::MAX_NAME` units).
unsafe fn wide_text(text: *const u16) -> String {
    let mut units = Vec::with_capacity(16);
    for i in 0..wire::MAX_NAME {
        // SAFETY: the caller's promise; we stop at the NUL.
        let unit = unsafe { text.add(i).read_unaligned() };
        if unit == 0 {
            break;
        }
        units.push(unit);
    }
    String::from_utf16_lossy(&units)
}

/// Starts the library: says hello to the service, without an app title.
#[unsafe(no_mangle)]
pub extern "C" fn Init() -> RzResult {
    guard(|| {
        send::sender().init("", Instant::now());
        SUCCESS
    })
}

/// Starts the library: says hello to the service with the app's title (`app_info`
/// may be null: no title).
///
/// # Safety
///
/// `app_info` is null or points to an `APPINFOTYPE`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn InitSDK(app_info: *const AppInfo) -> RzResult {
    guard(|| {
        let title = if app_info.is_null() {
            String::new()
        } else {
            // SAFETY: the caller's promise.
            let units = unsafe { ptr::addr_of!((*app_info).title).read_unaligned() };
            let end = units.iter().position(|&u| u == 0).unwrap_or(units.len());
            String::from_utf16_lossy(&units[..end])
        };
        send::sender().init(&title, Instant::now());
        SUCCESS
    })
}

/// Stops the library: forgets the kept effects and says goodbye to the service.
#[unsafe(no_mangle)]
pub extern "C" fn UnInit() -> RzResult {
    guard(|| {
        store::store().clear();
        send::sender().bye();
        SUCCESS
    })
}

/// A generic effect (`ChromaSDK::EFFECT_TYPE`) on the device with id `device_id`.
///
/// # Safety
///
/// `param` is null or points to the structure `effect` takes; `effect_id` is null or
/// writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn CreateEffect(
    device_id: Guid,
    effect: i32,
    param: *const c_void,
    effect_id: *mut Guid,
) -> RzResult {
    guard(|| unsafe { create(effects::generic(&device_id, effect, param), effect_id) })
}

/// A keyboard effect (`ChromaSDK::Keyboard::EFFECT_TYPE`).
///
/// # Safety
///
/// `param` is null or points to the structure `effect` takes; `effect_id` is null or
/// writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn CreateKeyboardEffect(effect: i32, param: *const c_void, effect_id: *mut Guid) -> RzResult {
    guard(|| unsafe { create(effects::keyboard(effect, param), effect_id) })
}

/// A mouse effect (`ChromaSDK::Mouse::EFFECT_TYPE`).
///
/// # Safety
///
/// `param` is null or points to the structure `effect` takes; `effect_id` is null or
/// writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn CreateMouseEffect(effect: i32, param: *const c_void, effect_id: *mut Guid) -> RzResult {
    guard(|| unsafe { create(effects::mouse(effect, param), effect_id) })
}

/// A headset effect (`ChromaSDK::Headset::EFFECT_TYPE`).
///
/// # Safety
///
/// `param` is null or points to the structure `effect` takes; `effect_id` is null or
/// writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn CreateHeadsetEffect(effect: i32, param: *const c_void, effect_id: *mut Guid) -> RzResult {
    guard(|| unsafe { create(effects::headset(effect, param), effect_id) })
}

/// A mousepad effect (`ChromaSDK::Mousepad::EFFECT_TYPE`).
///
/// # Safety
///
/// `param` is null or points to the structure `effect` takes; `effect_id` is null or
/// writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn CreateMousepadEffect(effect: i32, param: *const c_void, effect_id: *mut Guid) -> RzResult {
    guard(|| unsafe { create(effects::mousepad(effect, param), effect_id) })
}

/// A keypad effect (`ChromaSDK::Keypad::EFFECT_TYPE`).
///
/// # Safety
///
/// `param` is null or points to the structure `effect` takes; `effect_id` is null or
/// writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn CreateKeypadEffect(effect: i32, param: *const c_void, effect_id: *mut Guid) -> RzResult {
    guard(|| unsafe { create(effects::keypad(effect, param), effect_id) })
}

/// A Chroma Link effect (`ChromaSDK::ChromaLink::EFFECT_TYPE`).
///
/// # Safety
///
/// `param` is null or points to the structure `effect` takes; `effect_id` is null or
/// writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn CreateChromaLinkEffect(effect: i32, param: *const c_void, effect_id: *mut Guid) -> RzResult {
    guard(|| unsafe { create(effects::chroma_link(effect, param), effect_id) })
}

/// Shows a kept effect.
#[unsafe(no_mangle)]
pub extern "C" fn SetEffect(effect_id: Guid) -> RzResult {
    guard(|| match store::store().get(&effect_id) {
        Some(effect) => {
            show(effect);
            SUCCESS
        }
        None => NOT_FOUND,
    })
}

/// Forgets a kept effect.
#[unsafe(no_mangle)]
pub extern "C" fn DeleteEffect(effect_id: Guid) -> RzResult {
    guard(|| if store::store().remove(&effect_id) { SUCCESS } else { NOT_FOUND })
}

/// Accepted; the library posts no window messages (Chroma's access events).
#[unsafe(no_mangle)]
pub extern "C" fn RegisterEventNotification(_window: *mut c_void) -> RzResult {
    guard(|| SUCCESS)
}

#[unsafe(no_mangle)]
pub extern "C" fn UnregisterEventNotification() -> RzResult {
    guard(|| SUCCESS)
}

/// Every device of `RzChromaSDKDefines.h` is connected.
///
/// # Safety
///
/// `device_info` is null or points to a writable `DEVICE_INFO_TYPE`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn QueryDevice(device_id: Guid, device_info: *mut DeviceInfo) -> RzResult {
    guard(|| {
        if device_info.is_null() {
            return INVALID_PARAMETER;
        }
        let Some(known) = razer::known_device(&device_id) else {
            return DEVICE_NOT_CONNECTED;
        };
        let info = DeviceInfo { device_type: known.device_type, connected: 1 };
        // SAFETY: the caller's promise.
        unsafe { device_info.write_unaligned(info) };
        SUCCESS
    })
}

/// Chroma is always active.
///
/// # Safety
///
/// `active` is null or points to a writable `BOOL`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn IsActive(active: *mut i32) -> RzResult {
    guard(|| {
        if active.is_null() {
            return INVALID_PARAMETER;
        }
        // SAFETY: the caller's promise.
        unsafe { active.write_unaligned(1) };
        SUCCESS
    })
}

/// Devices of every type are connected.
///
/// # Safety
///
/// `device_info` is null or points to a writable `DEVICE_INFO_TYPE`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn IsConnected(device_info: *mut DeviceInfo) -> RzResult {
    guard(|| {
        if device_info.is_null() {
            return INVALID_PARAMETER;
        }
        // SAFETY: the caller's promise.
        unsafe { ptr::addr_of_mut!((*device_info).connected).write_unaligned(1) };
        SUCCESS
    })
}

/// Passes a game event's name on to the service.
///
/// # Safety
///
/// `name` is null or points to a NUL-terminated UTF-16 string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn SetEventName(name: *const u16) -> RzResult {
    guard(|| {
        if name.is_null() {
            return INVALID_PARAMETER;
        }
        // SAFETY: the caller's promise.
        let name = unsafe { wide_text(name) };
        send::sender().event(&name, Instant::now());
        SUCCESS
    })
}

/// Candela's own: the text that marks this library as Candela's (`wire::MARKER`,
/// NUL-terminated). The service finds it in the file to tell its copies from Razer's
/// library; the export keeps it in the file.
#[unsafe(no_mangle)]
pub extern "C" fn CandelaChromaBridge() -> *const u8 {
    wire::MARKER.as_ptr()
}
