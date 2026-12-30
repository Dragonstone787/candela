//! The Galahad II Trinity's packets and the allow-list in front of every write.
//!
//! Byte layouts are ported from lian-li-linux (Copyright (c) 2026 sgtaziz, MIT
//! licence, see the module docs of [`super`]), commit 09b7ffecc8:
//! `crates/lianli-devices/src/galahad2_trinity.rs` (the packet header, the handshake
//! and its reply, the firmware request, pump and fan speed, the pump and fan light
//! commands as its direct colours send them) and `crates/lianli-shared/src/aio.rs`
//! (the pump's floor) and `rgb.rs` (the static mode byte, the effect defaults its
//! direct colours use, and which pump-light scopes a static effect may take).
//!
//! Every packet is a 64-byte output report: `01 cmd 00 00 00 len data…`, zero
//! padded.

use candela_core::Rgb;

pub(super) const REPORT_ID: u8 = 0x01;
pub(super) const PACKET_LEN: usize = 64;
const HEADER_LEN: usize = 6;

pub(super) const CMD_HANDSHAKE: u8 = 0x81;
pub(super) const CMD_FIRMWARE: u8 = 0x86;
const CMD_PUMP_LIGHT: u8 = 0x83;
const CMD_FAN_LIGHT: u8 = 0x85;
const CMD_PUMP_SPEED: u8 = 0x8A;
const CMD_FAN_SPEED: u8 = 0x8B;

/// The static effect's mode byte.
const MODE_STATIC: u8 = 3;
/// lian-li-linux's direct colours: the effect defaults, brightness 4 (the highest)
/// and speed 2.
const DIRECT_BRIGHTNESS: u8 = 4;
const DIRECT_SPEED: u8 = 2;
/// LEDs on the fan channel, as the fan light command tells the AIO (lian-li-linux's
/// `FAN_LED_COUNT`).
pub(super) const FAN_LEDS: u8 = 24;

/// The pump's floor, percent: the lowest duty of both variants' envelopes in
/// lian-li-linux.
pub(super) const PUMP_FLOOR: u8 = 30;
/// The fans' lowest duty, percent: lian-li-linux's `.max(10)`, L-Connect's minimum.
pub(super) const FAN_MIN: u8 = 10;
/// A speed command's source byte: the AIO runs the duty, or the motherboard's header
/// drives the channel.
pub(super) const SOURCE_AIO: u8 = 0;
pub(super) const SOURCE_MOTHERBOARD: u8 = 1;
/// The duty byte of a hand-back to the motherboard: probably ignored with that
/// source, and safe if not.
pub(super) const HAND_BACK_DUTY: u8 = 100;

/// Which ring of the pump head a pump light command sets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Ring {
    Inner = 0,
    Outer = 1,
}

/// `01 cmd 00 00 00 len data…`, padded to 64 bytes.
fn packet(cmd: u8, data: &[u8]) -> [u8; PACKET_LEN] {
    let mut p = [0u8; PACKET_LEN];
    p[0] = REPORT_ID;
    p[1] = cmd;
    p[5] = data.len() as u8;
    p[HEADER_LEN..HEADER_LEN + data.len()].copy_from_slice(data);
    p
}

/// The handshake, whose reply carries the fan and pump speeds.
pub(super) fn handshake() -> [u8; PACKET_LEN] {
    packet(CMD_HANDSHAKE, &[])
}

/// Asks for the firmware version (two replies: version, then build date).
pub(super) fn firmware() -> [u8; PACKET_LEN] {
    packet(CMD_FIRMWARE, &[])
}

/// The pump at `duty` percent (never below [`PUMP_FLOOR`]), run by the AIO.
pub(super) fn pump_duty(duty: u8) -> [u8; PACKET_LEN] {
    packet(CMD_PUMP_SPEED, &[SOURCE_AIO, duty.clamp(PUMP_FLOOR, 100)])
}

/// The pump handed to the motherboard's pump header.
pub(super) fn pump_hand_back() -> [u8; PACKET_LEN] {
    packet(CMD_PUMP_SPEED, &[SOURCE_MOTHERBOARD, HAND_BACK_DUTY])
}

/// The fans at `duty` percent (never below [`FAN_MIN`]), run by the AIO.
pub(super) fn fan_duty(duty: u8) -> [u8; PACKET_LEN] {
    packet(CMD_FAN_SPEED, &[SOURCE_AIO, duty.clamp(FAN_MIN, 100)])
}

/// A ring of the pump head shows `color`: the static effect as lian-li-linux sends
/// direct colours (brightness 4, speed 2, one colour, clockwise, enabled, from the
/// AIO, not the motherboard), for one ring.
pub(super) fn pump_light(ring: Ring, color: Rgb) -> [u8; PACKET_LEN] {
    let mut d = [0u8; 19];
    d[0] = ring as u8;
    d[1] = MODE_STATIC;
    d[2] = DIRECT_BRIGHTNESS;
    d[3] = DIRECT_SPEED;
    d[4..7].copy_from_slice(&[color.r, color.g, color.b]);
    packet(CMD_PUMP_LIGHT, &d)
}

/// The fans show `color`, as lian-li-linux sends direct colours: the static effect,
/// brightness 4, speed 2, one colour, from the AIO, not synced to the pump, 24 LEDs.
pub(super) fn fan_light(color: Rgb) -> [u8; PACKET_LEN] {
    let mut d = [0u8; 20];
    d[0] = MODE_STATIC;
    d[1] = DIRECT_BRIGHTNESS;
    d[2] = DIRECT_SPEED;
    d[3..6].copy_from_slice(&[color.r, color.g, color.b]);
    d[19] = FAN_LEDS;
    packet(CMD_FAN_LIGHT, &d)
}

/// Fan and pump speeds (rpm) from a handshake reply: big-endian at bytes 6 and 8,
/// whatever its length byte says (as lian-li-linux reads them). `None` for a reply
/// to another command or a short one.
pub(super) fn parse_handshake(reply: &[u8]) -> Option<(u16, u16)> {
    if reply.len() < HEADER_LEN + 4 || reply[1] != CMD_HANDSHAKE {
        return None;
    }
    let speed = |at: usize| u16::from_be_bytes([reply[at], reply[at + 1]]);
    Some((speed(HEADER_LEN), speed(HEADER_LEN + 2)))
}

/// The firmware version from the first firmware reply (its data as text).
pub(super) fn parse_version(reply: &[u8]) -> Option<String> {
    if reply.len() < HEADER_LEN || reply[1] != CMD_FIRMWARE {
        return None;
    }
    let end = (HEADER_LEN + usize::from(reply[5])).min(reply.len());
    let text = String::from_utf8_lossy(&reply[HEADER_LEN..end]);
    let text = text.trim_matches(char::from(0)).trim();
    (!text.is_empty() && text.chars().all(|c| c.is_ascii_graphic() || c == ' '))
        .then(|| text.to_string())
}

/// Why `p` may not go out.
fn refused(p: &[u8], why: &str) -> String {
    let head: Vec<String> = p.iter().take(8).map(|b| format!("{b:02X}")).collect();
    format!(
        "refused to send {} ({} bytes): {why}",
        head.join(" "),
        p.len()
    )
}

/// The allow-list: whether `p` is one of the packets this driver builds, byte for
/// byte. Checked right before the only write ([`super::Link::send`]); everything
/// else is refused, among it every effect but static, brightness levels, effect
/// speeds, directions, the "all rings" scope, motherboard ARGB sync and fan sync to
/// the pump on the light commands, another LED count for the fans, fan sync to the
/// motherboard, pump duties below [`PUMP_FLOOR`] and fan duties below [`FAN_MIN`].
pub(super) fn allowed(p: &[u8]) -> Result<(), String> {
    let Ok(p) = <&[u8; PACKET_LEN]>::try_from(p) else {
        return Err(refused(p, "not a 64-byte packet"));
    };
    let d = &p[HEADER_LEN..];
    let ok = match p[1] {
        CMD_HANDSHAKE => *p == handshake(),
        CMD_FIRMWARE => *p == firmware(),
        CMD_PUMP_SPEED => *p == pump_duty(d[1]) || *p == pump_hand_back(),
        CMD_FAN_SPEED => *p == fan_duty(d[1]),
        CMD_PUMP_LIGHT => {
            let color = Rgb::new(d[4], d[5], d[6]);
            *p == pump_light(Ring::Inner, color) || *p == pump_light(Ring::Outer, color)
        }
        CMD_FAN_LIGHT => *p == fan_light(Rgb::new(d[3], d[4], d[5])),
        _ => false,
    };
    if ok {
        Ok(())
    } else {
        Err(refused(p, "not a packet of this driver"))
    }
}
