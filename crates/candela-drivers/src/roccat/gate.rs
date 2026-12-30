//! The allow-list (section 11 of `docs/protocols/roccat.md`). The port asks
//! [`Gate::check`] right before every write and [`Gate::check_read`] before every
//! read; there is no other way to the keyboard.
//!
//! What passes on generation 2, and nothing else:
//!
//! - **Reads** (GET_REPORT on the control collection) of the status 0x04, the
//!   information 0x09 and the switch 0x0E, each with its own length or with the
//!   9-byte buffer Windows may need (section 3). The active profile 0x05, which
//!   section 11 also allows, passes only where Candela needs it: on the Magma
//!   family with "Take over the saved effect" on (section 11.1). No input report
//!   is ever asked for: the port has no way to ask.
//! - **The switch**, exactly `0E 05 01 00 00` or `0E 05 00 00 00`.
//! - **The one stored-lighting report of section 11.1**, and only on the Magma
//!   family with the owner's option on, while software control is on: exactly
//!   `11 1A <profile> 0B 01 45 00 00 00`, fifteen zeros and the right checksum,
//!   profile 0 to 4, and not for the profile this gate already let one through
//!   for. Every other 0x11 is refused (another effect, speed, brightness or
//!   colour, another length, a wrong checksum, profile 5 and up, a per-key
//!   board), and so is every profile (0x05), page selector (0x04), reset (0x09
//!   written), key table, macro or setting, and every report of generation 1.
//! - **Colour reports** for this model: 65 bytes, a leading zero, `A1`, a report
//!   number from 1 to the model's count, the frame length in the first report's
//!   header (in the byte order its firmware wants) and zeros in the others',
//!   then colour only where section 9 places one of the model's LEDs. Only while
//!   software control is on: after Candela turned it on and until it turns it off.
//!
//! And on generation 1 (section 16.7), where report ids mean other things:
//!
//! - **Reads** of the status 0x04, 3 bytes (or 9).
//! - **The two switches**, exactly `15 00 00`, `15 00 01`, `13 08 00` and `13 08 01`
//!   with five zeros. Not the stored lighting 0x0D, not the reset `11 03 04`, and
//!   generation 2's switch 0x0E as little as its 0x15 and 0x13 pass above.
//! - **Whole frames**: seven reports of 65 bytes, each with its leading zero, the
//!   first with the header `A1 01 01 B4`, colour only where the model has an LED, and
//!   only while live colours are on.
//!
//! A gate made for an id that isn't one of the models in `models::MODELS` (every id
//! on section 2's never-open list) refuses everything.

use super::layout;
use super::models::{self, Model};
use super::models::Lighting;
use super::protocol::{
    self, INFO, INFO_LEN, LIVE, MARK, Out, PROFILE, PROFILE_LEN, PROFILES, PROGRAM, REPORT_LEN, STATUS, STATUS_LEN,
    STATUS_LEN_FIRST, STORED, STORED_LEN, SWITCH, SWITCH_LEN, WIDE_LEN,
};

/// What the keyboard may be sent and asked.
#[derive(Clone, Debug)]
pub(super) struct Gate {
    model: Option<&'static Model>,
    /// Where the frame length takes two bytes: high byte first. `None`: not known,
    /// so no frame passes.
    high_first: Option<bool>,
    /// Software control (live colours on generation 1) is on: Candela turned it on and
    /// hasn't turned it off since.
    on: bool,
    /// For each report of a frame, the offsets that may carry colour.
    lit: Vec<[bool; REPORT_LEN]>,
    /// The owner turned "Take over the saved effect" on (section 11.1); only ever
    /// true on the Magma family.
    take_over: bool,
    /// The profile this gate last let the stored-lighting report through for.
    replaced: Option<u8>,
}

impl Gate {
    /// The gate for the device with these USB ids (its real ones, not a device
    /// rule's).
    pub fn new(vid: u16, pid: u16) -> Self {
        let model = match models::never_open(vid, pid) {
            Some(_) => None,
            None => models::find(vid, pid),
        };
        let mut lit = Vec::new();
        if let Some(model) = model {
            lit = vec![[false; REPORT_LEN]; model.reports()];
            for led in layout::all_leds(model) {
                for (report, at) in protocol::places(model, led) {
                    if let Some(offsets) = lit.get_mut(report) {
                        offsets[at] = true;
                    }
                }
            }
        }
        Self {
            model,
            high_first: model.and_then(|m| protocol::high_first(m, None)),
            on: false,
            lit,
            take_over: false,
            replaced: None,
        }
    }

    /// The owner's "Take over the saved effect" option (section 11.1). It has no
    /// effect on a per-key board, whose stored lighting has another layout.
    pub fn set_take_over(&mut self, on: bool) {
        self.take_over = on && self.model.is_some_and(|m| matches!(m.lighting, Lighting::Zones { .. }));
    }

    /// The frame length's byte order, once the firmware told it.
    pub fn set_high_first(&mut self, high_first: bool) {
        if self.model.is_some_and(|m| m.long()) {
            self.high_first = Some(high_first);
        }
    }

    /// May feature report `id` be read into a buffer of `len` bytes?
    pub fn check_read(&self, id: u8, len: usize) -> Result<(), String> {
        let Some(model) = self.model else {
            return Err(format!("refused to read report {id:02X}: this device isn't one Candela drives"));
        };
        let own = match id {
            STATUS if model.first_generation() => STATUS_LEN_FIRST,
            _ if model.first_generation() => {
                return Err(format!("refused to read report {id:02X}: Candela reads only 04 of a first-generation keyboard"));
            }
            STATUS => STATUS_LEN,
            INFO => INFO_LEN,
            SWITCH => SWITCH_LEN,
            PROFILE if self.take_over => PROFILE_LEN,
            PROFILE => {
                return Err(format!(
                    "refused to read report {id:02X}: the active profile is read only on a Magma with \
                     Take over the saved effect on"
                ));
            }
            _ => return Err(format!("refused to read report {id:02X}: Candela reads only 04, 09 and 0E")),
        };
        if len == own || len == WIDE_LEN {
            Ok(())
        } else {
            Err(format!("refused to read report {id:02X} into {len} bytes: it has {own}"))
        }
    }

    /// May `out` be written now?
    pub fn check(&self, out: &Out) -> Result<(), String> {
        let Some(model) = self.model else {
            return Err(refused(out, "this device isn't one Candela drives"));
        };
        if model.first_generation() {
            return self.check_first(model, out);
        }
        match out {
            Out::Feature(bytes) => match bytes.as_slice() {
                [SWITCH, 0x05, 0x00 | 0x01, 0x00, 0x00] => Ok(()),
                [STORED, ..] => self.check_stored(out, bytes),
                _ => Err(refused(out, "the only feature report Candela writes is the switch, 0E 05 00 00 00 or 0E 05 01 00 00")),
            },
            Out::Output(bytes) => self.check_colour(model, out, bytes),
            Out::Whole(_) => Err(refused(out, "this keyboard's reports each have a header")),
        }
    }

    /// Generation 1 (section 16.7): its two switches, and whole frames while live
    /// colours are on.
    fn check_first(&self, model: &Model, out: &Out) -> Result<(), String> {
        let reports = match out {
            Out::Feature(bytes) => {
                return match bytes.as_slice() {
                    [PROGRAM, 0x00, 0x00 | 0x01] | [LIVE, 0x08, 0x00 | 0x01, 0, 0, 0, 0, 0] => Ok(()),
                    _ => Err(refused(out, "this keyboard gets only 15 00 and 13 08 with 00 or 01, then zeros")),
                };
            }
            Out::Output(_) => return Err(refused(out, "this keyboard's frames go out whole")),
            Out::Whole(reports) => reports,
        };
        if !self.on {
            return Err(refused(out, "live colours aren't on"));
        }
        let [high, low] = model.frame_len.to_be_bytes();
        if reports.len() != model.reports()
            || reports.iter().any(|r| r.len() != 1 + REPORT_LEN || r[0] != 0)
            || reports[0][1..5] != [MARK, 0x01, high, low]
        {
            return Err(refused(out, "a frame is seven reports of 64 bytes after a zero, the first with A1 01 01 B4"));
        }
        let bytes = reports.iter().zip(&self.lit).flat_map(|(r, lit)| r[1..].iter().zip(lit));
        match bytes.skip(model.header()).position(|(&b, &lit)| b != 0 && !lit) {
            Some(at) => Err(refused(out, &format!("colour byte {at} lights no LED the {} has", model.name))),
            None => Ok(()),
        }
    }

    /// Section 11.1: the one stored-lighting report, under all its conditions.
    fn check_stored(&self, out: &Out, bytes: &[u8]) -> Result<(), String> {
        if !self.take_over {
            return Err(refused(
                out,
                "the stored lighting is written only on a Magma with Take over the saved effect on",
            ));
        }
        if !self.on {
            return Err(refused(out, "software control isn't on"));
        }
        if bytes.len() != STORED_LEN {
            return Err(refused(out, "the Magma's stored lighting has 26 bytes"));
        }
        let profile = bytes[2];
        if profile >= PROFILES {
            return Err(refused(out, "profiles go from 0 to 4"));
        }
        if self.replaced == Some(profile) {
            return Err(refused(out, &format!("profile {profile} was written already")));
        }
        let Out::Feature(only) = protocol::dark_custom(profile) else {
            unreachable!("the stored lighting is a feature report")
        };
        if bytes != only.as_slice() {
            return Err(refused(
                out,
                &format!("the only stored lighting Candela writes is {} (dark custom, with its checksum)", hex(&only)),
            ));
        }
        Ok(())
    }

    fn check_colour(&self, model: &Model, out: &Out, bytes: &[u8]) -> Result<(), String> {
        if !self.on {
            return Err(refused(out, "software control isn't on"));
        }
        let [0x00, report @ ..] = bytes else {
            return Err(refused(out, "a colour report starts with a zero"));
        };
        if report.len() != REPORT_LEN {
            return Err(refused(out, "a colour report has 64 bytes after the zero"));
        }
        if report[0] != MARK {
            return Err(refused(out, "a colour report starts A1"));
        }
        let number = usize::from(report[1]);
        if number == 0 || number > model.reports() {
            return Err(refused(out, &format!("the {} takes reports 1 to {}", model.name, model.reports())));
        }
        let header = model.header();
        let expected: Vec<u8> = if number > 1 {
            vec![0; header - 2]
        } else if model.long() {
            let Some(high_first) = self.high_first else {
                return Err(refused(out, "the byte order of the frame length isn't known"));
            };
            let [low, high] = model.frame_len.to_le_bytes();
            if high_first { vec![high, low] } else { vec![low, high] }
        } else {
            vec![model.frame_len as u8]
        };
        if report[2..header] != expected[..] {
            return Err(refused(out, &format!("report {number}'s header must be A1 {number:02X} {}", hex(&expected))));
        }
        let lit = &self.lit[number - 1];
        if let Some(at) = (header..REPORT_LEN).find(|&at| report[at] != 0 && !lit[at]) {
            return Err(refused(
                out,
                &format!("offset {at} of report {number} lights no LED the {} has", model.name),
            ));
        }
        Ok(())
    }

    /// Notes what was written: the switch turns frames on and off; the stored
    /// lighting isn't let through again for the same profile.
    pub fn sent(&mut self, out: &Out) {
        if let Out::Feature(bytes) = out {
            match bytes.as_slice() {
                [SWITCH, 0x05, state, ..] | [LIVE, 0x08, state, ..] => self.on = *state == 0x01,
                [STORED, _, profile, ..] => self.replaced = Some(*profile),
                _ => {}
            }
        }
    }
}

/// Why `out` doesn't go out, with what it is.
fn refused(out: &Out, why: &str) -> String {
    match out {
        Out::Feature(bytes) => {
            let head = bytes.iter().take(4).map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(" ");
            format!("refused to send feature report {head} ({} bytes): {why}", bytes.len())
        }
        Out::Output(bytes) => {
            let head = bytes.iter().skip(1).take(4).map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(" ");
            format!("refused to send colour report {head} ({} bytes): {why}", bytes.len())
        }
        Out::Whole(reports) => format!("refused to send a frame of {} reports: {why}", reports.len()),
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(" ")
}
