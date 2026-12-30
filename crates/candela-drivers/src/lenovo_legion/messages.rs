//! The reports Candela sends to Lenovo's keyboard controllers (section 6 of
//! `docs/protocols/lenovo-legion.md`), and the gate every one of them passes right
//! before it goes out: these and nothing else, so nothing of section 11 (profile
//! writes, resets and switches, the stored brightness and logo) can be sent.

use crate::laptop_usb::refused;
use candela_core::Rgb;

// --- 4-zone keyboards ------------------------------------------------------------

pub(super) const ZONES_LEN: usize = 33;
pub(super) const ZONES_ID: u8 = 0xCC;
const ZONES_FIXED: u8 = 0x16;
pub(super) const SPEEDS: std::ops::RangeInclusive<u8> = 1..=4;

/// What a 4-zone keyboard shows: Candela's colours or an effect of its firmware.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Effect {
    Static,
    Breathing,
    WaveRight,
    WaveLeft,
    Cycle,
}

impl Effect {
    fn code(self) -> u8 {
        match self {
            Effect::Static => 0x01,
            Effect::Breathing => 0x03,
            Effect::WaveRight | Effect::WaveLeft => 0x04,
            Effect::Cycle => 0x06,
        }
    }

    /// Whether it uses the four zone colours; the others make their own.
    fn coloured(self) -> bool {
        matches!(self, Effect::Static | Effect::Breathing)
    }
}

pub(super) fn zones(effect: Effect, speed: u8, bright: bool, colours: [Rgb; 4]) -> [u8; ZONES_LEN] {
    let mut r = [0u8; ZONES_LEN];
    r[..2].copy_from_slice(&[ZONES_ID, ZONES_FIXED]);
    r[2] = effect.code();
    r[3] = if effect == Effect::Static { 1 } else { speed };
    r[4] = if bright { 2 } else { 1 };
    if effect.coloured() {
        for (at, c) in r[5..17].chunks_exact_mut(3).zip(colours) {
            at.copy_from_slice(&[c.r, c.g, c.b]);
        }
    }
    r[18] = u8::from(effect == Effect::WaveRight);
    r[19] = u8::from(effect == Effect::WaveLeft);
    r
}

// --- Per-key keyboards of 2020 and 2021 ------------------------------------------

pub(super) const KEYS_LEN: usize = 192;
/// The report id of the per-key and the Spectrum keyboards.
pub(super) const KEYS_ID: u8 = 0x07;
/// LEDs one report sets.
pub(super) const KEYS_MAX: usize = 47;
const TAKE: u8 = 0xB2;
const GIVE_BACK: u8 = 0xB1;
const SET: u8 = 0xA0;

pub(super) fn keys(head: &[u8]) -> [u8; KEYS_LEN] {
    let mut r = [0u8; KEYS_LEN];
    r[0] = KEYS_ID;
    r[1..1 + head.len()].copy_from_slice(head);
    r
}

/// Software control: without it, set LEDs turn white.
pub(super) fn take() -> [u8; KEYS_LEN] {
    keys(&[TAKE])
}

/// Back to the firmware's own effect.
pub(super) fn give_back() -> [u8; KEYS_LEN] {
    keys(&[GIVE_BACK])
}

/// Sets up to [`KEYS_MAX`] LEDs of one zone.
pub(super) fn set(zone: u8, leds: &[(u8, Rgb)]) -> [u8; KEYS_LEN] {
    let mut r = keys(&[SET + zone, leds.len() as u8]);
    for (at, (led, c)) in r[4..].chunks_exact_mut(4).zip(leds) {
        at.copy_from_slice(&[*led, c.r, c.g, c.b]);
    }
    r
}

// --- Spectrum keyboards ----------------------------------------------------------

pub(super) const SPECTRUM_LEN: usize = 960;
/// Lights one frame report holds.
pub(super) const LIGHTS_MAX: usize = 191;
/// The most rows a layout may have, and the light codes one of its pages holds.
pub(super) const ROWS_MAX: u8 = 9;
pub(super) const SLOTS: usize = 32;
/// The keyboard keeps six profiles.
pub(super) const PROFILES: std::ops::RangeInclusive<u8> = 1..=6;

pub(super) const IS_RGB: u8 = 0xD1;
pub(super) const LAYOUT: u8 = 0xC4;
pub(super) const PAGE: u8 = 0xC5;
pub(super) const PROFILE: u8 = 0xCA;
pub(super) const EFFECTS: u8 = 0xCC;
pub(super) const BRIGHTNESS: u8 = 0xCD;
const SYNC: u8 = 0xD0;
const FRAME: u8 = 0xA1;
/// The pages of keys and of the extra lights.
pub(super) const PAGE_KEYS: u8 = 0x07;
pub(super) const PAGE_EXTRA: u8 = 0x08;

/// The length field of the 2022 to 2024 models, and of every read.
const FIXED_LENGTH: [u8; 2] = [0xC0, 0x03];

pub(super) type Spectrum = [u8; SPECTRUM_LEN];

fn spectrum(operation: u8, length: [u8; 2], data: &[u8]) -> Spectrum {
    let mut r = [0u8; SPECTRUM_LEN];
    r[0] = KEYS_ID;
    r[1] = operation;
    r[2..4].copy_from_slice(&length);
    r[4..4 + data.len()].copy_from_slice(data);
    r
}

pub(super) fn ask(operation: u8, data: &[u8]) -> Spectrum {
    spectrum(operation, FIXED_LENGTH, data)
}

/// The length field of a message with `used` bytes of data: the 2025 models count
/// them.
fn length(gen10: bool, used: usize) -> [u8; 2] {
    if gen10 {
        (used as u16).to_le_bytes()
    } else {
        FIXED_LENGTH
    }
}

/// Turns the active profile's screen-sync effect on or off, which is what shows
/// the frames.
pub(super) fn sync(gen10: bool, on: bool, profile: u8) -> Spectrum {
    let data = [if on { 1 } else { 2 }, profile];
    spectrum(SYNC, length(gen10, data.len()), &data)
}

/// Up to [`LIGHTS_MAX`] lights with their colours.
pub(super) fn frame(gen10: bool, lights: &[(u16, Rgb)]) -> Spectrum {
    let data: Vec<u8> = lights
        .iter()
        .flat_map(|(code, c)| {
            let [lo, hi] = code.to_le_bytes();
            [lo, hi, c.r, c.g, c.b]
        })
        .collect();
    spectrum(FRAME, length(gen10, data.len()), &data)
}

// --- The gate --------------------------------------------------------------------

fn zero(bytes: &[u8]) -> bool {
    bytes.iter().all(|&b| b == 0)
}

/// Which keyboard a gate is for, with the lights it may colour.
#[derive(Clone, Debug)]
pub(super) enum Speaks {
    Zones,
    /// The LEDs by the zone number they are set in.
    Keys(Vec<(u8, u8)>),
    Spectrum {
        gen10: bool,
        codes: Vec<u16>,
    },
}

/// The allow-list. Reads pass always, everything else only between `open` and
/// `close` (the device's start and stop).
#[derive(Clone, Debug)]
pub(super) struct Gate {
    speaks: Speaks,
    open: bool,
}

impl Gate {
    pub(super) fn new(speaks: Speaks) -> Self {
        Self {
            speaks,
            open: false,
        }
    }

    pub(super) fn set(&mut self, speaks: Speaks) {
        self.speaks = speaks;
    }

    pub(super) fn open(&mut self) {
        self.open = true;
    }

    pub(super) fn close(&mut self) {
        self.open = false;
    }

    pub(super) fn is_open(&self) -> bool {
        self.open
    }

    /// Lets `report` through, or says why not.
    pub(super) fn check(&self, report: &[u8]) -> Result<(), String> {
        let (known, is_read) = match &self.speaks {
            Speaks::Zones => (zones_allowed(report), false),
            Speaks::Keys(leds) => (
                keys_allowed(report, leds),
                report.get(1).is_some_and(|i| *i <= 7),
            ),
            Speaks::Spectrum { gen10, codes } => (
                spectrum_allowed(report, *gen10, codes),
                report.get(1).is_some_and(|o| !matches!(*o, SYNC | FRAME)),
            ),
        };
        if !known {
            return Err(refused(report, "not one of Candela's messages"));
        }
        if !is_read && !self.open {
            return Err(refused(report, "Candela doesn't drive the lights now"));
        }
        Ok(())
    }
}

fn zones_allowed(r: &[u8]) -> bool {
    if r.len() != ZONES_LEN || r[..2] != [ZONES_ID, ZONES_FIXED] {
        return false;
    }
    let (speed, wave) = (r[3], (r[18], r[19]));
    let effect = match r[2] {
        0x01 => speed == 1 && wave == (0, 0),
        0x03 => wave == (0, 0),
        0x04 => matches!(wave, (1, 0) | (0, 1)) && zero(&r[5..17]),
        0x06 => wave == (0, 0) && zero(&r[5..17]),
        _ => false,
    };
    effect && SPEEDS.contains(&speed) && matches!(r[4], 1 | 2) && r[17] == 0 && zero(&r[20..])
}

fn keys_allowed(r: &[u8], leds: &[(u8, u8)]) -> bool {
    if r.len() != KEYS_LEN || r[0] != KEYS_ID {
        return false;
    }
    match r[1] {
        // The information reads that tell the layout.
        0x01 | 0x04 | 0x07 | TAKE | GIVE_BACK => zero(&r[2..]),
        0xA1..=0xA4 => {
            let (zone, n) = (r[1] - SET, usize::from(r[2]));
            if !(1..=KEYS_MAX).contains(&n) || r[3] != 0 {
                return false;
            }
            let named: Vec<u8> = r[4..4 + 4 * n].chunks_exact(4).map(|c| c[0]).collect();
            named
                .iter()
                .enumerate()
                .all(|(i, l)| leds.contains(&(zone, *l)) && !named[..i].contains(l))
                && zero(&r[4 + 4 * n..])
        }
        _ => false,
    }
}

fn spectrum_allowed(r: &[u8], gen10: bool, codes: &[u16]) -> bool {
    if r.len() != SPECTRUM_LEN || r[0] != KEYS_ID {
        return false;
    }
    let data = &r[4..];
    let is_read = r[2..4] == FIXED_LENGTH;
    match r[1] {
        IS_RGB | PROFILE | BRIGHTNESS => is_read && zero(data),
        LAYOUT => is_read && data[0] == PAGE_KEYS && zero(&data[1..]),
        PAGE => {
            is_read
                && match data[0] {
                    PAGE_KEYS => data[1] < ROWS_MAX,
                    PAGE_EXTRA => data[1] == 0,
                    _ => false,
                }
                && zero(&data[2..])
        }
        EFFECTS => is_read && PROFILES.contains(&data[0]) && zero(&data[1..]),
        SYNC => {
            r[2..4] == length(gen10, 2)
                && matches!(data[0], 1 | 2)
                && PROFILES.contains(&data[1])
                && zero(&data[2..])
        }
        FRAME => {
            let named: Vec<u16> = data
                .chunks_exact(5)
                .map(|l| u16::from_le_bytes([l[0], l[1]]))
                .take_while(|&c| c != 0)
                .collect();
            let used = 5 * named.len();
            !named.is_empty()
                && r[2..4] == length(gen10, used)
                && named
                    .iter()
                    .enumerate()
                    .all(|(i, c)| codes.contains(c) && !named[..i].contains(c))
                && zero(&data[used..])
        }
        _ => false,
    }
}
