//! The allow-list every message passes right before the only write
//! ([`super::Link::exchange`]): each message of section 6.2 exactly in its shape,
//! and nothing else.
//!
//! Let through: the status request; the lighting setup with direct colours, exactly
//! iCUE's; the two identity LED maps (the second only on coolers that take it);
//! colours, once the direct setup went out, for the LEDs the cooler has; and the
//! cooling settings with the save switch at 00, fan modes 00 (a curve, at 100 % by
//! 60 °C) or 02 (a fixed duty), neither below Candela's minimum, a pump mode,
//! and the third fan's message on HY3 only, and only on firmware that takes them.
//!
//! Refused, among everything else, every row of section 11 for these coolers: a save
//! switch other than 00, the restart message (its byte 0 isn't 3F), the setup for
//! the cooler's own effect and any other LED map, channel 7, and fan modes 01, 03
//! and 04.

use super::message::{
    self, CURVE_POINTS, DATA, Data, LEDS_PER_MAP, LEDS_PER_MESSAGE, MARKER, MESSAGE, REPORT,
    channel, fan_mode,
};
use super::models::{Model, Variant};

/// The lowest fixed duty that goes out, in percent: Candela's usual fan minimum, as
/// the description gives none for these fans (open question 24).
pub(crate) const FAN_MIN_PERCENT: f32 = 20.0;
/// The hottest a curve's last point may be, and that point's duty (section 7.2).
const CURVE_FULL_BY: u8 = 60;
const FULL: u8 = 0xFF;

/// What may go to one cooler.
#[derive(Clone, Debug)]
pub(crate) struct Gate {
    model: &'static Model,
    /// The direct setup went out: colours may follow.
    direct: bool,
    /// Fan settings may go out: the firmware is new enough (section 7.2).
    cooling: bool,
}

impl Gate {
    pub(crate) fn new(model: &'static Model) -> Self {
        Self {
            model,
            direct: false,
            cooling: false,
        }
    }

    /// Lets cooling settings through (firmware 1.1.0 or later), or not.
    pub(crate) fn allow_cooling(&mut self, allow: bool) {
        self.cooling = allow;
    }

    /// Notes a message that went out: after the direct setup, colours may follow.
    pub(crate) fn sent(&mut self, report: &[u8]) {
        if report.len() == REPORT && report[2] & 0x07 == channel::SETUP {
            self.direct = true;
        }
    }

    /// The cooler may have forgotten the setup (a restart, a resume).
    pub(crate) fn forget_setup(&mut self) {
        self.direct = false;
    }

    /// Lets `report` (as written, with its report id) through when it is one of the
    /// messages of section 6.2 in its shape, or says why not.
    pub(crate) fn check(&self, report: &[u8]) -> Result<(), String> {
        let refuse = |why: &str| {
            let head: Vec<String> = report
                .iter()
                .skip(1)
                .take(4)
                .map(|b| format!("{b:02X}"))
                .collect();
            Err(format!(
                "refused to send {} … ({} bytes): {why}",
                head.join(" "),
                report.len()
            ))
        };
        if report.len() != REPORT {
            return refuse("a message is 64 bytes after the report id");
        }
        if report[0] != 0x00 {
            return refuse("these coolers have no numbered reports");
        }
        let msg = &report[1..];
        if msg[0] != MARKER {
            // The restart message starts with 00 (section 11).
            return refuse("byte 0 of a message is 3F");
        }
        if msg[MESSAGE - 1] != message::crc8(&msg[1..MESSAGE - 1]) {
            return refuse("wrong checksum");
        }
        let counter = msg[1] >> 3;
        if !(1..=message::COUNTER_MAX).contains(&counter) {
            return refuse("the counter runs from 1 to 31");
        }
        let data: &Data = msg[2..2 + DATA].try_into().expect("61 bytes");
        match msg[1] & 0x07 {
            channel::CONTROL if *data == message::status_request() => Ok(()),
            channel::CONTROL => self
                .cooling_message(data, false)
                .or_else(|why| refuse(&why)),
            channel::SETUP if *data == message::direct_setup() => Ok(()),
            channel::SETUP => refuse(
                "the lighting setup is iCUE's direct setup, exactly (the cooler's own effect is never set up)",
            ),
            channel::MAP_1 if *data == message::identity_map(0) => Ok(()),
            channel::MAP_1 => refuse("the first LED map is the identity map, exactly"),
            channel::MAP_2 if data[0] == message::COOLING => {
                if self.model.variant != Variant::Hy3 {
                    return refuse(
                        "only coolers with three fan channels take a third fan's settings",
                    );
                }
                self.cooling_message(data, true).or_else(|why| refuse(&why))
            }
            channel::MAP_2 if !self.model.second_map => {
                refuse("this cooler gets only the first LED map")
            }
            channel::MAP_2 if *data == message::identity_map(LEDS_PER_MAP as u8) => Ok(()),
            channel::MAP_2 => refuse("the second LED map is the identity map, exactly"),
            ch @ 4..=6 => self.colours(ch, data).or_else(|why| refuse(&why)),
            _ => refuse("channel 7 is never used"),
        }
    }

    /// Colours on channel `ch` (4, 5 or 6): after the direct setup, for LEDs the
    /// cooler has, zeros for the others and in byte 62.
    fn colours(&self, ch: u8, data: &Data) -> Result<(), String> {
        if !self.direct {
            return Err("colours go out only after the direct lighting setup".into());
        }
        let first = usize::from(ch - channel::COLOURS) * LEDS_PER_MESSAGE;
        let leds = usize::from(self.model.leds);
        if first >= leds {
            return Err(format!(
                "this cooler has {leds} LEDs: no colours on channel {ch}"
            ));
        }
        let carried = (leds - first).min(LEDS_PER_MESSAGE);
        if data[3 * carried..].iter().any(|&b| b != 0) {
            return Err("bytes past the cooler's LEDs and byte 62 are 00".into());
        }
        Ok(())
    }

    /// Cooling settings: the main message (channel 0) or the third fan's (channel
    /// 3, `third`), in the shapes of section 4.2.1.
    fn cooling_message(&self, data: &Data, third: bool) -> Result<(), String> {
        let at = |offset: usize| data[offset - 2];
        let range = |from: usize, to: usize| &data[from - 2..=to - 2];
        if at(2) != message::COOLING {
            return Err(
                "channel 0 carries the status request (FF) or the cooling settings (14)".into(),
            );
        }
        if at(3) != message::SAVE_NEVER {
            return Err(
                "the save switch (byte 3) is 00, always: nothing is saved in the cooler".into(),
            );
        }
        if !self.cooling {
            return Err("no fan settings on this cooler (its firmware is older than 1.1.0)".into());
        }
        if range(4, 10) != [0xFF, 0x05, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF] {
            return Err("bytes 4 to 10 are FF 05 FF FF FF FF FF".into());
        }
        if usize::from(at(29)) != CURVE_POINTS {
            return Err("a curve has seven points".into());
        }
        fan(range(11, 16), range(30, 43))?;
        if third {
            if range(17, 28).iter().any(|&b| b != 0xFF) {
                return Err(
                    "in the third fan's message fan 2's block and the pump block are FF".into(),
                );
            }
            if range(44, 62).iter().any(|&b| b != 0) {
                return Err("bytes 44 to 62 of the third fan's message are 00".into());
            }
        } else {
            fan(range(17, 22), range(44, 57))?;
            if at(23) > 0x02 {
                return Err("the pump mode is 00, 01 or 02".into());
            }
            if range(24, 28) != [0xFF, 0xFF, 0x00, 0x00, 0xFF] {
                return Err("bytes 24 to 28 are FF FF 00 00 FF".into());
            }
            if range(58, 62).iter().any(|&b| b != 0) {
                return Err("bytes 58 to 62 are 00".into());
            }
        }
        Ok(())
    }
}

/// One fan's block (mode, rpm, outside temperature, duty) and its curve.
fn fan(block: &[u8], curve: &[u8]) -> Result<(), String> {
    if block[1..5].iter().any(|&b| b != 0) {
        return Err("the fixed rpm and the outside temperature are unused: 00".into());
    }
    match block[0] {
        fan_mode::CURVE => {
            if block[5] != 0x00 {
                return Err("a fan on a curve has 00 in its duty byte".into());
            }
            checked_curve(curve)
        }
        fan_mode::FIXED => {
            if block[5] < message::duty_byte(FAN_MIN_PERCENT) {
                return Err(format!("no fixed duty below {FAN_MIN_PERCENT} %"));
            }
            if curve.iter().any(|&b| b != 0) {
                return Err("a fan at a fixed duty has a curve of zeros".into());
            }
            Ok(())
        }
        0x01 | 0x04 => Err("fan modes 01 and 04 are never used (section 11)".into()),
        mode => Err(format!(
            "fan mode {mode:02X} is never used: only 00 (a curve) and 02 (a fixed duty)"
        )),
    }
}

/// A curve the cooler runs on its own: temperatures rising, duties never falling nor
/// below Candela's minimum, and 100 % at its last point, by 60 °C.
fn checked_curve(curve: &[u8]) -> Result<(), String> {
    let points: Vec<(u8, u8)> = curve.chunks(2).map(|p| (p[0], p[1])).collect();
    if points
        .windows(2)
        .any(|w| w[1].0 <= w[0].0 || w[1].1 < w[0].1)
    {
        return Err("a curve's temperatures rise and its duties never fall".into());
    }
    if points[0].1 < message::duty_byte(FAN_MIN_PERCENT) {
        return Err(format!("no duty below {FAN_MIN_PERCENT} % on a curve"));
    }
    match points.last() {
        Some(&(temp, FULL)) if temp <= CURVE_FULL_BY => Ok(()),
        _ => Err(format!("a curve ends at 100 % by {CURVE_FULL_BY} °C")),
    }
}
