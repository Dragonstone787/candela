//! The coolers' messages and answers (sections 4.2, 5.2 and 6.2 of the description).
//!
//! A message is one 64-byte output report without a report id (written as 65 bytes
//! with the absent id 00 in front): the marker 3F, the sequence byte (a counter 1 to
//! 31 in bits 7–3, the channel in bits 2–0), 61 bytes of data, and a CRC-8 over
//! bytes 1 to 62 in byte 63. The cooler answers every message with a status report
//! (marker FF) that echoes the sequence byte; its CRC over bytes 1 to 63 is 00.
//!
//! Only the messages of section 6.2 are built here, each in its shape: the status
//! request, the direct lighting setup, the two identity LED maps, colours, and the
//! cooling settings (with the third fan's on HY3). Nothing here builds a save, the
//! restart message, the cooler's own effect or channel 7; the allow-list
//! ([`super::gate`]) refuses them besides.

use candela_core::Rgb;

/// Bytes in a message and in an answer (section 3).
pub(crate) const MESSAGE: usize = 64;
/// A message as written: the absent report id 00, then the message.
pub(crate) const REPORT: usize = MESSAGE + 1;
/// Bytes 2 to 62: what goes between the sequence byte and the checksum.
pub(crate) const DATA: usize = 61;
/// A message's data, bytes 2 to 62 (index 0 is byte 2).
pub(crate) type Data = [u8; DATA];

/// Byte 0 of every message: the 63 bytes that follow.
pub(crate) const MARKER: u8 = 0x3F;
/// Byte 0 of every answer.
pub(crate) const ANSWER: u8 = 0xFF;
/// The highest counter; after it comes 1 again (never 0).
pub(crate) const COUNTER_MAX: u8 = 31;

/// The channels (the low three bits of byte 1).
pub(crate) mod channel {
    /// The status request (byte 2 = FF) and the cooling settings (byte 2 = 14).
    pub const CONTROL: u8 = 0;
    /// The lighting setup.
    pub const SETUP: u8 = 1;
    /// The first LED map, LEDs 0–39.
    pub const MAP_1: u8 = 2;
    /// The second LED map (LEDs 40–79) or, with byte 2 = 14, the third fan.
    pub const MAP_2: u8 = 3;
    /// Colours of LEDs 0–19; 5 has 20–39 and 6 has 40–59.
    pub const COLOURS: u8 = 4;
}

/// Byte 2 of a status request.
pub(crate) const STATUS_REQUEST: u8 = 0xFF;
/// Byte 2 of the cooling settings.
pub(crate) const COOLING: u8 = 0x14;
/// Byte 3 of the cooling settings, the save switch: 00, always (section 11).
pub(crate) const SAVE_NEVER: u8 = 0x00;
/// Points in a fan curve (byte 29).
pub(crate) const CURVE_POINTS: usize = 7;
/// LEDs in one colour message.
pub(crate) const LEDS_PER_MESSAGE: usize = 20;
/// LEDs in one LED map.
pub(crate) const LEDS_PER_MAP: usize = 40;

/// Status codes (answer byte 4, section 5.2).
pub(crate) mod code {
    pub const FINE: u8 = 0x00;
    /// The liquid temperature is unavailable.
    pub const SENSOR_FAULT: u8 = 0x01;
    pub const PUMP_FAULT: u8 = 0x02;
    /// Another program asked it to save its settings.
    pub const SAVING: u8 = 0x08;
    /// The counter wasn't the one it wanted: take its counter, send once more.
    pub const SEQUENCE: u8 = 0x10;
    /// The checksum was wrong: send once more.
    pub const CHECKSUM: u8 = 0x20;
    /// A third error kind (report it and carry on).
    pub const OTHER: u8 = 0x30;
}

/// CRC-8 with polynomial 07, starting at 00, no reflection, no final XOR (section
/// 5.2).
pub(crate) fn crc8(bytes: &[u8]) -> u8 {
    let mut crc = 0u8;
    for &b in bytes {
        crc ^= b;
        for _ in 0..8 {
            crc = if crc & 0x80 != 0 {
                (crc << 1) ^ 0x07
            } else {
                crc << 1
            };
        }
    }
    crc
}

/// The counter after `counter`: 1 to 31, then 1 again (0, none yet, is followed by
/// 1).
pub(crate) fn next_counter(counter: u8) -> u8 {
    if counter >= COUNTER_MAX {
        1
    } else {
        counter + 1
    }
}

/// The sequence byte of a message.
pub(crate) fn sequence(counter: u8, channel: u8) -> u8 {
    (counter << 3) | (channel & 0x07)
}

/// A message as written: report id 00, the marker, `sequence`, `data` and the
/// checksum over bytes 1 to 62.
pub(crate) fn report(sequence: u8, data: &Data) -> [u8; REPORT] {
    let mut r = [0u8; REPORT];
    r[1] = MARKER;
    r[2] = sequence;
    r[3..3 + DATA].copy_from_slice(data);
    r[REPORT - 1] = crc8(&r[2..REPORT - 1]);
    r
}

/// Data with every byte of the message from `offset` on (message offsets) set from
/// `bytes`.
fn put(d: &mut Data, offset: usize, bytes: &[u8]) {
    d[offset - 2..offset - 2 + bytes.len()].copy_from_slice(bytes);
}

/// The status request, `3F s0 FF 00…` (golden packet H1).
pub(crate) fn status_request() -> Data {
    let mut d = [0u8; DATA];
    put(&mut d, 2, &[STATUS_REQUEST]);
    d
}

/// The lighting setup with direct colours, exactly iCUE's (section 4.2.3, golden
/// packet H3). Byte 2 = 01: the computer draws the lights. The setup for the
/// cooler's own effect (byte 2 = 00) is never built (section 11).
pub(crate) fn direct_setup() -> Data {
    let mut d = [0xFFu8; DATA];
    put(&mut d, 2, &[0x01, 0x01]);
    // 4–16 FF; 17–20 7F; 21 FF.
    put(&mut d, 17, &[0x7F; 4]);
    // Six effect groups, each 00 FF FF FF FF; 52 (brightness) and 53–62 FF.
    for group in 0..6 {
        put(&mut d, 22 + group * 5, &[0x00]);
    }
    d
}

/// An identity LED map: LED `first + n` shows slot `first + n` (section 9; golden
/// packets H4 with `first` 0 and H5 with 40), then FF.
pub(crate) fn identity_map(first: u8) -> Data {
    let mut d = [0xFFu8; DATA];
    for (n, slot) in d.iter_mut().take(LEDS_PER_MAP).enumerate() {
        *slot = first + n as u8;
    }
    d
}

/// The colours of up to 20 LEDs as (blue, green, red), then zeros (byte 62 among
/// them) for LEDs the message doesn't carry (golden packets H6 and H7).
pub(crate) fn colours(leds: &[Rgb]) -> Data {
    let mut d = [0u8; DATA];
    for (i, c) in leds.iter().take(LEDS_PER_MESSAGE).enumerate() {
        d[3 * i..3 * i + 3].copy_from_slice(&[c.b, c.g, c.r]);
    }
    d
}

/// What a fan is to run (section 4.2.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FanMode {
    /// Mode 00: [`EXIT_CURVE`] on the liquid temperature, run by the cooler itself.
    Curve,
    /// Mode 00: this duty (0–255) up to [`HELD_UNTIL`], then rising to 100 % at 60 °C
    /// ([`held_curve`]), run by the cooler itself: a duty fan control sets, which
    /// doesn't leave the fans slow on a hot cooler if Candela dies.
    Held(u8),
    /// Mode 02: a fixed duty, 0–255.
    Fixed(u8),
}

/// The pump's modes (byte 23). There is no pump duty in this family.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PumpMode {
    Quiet,
    Balanced,
    Extreme,
}

impl PumpMode {
    pub(crate) const ALL: [PumpMode; 3] = [PumpMode::Quiet, PumpMode::Balanced, PumpMode::Extreme];

    pub(crate) fn byte(self) -> u8 {
        match self {
            PumpMode::Quiet => 0x00,
            PumpMode::Balanced => 0x01,
            PumpMode::Extreme => 0x02,
        }
    }

    pub(crate) fn label(self) -> &'static str {
        match self {
            PumpMode::Quiet => "Quiet",
            PumpMode::Balanced => "Balanced",
            PumpMode::Extreme => "Extreme",
        }
    }

    pub(crate) fn from_label(label: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.label() == label)
    }
}

/// Fan modes as the message and the status report hold them.
pub(crate) mod fan_mode {
    /// A curve on the liquid temperature, run by the cooler.
    pub const CURVE: u8 = 0x00;
    /// A fixed duty.
    pub const FIXED: u8 = 0x02;
}

/// Candela's curve for a fan the cooler runs on its own (its exit setting, section
/// 7.2), as (liquid °C, duty %): rising, and at 100 % by 60 °C, so the cooler goes
/// to full speed by itself however hot it gets.
pub(crate) const EXIT_CURVE: [(u8, u8); CURVE_POINTS] = [
    (20, 25),
    (30, 40),
    (35, 50),
    (40, 65),
    (45, 75),
    (50, 85),
    (60, 100),
];

/// The liquid temperature (°C) up to which a held duty stays as set.
const HELD_UNTIL: u8 = 50;

/// The curve of [`FanMode::Held`], as (liquid °C, duty 0–255).
fn held_curve(duty: u8) -> [(u8, u8); CURVE_POINTS] {
    let halfway = duty + (0xFF - duty).div_ceil(2);
    [
        (20, duty),
        (30, duty),
        (40, duty),
        (45, duty),
        (HELD_UNTIL, duty),
        (55, halfway),
        (60, 0xFF),
    ]
}

/// A duty in percent as the cooler takes it: percent × 255 / 100, rounded (40 % =
/// 66h, 55 % = 8Ch).
pub(crate) fn duty_byte(percent: f32) -> u8 {
    (percent.clamp(0.0, 100.0) * 255.0 / 100.0).round() as u8
}

/// A duty byte (message or status report) in percent.
pub(crate) fn duty_percent(byte: u8) -> f32 {
    f32::from(byte) * 100.0 / 255.0
}

/// A fan's six bytes (11–16 for fan 1): mode, fixed rpm (unused: 00 00), outside
/// temperature (unused: 00 00), duty. In curve mode the duty byte is 00, the curve
/// taking its place: the only form a public driver uses (questions 22 and 33 of the
/// description; FF before the third check).
fn fan_block(mode: FanMode) -> [u8; 6] {
    match mode {
        FanMode::Curve | FanMode::Held(_) => [fan_mode::CURVE, 0, 0, 0, 0, 0x00],
        FanMode::Fixed(duty) => [fan_mode::FIXED, 0, 0, 0, 0, duty],
    }
}

/// A fan's curve, seven (°C, duty) pairs: [`EXIT_CURVE`] or [`held_curve`] in curve
/// mode, zeros with a fixed duty (as in golden packet H8).
fn curve(mode: FanMode) -> [u8; 2 * CURVE_POINTS] {
    let points = match mode {
        FanMode::Curve => EXIT_CURVE.map(|(temp, percent)| (temp, duty_byte(f32::from(percent)))),
        FanMode::Held(duty) => held_curve(duty),
        FanMode::Fixed(_) => [(0, 0); CURVE_POINTS],
    };
    let mut c = [0u8; 2 * CURVE_POINTS];
    for (i, (temp, duty)) in points.into_iter().enumerate() {
        c[2 * i] = temp;
        c[2 * i + 1] = duty;
    }
    c
}

/// Bytes 2 to 10 of both cooling messages: the command, the save switch at 00, then
/// FF 05 FF FF FF FF FF.
fn cooling_head(d: &mut Data) {
    put(d, 2, &[COOLING, SAVE_NEVER, 0xFF, 0x05]);
    put(d, 6, &[0xFF; 5]);
}

/// The main cooling settings, channel 0 (section 4.2.1, golden packet H8): fans 1
/// and 2 and the pump mode, nothing saved.
pub(crate) fn cooling(fan1: FanMode, fan2: FanMode, pump: PumpMode) -> Data {
    let mut d = [0u8; DATA];
    cooling_head(&mut d);
    put(&mut d, 11, &fan_block(fan1));
    put(&mut d, 17, &fan_block(fan2));
    put(&mut d, 23, &[pump.byte(), 0xFF, 0xFF, 0x00, 0x00, 0xFF]);
    put(&mut d, 29, &[CURVE_POINTS as u8]);
    put(&mut d, 30, &curve(fan1));
    put(&mut d, 44, &curve(fan2));
    // 58–62: 00.
    d
}

/// The third fan's settings, channel 3 on HY3 (golden packet H9): fan 3 in fan 1's
/// place, fan 2's block and the pump block FF (FanControl's form; the sources differ
/// there, section 4.2.1), the curve length 07.
pub(crate) fn third_fan(fan3: FanMode) -> Data {
    let mut d = [0u8; DATA];
    cooling_head(&mut d);
    put(&mut d, 11, &fan_block(fan3));
    put(&mut d, 17, &[0xFF; 12]);
    put(&mut d, 29, &[CURVE_POINTS as u8]);
    put(&mut d, 30, &curve(fan3));
    // 44–62: 00.
    d
}

/// One fan in a status report.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct FanStatus {
    pub mode: u8,
    /// 0–255.
    pub duty: u8,
    pub rpm: u16,
}

/// A status report (section 4.2.2).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Status {
    /// Major, minor, patch.
    pub firmware: (u8, u8, u8),
    pub code: u8,
    /// °C.
    pub liquid: f32,
    /// Fans 1, 2 and 3 (the third on HY3 only).
    pub fans: [FanStatus; 3],
    pub pump_mode: u8,
    pub pump_rpm: u16,
}

/// Whether `answer` is a whole status report with a good checksum (section 5.2).
pub(crate) fn good_answer(answer: &[u8]) -> bool {
    answer.len() >= MESSAGE && answer[0] == ANSWER && crc8(&answer[1..MESSAGE]) == 0
}

fn u16_at(a: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([a[offset], a[offset + 1]])
}

/// The values of a status report (`answer` passed [`good_answer`]).
pub(crate) fn status(answer: &[u8]) -> Status {
    let fan = |mode: usize, duty: usize, rpm: usize| FanStatus {
        mode: answer[mode],
        duty: answer[duty],
        rpm: u16_at(answer, rpm),
    };
    Status {
        firmware: (answer[2] >> 4, answer[2] & 0x0F, answer[3]),
        code: answer[4],
        liquid: f32::from(i16::from_le_bytes([answer[7], answer[8]])) / 256.0,
        fans: [fan(10, 14, 15), fan(17, 21, 22), fan(38, 42, 43)],
        pump_mode: answer[24],
        pump_rpm: u16_at(answer, 29),
    }
}
