//! Lighting on protocol 9 with the Vial marker (4.3): no channel byte, value
//! numbers 80 to 83 for the RGB light or the RGB matrix (whichever the board
//! has; which one can't be read), 09 and 0A for the backlight. Also the Vial read
//! (`FE 00`, section 6), which tells whether VialRGB is built in.
//!
//! Differences from the channel layout that matter here:
//!
//! - an unknown value number comes back unchanged rather than with FF, so the
//!   probes fill the value bytes with a pattern (section 5);
//! - the effect read doesn't show whether the system is on; the colour-write test
//!   does (4.3);
//! - an effect set while the system is off only switches it on, so it is sent
//!   twice then;
//! - the brightness is the raw stored value, with no scaling. The description
//!   doesn't say whether the firmware cuts a value above the board's ceiling
//!   (section 14, question 13), so Candela never writes more than the board had
//!   at start;
//! - the speed is four steps on the RGB matrix and the raw value on the RGB
//!   light, and which of the two answers can't be read (section 14, question
//!   14). Candela never changes it, so it neither reads nor writes it: writing
//!   back the step that was read would move the matrix's speed (a stored 128
//!   reads as step 2, which stores 127).

use super::gate::{GET, SET};
use super::port::{Port, Reply, Request, UNHANDLED};
use crate::hid_util::HidIo;
use candela_core::{DeviceError, DeviceResult};
use serde::{Deserialize, Serialize};

/// Backlight breathing (read only: its set writes EEPROM). Its brightness, 09,
/// isn't used: see [`super::gate`].
pub(super) const BACKLIGHT_BREATHING: u8 = 0x0A;
/// RGB brightness, effect and colour. The speed, 82, isn't used (see above).
pub(super) const BRIGHTNESS: u8 = 0x80;
pub(super) const EFFECT: u8 = 0x81;
pub(super) const COLOUR: u8 = 0x83;

/// The value bytes of a probing get (section 5): a handler overwrites them, an
/// unhandled request brings them back. The second pattern settles a reply that
/// matched the first by chance. The description leaves its value to the builder
/// (section 14, question 17): it differs from the first in every byte.
pub(super) const FIRST_PATTERN: [u8; 2] = [0x5A, 0xA5];
pub(super) const SECOND_PATTERN: [u8; 2] = [0xA5, 0x5A];

pub(super) fn get(value: u8) -> Request {
    Request::short(GET, value, &[])
}

pub(super) fn set(value: u8, bytes: &[u8]) -> Request {
    Request::short(SET, value, bytes)
}

/// What the Vial read says (section 6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct VialRead {
    /// The Vial protocol version (bytes 0 to 3, low byte first).
    pub protocol: u32,
    /// The board's 8-byte id.
    pub board: [u8; 8],
    /// Byte 12 is 01: VialRGB is built in.
    pub vialrgb: bool,
}

/// Reads the reply to `FE 00`. `None` when it says nothing: FF (no handler), or
/// the request back unchanged (Vial answers only some of its requests while an
/// unlock is in progress, section 5).
pub(super) fn parse_vial_read(reply: &Reply, sent: &Reply) -> Option<VialRead> {
    if reply == sent || (reply[0] == UNHANDLED && reply[1..] == sent[1..]) {
        return None;
    }
    let mut board = [0u8; 8];
    board.copy_from_slice(&reply[4..12]);
    Some(VialRead {
        protocol: u32::from_le_bytes([reply[0], reply[1], reply[2], reply[3]]),
        board,
        vialrgb: reply[12] == 0x01,
    })
}

/// What the Vial read said of the board.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Said {
    Read(VialRead),
    /// FF: no handler, so the board has no Vial read to give.
    Unhandled,
    /// The request back unchanged: nothing this time (Vial during an unlock, section 5).
    Nothing,
}

/// Sends the Vial read ([`parse_vial_read`]).
pub(super) fn vial_read<I: HidIo>(port: &mut Port<I>) -> DeviceResult<Said> {
    let req = Request::vial_read();
    let reply = port.ask(&req)?;
    Ok(match parse_vial_read(&reply, &req.bytes) {
        Some(read) => Said::Read(read),
        None if reply[0] == UNHANDLED => Said::Unhandled,
        None => Said::Nothing,
    })
}

/// Section 5's patterned get: whether value number `value` is handled. A reply
/// with FF, or with the pattern back twice, says it isn't.
pub(super) fn handled<I: HidIo>(port: &mut Port<I>, value: u8) -> DeviceResult<bool> {
    for pattern in [FIRST_PATTERN, SECOND_PATTERN] {
        let reply = port.ask(&Request::short(GET, value, &pattern))?;
        if reply[0] == UNHANDLED {
            return Ok(false);
        }
        if [reply[2], reply[3]] != pattern {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Reads one value: byte 2, and byte 3 for the colour.
fn read<I: HidIo>(port: &mut Port<I>, value: u8) -> DeviceResult<[u8; 2]> {
    let reply = port.ask(&get(value))?;
    if reply[0] == UNHANDLED {
        return Err(DeviceError::Protocol(format!(
            "the board stopped answering 08 {value:02X}"
        )));
    }
    Ok([reply[2], reply[3]])
}

/// Sets one value and reads its echo.
pub(super) fn write<I: HidIo>(port: &mut Port<I>, value: u8, bytes: &[u8]) -> DeviceResult<()> {
    port.ask(&set(value, bytes)).map(|_| ())
}

/// What the RGB system showed when Candela took it over (Start, step 1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Start {
    /// The stored effect, even while off.
    pub effect: u8,
    /// The raw brightness.
    pub brightness: u8,
    /// Hue and saturation.
    pub colour: [u8; 2],
    /// Whether the system was on (the colour-write test).
    pub on: bool,
}

/// What the RGB system shows, read before the colour-write test changes the colour for
/// a moment (Start, step 1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Values {
    pub effect: u8,
    pub brightness: u8,
    pub colour: [u8; 2],
}

/// Start, step 1, without the test: effect, brightness and colour.
pub(super) fn read_values<I: HidIo>(port: &mut Port<I>) -> DeviceResult<Values> {
    Ok(Values {
        effect: read(port, EFFECT)?[0],
        brightness: read(port, BRIGHTNESS)?[0],
        colour: read(port, COLOUR)?,
    })
}

impl Values {
    /// The start values, with whether the system is on.
    pub(super) fn start(self, on: bool) -> Start {
        Start {
            effect: self.effect,
            brightness: self.brightness,
            colour: self.colour,
            on,
        }
    }
}

/// The colour-write test of 4.3: colour writes are ignored while the system is
/// off. Write a hue one step away, read the colour back, then write the colour
/// read at first. The system is on if the read-back changed. Cut short after its
/// first write, it leaves the hue one step away: the caller keeps `colour` to put
/// back.
pub(super) fn is_on<I: HidIo>(port: &mut Port<I>, colour: [u8; 2]) -> DeviceResult<bool> {
    write(port, COLOUR, &[colour[0].wrapping_add(1), colour[1]])?;
    let back = read(port, COLOUR)?;
    write(port, COLOUR, &colour)?;
    Ok(back != colour)
}

/// Sets the effect; twice when the system may be off, since the first set then
/// only switches it on (4.3).
pub(super) fn set_effect<I: HidIo>(
    port: &mut Port<I>,
    effect: u8,
    twice: bool,
) -> DeviceResult<()> {
    write(port, EFFECT, &[effect])?;
    if twice {
        write(port, EFFECT, &[effect])?;
    }
    Ok(())
}

/// The number of effects, while the system is on: `07 81 FF`, then `08 81`
/// (section 7, Open, step 8). The caller sets its own effect after.
pub(super) fn count_effects<I: HidIo>(port: &mut Port<I>) -> DeviceResult<u8> {
    write(port, EFFECT, &[0xFF])?;
    Ok(read(port, EFFECT)?[0])
}

/// The raw brightness for Candela's `v` (0 to 255): never above what the board
/// had at start.
pub(super) fn brightness(v: u8, at_start: u8) -> u8 {
    (u16::from(v) * u16::from(at_start) / 255) as u8
}

/// Stop: colour, brightness (raw, so exact), then the effect: the start effect
/// set twice (in case the system is off by now), or off again for a system that
/// was off, which leaves effect 1 in RAM (4.3). Each step is tried even when one
/// before failed; the first error is returned.
pub(super) fn put_back<I: HidIo>(port: &mut Port<I>, start: &Start) -> DeviceResult<()> {
    let mut first_error = None;
    let mut note = |r: DeviceResult<()>| {
        if let Err(e) = r {
            first_error.get_or_insert(e);
        }
    };
    note(write(port, COLOUR, &start.colour));
    note(write(port, BRIGHTNESS, &[start.brightness]));
    if start.on {
        note(set_effect(port, start.effect, true));
    } else {
        note(write(port, EFFECT, &[0]));
    }
    first_error.map_or(Ok(()), Err)
}
