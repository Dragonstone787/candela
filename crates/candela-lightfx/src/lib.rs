//! Candela's LightFX library: a stand-in for Alienware's `LightFX.dll`. Games that
//! support Alienware lighting load it by name and call its functions; what they show
//! becomes UDP datagrams for the Candela service (the format is candela-games'
//! `chroma/wire.rs`), which plays it on the user's lighting. Built as
//! `candela-lightfx64.dll` and `candela-lightfx32.dll`; the service puts copies named
//! `LightFX.dll` into Windows' system folders. The interface is described in
//! docs/protocols/game-sdk-others.md, which this library is built from.
//!
//! It runs inside games, so the functions never block (a non-blocking socket, errors
//! ignored: the service may not run), never unwind into the game (a panic returns
//! `LFX_FAILURE`), allocate only bounded amounts, start no threads or timers (the
//! service plays pulses and morphs) and are safe to call from any thread. Nothing
//! happens when the library loads (there is no `DllMain`): the socket is made on the
//! first message.
//!
//! The exports are LightFX's, all of them, with the same undecorated names and C
//! calling convention, plus [`CandelaLightFxBridge`]. There is always one device with
//! 27 lights, whether or not the service runs: games that find none commonly leave
//! their lighting off.

// The exports carry LightFX's names.
#![allow(non_snake_case)]

use std::ffi::c_char;
use std::panic::{self, AssertUnwindSafe};
use std::sync::{Mutex, PoisonError};
use std::time::Instant;

// The sender is the Logitech library's; both name themselves in `LIBRARY`.
#[path = "../../candela-logiled/src/send.rs"]
mod send;
mod state;
#[cfg(test)]
mod tests;
// Shared with the service, which decodes what this library encodes.
#[allow(dead_code)]
#[path = "../../candela-games/src/chroma/wire.rs"]
mod wire;

use state::{Action, Color, LIGHTS, System};

const LIBRARY: wire::Library = wire::Library::LightFx;

// With panic = "abort", a panic would end the game instead of being caught.
#[cfg(panic = "abort")]
compile_error!("candela-lightfx runs inside games: it must be built with panic = \"unwind\"");

/// What every function returns.
pub type LfxResult = u32;
pub const LFX_SUCCESS: LfxResult = 0;
pub const LFX_FAILURE: LfxResult = 1;
pub const LFX_ERROR_NOINIT: LfxResult = 2;
pub const LFX_ERROR_NODEVS: LfxResult = 3;
pub const LFX_ERROR_NOLIGHTS: LfxResult = 4;
pub const LFX_ERROR_BUFFSIZE: LfxResult = 5;

/// The version it reports. What Alienware's own answers is unverified; games are said
/// to accept this one.
const VERSION: &str = "2.2.0.0";
const DEVICE_NAME: &str = "Candela";
/// A desktop, in LightFX's device types.
const DEVICE_TYPE: u8 = 2;

/// A light's colour, as games pass it by pointer.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LfxColor {
    pub red: u8,
    pub green: u8,
    pub blue: u8,
    pub brightness: u8,
}

/// A light's place, in centimetres from the device's lower left rear corner.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LfxPosition {
    pub x: u8,
    pub y: u8,
    pub z: u8,
}

static SYSTEM: Mutex<System> = Mutex::new(System::new());

/// Runs an export's body: a panic returns `LFX_FAILURE` instead of unwinding into the
/// game. What the game has set stays consistent through one.
fn guard(body: impl FnOnce(&mut System) -> Result<(), LfxResult>) -> LfxResult {
    let run = || body(&mut SYSTEM.lock().unwrap_or_else(PoisonError::into_inner));
    match panic::catch_unwind(AssertUnwindSafe(run)) {
        Ok(Ok(())) => LFX_SUCCESS,
        Ok(Err(code)) => code,
        Err(_) => LFX_FAILURE,
    }
}

/// An export that needs an initialised system.
fn call(body: impl FnOnce(&mut System) -> Result<(), LfxResult>) -> LfxResult {
    guard(|sys| if sys.ready { body(sys) } else { Err(LFX_ERROR_NOINIT) })
}

/// Device `device`: there is one, number 0.
fn check_device(device: u32) -> Result<(), LfxResult> {
    if device == 0 { Ok(()) } else { Err(LFX_ERROR_NODEVS) }
}

/// The light `light` of `device`.
fn check_light(device: u32, light: u32) -> Result<usize, LfxResult> {
    check_device(device)?;
    Some(light as usize).filter(|l| *l < LIGHTS).ok_or(LFX_ERROR_NOLIGHTS)
}

/// Writes `value` to `out`.
///
/// # Safety
///
/// `out` is null (a failure) or writable.
unsafe fn put<T>(out: *mut T, value: T) -> Result<(), LfxResult> {
    if out.is_null() {
        return Err(LFX_FAILURE);
    }
    // SAFETY: the caller's promise.
    unsafe { out.write_unaligned(value) };
    Ok(())
}

/// Writes `text` with its ending zero to a buffer of `size` characters.
///
/// # Safety
///
/// `out` is null (a failure) or has `size` writable bytes.
unsafe fn put_text(out: *mut c_char, size: u32, text: &str) -> Result<(), LfxResult> {
    if out.is_null() {
        return Err(LFX_FAILURE);
    }
    if text.len() >= size as usize {
        return Err(LFX_ERROR_BUFFSIZE);
    }
    // SAFETY: the caller's promise; the text and its zero fit.
    unsafe {
        out.cast::<u8>().copy_from_nonoverlapping(text.as_ptr(), text.len());
        out.cast::<u8>().add(text.len()).write(0);
    }
    Ok(())
}

/// # Safety
///
/// `color` is null (a failure) or points to a colour.
unsafe fn read_color(color: *const LfxColor) -> Result<Color, LfxResult> {
    if color.is_null() {
        return Err(LFX_FAILURE);
    }
    // SAFETY: the caller's promise.
    let c = unsafe { color.read_unaligned() };
    Ok([c.red, c.green, c.blue, c.brightness])
}

/// The colour of the location functions: blue in the low byte, then green, red and
/// brightness.
fn unpack(color: u32) -> Color {
    let [b, g, r, brightness] = color.to_le_bytes();
    [r, g, b, brightness]
}

/// Black at no brightness, a single colour's second.
const BLACK: Color = [0; 4];

/// Sets the lights in the cells of `mask`.
fn set_cells(mask: u32, action: u32, first: Color, second: Color) -> LfxResult {
    call(|sys| {
        if mask & ((1 << LIGHTS) - 1) == 0 {
            return Err(LFX_ERROR_NOLIGHTS);
        }
        sys.set(mask, Action::from_u32(action).ok_or(LFX_FAILURE)?, first, second);
        Ok(())
    })
}

/// Sets one light; the colours are read once the light is known to be there.
fn set_light(
    device: u32,
    light: u32,
    action: u32,
    colors: impl FnOnce() -> Result<(Color, Color), LfxResult>,
) -> LfxResult {
    call(|sys| {
        let light = check_light(device, light)?;
        let (first, second) = colors()?;
        sys.set(1 << light, Action::from_u32(action).ok_or(LFX_FAILURE)?, first, second);
        Ok(())
    })
}

/// LightFX's number for a plain colour.
const PLAIN: u32 = 3;

/// Starts the system: says hello to the service. Always succeeds.
#[unsafe(no_mangle)]
pub extern "C" fn LFX_Initialize() -> LfxResult {
    guard(|sys| {
        sys.initialize(Instant::now());
        Ok(())
    })
}

/// Ends it: the service forgets the game's lighting.
#[unsafe(no_mangle)]
pub extern "C" fn LFX_Release() -> LfxResult {
    guard(|sys| {
        sys.release();
        Ok(())
    })
}

/// Turns every light off, with the next update.
#[unsafe(no_mangle)]
pub extern "C" fn LFX_Reset() -> LfxResult {
    call(|sys| {
        sys.reset();
        Ok(())
    })
}

/// Shows everything set since the last update.
#[unsafe(no_mangle)]
pub extern "C" fn LFX_Update() -> LfxResult {
    call(|sys| {
        sys.update(Instant::now());
        Ok(())
    })
}

/// A plain update: Candela never stores a game's lighting as the lighting devices
/// start with.
#[unsafe(no_mangle)]
pub extern "C" fn LFX_UpdateDefault() -> LfxResult {
    LFX_Update()
}

/// One device.
///
/// # Safety
///
/// `count` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn LFX_GetNumDevices(count: *mut u32) -> LfxResult {
    // SAFETY: the caller's promise.
    call(|_| unsafe { put(count, 1) })
}

/// A device's name and type.
///
/// # Safety
///
/// `name` is null or has `size` writable bytes; `device_type` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn LFX_GetDeviceDescription(
    device: u32,
    name: *mut c_char,
    size: u32,
    device_type: *mut u8,
) -> LfxResult {
    call(|_| {
        check_device(device)?;
        if device_type.is_null() {
            return Err(LFX_FAILURE);
        }
        // SAFETY: the caller's promise.
        unsafe {
            put_text(name, size, DEVICE_NAME)?;
            put(device_type, DEVICE_TYPE)
        }
    })
}

/// How many lights a device has.
///
/// # Safety
///
/// `count` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn LFX_GetNumLights(device: u32, count: *mut u32) -> LfxResult {
    call(|_| {
        check_device(device)?;
        // SAFETY: the caller's promise.
        unsafe { put(count, LIGHTS as u32) }
    })
}

/// A light's name: where it sits, in words.
///
/// # Safety
///
/// `name` is null or has `size` writable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn LFX_GetLightDescription(device: u32, light: u32, name: *mut c_char, size: u32) -> LfxResult {
    call(|_| {
        let [side, height, depth] = place(check_light(device, light)?);
        let text = format!(
            "{} {} {}",
            ["front", "middle", "rear"][depth],
            ["lower", "middle", "upper"][height],
            ["left", "centre", "right"][side]
        );
        // SAFETY: the caller's promise.
        unsafe { put_text(name, size, &text) }
    })
}

/// A light's cell in the box: from the left, from below and from the front.
fn place(light: usize) -> [usize; 3] {
    [light % 3, light / 3 % 3, light / 9]
}

/// Where a light sits: the middle of its cell, in a box of 30 cm.
///
/// # Safety
///
/// `position` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn LFX_GetLightLocation(device: u32, light: u32, position: *mut LfxPosition) -> LfxResult {
    call(|_| {
        let [side, height, depth] = place(check_light(device, light)?).map(|n| 5 + 10 * n as u8);
        // Counted from the rear, unlike the cells.
        let at = LfxPosition { x: side, y: height, z: 30 - depth };
        // SAFETY: the caller's promise.
        unsafe { put(position, at) }
    })
}

/// The colour a light was given, shown or not.
///
/// # Safety
///
/// `color` is null or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn LFX_GetLightColor(device: u32, light: u32, color: *mut LfxColor) -> LfxResult {
    call(|sys| {
        let [red, green, blue, brightness] = sys.color(check_light(device, light)?);
        // SAFETY: the caller's promise.
        unsafe { put(color, LfxColor { red, green, blue, brightness }) }
    })
}

/// Gives one light a colour, with the next update.
///
/// # Safety
///
/// `color` is null or points to a colour.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn LFX_SetLightColor(device: u32, light: u32, color: *const LfxColor) -> LfxResult {
    // SAFETY: the caller's promise.
    set_light(device, light, PLAIN, || Ok((unsafe { read_color(color) }?, BLACK)))
}

/// Gives every light in the cells of `mask` a colour, with the next update.
#[unsafe(no_mangle)]
pub extern "C" fn LFX_Light(mask: u32, color: u32) -> LfxResult {
    set_cells(mask, PLAIN, unpack(color), BLACK)
}

/// Gives one light an action with one colour (a morph goes to black).
///
/// # Safety
///
/// `color` is null or points to a colour.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn LFX_SetLightActionColor(
    device: u32,
    light: u32,
    action: u32,
    color: *const LfxColor,
) -> LfxResult {
    // SAFETY: the caller's promise.
    set_light(device, light, action, || Ok((unsafe { read_color(color) }?, BLACK)))
}

/// Gives one light an action with two colours.
///
/// # Safety
///
/// `first` and `second` are null or point to a colour.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn LFX_SetLightActionColorEx(
    device: u32,
    light: u32,
    action: u32,
    first: *const LfxColor,
    second: *const LfxColor,
) -> LfxResult {
    // SAFETY: the caller's promise.
    set_light(device, light, action, || unsafe { Ok((read_color(first)?, read_color(second)?)) })
}

/// Gives the lights in the cells of `mask` an action with one colour (a morph goes to
/// black).
#[unsafe(no_mangle)]
pub extern "C" fn LFX_ActionColor(mask: u32, action: u32, color: u32) -> LfxResult {
    set_cells(mask, action, unpack(color), BLACK)
}

/// Gives the lights in the cells of `mask` an action with two colours.
#[unsafe(no_mangle)]
pub extern "C" fn LFX_ActionColorEx(mask: u32, action: u32, first: u32, second: u32) -> LfxResult {
    set_cells(mask, action, unpack(first), unpack(second))
}

/// The tempo of the actions set after it. Taken before an initialisation too.
#[unsafe(no_mangle)]
pub extern "C" fn LFX_SetTiming(tempo: i32) -> LfxResult {
    guard(|sys| {
        sys.set_tempo(tempo);
        Ok(())
    })
}

/// The interface version, as text. Answered before an initialisation too.
///
/// # Safety
///
/// `version` is null or has `size` writable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn LFX_GetVersion(version: *mut c_char, size: u32) -> LfxResult {
    // SAFETY: the caller's promise.
    guard(|_| unsafe { put_text(version, size, VERSION) })
}

/// Candela's own: the text that marks this library as Candela's
/// (`wire::Library::marker`, NUL-terminated). The service finds it in the file to
/// tell its copies from Alienware's; the export keeps it in the file.
#[unsafe(no_mangle)]
pub extern "C" fn CandelaLightFxBridge() -> *const u8 {
    const MARKER: &[u8] = LIBRARY.marker();
    MARKER.as_ptr()
}
