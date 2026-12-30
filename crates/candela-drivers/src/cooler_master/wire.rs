//! The messages of each family (sections 4 and 6), 64 bytes without the leading 00,
//! the allow-list ([`Family::allows`]) and the connection that checks it ([`Wire`]).

use super::keys::{self, Board};
use crate::hid_util::HidIo;
use crate::laptop_usb::refused;
use crate::read_only::{answer, drain};
use candela_core::{DeviceError, DeviceResult, Rgb};
use std::time::Duration;

pub(crate) type Message = [u8; 64];

/// The most LEDs on a port of the first controllers, and in a frame of the second
/// generation's.
pub(crate) const FIRST_MAX: usize = 48;
pub(crate) const GEN2_MAX: usize = 60;
/// Every port and address of a second-generation controller: only for black frames.
pub(crate) const ALL: u8 = 0xFF;

/// `head`, filled with zeros.
pub(crate) fn message(head: &[u8]) -> Message {
    let mut m = [0u8; 64];
    m[..head.len()].copy_from_slice(head);
    m
}

pub(crate) const ARGB_START: &[u8] = &[0x80, 0x01, 0x01, 0x02];
pub(crate) const SMALL_START: &[u8] = &[0x80, 0x10, 0x01, 0x00, 0x02];
pub(crate) const GEN2_FIRMWARE: u8 = 0xB4;
pub(crate) const GEN2_GENERATION: u8 = 0x0B;
pub(crate) const GEN2_FIRST_PARTS: u8 = 0x06;
pub(crate) const GEN2_SECOND_PARTS: u8 = 0x07;
pub(crate) const GEN2_LIVE_ON: &[u8] = &[0x80, 0x01, 0x02, 0x01];
pub(crate) const GEN2_LIVE_OFF: &[u8] = &[0x80, 0x01, 0x02, 0x00];
pub(crate) const MOUSE_START: &[u8] = &[0x44, 0x81, 0x02];
pub(crate) const MOUSE_LIVE_ON: &[u8] = &[0x5A, 0x81, 0x02];
pub(crate) const MOUSE_LIVE_OFF: &[u8] = &[0x5A, 0x81, 0x01];
pub(crate) const KEYS_TAKE: &[u8] = &[0x41, 0x02];
pub(crate) const KEYS_GIVE: &[u8] = &[0x41, 0x00];
pub(crate) const KEYS_FIRMWARE: &[u8] = &[0x01, 0x02];
/// Packets of a keyboard frame, and LEDs in each.
pub(crate) const KEYS_PACKETS: usize = 8;
pub(crate) const KEYS_EACH: usize = 16;
/// A keyboard's answer "unknown command" (`docs/research/wave1-open-questions.md`,
/// section 4): a refusal, never data.
pub(crate) const REFUSED: [u8; 2] = [0xFF, 0xAA];
pub(crate) const MAT_STATUS: &[u8] = &[0x07];
/// The mats' speeds of section 16.3, slowest first.
pub(crate) const MAT_SPEEDS: [u8; 9] = [0xFF, 0xE0, 0xC0, 0xA0, 0x80, 0x60, 0x40, 0x20, 0x00];
/// The mats' modes "off" and "static" (16.3): the only two Candela sets.
pub(crate) const MAT_OFF: u8 = 0x00;
pub(crate) const MAT_STILL: u8 = 0x01;

fn bytes(leds: &[Rgb]) -> Vec<u8> {
    leds.iter().flat_map(|c| [c.r, c.g, c.b]).collect()
}

/// A frame whose first packet starts with `head` after its number; the last one's
/// number has the top bit set (sections 4.1 and 4.2).
fn numbered(head: &[u8], leds: &[Rgb]) -> Vec<Message> {
    let colours = bytes(leds);
    let (first, rest) = colours.split_at(colours.len().min(63 - head.len()));
    let mut out = vec![message(&[&[0], head, first].concat())];
    for part in rest.chunks(63) {
        let n = out.len() as u8;
        out.push(message(&[&[n], part].concat()));
    }
    if let Some(last) = out.last_mut() {
        last[0] |= 0x80;
    }
    out
}

pub(crate) fn argb_frame(port: u8, leds: &[Rgb]) -> Vec<Message> {
    numbered(&[0x07, port, leds.len() as u8], leds)
}

pub(crate) fn small_frame(leds: &[Rgb]) -> Vec<Message> {
    numbered(&[0x10, 0x02, 0xFF, leds.len() as u8], leds)
}

pub(crate) fn gen2_read(command: u8, port: Option<u8>) -> Message {
    message(&[0x80, command, 0x01, port.unwrap_or(0)])
}

/// A port's or part's frame: always 60 LEDs, the missing ones black.
pub(crate) fn gen2_frame(port: u8, address: u8, leds: &[Rgb]) -> [Message; 3] {
    let mut c = bytes(leds);
    c.resize(3 * GEN2_MAX, 0);
    [
        message(&[&[0x00, 0x09, port, address, 0x3C], &c[..59]].concat()),
        message(&[&[0x01, 0x09], &c[59..121]].concat()),
        message(&[&[0x82, 0x09], &c[121..]].concat()),
    ]
}

pub(crate) fn mouse_colour(c: Rgb) -> Message {
    message(&[0x5A, 0x81, 0x03, c.r, c.g, c.b])
}

/// A keyboard's frame from the colours by LED number.
pub(crate) fn keys_frame(leds: &[Rgb; KEYS_PACKETS * KEYS_EACH]) -> [Message; KEYS_PACKETS] {
    std::array::from_fn(|i| {
        let part = &leds[KEYS_EACH * i..KEYS_EACH * (i + 1)];
        message(&[&[0xC0, 0x02, 2 * i as u8, 0x00], bytes(part).as_slice()].concat())
    })
}

/// One colour for the whole of a later keyboard (16.4).
pub(crate) fn keys_whole(c: Rgb) -> Message {
    message(&[0xC0, 0x00, 0x00, 0x00, c.r, c.g, c.b])
}

/// One LED of a later keyboard, by its number (16.4).
pub(crate) fn keys_one(led: u8, c: Rgb) -> Message {
    message(&[0xC0, 0x01, 0x01, 0x00, led, c.r, c.g, c.b])
}

/// A mat's set message (16.3): a still colour, or off for black. `speed` means
/// nothing to either; it is one of [`MAT_SPEEDS`].
pub(crate) fn mat_set(c: Rgb, speed: u8) -> Message {
    if c == Rgb::BLACK {
        message(&[MAT_OFF, 0x04, 0, 0, 0, speed])
    } else {
        message(&[MAT_STILL, 0x04, c.r, c.g, c.b, speed])
    }
}

/// The devices that understand the same messages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Family {
    /// The ARGB LED Controller.
    Argb,
    /// The Small ARGB controller.
    Small,
    /// ARGB Gen 2 A1, A1 V2 and A1 Mini.
    Gen2,
    /// The MM712.
    Mouse,
    /// MasterKeys Pro S, Pro L and Pro L White.
    Keys,
    /// MK750, SK630 or SK650: the messages of the Pro S, and one colour for all or
    /// for one LED (16.4).
    LaterKeys(Board),
    /// The MP750 mats: they store every change (16.3).
    Mat,
}

impl Family {
    /// The allow-list: exactly the messages above. Nothing that saves, chooses a
    /// profile or an effect, or sets a LED count; to a mat only its status and a
    /// still colour or off.
    pub(crate) fn allows(self, m: &Message) -> bool {
        let is = |head: &[u8]| *m == message(head);
        let dark = |from: usize| m[from.min(64)..].iter().all(|&b| b == 0);
        // The first packet of a numbered frame whose colours start at `at`.
        let first = |at: usize| {
            let leds = usize::from(m[at - 1]);
            let single = 3 * leds <= 64 - at;
            (1..=FIRST_MAX).contains(&leds)
                && single == (m[0] == 0x80)
                && (!single || dark(at + 3 * leds))
        };
        // Its next ones: the colours alone.
        let next = matches!(m[0], 0x01 | 0x02 | 0x81 | 0x82);
        match self {
            Family::Argb => {
                is(ARGB_START) || next || matches!(m, [0 | 0x80, 0x07, 0..=3, ..]) && first(4)
            }
            Family::Small => {
                is(SMALL_START) || next || matches!(m, [0 | 0x80, 0x10, 0x02, 0xFF, ..]) && first(5)
            }
            Family::Gen2 => match m {
                [0x80, GEN2_FIRMWARE, 0x01, ..] => dark(3),
                [
                    0x80,
                    GEN2_GENERATION | GEN2_FIRST_PARTS | GEN2_SECOND_PARTS,
                    0x01,
                    1 | 2 | 4,
                    ..,
                ] => dark(4),
                [0x00, 0x09, 1 | 2 | 4, address, 0x3C, ..] => *address != ALL,
                [0x00, 0x09, ALL, ALL, 0x3C, ..] => dark(5),
                [0x01, 0x09, ..] => true,
                [0x82, 0x09, ..] => dark(61),
                _ => is(GEN2_LIVE_ON) || is(GEN2_LIVE_OFF),
            },
            Family::Mouse => {
                is(MOUSE_START)
                    || is(MOUSE_LIVE_ON)
                    || is(MOUSE_LIVE_OFF)
                    || m.starts_with(&[0x5A, 0x81, 0x03]) && dark(6)
            }
            Family::Keys => Family::pro_s(m),
            // Never a frame packet beyond the eighth (question 12); one LED only
            // from 128, and only one the board has (16.5).
            Family::LaterKeys(board) => {
                let has = |n: u8| n >= 128 && keys::numbers(board).any(|l| l == n);
                Family::pro_s(m)
                    || matches!(m, [0xC0, 0x00, 0x00, 0x00, ..]) && dark(7)
                    || matches!(m, [0xC0, 0x01, 0x01, 0x00, n, ..] if has(*n)) && dark(8)
            }
            // The status, and the set message with mode off (and no colour) or static;
            // never another mode, which would be stored as well.
            Family::Mat => {
                is(MAT_STATUS)
                    || match m {
                        [MAT_OFF, 0x04, 0, 0, 0, speed, ..]
                        | [MAT_STILL, 0x04, _, _, _, speed, ..] => {
                            MAT_SPEEDS.contains(speed) && dark(6)
                        }
                        _ => false,
                    }
            }
        }
    }

    /// The Pro S's messages: take over, give back, firmware, the eight packets of a
    /// frame.
    fn pro_s(m: &Message) -> bool {
        let is = |head: &[u8]| *m == message(head);
        is(KEYS_TAKE)
            || is(KEYS_GIVE)
            || is(KEYS_FIRMWARE)
            || matches!(m, [0xC0, 0x02, n, 0x00, ..] if n % 2 == 0 && *n <= 14)
                && m[52..].iter().all(|&b| b == 0)
    }

    /// How long an answer may take (section 3).
    fn wait(self) -> Duration {
        Duration::from_millis(if self == Family::Gen2 { 150 } else { 250 })
    }
}

/// An open device.
pub(crate) struct Wire<I> {
    pub(crate) io: I,
    pub(crate) family: Family,
}

impl<I: HidIo> Wire<I> {
    /// Sends `m` when the allow-list has it: the only write.
    pub(crate) fn send(&mut self, m: &Message) -> DeviceResult<()> {
        if !self.family.allows(m) {
            let why = refused(m, "not a message this driver sends to this device");
            tracing::error!("cooler_master: {why}");
            return Err(DeviceError::Protocol(why));
        }
        let mut report = [0u8; 65];
        report[1..].copy_from_slice(m);
        self.io.write(&report).map(|_| ())
    }

    /// Sends `m` once and waits for the answer that `take` reads.
    pub(crate) fn once<T>(
        &mut self,
        m: &Message,
        take: impl FnMut(&[u8]) -> Option<T>,
    ) -> DeviceResult<T> {
        drain(&mut self.io)?;
        self.send(m)?;
        answer(&mut self.io, self.family.wait(), take)
    }

    /// The same, a second time when none comes; still none ends the session
    /// (section 5).
    pub(crate) fn ask<T>(
        &mut self,
        m: &Message,
        mut take: impl FnMut(&[u8]) -> Option<T>,
    ) -> DeviceResult<T> {
        for _ in 0..2 {
            match self.once(m, &mut take) {
                Err(DeviceError::Timeout) => {}
                done => return done,
            }
        }
        Err(DeviceError::Disconnected)
    }

    /// A keyboard's question, sent once: what `take` reads, or `None` for the
    /// refusal, which is never read as an answer.
    pub(crate) fn once_or_refused<T>(
        &mut self,
        m: &Message,
        mut take: impl FnMut(&[u8]) -> Option<T>,
    ) -> DeviceResult<Option<T>> {
        self.once(m, |r| keys_answer(r, &mut take))
    }

    /// The same, a second time when nothing comes, as [`Wire::ask`].
    pub(crate) fn ask_or_refused<T>(
        &mut self,
        m: &Message,
        mut take: impl FnMut(&[u8]) -> Option<T>,
    ) -> DeviceResult<Option<T>> {
        self.ask(m, |r| keys_answer(r, &mut take))
    }
}

fn keys_answer<T>(r: &[u8], take: &mut impl FnMut(&[u8]) -> Option<T>) -> Option<Option<T>> {
    if r.starts_with(&REFUSED) {
        Some(None)
    } else {
        take(r).map(Some)
    }
}
