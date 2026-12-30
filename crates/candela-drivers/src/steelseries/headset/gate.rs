//! The headsets' part of the allow-list: the requests section 6 of
//! `docs/protocols/steelseries-headsets.md` marks "yes" or "vendor", each with
//! its values in the range section 6 gives, and the reads of sections 4.2 and 10
//! that Candela uses, family by family. [`crate::steelseries::protocol::allowed`]
//! asks it right before every write, after the battery reads of the product's
//! line; everything else is refused (section 11): saves, resets, pairing, radio
//! and Bluetooth settings, firmware messages, the named equaliser slots, the
//! software ChatMix switch, and every setting section 6 leaves out or marks
//! unknown. To a device a rule opened only the reads go out, no setting.

use super::super::models::Audio;
use super::super::protocol::{Kind, Report};
use std::ops::RangeInclusive;

/// The first fitting request's name; `None`: not one this family may be sent.
/// Without `settings` (a device a rule opened), only its reads.
pub(in crate::steelseries) fn allowed(r: &Report, audio: Audio, settings: bool) -> Option<&'static str> {
    // Every request is an output report (section 3; the Nova 3's too, section 6).
    if r.kind != Kind::Output {
        return None;
    }
    let g = Gate::new(&r.bytes, settings);
    let g = match audio {
        Audio::S1 => arctis_1(g, 0x53),
        Audio::S2 => arctis_1(g, 0x51)
            .read("ChatMix read", &[0x06, 0x24])
            .read("microphone read", &[0x06, 0x30]),
        Audio::S3 { sidetone, .. } => g
            .when(sidetone, |g| g.value("sidetone", &[0x00, 0x39], 0..=3))
            .value("microphone level", &[0x00, 0x37], 1..=7)
            .value("auto-off", &[0x00, 0xA3], 0..=90)
            .value("mute light", &[0x00, 0xAE], 0..=3)
            // Ten bands, then one 00: the padding's first byte.
            .bands("equaliser", &[0x00, 0x33], 10, 0..=48),
        Audio::S4 => g
            .value("sidetone", &[0x00, 0x06, 0x00], 0xC0..=0xFD)
            .value("microphone gain", &[0x00, 0x05, 0x00], 0..=0xFF)
            .minutes("auto-off", &[0x00, 0x04, 0x00])
            .value("equaliser preset", &[0x00, 0x0B, 0x00], 0..=4),
        Audio::S5 => g
            .value("sidetone", &[0x00, 0x39, 0xAA], 0..=9)
            .value("auto-off", &[0x00, 0x3C, 0xAA], 0..=12)
            .value("mute light", &[0x00, 0x3E, 0xAA], 0..=10)
            .value("volume limiter", &[0x00, 0x27, 0xAA], 0..=1),
        Audio::S8 => g
            .value("sidetone", &[0x06, 0x39], 0..=3)
            .value("microphone level", &[0x06, 0x37], 1..=10)
            .value("mute light", &[0x06, 0xAE], 0..=3)
            // ±6 dB as 20 + 2 × dB.
            .bands("equaliser", &[0x06, 0x33], 6, 8..=32),
        Audio::S9 => g
            .value("sidetone", &[0x00, 0x39], 0..=10)
            .value("microphone level", &[0x00, 0x37], 0..=15)
            .value("volume limiter", &[0x00, 0x27], 0..=1)
            .read("audio settings read", &[0x00, 0x20])
            .read("microphone read", &[0x00, 0x52]),
        Audio::S10 => g
            .value("sidetone", &[0x00, 0x39], 0..=3)
            .value("microphone level", &[0x00, 0x37], 0..=7)
            .value("volume limiter", &[0x00, 0x3A], 0..=1)
            .value("auto-off", &[0x00, 0xA3], 0..=255)
            .value_then("mute light", &[0x00, 0xAE], 0..=3, &[0x01, 0x14])
            .bands("equaliser", &[0x00, 0x33], 10, 0..=48),
        Audio::S11 => g
            .value("sidetone", &[0x00, 0x39], 0..=10)
            .value("microphone level", &[0x00, 0x37], 0..=15)
            .value("volume limiter", &[0x00, 0x27], 0..=1)
            .value("auto-off", &[0x00, 0xA3], 0..=255)
            .one_of("mute light", &[0x00, 0xAE], &[0x00, 0x01, 0x04, 0x0A])
            .read("audio settings read", &[0x00, 0x20])
            .read("user settings read", &[0x00, 0xA0]),
        Audio::S12 { p } | Audio::S13 { p } => g
            .when(!p, |g| g.value("sidetone", &[0x00, 0x39], 0..=3))
            .value("microphone level", &[0x00, 0x37], 0..=7)
            .value("volume limiter", &[0x00, 0x3A], 0..=1)
            .value("auto-off", &[0x00, 0xA3], 0..=255)
            .value("mute light", &[0x00, 0xAE], 0..=3)
            .when(matches!(audio, Audio::S13 { .. }), |g| {
                g.read("audio settings read", &[0x00, 0x20])
                    .read("user settings read", &[0x00, 0xA0])
            }),
        Audio::S14 => g
            .value("sidetone", &[0x06, 0x39], 0..=3)
            .value("microphone level", &[0x06, 0x37], 1..=10)
            .value("mute light", &[0x06, 0xBF], 1..=10)
            .value("auto-off", &[0x06, 0xC1], 0..=6)
            .value("equaliser preset", &[0x06, 0x2E], 0..=18)
            .bands("custom equaliser", &[0x06, 0x33], 10, 0..=40)
            .value("noise mode", &[0x06, 0xBD], 0..=2)
            .value("transparency", &[0x06, 0xB9], 1..=10)
            .read("audio settings read", &[0x06, 0x20]),
        Audio::S15 => g
            .value("sidetone", &[0x06, 0x39], 0..=3)
            .value("microphone level", &[0x06, 0x37], 1..=10)
            .value("equaliser preset", &[0x06, 0x2E], 0..=18)
            .bands("custom equaliser", &[0x06, 0x33], 10, 0..=40)
            .read("audio settings read", &[0x06, 0x20]),
        Audio::S16 { elite } => g
            .sidetone("sidetone", &[0x01, 0x38])
            .when(elite, |g| g.sidetone("on-ear sidetone", &[0x01, 0x39]))
            .value("microphone level", &[0x01, 0x37], 1..=10)
            .value("mute light", &[0x01, 0xBF], 1..=10)
            .value("auto-off", &[0x01, 0xC1], 0..=6)
            .value("noise mode", &[0x01, 0xBD], 0..=2)
            .value("ANC strength", &[0x01, 0xB8], 1..=3)
            .value("transparency", &[0x01, 0xB9], 1..=10)
            .value("volume limiter", &[0x01, 0x27], 0..=1),
        Audio::S17 => g
            .one_of("sidetone", &[0x00, 0x39], &[0x00, 0x03, 0x06, 0x0A])
            .value("noise mode", &[0x00, 0xBD], 0..=2)
            .value("ANC strength", &[0x00, 0xB8], 1..=3)
            .one_of("transparency", &[0x00, 0xB9], &[0x03, 0x06, 0x0A])
            .value("microphone level", &[0x00, 0x37], 1..=10)
            .value("volume limiter", &[0x00, 0x27], 0..=1)
            .value("auto-off", &[0x00, 0xC1], 0..=255),
    };
    g.hit
}

/// The Arctis 1 and Arctis 7 settings (S1, S2): the same sidetone and
/// microphone level, the auto-off under its own command.
fn arctis_1(g: Gate<'_>, auto_off: u8) -> Gate<'_> {
    g.bare("sidetone off", &[0x06, 0x35, 0x00])
        // On with a level: HC's 00–12 hex, inside the vendor model's 0–100.
        // Candela sends off for level 0.
        .value("sidetone", &[0x06, 0x35, 0x01, 0x00], 0x01..=0x12)
        .value("auto-off", &[0x06, auto_off], 0..=90)
        .value("microphone level", &[0x06, 0x33, 0x00], 0..=100)
}

/// A report read with zeros past its end: section 3 pads every request with
/// zeros, so a request and its padded form are the same message.
struct Gate<'a> {
    bytes: &'a [u8],
    hit: Option<&'static str>,
    /// Settings may be written: not to a device a rule opened.
    writes: bool,
}

impl<'a> Gate<'a> {
    fn new(bytes: &'a [u8], writes: bool) -> Self {
        Self { bytes, hit: None, writes }
    }

    fn at(&self, i: usize) -> u8 {
        self.bytes.get(i).copied().unwrap_or(0)
    }

    fn starts(&self, head: &[u8]) -> bool {
        head.iter().enumerate().all(|(i, &b)| self.at(i) == b)
    }

    fn zeros_from(&self, n: usize) -> bool {
        self.bytes.iter().skip(n).all(|&b| b == 0)
    }

    /// Names the report `name` when nothing fitted before and `fits` holds: a
    /// setting, only where settings may be written.
    fn check(self, name: &'static str, fits: impl FnOnce(&Self) -> bool) -> Self {
        if self.writes { self.found(name, fits) } else { self }
    }

    /// [`Gate::check`] for a read, which goes out to every device.
    fn found(mut self, name: &'static str, fits: impl FnOnce(&Self) -> bool) -> Self {
        if self.hit.is_none() && fits(&self) {
            self.hit = Some(name);
        }
        self
    }

    /// Only for the products where `on` holds.
    fn when(self, on: bool, then: impl FnOnce(Self) -> Self) -> Self {
        if on { then(self) } else { self }
    }

    /// `head` and nothing after it: a request whose value is in `head`.
    fn bare(self, name: &'static str, head: &[u8]) -> Self {
        self.check(name, |g| g.starts(head) && g.zeros_from(head.len()))
    }

    /// `head` and nothing after it: a read.
    fn read(self, name: &'static str, head: &[u8]) -> Self {
        self.found(name, |g| g.starts(head) && g.zeros_from(head.len()))
    }

    /// `head`, one value in `range`, nothing after it.
    fn value(self, name: &'static str, head: &[u8], range: RangeInclusive<u8>) -> Self {
        self.value_then(name, head, range, &[])
    }

    /// `head`, one value in `range`, the fixed bytes `tail`, nothing after them.
    fn value_then(
        self,
        name: &'static str,
        head: &[u8],
        range: RangeInclusive<u8>,
        tail: &[u8],
    ) -> Self {
        let n = head.len();
        self.check(name, |g| {
            g.starts(head)
                && range.contains(&g.at(n))
                && tail.iter().enumerate().all(|(i, &b)| g.at(n + 1 + i) == b)
                && g.zeros_from(n + 1 + tail.len())
        })
    }

    /// `head`, one of `values`, nothing after it.
    fn one_of(self, name: &'static str, head: &[u8], values: &[u8]) -> Self {
        let n = head.len();
        self.check(name, |g| {
            g.starts(head) && values.contains(&g.at(n)) && g.zeros_from(n + 1)
        })
    }

    /// `head`, `count` band bytes each in `range`, nothing after them.
    fn bands(
        self,
        name: &'static str,
        head: &[u8],
        count: usize,
        range: RangeInclusive<u8>,
    ) -> Self {
        let n = head.len();
        self.check(name, |g| {
            g.starts(head)
                && (n..n + count).all(|i| range.contains(&g.at(i)))
                && g.zeros_from(n + count)
        })
    }

    /// The Arctis 9's auto-off: seconds, high byte first, in whole minutes up to
    /// 255 (HC's limit), 0 for never.
    fn minutes(self, name: &'static str, head: &[u8]) -> Self {
        let n = head.len();
        self.check(name, |g| {
            let seconds = u16::from_be_bytes([g.at(n), g.at(n + 1)]);
            g.starts(head) && seconds % 60 == 0 && seconds / 60 <= 255 && g.zeros_from(n + 2)
        })
    }

    /// A GameHub sidetone (S16): on 00 or 01, then a level 1–10, also when off
    /// (the firmware misbehaves on level 0).
    fn sidetone(self, name: &'static str, head: &[u8]) -> Self {
        let n = head.len();
        self.check(name, |g| {
            g.starts(head) && g.at(n) <= 1 && (1..=10).contains(&g.at(n + 1)) && g.zeros_from(n + 2)
        })
    }
}
