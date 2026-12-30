//! The messages Candela sends to AlienFX controllers (section 6 of
//! `docs/protocols/alienfx.md`), and the gate every one of them passes right
//! before it goes out: these and nothing else, so nothing of section 11 (stored
//! programs, power-state lighting, the flash erase, dimming) can be sent.

use crate::laptop_usb::refused;
use candela_core::Rgb;

/// An AW-ELC report, the leading 0 (no report id) included.
pub(super) const ELC_LEN: usize = 34;
/// Zones one select message holds.
pub(super) const MAX_ZONES: usize = 25;
/// Select and colour pairs one program holds: what the pickiest firmware takes
/// (section 8). A program with hundreds of actions hung a controller until the
/// computer was switched off.
pub(super) const MAX_PAIRS: usize = 13;

const MARK: u8 = 0x03;
const READ: u8 = 0x20;
const PROGRAM: u8 = 0x21;
const SELECT: u8 = 0x23;
const ACTION: u8 = 0x24;
/// What a read asks for.
pub(super) const FIRMWARE: u8 = 0x00;
pub(super) const PLATFORM: u8 = 0x02;
/// A steady colour: its type, duration (2000 ms) and tempo.
const STEADY: [u8; 5] = [0x00, 0x07, 0xD0, 0x00, 0xFA];
/// Where an action's colour starts.
const COLOUR_AT: usize = 8;

pub(super) type Elc = [u8; ELC_LEN];

fn elc(head: &[u8]) -> Elc {
    let mut r = [0u8; ELC_LEN];
    r[1] = MARK;
    r[2..2 + head.len()].copy_from_slice(head);
    r
}

pub(super) fn read(what: u8) -> Elc {
    elc(&[READ, what])
}

/// Starts a program in slot FFFF, the one that is never stored.
pub(super) fn begin() -> Elc {
    elc(&[PROGRAM, 0x00, 0x01, 0xFF, 0xFF])
}

/// Finishes that program and plays it.
pub(super) fn play() -> Elc {
    elc(&[PROGRAM, 0x00, 0x03, 0xFF, 0xFF])
}

/// Selects up to [`MAX_ZONES`] zones for the colour that follows.
pub(super) fn select(zones: &[u8]) -> Elc {
    let mut r = elc(&[SELECT, 0x01, 0x00, zones.len() as u8]);
    r[6..6 + zones.len()].copy_from_slice(zones);
    r
}

pub(super) fn steady(c: Rgb) -> Elc {
    let mut r = elc(&[ACTION]);
    r[3..COLOUR_AT].copy_from_slice(&STEADY);
    r[COLOUR_AT..COLOUR_AT + 3].copy_from_slice(&[c.r, c.g, c.b]);
    r
}

/// Whether a reply says that the controller refused the finished program.
pub(super) fn rejected(reply: &Elc) -> bool {
    reply[2..7] == play()[2..7] && reply[7] == 0xFF
}

/// An older controller's report, its id 02 included: 9 bytes with 4 bits a colour
/// channel, or 12 bytes with 8.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Form {
    Nine,
    Twelve,
}

const OLD_ID: u8 = 0x02;
const COLOUR: u8 = 0x03;
const END: u8 = 0x04;
const SHOW: u8 = 0x05;
const STATUS: u8 = 0x06;
const RESET: u8 = 0x07;
/// The reset that leaves all lights on.
const LIGHTS_ON: u8 = 0x04;

impl Form {
    pub(super) fn len(self) -> usize {
        match self {
            Form::Nine => 9,
            Form::Twelve => 12,
        }
    }

    fn message(self, head: &[u8]) -> Vec<u8> {
        let mut r = vec![0u8; self.len()];
        r[0] = OLD_ID;
        r[1..1 + head.len()].copy_from_slice(head);
        r
    }

    pub(super) fn status(self) -> Vec<u8> {
        self.message(&[STATUS])
    }

    pub(super) fn reset(self) -> Vec<u8> {
        self.message(&[RESET, LIGHTS_ON])
    }

    pub(super) fn end_of_block(self) -> Vec<u8> {
        self.message(&[END])
    }

    pub(super) fn show(self) -> Vec<u8> {
        self.message(&[SHOW])
    }

    /// The colour as this form can show it.
    pub(super) fn shown(self, c: Rgb) -> Rgb {
        match self {
            Form::Nine => Rgb::new(c.r & 0xF0, c.g & 0xF0, c.b & 0xF0),
            Form::Twelve => c,
        }
    }

    /// A colour for the lights of `mask`, in block `block` (counted from 1).
    pub(super) fn colour(self, block: u8, mask: u32, c: Rgb) -> Vec<u8> {
        let [_, hi, mid, lo] = mask.to_be_bytes();
        let mut r = self.message(&[COLOUR, block, hi, mid, lo]);
        match self {
            Form::Nine => {
                r[6] = (c.r & 0xF0) | (c.g >> 4);
                r[7] = c.b & 0xF0;
            }
            Form::Twelve => r[6..9].copy_from_slice(&[c.r, c.g, c.b]),
        }
        r
    }
}

fn zero(bytes: &[u8]) -> bool {
    bytes.iter().all(|&b| b == 0)
}

/// Which controller a gate is for, with the lights it may colour.
#[derive(Clone, Debug)]
pub(super) enum Speaks {
    Elc { zones: Vec<u8> },
    Older { form: Form, mask: u32 },
}

/// The allow-list. Reads pass always, everything else only between `open` and
/// `close` (the device's start and stop).
#[derive(Clone, Debug)]
pub(super) struct Gate {
    speaks: Speaks,
    open: bool,
    /// Selections since the program was started.
    pairs: usize,
}

impl Gate {
    pub(super) fn new(speaks: Speaks) -> Self {
        Self {
            speaks,
            open: false,
            pairs: 0,
        }
    }

    pub(super) fn set_zones(&mut self, zones: Vec<u8>) {
        self.speaks = Speaks::Elc { zones };
    }

    pub(super) fn open(&mut self) {
        self.open = true;
    }

    pub(super) fn close(&mut self) {
        self.open = false;
    }

    /// Lets `report` through, or says why not.
    pub(super) fn check(&mut self, report: &[u8]) -> Result<(), String> {
        let (known, is_read) = match &self.speaks {
            Speaks::Elc { zones } => (elc_allowed(report, zones), report.get(2) == Some(&READ)),
            Speaks::Older { form, mask } => (
                older_allowed(report, *form, *mask),
                report.get(1) == Some(&STATUS),
            ),
        };
        if !known {
            return Err(refused(report, "not one of Candela's messages"));
        }
        if !is_read && !self.open {
            return Err(refused(report, "Candela doesn't drive the lights now"));
        }
        if matches!(self.speaks, Speaks::Elc { .. }) {
            match report[2] {
                PROGRAM => self.pairs = 0,
                SELECT if self.pairs == MAX_PAIRS => {
                    return Err(refused(report, "the program is full"));
                }
                SELECT => self.pairs += 1,
                _ => {}
            }
        }
        Ok(())
    }
}

fn elc_allowed(r: &[u8], zones: &[u8]) -> bool {
    if r.len() != ELC_LEN || r[..2] != [0x00, MARK] {
        return false;
    }
    match r[2] {
        READ => matches!(r[3], FIRMWARE | PLATFORM) && zero(&r[4..]),
        PROGRAM => r == begin() || r == play(),
        SELECT => {
            let n = usize::from(r[5]);
            r[3..5] == [0x01, 0x00]
                && (1..=MAX_ZONES).contains(&n)
                && (6..6 + n).all(|i| zones.contains(&r[i]) && !r[6..i].contains(&r[i]))
                && zero(&r[6 + n..])
        }
        ACTION => {
            let (colour, rest) = r[COLOUR_AT..].split_at(3);
            r[3..COLOUR_AT] == STEADY && !zero(colour) && zero(rest)
        }
        _ => false,
    }
}

fn older_allowed(r: &[u8], form: Form, mask: u32) -> bool {
    if r.len() != form.len() || r[0] != OLD_ID {
        return false;
    }
    match r[1] {
        STATUS | END | SHOW => zero(&r[2..]),
        RESET => r[2] == LIGHTS_ON && zero(&r[3..]),
        COLOUR => {
            let lights = u32::from_be_bytes([0, r[3], r[4], r[5]]);
            r[2] > 0
                && lights != 0
                && lights & !mask == 0
                && match form {
                    Form::Nine => r[7] & 0x0F == 0 && r[8] == 0,
                    Form::Twelve => zero(&r[9..]),
                }
        }
        _ => false,
    }
}
