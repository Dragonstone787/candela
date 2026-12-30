//! The TL controller's packets and the allow-list in front of every write.
//!
//! Byte layouts are ported from lian-li-linux (Copyright (c) 2026 sgtaziz, MIT
//! licence, see the module docs of [`super`]), commit 09b7ffecc8:
//! `crates/lianli-devices/src/tl_fan/mod.rs` and `tl_fan/controller.rs` (the packet
//! header, the handshake and its reply, product info, fan speed, motherboard PWM
//! sync, the per-fan light command) and `tl_fan/port_rgb.rs` (direct colours as a
//! static per-fan light), with `crates/lianli-shared/src/rgb.rs` for the static
//! mode byte.
//!
//! Every packet is a 64-byte output report: `01 cmd 00 00 00 len data…`, zero
//! padded.

use candela_core::Rgb;

pub(super) const REPORT_ID: u8 = 0x01;
pub(super) const PACKET_LEN: usize = 64;
const HEADER_LEN: usize = 6;
/// Ports on the controller.
pub(super) const PORTS: usize = 4;
/// The most fans a port's handshake entries can name (a 4-bit index).
pub(super) const MAX_FAN_INDEX: u8 = 15;

pub(super) const CMD_HANDSHAKE: u8 = 0xA1;
pub(super) const CMD_PRODUCT_INFO: u8 = 0xA6;
const CMD_SET_FAN_LIGHT: u8 = 0xA3;
const CMD_SET_FAN_SPEED: u8 = 0xAA;
const CMD_MB_RPM_SYNC: u8 = 0xB1;
/// The static effect's mode byte.
const MODE_STATIC: u8 = 3;
/// lian-li-linux's direct colours: brightness 4 (the highest), speed 0.
const DIRECT_BRIGHTNESS: u8 = 4;
const DIRECT_SPEED: u8 = 0;

/// The lowest duty Candela sends, percent: no source gives this controller a
/// floor (lian-li-linux sends any duty, 0 % as stop), so it is L-Connect's minimum
/// for Lian Li's other fans.
pub(super) const MIN_DUTY: u8 = 10;

/// `01 cmd 00 00 00 len data…`, padded to 64 bytes.
fn packet(cmd: u8, data: &[u8]) -> [u8; PACKET_LEN] {
    let mut p = [0u8; PACKET_LEN];
    p[0] = REPORT_ID;
    p[1] = cmd;
    p[5] = data.len() as u8;
    p[HEADER_LEN..HEADER_LEN + data.len()].copy_from_slice(data);
    p
}

/// The handshake, whose reply lists every fan with its speed.
pub(super) fn handshake() -> [u8; PACKET_LEN] {
    packet(CMD_HANDSHAKE, &[])
}

/// Asks for the firmware version (two replies: version, then build date).
pub(super) fn product_info() -> [u8; PACKET_LEN] {
    packet(CMD_PRODUCT_INFO, &[0x00, 0x00])
}

/// Fan `fan` of port `port` at `duty` percent (kept at [`MIN_DUTY`] or more).
pub(super) fn speed(port: u8, fan: u8, duty: u8) -> [u8; PACKET_LEN] {
    packet(
        CMD_SET_FAN_SPEED,
        &[
            (port << 4) | (fan & MAX_FAN_INDEX),
            duty.clamp(MIN_DUTY, 100),
        ],
    )
}

/// Fan `fan` of port `port` follows the motherboard's PWM signal (`on`) or the
/// controller's duty.
pub(super) fn mb_sync(port: u8, fan: u8, on: bool) -> [u8; PACKET_LEN] {
    packet(
        CMD_MB_RPM_SYNC,
        &[(u8::from(on) << 7) | (port << 4) | (fan & MAX_FAN_INDEX)],
    )
}

/// Fan `fan` of port `port` shows `color` as lian-li-linux sends direct colours: the
/// static effect, brightness 4, speed 0, one colour, not synced, enabled.
pub(super) fn static_light(port: u8, fan: u8, color: Rgb) -> [u8; PACKET_LEN] {
    let mut d = [0u8; 20];
    d[0] = port << 4;
    d[1] = (port << 4) | (fan & MAX_FAN_INDEX);
    d[2] = MODE_STATIC;
    d[3] = DIRECT_BRIGHTNESS;
    d[4] = DIRECT_SPEED;
    d[5..8].copy_from_slice(&[color.r, color.g, color.b]);
    d[19] = 1;
    packet(CMD_SET_FAN_LIGHT, &d)
}

/// One fan in a handshake reply.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Fan {
    pub port: u8,
    pub index: u8,
    pub rpm: u16,
}

/// The fans a handshake reply lists as detected: entries of three bytes after the
/// header (`[detected:1 upgrading:1 port:2 index:4]`, rpm big-endian), as many as
/// its length byte announces and the reply holds. `None` for a reply to another
/// command or one without a header.
pub(super) fn parse_handshake(reply: &[u8]) -> Option<Vec<Fan>> {
    if reply.len() < HEADER_LEN || reply[1] != CMD_HANDSHAKE {
        return None;
    }
    let end = (HEADER_LEN + usize::from(reply[5])).min(reply.len());
    let data = &reply[HEADER_LEN..end];
    Some(
        data.chunks_exact(3)
            .filter(|e| e[0] & 0x80 != 0)
            .map(|e| Fan {
                port: (e[0] >> 4) & 0x03,
                index: e[0] & MAX_FAN_INDEX,
                rpm: u16::from_be_bytes([e[1], e[2]]),
            })
            .collect(),
    )
}

/// Fans per port from a handshake: one past the highest index detected.
pub(super) fn fan_counts(fans: &[Fan]) -> [u8; PORTS] {
    let mut counts = [0u8; PORTS];
    for f in fans {
        let c = &mut counts[usize::from(f.port)];
        *c = (*c).max(f.index + 1);
    }
    counts
}

/// The firmware version from the first product-info reply (its data as text).
pub(super) fn parse_version(reply: &[u8]) -> Option<String> {
    if reply.len() < HEADER_LEN || reply[1] != CMD_PRODUCT_INFO {
        return None;
    }
    let len = usize::from(reply[5]).min(PACKET_LEN - HEADER_LEN);
    let data = reply.get(HEADER_LEN..HEADER_LEN + len)?;
    let text = String::from_utf8_lossy(data)
        .trim_matches(char::from(0))
        .trim()
        .to_string();
    (!text.is_empty() && text.chars().all(|c| c.is_ascii_graphic() || c == ' ')).then_some(text)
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
/// else is refused, among it the fan-group setup (`AD`), group lighting (`B0`),
/// fan and port directions (`AE`, `AF`), the test light and port blink (`B3`,
/// `B4`), every effect but static, effect speeds, brightness levels, colour
/// palettes and motherboard ARGB sync on the light command, and duties outside
/// [`MIN_DUTY`]..=100.
pub(super) fn allowed(p: &[u8]) -> Result<(), String> {
    let Ok(p) = <&[u8; PACKET_LEN]>::try_from(p) else {
        return Err(refused(p, "not a 64-byte packet"));
    };
    let ok = match (p[1], &p[HEADER_LEN..HEADER_LEN + 2]) {
        (CMD_HANDSHAKE, _) => *p == handshake(),
        (CMD_PRODUCT_INFO, _) => *p == product_info(),
        (CMD_SET_FAN_SPEED, &[addr, duty]) => {
            *p == speed(addr >> 4, addr & MAX_FAN_INDEX, duty)
                && addr >> 4 < PORTS as u8
                && duty >= MIN_DUTY
        }
        (CMD_MB_RPM_SYNC, &[bits, _]) => {
            let port = (bits >> 4) & 0x07;
            port < PORTS as u8 && *p == mb_sync(port, bits & MAX_FAN_INDEX, bits & 0x80 != 0)
        }
        (CMD_SET_FAN_LIGHT, &[_, addr]) => {
            let port = addr >> 4;
            let color = Rgb::new(p[HEADER_LEN + 5], p[HEADER_LEN + 6], p[HEADER_LEN + 7]);
            port < PORTS as u8 && *p == static_light(port, addr & MAX_FAN_INDEX, color)
        }
        _ => false,
    };
    if ok {
        Ok(())
    } else {
        Err(refused(p, "not a packet of this driver"))
    }
}
