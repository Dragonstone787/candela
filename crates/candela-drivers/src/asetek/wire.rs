//! The messages Candela sends and the answers it reads (sections 4, 6 and 10). Each
//! message is made here from typed values; its command byte comes from this file
//! only, and [`super::gate`] checks every one again before it goes out.

use candela_core::Rgb;

/// The command bytes Candela uses (section 6).
pub(crate) mod command {
    /// G5: configuration (LED, alert, fan type).
    pub const CONFIG: u8 = 0x10;
    /// G5: fan curve.
    pub const CURVE: u8 = 0x11;
    /// G5: pump.
    pub const PUMP: u8 = 0x13;
    /// G5: status.
    pub const STATUS: u8 = 0x14;
    /// G6: firmware.
    pub const FIRMWARE: u8 = 0xAA;
    /// G6: liquid temperature.
    pub const LIQUID: u8 = 0xA9;
    /// G6: pump speed.
    pub const PUMP_SPEED: u8 = 0x31;
    /// G6: one fan's speed.
    pub const FAN_SPEED: u8 = 0x41;
    /// G6: pump duty.
    pub const PUMP_DUTY: u8 = 0x30;
    /// G6: one fan's duty.
    pub const FAN_DUTY: u8 = 0x42;
    /// G6: one fan's curve.
    pub const FAN_CURVE: u8 = 0x40;
    /// G6: the colour list.
    pub const COLOURS: u8 = 0x56;
    /// G6: start the colour shift, which shows a list of one colour twice as a still
    /// colour.
    pub const SHIFT: u8 = 0x55;
}

/// The bridge's vendor control request (section 3.2) and its two values Candela sends.
pub(crate) const BRIDGE: u8 = 0x02;
/// Lets the bridge send data to the host.
pub(crate) const CLEAR_TO_SEND: u16 = 0x0002;
/// Empties the bridge's buffers (before each G5 message, as liquidctl does).
pub(crate) const EMPTY_BUFFERS: u16 = 0x0001;

/// Candela's lowest fan duty, %: the floor of its other coolers' fans (Open Link Hub
/// never sends less, section 8).
pub(crate) const FAN_LOWEST: u8 = 20;
/// Full speed, %.
pub(crate) const FULL: u8 = 100;
/// The lowest and the highest G5 pump value: what every source sends to these
/// coolers (sections 4.3 and 8).
pub(crate) const G5_PUMP_LOWEST: u8 = 0x32;
pub(crate) const G5_PUMP_HIGHEST: u8 = 0x42;
/// The pump's floor in Candela, %: the lowest G6 pump duty (section 8), and on G5 the
/// lowest level, 32, which both readings of the value put at 50 % (section 4.3).
pub(crate) const PUMP_FLOOR: u8 = 50;
/// The liquid temperature (°C) by which every curve Candela sends is at full speed:
/// liquidctl's filling (section 4.2).
pub(crate) const FULL_BY: u8 = 60;
/// The G5 alert threshold, °C of liquid (section 4.1: 45 °C).
const ALERT_AT: u8 = 0x2D;
/// The length of the G5 configuration message, the G5 curve and the G6 curve.
pub(crate) const CONFIG_LEN: usize = 19;
pub(crate) const G5_CURVE_LEN: usize = 14;
pub(crate) const G6_CURVE_LEN: usize = 16;
/// The G5 status report's length.
pub(crate) const STATUS_LEN: usize = 32;
/// The G6 firmware reply's length.
pub(crate) const FIRMWARE_LEN: usize = 7;

/// A message as it goes out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Message(Vec<u8>);

impl Message {
    pub fn bytes(&self) -> &[u8] {
        &self.0
    }

    pub fn command(&self) -> u8 {
        self.0[0]
    }

    /// A setting of the pump or the fans (G5 the curve and the pump, G6 the pump, a
    /// fan's duty or curve): never held back by an exchange that failed before.
    pub fn sets_fans(&self) -> bool {
        use command::*;
        matches!(self.command(), CURVE | PUMP | PUMP_DUTY | FAN_DUTY | FAN_CURVE)
    }

    /// How many bytes of its answer the driver reads through Silicon Labs' library
    /// (sections 4.4, 4.5 and 6.2): the length it is known to have, else only the bytes
    /// the driver checks. Every G5 message is answered by the status, whose length is
    /// checked: 32; G6 the firmware 7, the liquid temperature 6, the pump's speed 5, a
    /// fan's speed 6, the colour list and "show" 3 each (third fix round, point 6); the
    /// answers to the pump duty ("echo"), a fan's duty and curve ("up to 32"), whose
    /// length isn't known, only their first byte, the command echoed
    /// ([`Message::answer_unknown`]). What has arrived by the next write is emptied then.
    pub fn reply_len(&self) -> usize {
        use command::*;
        match self.command() {
            FIRMWARE => FIRMWARE_LEN,
            LIQUID | FAN_SPEED => 6,
            PUMP_SPEED => 5,
            COLOURS | SHIFT => 3,
            PUMP_DUTY | FAN_DUTY | FAN_CURVE => 1,
            _ => STATUS_LEN,
        }
    }

    /// Whether the length of its answer isn't known (G6: the pump duty, a fan's duty
    /// and curve): only the first byte is read, and the rest may still be on its way.
    pub fn answer_unknown(&self) -> bool {
        use command::*;
        matches!(self.command(), PUMP_DUTY | FAN_DUTY | FAN_CURVE)
    }

    /// Any bytes, for the tests that show the gate refuses them.
    #[cfg(test)]
    pub fn raw(bytes: &[u8]) -> Self {
        Self(bytes.to_vec())
    }
}

/// A fan curve the cooler runs on its liquid temperature: `N` points of (°C, %), six
/// on G5 and seven on G6.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Curve<const N: usize> {
    points: [(u8, u8); N],
}

impl<const N: usize> Curve<N> {
    /// `given` in order, the points left filled with 60 °C and 100 % (liquidctl's
    /// filling, sections 4.2 and 4.5). Duties are held to Candela's fan floor.
    pub fn filled(given: &[(u8, u8)]) -> Self {
        let mut points = [(FULL_BY, FULL); N];
        for (p, &(t, d)) in points.iter_mut().zip(given) {
            *p = (t, d.clamp(FAN_LOWEST, FULL));
        }
        Self { points }
    }

    /// A duty held up to 59 °C, full speed from 60 °C: liquidctl's fixed duty, (0 °C,
    /// d), (59 °C, d), then 60 °C and 100 % (section 4.2).
    pub fn flat(duty: u8) -> Self {
        Self::filled(&[(0, duty), (FULL_BY - 1, duty)])
    }

    /// Its temperatures, then its duties, as the messages carry them.
    fn bytes(&self) -> impl Iterator<Item = u8> + '_ {
        self.points.iter().map(|p| p.0).chain(self.points.iter().map(|p| p.1))
    }
}

/// A duty in percent as a whole number within `low..=FULL`; not-a-number is full speed.
fn whole(percent: f32, low: u8) -> u8 {
    if percent.is_nan() {
        return FULL;
    }
    percent.round().clamp(f32::from(low), f32::from(FULL)) as u8
}

// ---- G5 (section 4.1 to 4.4) ----

/// The configuration message: the LED lit in `colour`, or dark (`None`: nothing lit,
/// which also keeps the alert from showing); the alert on at 45 °C in red; PWM fans.
pub(crate) fn configuration(colour: Option<Rgb>) -> Message {
    let (lit, [r, g, b]) = match colour {
        Some(c) => (1, [c.r, c.g, c.b]),
        None => (0, [0, 0, 0]),
    };
    Message(vec![
        command::CONFIG, r, g, b, 0, 0, 0, 0xFF, 0, 0, ALERT_AT, 0, 0, lit, 0, 0, 1, 0, 1,
    ])
}

/// The fan curve of the one fan header.
pub(crate) fn g5_curve(curve: &Curve<6>) -> Message {
    let mut m = vec![command::CURVE, 0];
    m.extend(curve.bytes());
    Message(m)
}

/// The pump level for `percent`: Candela's 50 % is the lowest level (32), 100 % the
/// highest (42), the 17 levels spread evenly between (instruction 5: levels, not a
/// percentage, as the sources disagree on what the value means).
pub(crate) fn g5_pump_level(percent: f32) -> u8 {
    let steps = G5_PUMP_HIGHEST - G5_PUMP_LOWEST;
    let p = f32::from(whole(percent, PUMP_FLOOR) - PUMP_FLOOR);
    G5_PUMP_LOWEST + (p * f32::from(steps) / 50.0).round() as u8
}

/// The percentage Candela shows for pump level `level`.
pub(crate) fn g5_pump_percent(level: u8) -> f32 {
    let steps = f32::from(G5_PUMP_HIGHEST - G5_PUMP_LOWEST);
    50.0 + f32::from(level.clamp(G5_PUMP_LOWEST, G5_PUMP_HIGHEST) - G5_PUMP_LOWEST) * 50.0 / steps
}

/// The pump message for `percent` ([`g5_pump_level`]).
pub(crate) fn g5_pump(percent: f32) -> Message {
    Message(vec![command::PUMP, g5_pump_level(percent)])
}

/// The status request.
pub(crate) fn g5_status() -> Message {
    Message(vec![command::STATUS, 0, 0, 0])
}

/// What Candela reads from the G5 status report.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Status {
    pub fan_rpm: u16,
    pub pump_rpm: u16,
    /// Liquid temperature, °C.
    pub liquid: f32,
    pub firmware: [u8; 4],
}

/// The status report that answers a message with `command`: 32 bytes that echo it at
/// offset 11 (sections 4.4 and 5). The answer to the status request needs only its 32
/// bytes: whether it echoes `14` is not known (section 4.4).
pub(crate) fn status(reply: &[u8], command: u8) -> Result<Status, String> {
    if reply.len() != STATUS_LEN {
        return Err(format!("an answer of {} bytes, not 32", reply.len()));
    }
    if reply[11] != command && command != command::STATUS {
        return Err(format!("an answer that echoes {:02X}, not {command:02X}", reply[11]));
    }
    Ok(Status {
        fan_rpm: u16::from_be_bytes([reply[0], reply[1]]),
        pump_rpm: u16::from_be_bytes([reply[8], reply[9]]),
        liquid: f32::from(reply[10]) + f32::from(reply[14]) / 10.0,
        firmware: [reply[23], reply[24], reply[25], reply[26]],
    })
}

// ---- G6 (section 4.5) ----

pub(crate) fn g6_firmware() -> Message {
    Message(vec![command::FIRMWARE])
}

pub(crate) fn g6_liquid() -> Message {
    Message(vec![command::LIQUID])
}

pub(crate) fn g6_pump_speed() -> Message {
    Message(vec![command::PUMP_SPEED])
}

/// The speed of fan `channel` (from 0).
pub(crate) fn g6_fan_speed(channel: u8) -> Message {
    Message(vec![command::FAN_SPEED, channel])
}

/// The pump at `percent`, never below 50.
pub(crate) fn g6_pump(percent: f32) -> Message {
    Message(vec![command::PUMP_DUTY, whole(percent, PUMP_FLOOR)])
}

/// Fan `channel` (from 0) at `percent`, never below Candela's fan floor.
pub(crate) fn g6_fan(channel: u8, percent: f32) -> Message {
    Message(vec![command::FAN_DUTY, channel, whole(percent, FAN_LOWEST)])
}

/// A fan duty in percent as the G6 messages and curves take it.
pub(crate) fn fan_percent(percent: f32) -> u8 {
    whole(percent, FAN_LOWEST)
}

/// A curve the cooler runs for fan `channel` (from 0): only for when Candela lets go
/// of the fan (instruction 6).
pub(crate) fn g6_curve(channel: u8, curve: &Curve<7>) -> Message {
    let mut m = vec![command::FAN_CURVE, channel];
    m.extend(curve.bytes());
    Message(m)
}

/// The colour list for a still colour: the same colour twice (section 4.5).
pub(crate) fn g6_colours(c: Rgb) -> Message {
    Message(vec![command::COLOURS, 2, c.r, c.g, c.b, c.r, c.g, c.b])
}

/// Shows the colour list.
pub(crate) fn g6_show() -> Message {
    Message(vec![command::SHIFT, 1])
}

/// A G6 answer that echoes `command` at offset 0, at least `len` bytes long.
fn g6_answer(reply: &[u8], command: u8, len: usize) -> Result<(), String> {
    match reply.first() {
        None => Err("an empty answer".into()),
        Some(&c) if c != command => Err(format!("an answer that echoes {c:02X}, not {command:02X}")),
        Some(_) if reply.len() < len => Err(format!("an answer of {} bytes, not {len}", reply.len())),
        Some(_) => Ok(()),
    }
}

/// The answer to a setting or the colours: its command echoed (section 4.5).
pub(crate) fn echoed(reply: &[u8], command: u8) -> Result<(), String> {
    g6_answer(reply, command, 1)
}

/// The firmware reply, which proves the cooler: exactly 7 bytes starting with AA
/// (section 7.1).
pub(crate) fn firmware(reply: &[u8]) -> Result<[u8; 4], String> {
    if reply.len() != FIRMWARE_LEN {
        return Err(format!("an answer of {} bytes, not 7", reply.len()));
    }
    g6_answer(reply, command::FIRMWARE, FIRMWARE_LEN)?;
    Ok([reply[3], reply[4], reply[5], reply[6]])
}

/// The liquid temperature, °C: whole degrees signed, tenths 0 to 9, the tenths taken
/// away below zero.
pub(crate) fn liquid(reply: &[u8]) -> Result<f32, String> {
    g6_answer(reply, command::LIQUID, 6)?;
    let whole = reply[3] as i8;
    let tenths = reply[4];
    if tenths > 9 {
        return Err(format!("tenths of a degree {tenths}"));
    }
    let t = f32::from(tenths) / 10.0;
    Ok(if whole < 0 { f32::from(whole) - t } else { f32::from(whole) + t })
}

/// The pump's speed, rpm.
pub(crate) fn pump_speed(reply: &[u8]) -> Result<u16, String> {
    g6_answer(reply, command::PUMP_SPEED, 5)?;
    Ok(u16::from_be_bytes([reply[3], reply[4]]))
}

/// Fan `channel`'s speed, rpm; an answer for another fan is a failed reading.
pub(crate) fn fan_speed(reply: &[u8], channel: u8) -> Result<u16, String> {
    g6_answer(reply, command::FAN_SPEED, 6)?;
    if reply[3] != channel {
        return Err(format!("the speed of fan {}, not of fan {}", reply[3], channel));
    }
    Ok(u16::from_be_bytes([reply[4], reply[5]]))
}

/// Firmware a.b.c.d as text.
pub(crate) fn version(v: [u8; 4]) -> String {
    format!("{}.{}.{}.{}", v[0], v[1], v[2], v[3])
}
