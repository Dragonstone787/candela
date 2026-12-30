//! Candela's Logitech LED library: a stand-in for the library behind Logitech's LED
//! Illumination SDK (`LogitechLed.dll`). Games that support Logitech lighting find
//! that library through a registry value and call its functions; what they set
//! becomes UDP datagrams for the Candela service (the format is candela-games'
//! `chroma/wire.rs`), which plays it on the user's lighting. Built as
//! `candela-logiled64.dll` and `candela-logiled32.dll`; the service puts copies into
//! Windows' system folders and names them in the registry. The interface is described
//! in docs/protocols/game-sdk-logitech-led.md, which this library is built from.
//!
//! It runs inside games, so the functions never block (a non-blocking socket, errors
//! ignored: the service may not run), never unwind into the game (a panic returns
//! false), allocate only bounded amounts, start no threads or timers (the service
//! plays timed effects) and are safe to call from any thread. Nothing happens when
//! the library loads (there is no `DllMain`): the socket is made on the first message.
//!
//! The exports are the SDK's, all of them, with the same undecorated names and C
//! calling convention, plus [`CandelaLogitechBridge`]. Initialising always succeeds,
//! as games that fail once commonly never try again. Before it and after a shutdown
//! the other functions return false and do nothing, as Logitech's do.
//!
//! The loader that SDK 9.00 builds into games refuses a library Logitech hasn't signed
//! (its engine wrapper, a DLL that games ship, takes it); nothing here tries to pass as
//! signed.

// The exports carry Logitech's names.
#![allow(non_snake_case)]

use std::ffi::{c_char, c_void};
use std::panic::{self, AssertUnwindSafe};
use std::sync::{Mutex, PoisonError};
use std::time::Instant;

mod keys;
mod send;
mod state;
#[cfg(test)]
mod tests;
// Shared with the service, which decodes what this library encodes.
#[allow(dead_code)]
#[path = "../../candela-games/src/chroma/wire.rs"]
mod wire;

use state::{Effect, Rgb, Sdk};

const LIBRARY: wire::Library = wire::Library::Logitech;

/// The SDK version it reports: that of Logitech's own last library. The file's
/// version resource gives the same (`build.rs`).
const SDK_VERSION: [i32; 3] = [9, 4, 49];

// With panic = "abort", a panic would end the game instead of being caught.
#[cfg(panic = "abort")]
compile_error!("candela-logiled runs inside games: it must be built with panic = \"unwind\"");

/// The SDK's `bool`: one byte in C++, returned here as a clean 0 or 1 in the whole
/// register, as callers may read either.
pub type Bool = i32;

static SDK: Mutex<Sdk> = Mutex::new(Sdk::new());

/// Runs an export's body: a panic returns false instead of unwinding into the game.
/// What the game has set stays consistent through one.
fn guard(body: impl FnOnce(&mut Sdk) -> bool) -> Bool {
    let run = || body(&mut SDK.lock().unwrap_or_else(PoisonError::into_inner));
    panic::catch_unwind(AssertUnwindSafe(run)).unwrap_or(false).into()
}

/// An export that needs an initialised SDK.
fn call(body: impl FnOnce(&mut Sdk) -> bool) -> Bool {
    guard(|sdk| sdk.ready() && body(sdk))
}

/// An export that changes the lighting, which the service then hears.
fn light(change: impl FnOnce(&mut Sdk)) -> Bool {
    call(|sdk| {
        change(sdk);
        sdk.publish(Instant::now());
        true
    })
}

/// Percentages as a colour. Values out of range are clamped.
fn rgb(red: i32, green: i32, blue: i32) -> Rgb {
    [red, green, blue].map(|c| (c.clamp(0, 100) * 255 / 100) as u8)
}

/// A NUL-terminated 8-bit text of at most `wire::MAX_NAME` bytes, decoded lossily.
///
/// # Safety
///
/// `text` is null (no text) or points to a NUL-terminated string (or at least
/// `wire::MAX_NAME` bytes).
unsafe fn narrow_text(text: *const c_char) -> String {
    let mut bytes = Vec::with_capacity(32);
    if !text.is_null() {
        for i in 0..wire::MAX_NAME {
            // SAFETY: the caller's promise; we stop at the NUL.
            let b = unsafe { text.add(i).read() } as u8;
            if b == 0 {
                break;
            }
            bytes.push(b);
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// Starts the SDK: says hello to the service. Always succeeds.
#[unsafe(no_mangle)]
pub extern "C" fn LogiLedInit() -> Bool {
    guard(|sdk| {
        sdk.init("", Instant::now());
        true
    })
}

/// [`LogiLedInit`] with the name to show for the game (null: none).
///
/// # Safety
///
/// `name` is null or points to a NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn LogiLedInitWithName(name: *const c_char) -> Bool {
    guard(|sdk| {
        // SAFETY: the caller's promise.
        sdk.init(&unsafe { narrow_text(name) }, Instant::now());
        true
    })
}

/// The SDK's version. Answered before an initialisation too: Logitech's reports the
/// installed library's.
///
/// # Safety
///
/// The pointers are null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn LogiLedGetSdkVersion(major: *mut i32, minor: *mut i32, build: *mut i32) -> Bool {
    guard(|_| {
        let out = [major, minor, build];
        if out.iter().any(|p| p.is_null()) {
            return false;
        }
        for (p, v) in out.into_iter().zip(SDK_VERSION) {
            // SAFETY: the caller's promise.
            unsafe { p.write_unaligned(v) };
        }
        true
    })
}

/// Which classes of devices the calls after it reach: 1 monochrome, 2 RGB with one
/// colour or zones, 4 a colour per key, or a sum of them. Anything else changes nothing
/// and is accepted, as by G HUB's library.
#[unsafe(no_mangle)]
pub extern "C" fn LogiLedSetTargetDevice(mask: i32) -> Bool {
    call(|sdk| {
        sdk.set_mask(mask);
        true
    })
}

/// Keeps the lighting for [`LogiLedRestoreLighting`].
#[unsafe(no_mangle)]
pub extern "C" fn LogiLedSaveCurrentLighting() -> Bool {
    call(|sdk| {
        sdk.save();
        true
    })
}

/// One colour, in percent, for the targeted devices.
#[unsafe(no_mangle)]
pub extern "C" fn LogiLedSetLighting(red: i32, green: i32, blue: i32) -> Bool {
    light(|sdk| sdk.set_all(rgb(red, green, blue)))
}

/// Puts back the lighting saved last.
#[unsafe(no_mangle)]
pub extern "C" fn LogiLedRestoreLighting() -> Bool {
    light(Sdk::restore)
}

/// Blinks the targeted devices for `duration_ms` (0: until stopped).
#[unsafe(no_mangle)]
pub extern "C" fn LogiLedFlashLighting(red: i32, green: i32, blue: i32, duration_ms: i32, interval_ms: i32) -> Bool {
    call(|sdk| {
        sdk.effect_on_all(&Effect::flash(rgb(red, green, blue), duration_ms, interval_ms), Instant::now());
        true
    })
}

/// Fades the targeted devices in and out for `duration_ms` (0: until stopped).
#[unsafe(no_mangle)]
pub extern "C" fn LogiLedPulseLighting(red: i32, green: i32, blue: i32, duration_ms: i32, interval_ms: i32) -> Bool {
    call(|sdk| {
        sdk.effect_on_all(&Effect::pulse(rgb(red, green, blue), duration_ms, interval_ms), Instant::now());
        true
    })
}

/// Ends every flash and pulse.
#[unsafe(no_mangle)]
pub extern "C" fn LogiLedStopEffects() -> Bool {
    call(|sdk| {
        sdk.stop_effects();
        true
    })
}

/// Sets the keys from 21 × 6 cells of blue, green, red and alpha.
///
/// # Safety
///
/// `bitmap` is null or points to 504 readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn LogiLedSetLightingFromBitmap(bitmap: *const u8) -> Bool {
    if bitmap.is_null() {
        // Accepted, as by G HUB's library.
        return call(|_| true);
    }
    light(|sdk| {
        // SAFETY: the caller's promise.
        let bytes = unsafe { bitmap.cast::<[u8; keys::BITMAP_CELLS * 4]>().read_unaligned() };
        sdk.set_bitmap(&bytes);
    })
}

/// Sets one key by its scan code. An unknown one does nothing.
#[unsafe(no_mangle)]
pub extern "C" fn LogiLedSetLightingForKeyWithScanCode(code: i32, red: i32, green: i32, blue: i32) -> Bool {
    light(|sdk| sdk.set_key(keys::by_scan_code(code), rgb(red, green, blue)))
}

/// Sets one key by its USB HID keyboard usage. An unknown one does nothing.
#[unsafe(no_mangle)]
pub extern "C" fn LogiLedSetLightingForKeyWithHidCode(code: i32, red: i32, green: i32, blue: i32) -> Bool {
    light(|sdk| sdk.set_key(keys::by_hid_code(code), rgb(red, green, blue)))
}

/// Accepted; macOS key codes light nothing.
#[unsafe(no_mangle)]
pub extern "C" fn LogiLedSetLightingForKeyWithQuartzCode(_code: i32, _red: i32, _green: i32, _blue: i32) -> Bool {
    call(|_| true)
}

/// Sets one key by Logitech's key name. An unknown one does nothing.
#[unsafe(no_mangle)]
pub extern "C" fn LogiLedSetLightingForKeyWithKeyName(key: i32, red: i32, green: i32, blue: i32) -> Bool {
    light(|sdk| sdk.set_key(keys::by_name(key), rgb(red, green, blue)))
}

/// Keeps one key's colour for [`LogiLedRestoreLightingForKey`].
#[unsafe(no_mangle)]
pub extern "C" fn LogiLedSaveLightingForKey(key: i32) -> Bool {
    call(|sdk| {
        if let Some(cell) = keys::by_name(key) {
            sdk.save_key(cell);
        }
        true
    })
}

/// Puts back one key's saved colour.
#[unsafe(no_mangle)]
pub extern "C" fn LogiLedRestoreLightingForKey(key: i32) -> Bool {
    light(|sdk| {
        if let Some(cell) = keys::by_name(key) {
            sdk.restore_key(cell);
        }
    })
}

/// The keys bitmaps leave alone from now on, instead of those of the call before
/// (null or none: no key).
///
/// # Safety
///
/// `keys` is null or points to `count` key names.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn LogiLedExcludeKeysFromBitmap(keys: *const i32, count: i32) -> Bool {
    call(|sdk| {
        // More than there are key names would be a mistake in the game: read no further.
        const MOST: i32 = 512;
        let count = if keys.is_null() { 0 } else { count.clamp(0, MOST) as usize };
        // SAFETY: the caller's promise.
        sdk.exclude((0..count).filter_map(|i| keys::by_name(unsafe { keys.add(i).read_unaligned() })));
        true
    })
}

/// Blinks one key for `duration_ms` (0: until stopped).
#[unsafe(no_mangle)]
pub extern "C" fn LogiLedFlashSingleKey(
    key: i32,
    red: i32,
    green: i32,
    blue: i32,
    duration_ms: i32,
    interval_ms: i32,
) -> Bool {
    call(|sdk| {
        if let Some(cell) = keys::by_name(key) {
            sdk.effect_on_key(cell, &Effect::flash(rgb(red, green, blue), duration_ms, interval_ms), Instant::now());
        }
        true
    })
}

/// Fades one key from one colour to another over `duration_ms`, once or (`forever`,
/// a C++ `bool`) back and forth until stopped.
#[unsafe(no_mangle)]
pub extern "C" fn LogiLedPulseSingleKey(
    key: i32,
    start_red: i32,
    start_green: i32,
    start_blue: i32,
    finish_red: i32,
    finish_green: i32,
    finish_blue: i32,
    duration_ms: i32,
    forever: i32,
) -> Bool {
    call(|sdk| {
        let (from, to) = (rgb(start_red, start_green, start_blue), rgb(finish_red, finish_green, finish_blue));
        // Only the low byte is the caller's; the rest of the register may be anything.
        let forever = forever & 0xFF != 0;
        if let Some(cell) = keys::by_name(key) {
            sdk.effect_on_key(cell, &Effect::key_pulse(from, to, duration_ms, forever), Instant::now());
        }
        true
    })
}

/// Ends one key's flash or pulse.
#[unsafe(no_mangle)]
pub extern "C" fn LogiLedStopEffectsOnKey(key: i32) -> Bool {
    call(|sdk| {
        if let Some(cell) = keys::by_name(key) {
            sdk.stop_effects_on_key(cell);
        }
        true
    })
}

/// Sets one zone of a kind of device. An unknown one does nothing.
#[unsafe(no_mangle)]
pub extern "C" fn LogiLedSetLightingForTargetZone(device_type: i32, zone: i32, red: i32, green: i32, blue: i32) -> Bool {
    light(|sdk| sdk.set_zone(device_type, zone, rgb(red, green, blue)))
}

/// Stops the SDK: the service forgets the game's lighting.
#[unsafe(no_mangle)]
pub extern "C" fn LogiLedShutdown() {
    guard(|sdk| {
        sdk.shutdown();
        true
    });
}

/// The configuration options: there is nothing to configure, so every option keeps
/// the default the game passed. False only when a pointer it needs is null.
fn option(pointers: &[*const c_void]) -> Bool {
    call(|_| pointers.iter().all(|p| !p.is_null()))
}

/// A number option: keeps the game's default.
#[unsafe(no_mangle)]
pub extern "C" fn LogiLedGetConfigOptionNumber(path: *const u16, value: *mut f64) -> Bool {
    option(&[path.cast(), value.cast()])
}

/// A yes or no option: keeps the game's default.
#[unsafe(no_mangle)]
pub extern "C" fn LogiLedGetConfigOptionBool(path: *const u16, value: *mut u8) -> Bool {
    option(&[path.cast(), value.cast()])
}

/// A colour option: keeps the game's default.
#[unsafe(no_mangle)]
pub extern "C" fn LogiLedGetConfigOptionColor(
    path: *const u16,
    red: *mut i32,
    green: *mut i32,
    blue: *mut i32,
) -> Bool {
    option(&[path.cast(), red.cast(), green.cast(), blue.cast()])
}

/// A rectangle option: keeps the game's default.
#[unsafe(no_mangle)]
pub extern "C" fn LogiLedGetConfigOptionRect(
    path: *const u16,
    x: *mut i32,
    y: *mut i32,
    width: *mut i32,
    height: *mut i32,
) -> Bool {
    option(&[path.cast(), x.cast(), y.cast(), width.cast(), height.cast()])
}

/// A text option: keeps the game's default.
#[unsafe(no_mangle)]
pub extern "C" fn LogiLedGetConfigOptionString(path: *const u16, value: *mut u16, _size: i32) -> Bool {
    option(&[path.cast(), value.cast()])
}

/// A key option: keeps the game's default.
#[unsafe(no_mangle)]
pub extern "C" fn LogiLedGetConfigOptionKeyInput(path: *const u16, value: *mut u16, _size: i32) -> Bool {
    option(&[path.cast(), value.cast()])
}

/// A choice option: keeps the game's default.
#[unsafe(no_mangle)]
pub extern "C" fn LogiLedGetConfigOptionSelect(
    path: *const u16,
    value: *mut u16,
    value_size: *mut i32,
    choices: *const u16,
    _size: i32,
) -> Bool {
    option(&[path.cast(), value.cast(), value_size.cast(), choices.cast()])
}

/// A range option: keeps the game's default.
#[unsafe(no_mangle)]
pub extern "C" fn LogiLedGetConfigOptionRange(path: *const u16, value: *mut i32, _min: i32, _max: i32) -> Bool {
    option(&[path.cast(), value.cast()])
}

/// A nicer name for an option: accepted.
#[unsafe(no_mangle)]
pub extern "C" fn LogiLedSetConfigOptionLabel(path: *const u16, label: *const u16) -> Bool {
    option(&[path.cast(), label.cast()])
}

// The same functions under the names Logitech's own library exports, which its loaders
// look up. The loader adds a last parameter of unknown meaning.

/// A number option: keeps the game's default.
#[unsafe(no_mangle)]
pub extern "C" fn LogiGetConfigOptionNumber(path: *const u16, value: *mut f64, _extra: u32) -> Bool {
    option(&[path.cast(), value.cast()])
}

/// A yes or no option: keeps the game's default.
#[unsafe(no_mangle)]
pub extern "C" fn LogiGetConfigOptionBool(path: *const u16, value: *mut u8, _extra: u32) -> Bool {
    option(&[path.cast(), value.cast()])
}

/// A colour option: keeps the game's default.
#[unsafe(no_mangle)]
pub extern "C" fn LogiGetConfigOptionColor(
    path: *const u16,
    red: *mut i32,
    green: *mut i32,
    blue: *mut i32,
    _extra: u32,
) -> Bool {
    option(&[path.cast(), red.cast(), green.cast(), blue.cast()])
}

/// A rectangle option: keeps the game's default.
#[unsafe(no_mangle)]
pub extern "C" fn LogiGetConfigOptionRect(
    path: *const u16,
    x: *mut i32,
    y: *mut i32,
    width: *mut i32,
    height: *mut i32,
    _extra: u32,
) -> Bool {
    option(&[path.cast(), x.cast(), y.cast(), width.cast(), height.cast()])
}

/// A key option: keeps the game's default.
#[unsafe(no_mangle)]
pub extern "C" fn LogiGetConfigOptionKeyInput(path: *const u16, value: *mut u16, _size: i32, _extra: u32) -> Bool {
    option(&[path.cast(), value.cast()])
}

/// A choice option: keeps the game's default.
#[unsafe(no_mangle)]
pub extern "C" fn LogiGetConfigOptionSelect(
    path: *const u16,
    value: *mut u16,
    value_size: *mut i32,
    choices: *const u16,
    _size: i32,
    _extra: u32,
) -> Bool {
    option(&[path.cast(), value.cast(), value_size.cast(), choices.cast()])
}

/// A range option: keeps the game's default.
#[unsafe(no_mangle)]
pub extern "C" fn LogiGetConfigOptionRange(
    path: *const u16,
    value: *mut i32,
    _min: i32,
    _max: i32,
    _extra: u32,
) -> Bool {
    option(&[path.cast(), value.cast()])
}

/// A nicer name for an option: accepted.
#[unsafe(no_mangle)]
pub extern "C" fn LogiSetConfigOptionLabel(path: *const u16, label: *const u16, _extra: u32) -> Bool {
    option(&[path.cast(), label.cast()])
}

/// Candela's own: the text that marks this library as Candela's
/// (`wire::Library::marker`, NUL-terminated). The service finds it in the file to
/// tell its copies from other files; the export keeps it in the file.
#[unsafe(no_mangle)]
pub extern "C" fn CandelaLogitechBridge() -> *const u8 {
    const MARKER: &[u8] = LIBRARY.marker();
    MARKER.as_ptr()
}
