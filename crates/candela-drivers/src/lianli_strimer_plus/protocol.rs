//! The Strimer Plus controller's reports and the allow-list in front of every write.
//!
//! Byte layouts are ported from lian-li-linux (Copyright (c) 2026 sgtaziz, MIT
//! licence, see the module docs of [`super`]), commit 09b7ffecc8:
//! `crates/lianli-devices/src/strimer_plus.rs` (report id, the firmware and
//! channel-2 requests and their replies, the effect, colour and port-enable reports,
//! and the bytes its direct colours send).

use crate::lianli_uni_hub_slinf::cap;
use candela_core::Rgb;

pub(super) const REPORT_ID: u8 = 0xE0;
/// Strips ("ports") on the first channel; the second has 4 or 6.
pub(super) const CHANNEL_1_PORTS: u8 = 6;
pub(super) const MAX_PORTS: u8 = 12;
/// Entries of a strip's colour report.
pub(super) const LEDS_PER_PORT: usize = 27;
/// LEDs on each strip of the first channel, the 24-pin cable (6 strips of 20, as Lian
/// Li lists it); a GPU cable's strips have [`LEDS_PER_PORT`].
const LEDS_24_PIN: usize = 20;
/// The most red + green + blue an LED gets: half of full white. Lian Li dims static
/// white to 50 %.
pub(super) const MAX_LED_SUM: u16 = 382;
/// Input report length (report id included).
pub(super) const INPUT_LEN: usize = 65;

/// The static effect's mode byte.
const MODE_STATIC: u8 = 1;
/// lian-li-linux's direct colours: effect speed byte 0 (its default speed), forward,
/// brightness byte 0 (the brightest).
const DIRECT_SPEED: u8 = 0;
const DIRECT_DIRECTION: u8 = 0;
const DIRECT_BRIGHTNESS: u8 = 0;

/// A report, and how it goes out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Out<'a> {
    Feature(&'a [u8]),
    Output(&'a [u8]),
}

/// Asks for the firmware identification (answered as input report `E0`).
pub(super) fn firmware_request() -> [u8; 3] {
    [REPORT_ID, 0x50, 0x00]
}

/// Asks how many strips the second channel has (answered as input report `E0`).
pub(super) fn ports_request() -> [u8; 3] {
    [REPORT_ID, 0x50, 0x01]
}

/// Strip `port` runs the static effect as lian-li-linux sends direct colours.
pub(super) fn static_effect(port: u8) -> [u8; 6] {
    [
        REPORT_ID,
        0x10 | (port & 0x0F),
        MODE_STATIC,
        DIRECT_SPEED,
        DIRECT_DIRECTION,
        DIRECT_BRIGHTNESS,
    ]
}

/// LEDs on strip `port`.
pub(super) fn leds(port: u8) -> usize {
    if port < CHANNEL_1_PORTS {
        LEDS_24_PIN
    } else {
        LEDS_PER_PORT
    }
}

/// Strip `port`'s colours, one per LED: R, B, G (the controller's order), each within
/// [`MAX_LED_SUM`]; black for the entries a shorter strip has no LED for.
pub(super) fn colors(port: u8, leds: &[Rgb]) -> Vec<u8> {
    let mut b = Vec::with_capacity(2 + LEDS_PER_PORT * 3);
    b.extend([REPORT_ID, 0x30 | (port & 0x0F)]);
    for &c in leds {
        let c = cap(c, MAX_LED_SUM);
        b.extend([c.r, c.b, c.g]);
    }
    b.resize(b.len().max(2 + LEDS_PER_PORT * 3), 0);
    b
}

/// One bit per strip of a controller with `ports` strips: every strip on.
pub(super) fn all_ports(ports: u8) -> u16 {
    (1u16 << ports.min(MAX_PORTS)) - 1
}

/// Turns on the effects of the strips in `bitmap` (bit `p` for strip `p`).
pub(super) fn enable(bitmap: u16) -> [u8; 4] {
    let [hi, lo] = bitmap.to_be_bytes();
    [REPORT_ID, 0x2C, hi, lo]
}

/// The firmware version from the reply to [`firmware_request`] (input report, id
/// first): `None` unless it names the Strimer Plus (`E0 52 FF 40`); lian-li-linux's
/// formula on the fine-tune byte.
pub(super) fn parse_firmware(reply: &[u8]) -> Option<String> {
    let [_, 0xE0, 0x52, 0xFF, 0x40, fine, ..] = *reply else {
        return None;
    };
    let (hi, lo) = (i32::from(fine >> 4), i32::from(fine & 0x0F));
    let n = 10 * (hi + 1) + lo - 3;
    (lo <= 9 && n >= 0).then(|| format!("v{}.{}", n / 10, n % 10))
}

/// Strips on the second channel from the reply to [`ports_request`]: 4 or 6.
pub(super) fn parse_ports(reply: &[u8]) -> Option<u8> {
    match *reply {
        [_, n @ (4 | 6), ..] => Some(n),
        _ => None,
    }
}

/// Why `b` may not go out.
fn refused(b: &[u8], why: &str) -> String {
    let head: Vec<String> = b.iter().take(6).map(|x| format!("{x:02X}")).collect();
    format!(
        "refused to send {} ({} bytes): {why}",
        head.join(" "),
        b.len()
    )
}

/// The allow-list for a controller with `ports` strips: whether `out` is one of the
/// reports this driver builds. Checked right before the only write
/// ([`super::Link::send`]); everything else is refused, among it every effect but
/// static at lian-li-linux's direct-colour bytes, motherboard ARGB sync (mode
/// `40`, and the empty enable it goes with), single-strip enables, enables of
/// anything but every strip, colours of another length and strips the controller
/// doesn't have.
pub(super) fn allowed(ports: u8, out: Out<'_>) -> Result<(), String> {
    let ok = match out {
        Out::Output(b) => match *b {
            [REPORT_ID, cmd, ..] => {
                let port = cmd & 0x0F;
                (cmd & 0xF0) == 0x30 && port < ports && b.len() == 2 + LEDS_PER_PORT * 3
            }
            _ => false,
        },
        Out::Feature(b) => match *b {
            [REPORT_ID, 0x50, 0x00 | 0x01] => true,
            [REPORT_ID, cmd, ..]
                if b.len() == 6 && (cmd & 0xF0) == 0x10 && (cmd & 0x0F) < ports =>
            {
                *b == static_effect(cmd & 0x0F)
            }
            [REPORT_ID, 0x2C, _, _] => *b == enable(all_ports(ports)),
            _ => false,
        },
    };
    if ok {
        Ok(())
    } else {
        Err(refused(out_bytes(out), "not a report of this driver"))
    }
}

fn out_bytes(out: Out<'_>) -> &[u8] {
    match out {
        Out::Feature(b) | Out::Output(b) => b,
    }
}
