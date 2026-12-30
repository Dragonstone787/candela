//! Variant C, the Smart Device V1 and the Grid+ V3 (section 4.3): numbered
//! reports. Report 01 carries the two start commands, report 02 a fan duty or the
//! first half of a lighting frame, report 03 the second half; the status comes in
//! as input report 04, one fan channel per report, sent by the device by itself.

use candela_core::Rgb;

/// The start reports (golden packet 21): find out what is connected, then start
/// sending status reports. Two bytes each.
pub(crate) const START: [[u8; 2]; 2] = [[0x01, 0x5C], [0x01, 0x5D]];
/// The reports of a duty and of a frame's halves, with their ids.
pub(crate) const LEN: usize = 65;
pub(crate) const FIRST: u8 = 0x02;
pub(crate) const SECOND: u8 = 0x03;
/// Command bytes in report 02.
pub(crate) const DUTY: u8 = 0x4D;
pub(crate) const FRAME: u8 = 0x4B;
/// Byte 4 of a frame's first half: as in variant A (LC sends 02).
pub(crate) const FRAME_STEP: u8 = 0x02;
/// LEDs a frame carries: 19 in the first half, 21 in the second.
pub(crate) const MAX_LEDS: usize = 40;
pub(crate) const FIRST_LEDS: usize = 19;
/// The input report of the status.
pub(crate) const STATUS: u8 = 0x04;

/// Fan channel `channel` (from 0) at `duty` % (golden packet 22).
pub(crate) fn duty(channel: u8, duty: u8) -> [u8; LEN] {
    let mut r = [0u8; LEN];
    r[0] = FIRST;
    r[1] = DUTY;
    r[2] = channel;
    r[4] = duty;
    r
}

/// A static frame of up to 40 LEDs in green-red-blue order, in its two halves
/// (golden packet 23). LEDs the frame doesn't reach stay dark. The split after 19
/// LEDs fits the reports' sizes; one source splits after 20 and repeats the start
/// of the frame in its second half (†), which isn't followed.
pub(crate) fn frame(colors: &[Rgb]) -> [[u8; LEN]; 2] {
    let mut first = [0u8; LEN];
    first[0] = FIRST;
    first[1] = FRAME;
    // Bytes 2 and 3: static, no flags.
    first[4] = FRAME_STEP;
    let mut second = [0u8; LEN];
    second[0] = SECOND;
    for (i, c) in colors.iter().take(MAX_LEDS).enumerate() {
        let (report, at) = if i < FIRST_LEDS {
            (&mut first, 5 + 3 * i)
        } else {
            (&mut second, 1 + 3 * (i - FIRST_LEDS))
        };
        report[at..at + 3].copy_from_slice(&[c.g, c.r, c.b]);
    }
    [first, second]
}

/// How a fan channel is driven, as the device detected it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FanMode {
    None,
    Dc,
    Pwm,
}

/// What hangs on the lighting channel (status byte 16, bits 3 and up).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Strand {
    /// HUE+ strips, 10 LEDs each, up to 4.
    HuePlus,
    /// Aer RGB fans, 8 LEDs each, up to 5.
    AerRgb,
    /// A value the description doesn't name.
    Unknown(u8),
}

impl Strand {
    /// LEDs of one accessory, and how many of them a chain can take.
    pub(crate) fn size(self) -> Option<(usize, usize)> {
        match self {
            Strand::HuePlus => Some((10, 4)),
            Strand::AerRgb => Some((8, 5)),
            Strand::Unknown(_) => None,
        }
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Strand::HuePlus => "HUE+ strips",
            Strand::AerRgb => "Aer RGB fans",
            Strand::Unknown(_) => "LED channel",
        }
    }
}

/// One status report (input report 04, 21 bytes with the id, golden packet 24).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Status {
    /// The fan channel the report is about, from 0.
    pub channel: u8,
    pub mode: FanMode,
    pub rpm: u16,
    pub volts: f32,
    pub amps: f32,
    pub firmware: [u8; 4],
    pub strand: Strand,
    /// Accessories on the lighting channel.
    pub count: u8,
}

/// Reads input report 04: `None` for anything else.
pub(crate) fn parse_status(report: &[u8]) -> Option<Status> {
    if report.len() < 18 || report[0] != STATUS {
        return None;
    }
    let mode = match report[15] & 0x03 {
        1 => FanMode::Dc,
        2 => FanMode::Pwm,
        _ => FanMode::None,
    };
    let strand = match report[16] >> 3 {
        0 => Strand::HuePlus,
        1 => Strand::AerRgb,
        other => Strand::Unknown(other),
    };
    Some(Status {
        channel: report[15] >> 4,
        mode,
        rpm: u16::from_be_bytes([report[3], report[4]]),
        volts: f32::from(report[7]) + f32::from(report[8]) / 100.0,
        amps: f32::from(report[9]) + f32::from(report[10]) / 100.0,
        firmware: [report[11], report[12], report[13], report[14]],
        strand,
        count: report[17],
    })
}

/// The firmware as LC shows it: the first and the last number (section 10).
pub(crate) fn firmware_text(fw: [u8; 4]) -> String {
    format!("{}.{}", fw[0], fw[3])
}
