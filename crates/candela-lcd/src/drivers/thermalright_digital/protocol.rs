//! The wire format of Thermalright's digital displays (USB `0416:8001`), and the
//! allow-list ([`check`]) every message passes right before it is written.
//!
//! Every message starts with a 20-byte header: `DA DB DC DD`, the command in byte
//! 12 and the payload length (little-endian) in bytes 16–17, all other bytes 0.
//! Messages travel as 64-byte HID output reports with report id 0, the last one
//! padded with zeros. There are two commands:
//! - `1`, handshake, without payload. The display answers with a report that
//!   starts with the same magic and command, its model id in byte 5 and a sub id
//!   in byte 4 (one byte later where the report id leads the buffer), and 16
//!   serial-number bytes from byte 20 when byte 16 is 16. It may answer only once
//!   after it gets power.
//! - `2`, LED colours: red, green and blue bytes for each LED in the panel's wire
//!   order. Thermalright's TRCC scales every channel by 0.4 before sending, which
//!   keeps the LEDs' current down, so no channel is ever above [`CHANNEL_MAX`].
//!
//! Adapted from trcc-linux (<https://github.com/farhanlhsn/trcc-linux>, commit
//! 453d00e792, MIT, Copyright (c) 2026 Muhammad Farhan Al Hasan):
//! `trcc_linux/protocol.py` (header, commands, handshake
//! answer, model names, report chunking), `trcc_linux/device.py` (waiting for the
//! answer, skipping other reports) and `trcc_linux/layout.py` (brightness and the
//! 0.4 scale); and from linux-thermalright-lcd-control
//! (<https://github.com/rejeb/linux-thermalright-lcd-control>, commit e249ed9f33,
//! Apache-2.0, Copyright © 2025 Rejeb Ben Rejeb; rewritten in Rust):
//! `src/thermalright_lcd_control/device_controller/led/protocol.py` (the same
//! header, chunking and `COLOR_SCALE`), `led/handshake.py` (model and sub bytes)
//! and `led/detect.py` (the once-per-power-up answer and its timing). See the
//! NOTICE file of this crate for the licences.

use candela_core::Rgb;
use std::time::Duration;

pub const MAGIC: [u8; 4] = [0xDA, 0xDB, 0xDC, 0xDD];
pub const HEADER_LEN: usize = 20;
/// Payload bytes per HID report.
pub const REPORT_LEN: usize = 64;
pub const REPORT_ID: u8 = 0;
pub const CMD_HANDSHAKE: u8 = 1;
pub const CMD_LEDS: u8 = 2;
/// The largest channel byte: 255 scaled by TRCC's 0.4.
pub const CHANNEL_MAX: u8 = 102;
/// How long to wait for the answer to the handshake: linux-thermalright-lcd-control
/// lets the display settle 0.2 s and then reads for 1 s.
pub const ANSWER_WAIT: Duration = Duration::from_millis(1200);

fn header(cmd: u8, len: usize) -> [u8; HEADER_LEN] {
    let mut h = [0u8; HEADER_LEN];
    h[..4].copy_from_slice(&MAGIC);
    h[12] = cmd;
    h[16..18].copy_from_slice(&(len as u16).to_le_bytes());
    h
}

/// The handshake: asks the display which model it is.
pub fn handshake() -> Vec<u8> {
    header(CMD_HANDSHAKE, 0).to_vec()
}

/// A channel as sent: scaled by the brightness (0–100 %), then by TRCC's 0.4,
/// both rounded down as TRCC does.
pub fn channel(value: u8, brightness: u8) -> u8 {
    let v = value as u32 * brightness.min(100) as u32 / 100;
    (v * 4 / 10) as u8
}

/// LED colours, one per LED in wire order, at `brightness` percent.
pub fn leds(colours: &[Rgb], brightness: u8) -> Vec<u8> {
    let mut m = header(CMD_LEDS, colours.len() * 3).to_vec();
    for c in colours {
        m.extend([c.r, c.g, c.b].map(|v| channel(v, brightness)));
    }
    m
}

/// The HID output reports of a message: report id 0, then 64 bytes, the last
/// report padded with zeros.
pub fn reports(message: &[u8]) -> Vec<[u8; REPORT_LEN + 1]> {
    message
        .chunks(REPORT_LEN)
        .map(|chunk| {
            let mut r = [0u8; REPORT_LEN + 1];
            r[0] = REPORT_ID;
            r[1..=chunk.len()].copy_from_slice(chunk);
            r
        })
        .collect()
}

/// The allow-list: `message` may go out only if it is the handshake, or LED
/// colours for a panel of `leds` LEDs (known once the model is) with every
/// channel within [`CHANNEL_MAX`]. Everything else is refused, with the reason.
pub fn check(message: &[u8], leds: Option<usize>) -> Result<(), String> {
    if message.len() < HEADER_LEN || message[..4] != MAGIC {
        return Err("no message header".into());
    }
    let reserved = [&message[4..12], &message[13..16], &message[18..20]];
    if reserved.iter().any(|r| r.iter().any(|&b| b != 0)) {
        return Err("reserved header bytes are not zero".into());
    }
    let len = u16::from_le_bytes([message[16], message[17]]) as usize;
    if message.len() != HEADER_LEN + len {
        return Err(format!(
            "{} payload bytes, the header says {len}",
            message.len() - HEADER_LEN
        ));
    }
    match message[12] {
        CMD_HANDSHAKE if len == 0 => Ok(()),
        CMD_HANDSHAKE => Err("a handshake has no payload".into()),
        CMD_LEDS => {
            let Some(n) = leds else {
                return Err("LED colours before the display's LED layout is known".into());
            };
            if len != 3 * n {
                return Err(format!("{len} colour bytes for a display of {n} LEDs"));
            }
            if message[HEADER_LEN..].iter().any(|&c| c > CHANNEL_MAX) {
                return Err(format!(
                    "a channel above {CHANNEL_MAX} (TRCC's current limit)"
                ));
            }
            Ok(())
        }
        cmd => Err(format!("command {cmd} is not in the allow-list")),
    }
}

/// What the display says about itself in its answer to the handshake.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Identity {
    pub model: u8,
    pub sub: u8,
    /// 16 bytes in hex, when the display sends them.
    pub serial: Option<String>,
}

/// Reads an answer to the handshake: magic and handshake command at the start,
/// or one byte later behind report id 0 (TRCC on Windows reads it there).
/// `None` for any other report.
pub fn parse_answer(buf: &[u8]) -> Option<Identity> {
    let at = if buf.starts_with(&MAGIC) {
        0
    } else if buf.first() == Some(&REPORT_ID) && buf[1..].starts_with(&MAGIC) {
        1
    } else {
        return None;
    };
    let r = &buf[at..];
    if r.len() < HEADER_LEN || r[12] != CMD_HANDSHAKE {
        return None;
    }
    let serial = (r[16] == 16 && r.len() >= HEADER_LEN + 16).then(|| {
        r[HEADER_LEN..HEADER_LEN + 16]
            .iter()
            .map(|b| format!("{b:02X}"))
            .collect()
    });
    Some(Identity {
        model: r[5],
        sub: r[4],
        serial,
    })
}

/// The product a model id stands for (ids 16–31 other
/// than 23 are all Peerless Assassin 120 Digital there); 1 to 3 by the names
/// Thermalright sells them under.
pub fn model_name(model: u8) -> Option<&'static str> {
    Some(match model {
        1 => "Frozen Horizon Digital",
        2 => "Frozen Magic Digital",
        3 => "Assassin X 120 R Digital",
        23 => "RK120 Digital",
        16..=31 => "Peerless Assassin 120 Digital",
        32 => "AK120 Digital",
        48 => "LF8",
        49 | 96 => "LF10",
        80 => "LF12",
        112 => "LC2",
        128 => "LC1",
        129 => "LF11",
        144 => "LF15",
        160 => "LF13",
        176 => "LF25",
        208 => "CZ1",
        _ => return None,
    })
}
