//! What goes to a mouse (sections 17.3 and 17.9 of `docs/protocols/roccat.md`), and
//! the allow-list it all passes ([`Gate`]). Nothing here sends; the port in `mod.rs`
//! does, after the gate let it through.
//!
//! What the gate passes, and nothing else:
//!
//! - **Kone AIMO, AIMO 16K, Kone Pro, Burst Core, Burst Pro:** the switch, exactly
//!   `0E 06 01 01 00 FF` or `0E 06 01 00 00 FF`; their frame, `0D` with its length and
//!   colour only where one of the model's LEDs is (the AIMO's fourth byte of each LED
//!   00), only while the switch is on. Reads: on the AIMO and AIMO 16K the two of the
//!   first source's sequence (17.4), report 0 and 0x0D, 3 bytes each; none on the
//!   others.
//! - **Kone XTD:** its live colour, `10 10 02 01` and twelve colour bytes, and O's
//!   give-back, `10 10 00 FF` and twelve zeros. Reads: the status 0x04, 3 bytes.
//!
//! So everything of 17.7 is refused: the stored profiles (0x06), buttons and macros
//! (0x07, 0x08), every page selector (0x04 written), the device state `0E 03 01`, the
//! memory and firmware reports (the Kova's 0x0D of 1028 bytes, 0x1A, 0x1B, 0x1C), 0x09
//! and 0x0F written, the Burst Pro Air's 0x06 and the profile choice (0x05 written).
//! Of report 0x10 only the XTD's two forms pass, on the XTD alone; the Kova layout's
//! (R's messages for the shift key, its lock, the aim key and Talk FX, `10 10 FF FF
//! FF 00` among them) are refused on every mouse. A gate for a mouse `super::find`
//! doesn't know refuses everything.

use super::Kind;
use crate::roccat::protocol::STATUS;
use candela_core::Rgb;

/// The live switch of every mouse but the XTD: 6 bytes, report id included.
pub(super) const SWITCH: u8 = 0x0E;
pub(super) const SWITCH_LEN: usize = 6;
/// A frame of the AIMO family, the Kone Pro and the Burst.
pub(super) const FRAME: u8 = 0x0D;
/// The AIMO's frame: `0D 2E` and 11 LEDs of four bytes.
pub(super) const AIMO_LEN: usize = 46;
pub(super) const AIMO_LEDS: usize = 11;
/// The frame of the Kone Pro and the Burst: `0D 0B`, red, green, blue per LED, zeros.
pub(super) const SHORT_LEN: usize = 11;
/// The Kone XTD's live colour: `10 10 02 01` and four zones.
pub(super) const LIVE: u8 = 0x10;
pub(super) const LIVE_LEN: usize = 16;
pub(super) const XTD_ZONES: usize = 4;
/// The first source's reads around the AIMO's frames (17.4): report 0 before the
/// switch, 0x0D after each frame, 3 bytes each.
pub(super) const FIRST: u8 = 0x00;
pub(super) const LOOK_LEN: usize = 3;
/// The XTD's status: 3 bytes (17.3).
pub(super) const STATUS_LEN: usize = 3;

/// The switch: on, the mouse shows the colours of the frames; off, its own lighting.
pub(super) fn switch(on: bool) -> Vec<u8> {
    vec![SWITCH, SWITCH_LEN as u8, 0x01, u8::from(on), 0x00, 0xFF]
}

/// The report that shows `colours`, one per LED in frame order (17.6).
pub(super) fn frame(kind: Kind, colours: &[Rgb]) -> Vec<u8> {
    match kind {
        Kind::Aimo => {
            let mut out = vec![0; AIMO_LEN];
            out[..2].copy_from_slice(&[FRAME, AIMO_LEN as u8]);
            for (at, c) in out[2..].chunks_exact_mut(4).zip(colours) {
                at[..3].copy_from_slice(&[c.r, c.g, c.b]);
            }
            out
        }
        Kind::Short(leds) => {
            let mut out = vec![0; SHORT_LEN];
            out[..2].copy_from_slice(&[FRAME, SHORT_LEN as u8]);
            for (at, c) in out[2..].chunks_exact_mut(3).zip(colours.iter().take(usize::from(leds))) {
                at.copy_from_slice(&[c.r, c.g, c.b]);
            }
            out
        }
        Kind::Xtd => {
            let mut out = vec![0; LIVE_LEN];
            out[..4].copy_from_slice(&[LIVE, LIVE_LEN as u8, 0x02, 0x01]);
            for (at, c) in out[4..].chunks_exact_mut(3).zip(colours.iter().take(XTD_ZONES)) {
                at.copy_from_slice(&[c.r, c.g, c.b]);
            }
            out
        }
    }
}

/// The XTD's give-back (O's form): the mouse plays its own lighting again.
pub(super) fn give_back() -> Vec<u8> {
    let mut out = vec![0; LIVE_LEN];
    out[..4].copy_from_slice(&[LIVE, LIVE_LEN as u8, 0x00, 0xFF]);
    out
}

/// The feature reports the collection Candela talks to must declare, with their
/// lengths, report id included (17.2).
pub(super) fn needs(kind: Kind) -> &'static [(u8, usize)] {
    match kind {
        Kind::Aimo => &[(SWITCH, SWITCH_LEN), (FRAME, AIMO_LEN)],
        Kind::Short(_) => &[(SWITCH, SWITCH_LEN), (FRAME, SHORT_LEN)],
        Kind::Xtd => &[(LIVE, LIVE_LEN)],
    }
}

/// The reads Candela makes, with their buffers' lengths (17.3, 17.4).
fn reads(kind: Kind) -> &'static [(u8, usize)] {
    match kind {
        Kind::Aimo => &[(FIRST, LOOK_LEN), (FRAME, LOOK_LEN)],
        Kind::Short(_) => &[],
        Kind::Xtd => &[(STATUS, STATUS_LEN)],
    }
}

/// What a mouse may be sent and asked.
#[derive(Clone, Debug)]
pub(super) struct Gate {
    /// `None`: not a mouse Candela drives, and nothing passes.
    kind: Option<Kind>,
    /// The switch is on: Candela turned it on and hasn't turned it off since.
    on: bool,
}

impl Gate {
    pub fn new(kind: Option<Kind>) -> Self {
        Self { kind, on: false }
    }

    /// May feature report `id` be read into a buffer of `len` bytes?
    pub fn check_read(&self, id: u8, len: usize) -> Result<(), String> {
        let Some(kind) = self.kind else {
            return Err(format!("refused to read report {id:02X}: this device isn't one Candela drives"));
        };
        if reads(kind).contains(&(id, len)) {
            Ok(())
        } else {
            Err(format!("refused to read report {id:02X} into {len} bytes: not one of this mouse's reads"))
        }
    }

    /// May `bytes` (a feature report, id first) be written now?
    pub fn check(&self, bytes: &[u8]) -> Result<(), String> {
        let Some(kind) = self.kind else {
            return Err(refused(bytes, "this device isn't one Candela drives"));
        };
        match kind {
            Kind::Xtd if bytes.len() == LIVE_LEN && bytes[..4] == [LIVE, LIVE_LEN as u8, 0x02, 0x01] => Ok(()),
            Kind::Xtd if bytes == give_back() => Ok(()),
            Kind::Xtd => Err(refused(bytes, "this mouse takes only 10 10 02 01 with its colours and 10 10 00 FF")),
            _ if bytes == switch(true) || bytes == switch(false) => Ok(()),
            _ if bytes.first() == Some(&FRAME) => self.check_frame(kind, bytes),
            _ => Err(refused(bytes, "this mouse takes only 0E 06 01 00 00 FF, 0E 06 01 01 00 FF and its frames")),
        }
    }

    fn check_frame(&self, kind: Kind, bytes: &[u8]) -> Result<(), String> {
        let (len, lit) = match kind {
            Kind::Aimo => (AIMO_LEN, 2 + 4 * AIMO_LEDS),
            Kind::Short(leds) => (SHORT_LEN, 2 + 3 * usize::from(leds)),
            Kind::Xtd => unreachable!("the XTD has no frame of this kind"),
        };
        if bytes.len() != len || bytes[1] != len as u8 {
            return Err(refused(bytes, &format!("this mouse's frame is 0D {len:02X}, {len} bytes")));
        }
        if !self.on {
            return Err(refused(bytes, "the switch isn't on"));
        }
        // The AIMO's fourth byte of each LED is 00, as the first source sends it.
        let dark = |at: usize| at >= lit || (kind == Kind::Aimo && (at - 2) % 4 == 3);
        match (2..len).find(|&at| dark(at) && bytes[at] != 0) {
            Some(at) => Err(refused(bytes, &format!("byte {at} lights nothing this mouse has"))),
            None => Ok(()),
        }
    }

    /// Notes what was written: the switch turns frames on and off.
    pub fn sent(&mut self, bytes: &[u8]) {
        if bytes == switch(true) {
            self.on = true;
        } else if bytes == switch(false) {
            self.on = false;
        }
    }
}

/// Why `bytes` don't go out, with their first bytes.
fn refused(bytes: &[u8], why: &str) -> String {
    let head = bytes.iter().take(4).map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(" ");
    format!("refused to send feature report {head} ({} bytes): {why}", bytes.len())
}
