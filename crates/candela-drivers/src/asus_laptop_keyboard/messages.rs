//! The reports Candela sends to ASUS laptops' keyboards (sections 4 and 6 of
//! `docs/protocols/asus-laptop.md`), and the gate every one of them passes right
//! before it goes out: these and nothing else. "Apply" (B4), which stores an
//! effect, the power-state lighting (BD), the keyboard's brightness and the rest of
//! section 11 can't be sent.

use crate::laptop_usb::refused;
use candela_core::Rgb;

/// The lighting report.
pub(super) const ID: u8 = 0x5D;
/// Its length with the id. Older keyboards may declare a shorter one, which still
/// holds an effect.
pub(super) const LEN: usize = 64;
pub(super) const EFFECT_LEN: usize = 17;

const GREETING: [u8; 14] = *b"ASUS Tech.Inc.";
const QUERY: [u8; 5] = [0x05, 0x20, 0x31, 0x00, 0x20];
const DIRECT: u8 = 0xBC;
const EFFECT: u8 = 0xB3;
const SET: u8 = 0xB5;

/// Where the colours of a direct frame start.
const COLOURS_AT: usize = 9;
/// LEDs one block holds.
const BLOCK: usize = 16;
/// The slots of the per-key blocks, and of the extra-LED block after them.
pub(super) const KEY_SLOTS: usize = 167;
pub(super) const EXTRA_SLOTS: usize = 11;
pub(super) const SLOTS: usize = KEY_SLOTS + EXTRA_SLOTS;
/// The LEDs of the rear glow strip.
pub(super) const REAR: usize = 39;
/// The colours of a four-zone frame: four zones, two unused, six of the light bar.
pub(super) const ZONE_SLOTS: usize = 12;

pub(super) type Report = [u8; LEN];

fn report(head: &[u8], colours: &[Rgb]) -> Report {
    let mut r = [0u8; LEN];
    r[0] = ID;
    r[1..1 + head.len()].copy_from_slice(head);
    for (at, c) in r[COLOURS_AT..].chunks_exact_mut(3).zip(colours) {
        at.copy_from_slice(&[c.r, c.g, c.b]);
    }
    r
}

pub(super) fn greet() -> Report {
    report(&GREETING, &[])
}

pub(super) fn query() -> Report {
    report(&QUERY, &[])
}

/// Starts the direct mode: 0 per key and on early Strix models, else 1.
pub(super) fn start(kind: u8) -> Report {
    report(&[DIRECT, kind], &[])
}

/// A per-key frame: eleven blocks of keys, then the extra LEDs.
pub(super) fn per_key(slots: &[Rgb; SLOTS]) -> Vec<Report> {
    let (keys, extra) = slots.split_at(KEY_SLOTS);
    let mut out: Vec<Report> = keys
        .chunks(BLOCK)
        .enumerate()
        .map(|(i, block)| {
            let head = [DIRECT, 0, 1, 1, 1, (i * BLOCK) as u8, block.len() as u8];
            report(&head, block)
        })
        .collect();
    out.push(report(&[DIRECT, 0, 1, 4], extra));
    out
}

pub(super) fn rear(leds: &[Rgb; REAR]) -> Vec<Report> {
    leds.chunks(BLOCK)
        .enumerate()
        .map(|(i, block)| {
            let head = [DIRECT, 0, 1, 5, 0, (i * BLOCK + 1) as u8, block.len() as u8];
            report(&head, block)
        })
        .collect()
}

pub(super) fn four_zones(colours: &[Rgb; ZONE_SLOTS]) -> Report {
    report(&[DIRECT, 0, 1, 4], colours)
}

pub(super) fn one_zone(c: Rgb) -> Report {
    report(&[DIRECT, 1, 1], &[c])
}

/// How fast an effect runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Speed {
    Slow = 0xE1,
    Medium = 0xEB,
    Fast = 0xF5,
}

pub(super) const STATIC: u8 = 0x00;
pub(super) const BREATHE: u8 = 0x01;

/// One of the keyboard's effects on all its zones, shown by [`set`].
pub(super) fn effect(code: u8, first: Rgb, speed: Speed, second: Rgb) -> Report {
    let breathes = code == BREATHE;
    let second = if breathes { second } else { Rgb::new(0, 0, 0) };
    report(
        &[
            EFFECT,
            0,
            code,
            first.r,
            first.g,
            first.b,
            speed as u8,
            0,
            u8::from(breathes),
            second.r,
            second.g,
            second.b,
        ],
        &[],
    )
}

/// Shows the effect sent before, without the "apply" that stores it.
pub(super) fn set() -> Report {
    report(&[SET], &[])
}

/// What a keyboard takes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Speaks {
    /// Nothing but the greeting and the query: not known yet.
    Nothing,
    PerKey {
        rear: bool,
    },
    FourZones {
        start: u8,
    },
    OneZone,
    Effects(Vec<u8>),
}

/// The allow-list. The greeting and the query pass always, everything else only
/// between `open` and `close` (the device's start and stop).
#[derive(Clone, Debug)]
pub(super) struct Gate {
    speaks: Speaks,
    /// The length its reports go out at: the one the keyboard declares.
    len: usize,
    open: bool,
}

fn zero(bytes: &[u8]) -> bool {
    bytes.iter().all(|&b| b == 0)
}

impl Gate {
    pub(super) fn new(len: usize) -> Self {
        Self {
            speaks: Speaks::Nothing,
            len,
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

    pub(super) fn len(&self) -> usize {
        self.len
    }

    /// Lets `report` through, or says why not.
    pub(super) fn check(&self, report: &[u8]) -> Result<(), String> {
        if report.len() != self.len || !(EFFECT_LEN..=LEN).contains(&self.len) || report[0] != ID {
            return Err(refused(report, "not the keyboard's lighting report"));
        }
        // Compared at the full length, whatever the keyboard declares.
        let mut r = [0u8; LEN];
        r[..report.len()].copy_from_slice(report);
        if r == greet() || r == query() {
            return Ok(());
        }
        let known = match &self.speaks {
            Speaks::Nothing => false,
            Speaks::PerKey { rear } => r == start(0) || per_key_block(&r, *rear),
            Speaks::FourZones { start: kind } => {
                r == start(*kind) || (r[1..9] == [DIRECT, 0, 1, 4, 0, 0, 0, 0] && tail(&r, 12))
            }
            Speaks::OneZone => {
                r == start(1) || (r[1..9] == [DIRECT, 1, 1, 0, 0, 0, 0, 0] && tail(&r, 1))
            }
            Speaks::Effects(codes) => r == set() || effect_allowed(&r, codes),
        };
        if !known {
            return Err(refused(report, "not one of Candela's messages"));
        }
        if !self.open {
            return Err(refused(report, "Candela doesn't drive the lights now"));
        }
        Ok(())
    }
}

/// Whether nothing follows the first `leds` colours.
fn tail(r: &Report, leds: usize) -> bool {
    zero(&r[COLOURS_AT + 3 * leds..])
}

fn per_key_block(r: &Report, rear: bool) -> bool {
    if r[1..4] != [DIRECT, 0, 1] || r[8] != 0 {
        return false;
    }
    let (first, n) = (usize::from(r[6]), usize::from(r[7]));
    let one_of = |leds: usize, from: usize| {
        first >= from
            && (first - from).is_multiple_of(BLOCK)
            && first - from < leds
            && n == (leds - (first - from)).min(BLOCK)
            && tail(r, n)
    };
    match (r[4], r[5]) {
        (1, 1) => one_of(KEY_SLOTS, 0),
        (4, 0) => (first, n) == (0, 0) && tail(r, EXTRA_SLOTS),
        (5, 0) => rear && one_of(REAR, 1),
        _ => false,
    }
}

fn effect_allowed(r: &Report, codes: &[u8]) -> bool {
    let breathes = r[3] == BREATHE;
    r[1..3] == [EFFECT, 0]
        && codes.contains(&r[3])
        && [Speed::Slow, Speed::Medium, Speed::Fast]
            .iter()
            .any(|s| *s as u8 == r[7])
        && r[8] == 0
        && r[9] == u8::from(breathes)
        && (breathes || zero(&r[10..13]))
        && zero(&r[13..])
}
