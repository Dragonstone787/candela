//! The controllers' messages (sections 4 and 6.1) and the allow-list ([`Gate`]).
//! Messages are built with the report id 00 the operating system wants in front.

use crate::laptop_usb::refused;
use candela_core::Rgb;

/// Ports of a controller.
pub(crate) const PORTS: usize = 5;
/// A running fan's lowest duty: the device ignores 1 to 19 (section 7.1).
pub(crate) const FAN_LOWEST: u8 = 20;
/// The lowest duty of a port the user marked as a pump's (section 7.2).
pub(crate) const PUMP_FLOOR: u8 = 60;

/// LEDs in one part of a Trio's frame, and the parts of a port (section 7.1).
const PART: usize = 19;
const PARTS_MIN: usize = 2;
const PARTS_MAX: usize = 4;

/// The controller families, R1 to R4 in the description.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Series {
    First,
    Plus,
    Trio,
    Quad,
}

impl Series {
    /// The length of its output reports without the report id.
    pub(crate) fn report(self) -> usize {
        match self {
            Series::Quad => 192,
            _ => 64,
        }
    }

    /// The most LEDs on a port.
    pub(crate) fn max_leds(self) -> usize {
        match self {
            Series::First => 1,
            Series::Plus => 20,
            Series::Trio | Series::Quad => 54,
        }
    }

    /// The LEDs a port starts with (section 9); the controller doesn't say.
    pub(crate) fn usual_leds(self) -> usize {
        match self {
            Series::First => 1,
            Series::Plus => 12,
            Series::Trio => 30,
            Series::Quad => 54,
        }
    }

    /// The byte before the percentage in a duty message.
    fn duty_kind(self) -> u8 {
        if self == Series::First { 0x03 } else { 0x01 }
    }

    /// A whole report starting with `head`.
    pub(crate) fn message(self, head: &[u8]) -> Vec<u8> {
        let mut m = vec![0u8];
        m.extend_from_slice(head);
        m.resize(self.report() + 1, 0);
        m
    }

    /// The colours of port `port` (from 1) as messages: green, red, blue on all but
    /// the first series, whose message carries `first_mode` (section 6.1).
    pub(crate) fn colours(self, port: u8, leds: &[Rgb], first_mode: u8) -> Vec<Vec<u8>> {
        let grb = |head: &[u8], leds: &[Rgb]| {
            let mut m = head.to_vec();
            for c in leds {
                m.extend([c.g, c.r, c.b]);
            }
            self.message(&m)
        };
        match self {
            Series::First => {
                let c = leds.first().copied().unwrap_or(Rgb::BLACK);
                vec![self.message(&[0x32, 0x52, port, first_mode, c.r, c.g, c.b])]
            }
            Series::Plus => vec![grb(&[0x32, 0x52, port, 0x18], leds)],
            Series::Quad => vec![grb(&[0x32, 0x52, port, 0x24], leds)],
            Series::Trio => {
                let parts = leds.len().div_ceil(PART).clamp(PARTS_MIN, PARTS_MAX);
                (0..parts)
                    .map(|i| {
                        let from = (i * PART).min(leds.len());
                        let to = (from + PART).min(leds.len());
                        let head = [0x32, 0x52, port, 0x24, 0x03, i as u8 + 1, 0x00];
                        grb(&head, &leds[from..to])
                    })
                    .collect()
            }
        }
    }

    /// Port `port` (from 1) to `percent`.
    pub(crate) fn duty(self, port: u8, percent: u8) -> Vec<u8> {
        self.message(&[0x32, 0x51, port, self.duty_kind(), percent])
    }
}

pub(crate) const START: [u8; 2] = [0xFE, 0x33];
pub(crate) const FIRMWARE: [u8; 2] = [0x33, 0x50];
/// The first series' mode byte for one colour. The sources disagree (section 6.1,
/// question 16): `00` after the better supported one, `01` when the user says so.
pub(crate) const FIRST_COLOUR: u8 = 0x00;
pub(crate) const FIRST_COLOUR_OTHER: u8 = 0x01;

/// What may go out to one controller.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Gate {
    pub(crate) series: Series,
    /// Ports the user lets stop.
    pub(crate) may_stop: [bool; PORTS],
    /// Ports the user marked as a pump's.
    pub(crate) pump: [bool; PORTS],
    /// The first series' colour byte is [`FIRST_COLOUR_OTHER`] (the user's setting).
    pub(crate) other_colour: bool,
}

impl Gate {
    pub(crate) fn new(series: Series) -> Self {
        Self {
            series,
            may_stop: [false; PORTS],
            pump: [false; PORTS],
            other_colour: false,
        }
    }

    /// The mode byte of the first series' colour message.
    pub(crate) fn first_mode(&self) -> u8 {
        if self.other_colour { FIRST_COLOUR_OTHER } else { FIRST_COLOUR }
    }

    /// Lets `report` through, or says why not: only the messages of section 6.1
    /// that [`Series`] builds, never the save message `32 53`.
    pub(crate) fn check(&self, report: &[u8]) -> Result<(), String> {
        let no = |why: &str| Err(refused(report, why));
        if report.len() != self.series.report() + 1 || report[0] != 0 {
            return no("not a report of this controller");
        }
        let m = &report[1..];
        // Where the message must have ended.
        let end = match (m[0], m[1]) {
            (0xFE, 0x33) | (0x33, 0x50) => 2,
            (0x33, 0x51) | (0x32, 0x51 | 0x52) if !(1..=PORTS as u8).contains(&m[2]) => {
                return no("no such port");
            }
            (0x33, 0x51) => 3,
            (0x32, 0x51) => {
                let port = usize::from(m[2]) - 1;
                let low = if self.pump[port] {
                    PUMP_FLOOR
                } else {
                    FAN_LOWEST
                };
                let stop = m[4] == 0 && self.may_stop[port] && !self.pump[port];
                if m[3] != self.series.duty_kind() || !(stop || (low..=100).contains(&m[4])) {
                    return no("not a duty this port may get");
                }
                5
            }
            (0x32, 0x52) => match (self.series, m[3]) {
                (Series::First, mode) if mode == self.first_mode() => 7,
                (Series::Plus, 0x18) | (Series::Quad, 0x24) => 4 + 3 * self.series.max_leds(),
                (Series::Trio, 0x24)
                    if m[4] == 0x03 && (1..=PARTS_MAX as u8).contains(&m[5]) && m[6] == 0 =>
                {
                    7 + 3 * PART
                }
                _ => return no("not this controller's colour message"),
            },
            _ => return no("not a message this driver sends"),
        };
        if m[end..].iter().any(|&b| b != 0) {
            return no("bytes after the end of the message");
        }
        Ok(())
    }
}
