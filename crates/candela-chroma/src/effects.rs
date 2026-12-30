//! What the effects games create show: a frame of colours for one device, in the
//! service's terms ([`wire`]).

use std::ffi::c_void;

use crate::razer::{self, DEVICE_NOT_CONNECTED, Guid, INVALID_PARAMETER, RzResult};
use crate::wire::{self, Device};

/// An effect a game created.
pub(crate) enum Effect {
    /// Shown as this frame.
    Frame(Frame),
    /// Accepted but not shown: generic effects whose look Candela can't reproduce.
    Ignored,
}

/// One device's colours: 0 × 0 (the app shows nothing on it), 1 × 1 (one colour for
/// the whole device) or its full grid, as RGB triplets row by row.
pub(crate) struct Frame {
    pub device: Device,
    pub rows: u8,
    pub cols: u8,
    pub rgb: Box<[u8]>,
}

fn none(device: Device) -> Effect {
    Effect::Frame(Frame { device, rows: 0, cols: 0, rgb: Box::default() })
}

fn color(device: Device, color: u32) -> Effect {
    Effect::Frame(Frame { device, rows: 1, cols: 1, rgb: Box::new(wire::colorref_rgb(color)) })
}

fn grid(device: Device, rows: usize, cols: usize, colors: impl IntoIterator<Item = u32>) -> Effect {
    let mut rgb = Vec::with_capacity(rows * cols * 3);
    wire::push_rgb(&mut rgb, colors.into_iter().take(rows * cols));
    Effect::Frame(Frame { device, rows: rows as u8, cols: cols as u8, rgb: rgb.into_boxed_slice() })
}

/// The effect's parameters, Razer's structure `T`.
///
/// # Safety
///
/// `param` is null or points to a readable `T` (any alignment).
unsafe fn read<T: Copy>(param: *const c_void) -> Result<T, RzResult> {
    if param.is_null() {
        return Err(INVALID_PARAMETER);
    }
    // SAFETY: the caller's promise; `T` is plain integers, any bits are valid.
    Ok(unsafe { param.cast::<T>().read_unaligned() })
}

/// `CreateKeyboardEffect`.
///
/// # Safety
///
/// `param` is null or points to the structure `effect` takes.
pub(crate) unsafe fn keyboard(effect: i32, param: *const c_void) -> Result<Effect, RzResult> {
    use razer::keyboard::*;
    const D: Device = Device::Keyboard;
    Ok(match effect {
        CHROMA_NONE | CHROMA_REACTIVE | CHROMA_SPECTRUMCYCLING | CHROMA_WAVE | CHROMA_RESERVED => none(D),
        CHROMA_BREATHING => color(D, unsafe { read::<Breathing>(param) }?.color1),
        CHROMA_STATIC => color(D, unsafe { read::<Static>(param) }?.color),
        CHROMA_CUSTOM => {
            let p = unsafe { read::<Custom>(param) }?;
            grid(D, ROWS, COLUMNS, p.color.as_flattened().iter().copied())
        }
        CHROMA_CUSTOM_KEY => {
            let p = unsafe { read::<CustomKey>(param) }?;
            let keys = p.color.as_flattened().iter().zip(p.key.as_flattened());
            grid(D, ROWS, COLUMNS, keys.map(|(&c, &k)| wire::with_key(c, k)))
        }
        CHROMA_CUSTOM2 => {
            let p = unsafe { read::<v2::Custom>(param) }?;
            grid(D, ROWS, COLUMNS, wire::keyboard_from_extended(p.color.as_flattened(), p.key.as_flattened()))
        }
        _ => return Err(INVALID_PARAMETER),
    })
}

/// `CreateMouseEffect`. Effects for one LED (`LEDId`) light the whole mouse.
///
/// # Safety
///
/// `param` is null or points to the structure `effect` takes.
pub(crate) unsafe fn mouse(effect: i32, param: *const c_void) -> Result<Effect, RzResult> {
    use razer::mouse::*;
    const D: Device = Device::Mouse;
    Ok(match effect {
        CHROMA_NONE | CHROMA_REACTIVE | CHROMA_SPECTRUMCYCLING | CHROMA_WAVE => none(D),
        CHROMA_BLINKING | CHROMA_STATIC => color(D, unsafe { read::<Static>(param) }?.color),
        CHROMA_BREATHING => color(D, unsafe { read::<Breathing>(param) }?.color1),
        CHROMA_CUSTOM => {
            let p = unsafe { read::<Custom>(param) }?;
            let mut cells = [0u32; ROWS * COLUMNS];
            for (led, &c) in p.color.iter().enumerate() {
                if let Some((row, col)) = wire::mouse_led_cell(led) {
                    cells[row * COLUMNS + col] = c;
                }
            }
            grid(D, ROWS, COLUMNS, cells)
        }
        CHROMA_CUSTOM2 => {
            let p = unsafe { read::<Custom2>(param) }?;
            grid(D, ROWS, COLUMNS, p.color.as_flattened().iter().copied())
        }
        _ => return Err(INVALID_PARAMETER),
    })
}

/// `CreateHeadsetEffect`.
///
/// # Safety
///
/// `param` is null or points to the structure `effect` takes.
pub(crate) unsafe fn headset(effect: i32, param: *const c_void) -> Result<Effect, RzResult> {
    use razer::headset::*;
    const D: Device = Device::Headset;
    Ok(match effect {
        CHROMA_NONE | CHROMA_SPECTRUMCYCLING => none(D),
        CHROMA_STATIC | CHROMA_BREATHING => color(D, unsafe { read::<Static>(param) }?.color),
        CHROMA_CUSTOM => grid(D, 1, LEDS, unsafe { read::<Custom>(param) }?.color),
        _ => return Err(INVALID_PARAMETER),
    })
}

/// `CreateMousepadEffect`.
///
/// # Safety
///
/// `param` is null or points to the structure `effect` takes.
pub(crate) unsafe fn mousepad(effect: i32, param: *const c_void) -> Result<Effect, RzResult> {
    use razer::mousepad::*;
    const D: Device = Device::Mousepad;
    Ok(match effect {
        CHROMA_NONE | CHROMA_SPECTRUMCYCLING | CHROMA_WAVE => none(D),
        CHROMA_BREATHING => color(D, unsafe { read::<Breathing>(param) }?.color1),
        CHROMA_STATIC => color(D, unsafe { read::<Static>(param) }?.color),
        CHROMA_CUSTOM => grid(D, 1, LEDS, unsafe { read::<Custom>(param) }?.color),
        CHROMA_CUSTOM2 => grid(D, 1, LEDS2, unsafe { read::<Custom2>(param) }?.color),
        _ => return Err(INVALID_PARAMETER),
    })
}

/// `CreateKeypadEffect`.
///
/// # Safety
///
/// `param` is null or points to the structure `effect` takes.
pub(crate) unsafe fn keypad(effect: i32, param: *const c_void) -> Result<Effect, RzResult> {
    use razer::keypad::*;
    const D: Device = Device::Keypad;
    Ok(match effect {
        CHROMA_NONE | CHROMA_REACTIVE | CHROMA_SPECTRUMCYCLING | CHROMA_WAVE => none(D),
        CHROMA_BREATHING => color(D, unsafe { read::<Breathing>(param) }?.color1),
        CHROMA_STATIC => color(D, unsafe { read::<Static>(param) }?.color),
        CHROMA_CUSTOM => {
            let p = unsafe { read::<Custom>(param) }?;
            grid(D, ROWS, COLUMNS, p.color.as_flattened().iter().copied())
        }
        _ => return Err(INVALID_PARAMETER),
    })
}

/// `CreateChromaLinkEffect`.
///
/// # Safety
///
/// `param` is null or points to the structure `effect` takes.
pub(crate) unsafe fn chroma_link(effect: i32, param: *const c_void) -> Result<Effect, RzResult> {
    use razer::chroma_link::*;
    const D: Device = Device::ChromaLink;
    Ok(match effect {
        CHROMA_NONE => none(D),
        CHROMA_STATIC => color(D, unsafe { read::<Static>(param) }?.color),
        CHROMA_CUSTOM => grid(D, 1, LEDS, unsafe { read::<Custom>(param) }?.color),
        _ => return Err(INVALID_PARAMETER),
    })
}

/// The kind of lighting Candela shows for a device of this `DeviceType`: system
/// devices and speakers are Chroma Link lighting.
fn device_kind(device_type: i32) -> Device {
    match device_type {
        razer::DEVICE_KEYBOARD => Device::Keyboard,
        razer::DEVICE_MOUSE => Device::Mouse,
        razer::DEVICE_HEADSET => Device::Headset,
        razer::DEVICE_MOUSEPAD => Device::Mousepad,
        razer::DEVICE_KEYPAD => Device::Keypad,
        _ => Device::ChromaLink,
    }
}

/// `CreateEffect`: a generic effect on the device with id `device`. Only "none" and
/// one static colour are shown; the animated effects and the 30 × 30 grid of
/// `CHROMA_CUSTOM`, which can't be placed on the device reliably, are accepted
/// without showing anything.
///
/// # Safety
///
/// `param` is null or points to the structure `effect` takes.
pub(crate) unsafe fn generic(device: &Guid, effect: i32, param: *const c_void) -> Result<Effect, RzResult> {
    use razer::generic::*;
    let Some(known) = razer::known_device(device) else {
        return Err(DEVICE_NOT_CONNECTED);
    };
    let d = device_kind(known.device_type);
    Ok(match effect {
        CHROMA_NONE => none(d),
        CHROMA_STATIC => color(d, unsafe { read::<Static>(param) }?.color),
        CHROMA_WAVE | CHROMA_SPECTRUMCYCLING | CHROMA_BREATHING | CHROMA_BLINKING | CHROMA_REACTIVE
        | CHROMA_CUSTOM | CHROMA_RESERVED => Effect::Ignored,
        _ => return Err(INVALID_PARAMETER),
    })
}
