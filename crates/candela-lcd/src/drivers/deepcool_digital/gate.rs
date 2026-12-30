//! The allow-list. Every message this driver writes passes [`Gate::check`] first,
//! in [`super::Port::send`], the only place it writes; whatever the gate doesn't
//! know is refused before anything goes out. It lets through the messages of
//! section 6 in the form of the display's own variant, and nothing else:
//!
//! - A: 64 bytes, `10 mm bb h t o aa` with mode 13, 23 or 4C, a bar of 1 to 10,
//!   digits of 0 to 9, alarm 00 or 01, then zeros. A-SE: the same message without
//!   the report id, 65 bytes with 00 in front.
//! - G: 64 bytes, `10 mm 00 t o aa`, mode 13 or 4C (no °F), then zeros; never
//!   `10 13 00 00 00 00`, the temperature message with zeros that DeepCool's app
//!   sends the AG as its start message (section 11).
//! - C: 64 bytes, two displays of mode, bar and three digits, then zeros.
//! - L, P, Q, H and M: 64 bytes, `10 68 01`, the unit's own kind byte and its
//!   variant's length byte, command 01, the constants of 4.5 to 4.7, a unit byte of
//!   00 or 01, temperatures as whole degrees from 0 to 999, loads up to 100, H's
//!   pages 02 to 06 only and its unused byte 00, M's dot bytes without bit 08; the
//!   checksum of section 5, the end byte 16, then zeros.
//! - T: 00, the text of 4.10 (load 0 to 100, temperature 0 to 999, no leading
//!   zeros, `,0,0,`, unit C or F, CR LF), zeros up to the case's report length.
//!
//! So none of section 11 can pass: no `AA` or `FF` mode, none of the LD's start
//! messages (kind 01 with command 02 or 03), no page 00 or 01, no `S` in the text,
//! no other mode, kind, command, page or length byte or other length, and never
//! reports 2 to 5 of the descriptor (2.2): the first byte is 10 on report-id forms
//! and 00 on the two without. Nothing at all goes to an id that section 2.1 doesn't
//! list or that sections 2.1 and 2.4 keep closed, even with a made-up form.

use super::messages::{END, FRAME_CONSTANT, LEN, SHOW, START, checksum, mode};
use super::models::{self, Form, REPORT_ID, TEXT_MAX, Variant};

/// Why a message was refused, with its first bytes.
fn refused(msg: &[u8], why: &str) -> String {
    let head: Vec<String> = msg.iter().take(8).map(|b| format!("{b:02X}")).collect();
    format!(
        "refused to send {} ({} bytes): {why}",
        head.join(" "),
        msg.len()
    )
}

/// Whether every byte from `from` on is zero.
fn zeros(msg: &[u8], from: usize) -> bool {
    msg.iter().skip(from).all(|&b| b == 0)
}

/// A digit byte: 0 to 9 (4.11).
fn digit(b: u8) -> bool {
    b <= 9
}

/// A bar: 1 to 10 lit segments (4.1).
fn bar(b: u8) -> bool {
    (1..=10).contains(&b)
}

/// A framed temperature: a big-endian float of whole degrees from 0 to 999 (4.4,
/// section 8).
fn whole_degrees(b: &[u8]) -> bool {
    let Ok(bytes) = <[u8; 4]>::try_from(b) else {
        return false;
    };
    let t = f32::from_be_bytes(bytes);
    t.is_finite() && t.is_sign_positive() && t <= 999.0 && t.fract() == 0.0
}

/// A number written in decimal digits without leading zeros, at most `max`.
fn plain_number(text: &str, max: u32) -> bool {
    !text.is_empty()
        && text.len() <= 3
        && text.bytes().all(|b| b.is_ascii_digit())
        && (text == "0" || !text.starts_with('0'))
        && text.parse::<u32>().is_ok_and(|v| v <= max)
}

/// What may go out to one display.
#[derive(Clone, Copy, Debug)]
pub struct Gate {
    form: Form,
}

impl Gate {
    pub fn new(form: Form) -> Self {
        Gate { form }
    }

    /// Lets `msg` (as written, report id or 00 first) through, or says why not.
    pub fn check(&self, msg: &[u8]) -> Result<(), String> {
        let f = self.form;
        if let Some(why) = models::never_opened(f.vid, f.pid) {
            return Err(refused(
                msg,
                &format!("{:04x}:{:04x} is never written to: {why}", f.vid, f.pid),
            ));
        }
        let Some(model) = models::find(f.vid, f.pid) else {
            return Err(refused(msg, "the device isn't a display of section 2.1"));
        };
        // The form must be the model's: A-SE only on a variant-A id, the kind and
        // the watts of its own row.
        let variant_fits = match f.variant {
            Variant::ASe => model.variant == Variant::A,
            v => model.variant == v,
        };
        if !variant_fits || f.kind != model.kind || f.watts != model.watts {
            return Err(refused(
                msg,
                "the form doesn't match the display's row of section 2.1",
            ));
        }
        if matches!(msg.first(), Some(2..=5)) {
            return Err(refused(
                msg,
                "reports 2 to 5 of the descriptor are never written (2.2)",
            ));
        }
        match f.variant {
            Variant::A => self.digits_a(msg, REPORT_ID, LEN),
            Variant::ASe => self.digits_a(msg, 0x00, 1 + LEN),
            Variant::G => self.digits_g(msg),
            Variant::C => self.digits_c(msg),
            Variant::L | Variant::P | Variant::Q | Variant::H | Variant::M => self.framed(msg),
            Variant::T => self.text(msg),
        }
    }

    /// A (and A-SE, with `first` 00 and 65 bytes): mode, bar, three digits, alarm.
    fn digits_a(&self, m: &[u8], first: u8, len: usize) -> Result<(), String> {
        if m.len() != len || m[0] != first {
            return Err(refused(
                m,
                &format!("this display takes {len} bytes starting with {first:02X}"),
            ));
        }
        if !matches!(m[1], mode::CELSIUS | mode::FAHRENHEIT | mode::LOAD) {
            return Err(refused(m, "the mode must be 13, 23 or 4C"));
        }
        if !bar(m[2]) || !m[3..6].iter().all(|&d| digit(d)) || m[6] > 1 || !zeros(m, 7) {
            return Err(refused(
                m,
                "a bar of 1 to 10, digits of 0 to 9, alarm 00 or 01, then zeros",
            ));
        }
        Ok(())
    }

    /// G: mode (no °F), an unused 00, two digits, alarm.
    fn digits_g(&self, m: &[u8]) -> Result<(), String> {
        if m.len() != LEN || m[0] != REPORT_ID {
            return Err(refused(m, "this display takes 64 bytes starting with 10"));
        }
        if !matches!(m[1], mode::CELSIUS | mode::LOAD) {
            return Err(refused(m, "the mode must be 13 or 4C (no °F sign)"));
        }
        if m[2] != 0 || !digit(m[3]) || !digit(m[4]) || m[5] > 1 || !zeros(m, 6) {
            return Err(refused(
                m,
                "00, two digits of 0 to 9, alarm 00 or 01, then zeros",
            ));
        }
        if m[1..6] == [mode::CELSIUS, 0, 0, 0, 0] {
            return Err(refused(
                m,
                "this is the start message DeepCool's app sends the AG, a temperature \
                 message with zeros (section 11)",
            ));
        }
        Ok(())
    }

    /// C: two displays of mode, bar and three digits; no alarm.
    fn digits_c(&self, m: &[u8]) -> Result<(), String> {
        if m.len() != LEN || m[0] != REPORT_ID {
            return Err(refused(m, "this display takes 64 bytes starting with 10"));
        }
        for at in [1, 6] {
            if !matches!(m[at], mode::CELSIUS | mode::FAHRENHEIT | mode::LOAD)
                || !bar(m[at + 1])
                || !m[at + 2..at + 5].iter().all(|&d| digit(d))
            {
                return Err(refused(
                    m,
                    "each display: mode 13, 23 or 4C, a bar of 1 to 10, digits of 0 to 9",
                ));
            }
        }
        if !zeros(m, 11) {
            return Err(refused(m, "zeros after the second display"));
        }
        Ok(())
    }

    /// L, P, Q, H and M: the frame of 4.4 around the payload of the variant.
    fn framed(&self, m: &[u8]) -> Result<(), String> {
        let f = self.form;
        let Some(n) = f.variant.length() else {
            return Err(refused(m, "not a framed display"));
        };
        let n = usize::from(n);
        if m.len() != LEN {
            return Err(refused(m, "framed messages are 64 bytes"));
        }
        if m[..6] != [REPORT_ID, START, FRAME_CONSTANT, f.kind, n as u8, SHOW] {
            return Err(refused(
                m,
                &format!(
                    "the frame must be 10 68 01 {:02X} {n:02X} 01 for this display",
                    f.kind
                ),
            ));
        }
        if m[5 + n] != checksum(&m[1..5 + n]) || m[6 + n] != END || !zeros(m, 7 + n) {
            return Err(refused(
                m,
                "the checksum of section 5, the end byte 16, then zeros",
            ));
        }
        let unit = |at: usize| m[at] <= 1;
        let load = |at: usize| m[at] <= 100;
        let temp = |at: usize| whole_degrees(&m[at..at + 4]);
        let fields_ok = match f.variant {
            Variant::L => m[6..8] == [0x02, 0x05] && unit(10) && temp(11) && load(15),
            Variant::P => m[6..8] == [0x02, 0x08] && unit(10) && temp(11) && load(15),
            Variant::Q => m[6] == 0x02 && unit(9) && temp(10) && load(14),
            Variant::H => {
                (0x02..=0x06).contains(&m[6])
                    && unit(9)
                    && temp(10)
                    && load(14)
                    && temp(21)
                    && load(25)
                    && temp(30)
                    && load(34)
                    && m[39] == 0
            }
            Variant::M => m[6..34].iter().all(|&d| d & 0x08 == 0),
            _ => false,
        };
        if !fields_ok {
            return Err(refused(
                m,
                "a constant, page, unit, temperature, load or dot byte is outside section 4",
            ));
        }
        Ok(())
    }

    /// T: 00, the text of 4.10, zeros up to the case's report length.
    fn text(&self, m: &[u8]) -> Result<(), String> {
        let len = self.form.text_len;
        if len < TEXT_MAX || m.len() != 1 + len || m[0] != 0x00 {
            return Err(refused(
                m,
                &format!("this case takes 00 and its {len}-byte report"),
            ));
        }
        let body = &m[1..];
        let end = body.iter().rposition(|&b| b != 0).map_or(0, |i| i + 1);
        let ok = std::str::from_utf8(&body[..end])
            .ok()
            .and_then(|t| t.strip_prefix("HLXDATA("))
            .and_then(|t| t.strip_suffix(")\r\n"))
            .is_some_and(|inner| {
                let parts: Vec<&str> = inner.split(',').collect();
                matches!(parts.as_slice(), [load, temp, "0", "0", "C" | "F"]
                    if plain_number(load, 100) && plain_number(temp, 999))
            });
        if !ok {
            return Err(refused(
                m,
                "the text must be HLXDATA(load,temperature,0,0,C or F) with CR LF",
            ));
        }
        Ok(())
    }
}
