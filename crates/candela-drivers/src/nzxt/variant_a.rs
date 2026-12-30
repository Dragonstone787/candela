//! Variant A, the Kraken X42–X72 and M22 (section 4.1): numbered reports. Every
//! request is output report 02, the id and 64 bytes; the status comes in as input
//! report 04, which the cooler sends by itself about twice a second and never in
//! answer to a request.

use candela_core::Rgb;

/// The output report every request goes out in.
pub(crate) const REQUEST: u8 = 0x02;
/// The input report the status comes in.
pub(crate) const STATUS: u8 = 0x04;
/// A request with its report id.
pub(crate) const LEN: usize = 65;
/// Command byte of a lighting frame.
pub(crate) const FRAME: u8 = 0x4C;
/// Command byte of one point of a duty table.
pub(crate) const POINT: u8 = 0x4D;
/// Byte 4 of a frame: LC's middle speed, step 0, no marquee size. Meaningless for
/// a static frame, and the only value the gate lets through.
pub(crate) const FRAME_STEP: u8 = 0x02;
/// Byte 2 of a table point: the fan's first point, then the pump's.
pub(crate) const FAN_POINTS: u8 = 0x80;
pub(crate) const PUMP_POINTS: u8 = 0xC0;
/// Points in a table, and the LEDs of the ring.
pub(crate) const POINTS: usize = 36;
pub(crate) const RING: usize = 8;

/// The liquid temperatures of a table's points, the same on both channels:
/// 20 … 49 °C, then 50, 52, 54, 56 and 58 °C, then 60 °C, which is always 100 %.
pub(crate) const TEMPS: [u8; POINTS] = temps();

const fn temps() -> [u8; POINTS] {
    let mut t = [0u8; POINTS];
    let mut i = 0;
    while i < 30 {
        t[i] = 20 + i as u8;
        i += 1;
    }
    while i < 35 {
        t[i] = 50 + 2 * (i as u8 - 30);
        i += 1;
    }
    t[35] = 60;
    t
}

/// A table's channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Channel {
    Fan,
    Pump,
}

impl Channel {
    pub(crate) fn first_point(self) -> u8 {
        match self {
            Channel::Fan => FAN_POINTS,
            Channel::Pump => PUMP_POINTS,
        }
    }
}

/// A static frame: the logo in green-red-blue order, the ring's 8 LEDs in
/// red-green-blue order, both at once (target 00, mode 00, golden packet 25).
pub(crate) fn frame(logo: Rgb, ring: &[Rgb; RING]) -> [u8; LEN] {
    let mut r = [0u8; LEN];
    r[0] = REQUEST;
    r[1] = FRAME;
    // Byte 2: logo and ring together, no animation flags; byte 3: static.
    r[4] = FRAME_STEP;
    r[5..8].copy_from_slice(&[logo.g, logo.r, logo.b]);
    for (i, c) in ring.iter().enumerate() {
        r[8 + 3 * i..11 + 3 * i].copy_from_slice(&[c.r, c.g, c.b]);
    }
    r
}

/// Point `i` of `channel`'s table: [`TEMPS`]`[i]` at `duty` %.
pub(crate) fn point(channel: Channel, i: usize, duty: u8) -> [u8; LEN] {
    let mut r = [0u8; LEN];
    r[0] = REQUEST;
    r[1] = POINT;
    r[2] = channel.first_point() + i as u8;
    r[3] = TEMPS[i];
    r[4] = duty;
    r
}

/// A whole table: its 36 points in order.
pub(crate) fn table(channel: Channel, duties: &[u8; POINTS]) -> Vec<[u8; LEN]> {
    duties
        .iter()
        .enumerate()
        .map(|(i, &d)| point(channel, i, d))
        .collect()
}

/// A status report (input report 04).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Status {
    /// Liquid temperature in °C, with its tenth.
    pub liquid: f32,
    pub fan_rpm: u16,
    pub pump_rpm: u16,
    /// The four numbers of section 10.
    pub firmware: [u8; 4],
}

/// Reads input report 04 (with its id, 17 bytes): `None` for anything else.
pub(crate) fn parse_status(report: &[u8]) -> Option<Status> {
    if report.len() < 15 || report[0] != STATUS {
        return None;
    }
    // Tenths above 9 aren't tenths: the whole degrees alone then.
    let tenths = if report[2] <= 9 { report[2] } else { 0 };
    Some(Status {
        liquid: f32::from(report[1]) + f32::from(tenths) / 10.0,
        fan_rpm: u16::from_be_bytes([report[3], report[4]]),
        pump_rpm: u16::from_be_bytes([report[5], report[6]]),
        firmware: [report[11], report[12], report[13], report[14]],
    })
}

/// The firmware as LC shows it (section 10): "a.d" from major version 5 on,
/// "a.c.d" below.
pub(crate) fn firmware_text([a, _, c, d]: [u8; 4]) -> String {
    if a >= 5 {
        format!("{a}.{d}")
    } else {
        format!("{a}.{c}.{d}")
    }
}

/// Duty tables from major version 4 on (section 2.2; question 5 asks about 3).
pub(crate) fn takes_tables(firmware: [u8; 4]) -> bool {
    firmware[0] >= 4
}
