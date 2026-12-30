//! The allow-list (section 6 of `docs/protocols/via.md`): the one check every
//! request passes right before the only write to the board
//! ([`super::port::Port`]).
//!
//! Only the requests section 6 lists get out, each with only the channels, value
//! numbers and value bytes the description gives, and only those of the layout
//! the board answered with:
//!
//! - before recognition, the version read alone ([`Gate::Version`]);
//! - protocol 11 to 13, the channel layout of 4.2 ([`Gate::Channels`]), with sets
//!   only to the lighting systems the probes found;
//! - protocol 9 with the Vial marker, Vial's layout of 4.3 ([`Gate::Vial`]), and
//!   VialRGB's requests of 4.4 once the Vial read flags it, each only once what it
//!   needs is known (the version, the supported effects, the LED count).
//!
//! Everything else is refused: every request of section 11 (saves, the EEPROM
//! reset, the bootloader jump, "identify", keymaps, macros, encoders, the
//! board's own channel, audio, Vial's unlock and settings) and the reads Candela
//! doesn't need. A request must be exactly 32 bytes after a 00 report number,
//! and every byte past its values must be 00.
//!
//! One request section 6 lists is refused all the same: `07 09`, the backlight
//! brightness on protocol 9. Section 11 forbids `07 01` to `07 17` on protocol 9
//! (one designer's boards used those numbers for their own lighting code, whose
//! storage is unknown), and 09 lies in that range. Where the two sections
//! disagree the gate takes the safer one (section 14, question 10), so Candela
//! leaves a protocol-9 backlight as it is.

use super::port::REPORT_LEN;
use super::vial::{FIRST_PATTERN, SECOND_PATTERN};

/// The protocol-version read (4.1).
pub(super) const VERSION: u8 = 0x01;
/// Sets a lighting value (4.2, 4.3, 4.4).
pub(super) const SET: u8 = 0x07;
/// Gets a lighting value (4.2, 4.3, 4.4).
pub(super) const GET: u8 = 0x08;
/// Vial's prefix (section 6).
pub(super) const VIAL: u8 = 0xFE;
/// The one Vial sub-command Candela sends: the Vial read.
pub(super) const VIAL_READ: u8 = 0x00;

/// Channel gets of protocol 11 to 13 (section 6): channel, then the first and
/// last value number.
const CHANNEL_GETS: &[(u8, u8, u8)] = &[
    (0x01, 0x01, 0x02),
    (0x02, 0x01, 0x04),
    (0x03, 0x01, 0x04),
    (0x05, 0x01, 0x03),
];
/// Channel sets of protocol 11 to 13 (section 6). No backlight breathing
/// (channel 01, value 02): that set writes EEPROM.
const CHANNEL_SETS: &[(u8, u8, u8)] = &[
    (0x01, 0x01, 0x01),
    (0x02, 0x01, 0x04),
    (0x03, 0x01, 0x04),
    (0x05, 0x01, 0x03),
];
/// The colour value number of the channel layout, whose value is two bytes (hue,
/// saturation); every other value is one byte.
const CHANNEL_COLOUR: u8 = 0x04;

/// Value numbers of protocol 9 that may be read (section 6): backlight
/// brightness and breathing, RGB brightness, effect, speed and colour.
const VIAL_GETS: &[u8] = &[0x09, 0x0A, 0x80, 0x81, 0x82, 0x83];
/// Value numbers of protocol 9 that may be set: the RGB ones only (`07 09` is
/// refused, see the module notes; `07 0A` writes EEPROM).
const VIAL_SETS: &[u8] = &[0x80, 0x81, 0x82, 0x83];
/// The colour value number of protocol 9: two value bytes.
const VIAL_COLOUR: u8 = 0x83;
/// The value numbers one designer's boards used for their own lighting code on
/// protocol 9 (section 11).
const VIAL_OLD_NUMBERS: std::ops::RangeInclusive<u8> = 0x01..=0x17;

/// VialRGB's sub-commands (4.4).
const RGB_INFO: u8 = 0x40;
const RGB_MODE: u8 = 0x41;
const RGB_EFFECTS: u8 = 0x42;
const RGB_LED_COUNT: u8 = 0x43;
const RGB_LED: u8 = 0x44;
/// The direct-colours set shares its number with the effect-list get.
const RGB_DIRECT: u8 = 0x42;
/// VialRGB's direct effect.
const DIRECT_EFFECT: u16 = 1;
/// LEDs per direct-colours request (4.4).
pub(super) const MAX_DIRECT_LEDS: usize = 9;

/// What Candela knows about the board, which decides what may go out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Gate {
    /// Nothing at all: a board that may not be probed, or one that failed the
    /// recognition (section 7, Open, step 5: "send nothing more").
    Closed,
    /// Before recognition: only the version read, `01` with every other byte 00.
    Version,
    /// Protocol 11 to 13 (4.2): the channels the probes found, which sets may go to.
    Channels { found: Vec<u8> },
    /// Protocol 9 with the Vial marker (4.3).
    Vial { rgb: VialRgb },
}

/// How far VialRGB (4.4) is known on a Vial board.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum VialRgb {
    /// The Vial read hasn't flagged it: none of 4.4.
    Absent,
    /// Flagged by the Vial read: only the info read, until its version is known.
    Flagged,
    /// Its version isn't 1, the only one described: none of 4.4.
    Unknown,
    /// Version 1.
    Known(RgbLimits),
}

/// What VialRGB's sets must keep to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct RgbLimits {
    /// The board's brightness ceiling, from the info read.
    pub ceiling: u8,
    /// The supported effect ids, once the whole list is read.
    pub effects: Option<Vec<u16>>,
    /// The number of LEDs, once read (only with the direct effect).
    pub leds: Option<u16>,
}

impl RgbLimits {
    fn direct(&self) -> bool {
        self.effects
            .as_ref()
            .is_some_and(|e| e.contains(&DIRECT_EFFECT))
    }
}

impl Gate {
    /// The gate of a board that answered with protocol 11 to 13, before the probes.
    pub(super) fn channels() -> Self {
        Gate::Channels { found: Vec::new() }
    }

    /// The gate of a Vial board on protocol 9, before the Vial read.
    pub(super) fn vial() -> Self {
        Gate::Vial {
            rgb: VialRgb::Absent,
        }
    }

    /// The probes found `channel`: sets to it may go out from now on.
    pub(super) fn found(&mut self, channel: u8) {
        if let Gate::Channels { found } = self
            && !found.contains(&channel)
        {
            found.push(channel);
        }
    }

    /// The Vial read flagged VialRGB: its info read may go out.
    pub(super) fn vialrgb_flagged(&mut self) {
        if let Gate::Vial { rgb } = self
            && *rgb == VialRgb::Absent
        {
            *rgb = VialRgb::Flagged;
        }
    }

    /// VialRGB's info read gave `version` and the brightness `ceiling`.
    pub(super) fn vialrgb_info(&mut self, version: u16, ceiling: u8) {
        if let Gate::Vial { rgb } = self
            && *rgb == VialRgb::Flagged
        {
            *rgb = if version == 1 {
                VialRgb::Known(RgbLimits {
                    ceiling,
                    effects: None,
                    leds: None,
                })
            } else {
                VialRgb::Unknown
            };
        }
    }

    /// The whole list of supported VialRGB effects was read.
    pub(super) fn vialrgb_effects(&mut self, ids: &[u16]) {
        if let Gate::Vial {
            rgb: VialRgb::Known(limits),
        } = self
        {
            limits.effects = Some(ids.to_vec());
        }
    }

    /// VialRGB's LED count was read.
    pub(super) fn vialrgb_leds(&mut self, count: u16) {
        if let Gate::Vial {
            rgb: VialRgb::Known(limits),
        } = self
        {
            limits.leds = Some(count);
        }
    }

    /// Checks one hidapi buffer: the 00 report number, then the 32-byte request.
    /// `Err` says why it may not go out.
    pub(super) fn check(&self, out: &[u8]) -> Result<(), String> {
        if out.len() != REPORT_LEN + 1 {
            return Err(format!(
                "{} bytes; every request is a 00 report number and 32 bytes",
                out.len()
            ));
        }
        if out[0] != 0 {
            return Err(format!(
                "report number {:02X}; the interface has no report ids",
                out[0]
            ));
        }
        let p = &out[1..];
        match self {
            Gate::Closed => Err("nothing may be sent to this device".into()),
            Gate::Version => match p[0] {
                VERSION => zeros_from(p, 1),
                cmd => Err(format!(
                    "{cmd:02X} before the board is recognised; only the version read (01) may go out"
                )),
            },
            Gate::Channels { found } => channels(p, found),
            Gate::Vial { rgb } => vial(p, rgb),
        }
    }
}

/// Every byte from `from` on must be 00.
fn zeros_from(p: &[u8], from: usize) -> Result<(), String> {
    match p[from..].iter().position(|&b| b != 0) {
        None => Ok(()),
        Some(i) => Err(format!(
            "byte {} is {:02X}; past its values a request holds only 00",
            from + i,
            p[from + i]
        )),
    }
}

/// Protocol 11 to 13 (4.2).
fn channels(p: &[u8], found: &[u8]) -> Result<(), String> {
    let (cmd, channel, value) = (p[0], p[1], p[2]);
    let listed = |table: &[(u8, u8, u8)]| {
        table
            .iter()
            .any(|&(c, first, last)| c == channel && (first..=last).contains(&value))
    };
    match cmd {
        GET if listed(CHANNEL_GETS) => zeros_from(p, 3),
        SET if listed(CHANNEL_SETS) => {
            if !found.contains(&channel) {
                return Err(format!(
                    "channel {channel:02X} wasn't found by the probes; sets go only to channels that were"
                ));
            }
            let len = if value == CHANNEL_COLOUR { 2 } else { 1 };
            zeros_from(p, 3 + len)
        }
        GET | SET => Err(format!(
            "{cmd:02X} {channel:02X} {value:02X} isn't on the allow-list for protocol 11 to 13"
        )),
        _ => Err(format!(
            "command {cmd:02X} isn't on the allow-list for protocol 11 to 13"
        )),
    }
}

/// Protocol 9 with the Vial marker (4.3), and VialRGB (4.4).
fn vial(p: &[u8], rgb: &VialRgb) -> Result<(), String> {
    let (cmd, value) = (p[0], p[1]);
    match (cmd, value) {
        (VIAL, VIAL_READ) => zeros_from(p, 2),
        (VIAL, sub) => Err(format!(
            "FE {sub:02X}: of Vial's requests only the Vial read (FE 00) may go out"
        )),
        (GET, v) if VIAL_GETS.contains(&v) => {
            let bytes = [p[2], p[3]];
            if bytes != [0, 0] && bytes != FIRST_PATTERN && bytes != SECOND_PATTERN {
                return Err(format!(
                    "08 {v:02X} with value bytes {:02X} {:02X}; a get carries 00 or one of the two patterns",
                    bytes[0], bytes[1]
                ));
            }
            zeros_from(p, 4)
        }
        (SET, v) if VIAL_SETS.contains(&v) => {
            let len = if v == VIAL_COLOUR { 2 } else { 1 };
            zeros_from(p, 2 + len)
        }
        (GET | SET, RGB_INFO..=RGB_LED) => vialrgb(p, rgb),
        (SET, v) if VIAL_OLD_NUMBERS.contains(&v) => Err(format!(
            "07 {v:02X}: section 11 forbids 07 01 to 07 17 on protocol 9 (07 09 included, \
             section 14 question 10; 07 0A writes EEPROM)"
        )),
        _ => Err(format!(
            "{cmd:02X} {value:02X} isn't on the allow-list for protocol 9"
        )),
    }
}

/// VialRGB (4.4): each request only once what it needs is known.
fn vialrgb(p: &[u8], rgb: &VialRgb) -> Result<(), String> {
    let (cmd, sub) = (p[0], p[1]);
    let limits = match rgb {
        VialRgb::Absent => {
            return Err(format!(
                "{cmd:02X} {sub:02X}: the Vial read didn't flag VialRGB"
            ));
        }
        VialRgb::Unknown => {
            return Err(format!(
                "{cmd:02X} {sub:02X}: the board's VialRGB version isn't 1, the only one described"
            ));
        }
        VialRgb::Flagged if (cmd, sub) == (GET, RGB_INFO) => return zeros_from(p, 2),
        VialRgb::Flagged => {
            return Err(format!(
                "{cmd:02X} {sub:02X}: only VialRGB's info read (08 40) until its version is known"
            ));
        }
        VialRgb::Known(limits) => limits,
    };
    match (cmd, sub) {
        (GET, RGB_INFO | RGB_MODE) => zeros_from(p, 2),
        (GET, RGB_EFFECTS) => zeros_from(p, 4),
        (GET, RGB_LED_COUNT) if limits.direct() => zeros_from(p, 2),
        (GET, RGB_LED) if limits.direct() => {
            let leds = limits.leds.ok_or("08 44 before the LED count is read")?;
            if u16::from(p[2]) >= leds {
                return Err(format!("08 44 for LED {}, past the board's {leds}", p[2]));
            }
            zeros_from(p, 3)
        }
        (SET, RGB_MODE) => {
            let effects = limits
                .effects
                .as_ref()
                .ok_or("07 41 before the supported effects are read")?;
            let id = u16::from_le_bytes([p[2], p[3]]);
            if id != 0 && !effects.contains(&id) {
                return Err(format!(
                    "07 41 with effect {id}, which the board doesn't list"
                ));
            }
            if p[7] > limits.ceiling {
                return Err(format!(
                    "07 41 with brightness {}, above the ceiling {}",
                    p[7], limits.ceiling
                ));
            }
            zeros_from(p, 8)
        }
        (SET, RGB_DIRECT) if limits.direct() => {
            let leds = limits.leds.ok_or("07 42 before the LED count is read")?;
            let first = usize::from(u16::from_le_bytes([p[2], p[3]]));
            let count = usize::from(p[4]);
            if count == 0 || count > MAX_DIRECT_LEDS {
                return Err(format!(
                    "07 42 for {count} LEDs; a request takes 1 to {MAX_DIRECT_LEDS}"
                ));
            }
            if first + count > usize::from(leds) {
                return Err(format!(
                    "07 42 for LEDs {first} to {}, past the board's {leds}",
                    first + count - 1
                ));
            }
            for i in 0..count {
                let v = p[5 + 3 * i + 2];
                if v > limits.ceiling {
                    return Err(format!(
                        "07 42 with brightness {v}, above the ceiling {}",
                        limits.ceiling
                    ));
                }
            }
            zeros_from(p, 5 + 3 * count)
        }
        _ => Err(format!(
            "{cmd:02X} {sub:02X} isn't allowed on this VialRGB board"
        )),
    }
}
