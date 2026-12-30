//! The allow-list. Every report this driver sends passes [`Gate::check`] right
//! before it goes out (`Port::send`, the only place that writes), and nothing else
//! reaches a controller.
//!
//! It lets out the requests of section 6 in the shapes this driver builds them,
//! with the slot codes, masks and outputs section 9 gives the controller's
//! variant, and nothing else:
//!
//! - the identification `CC 60` at any time, and on the IT5711 the second block
//!   `CC 61`;
//! - everything else only once the identification checked out ([`Gate::arm`]), so
//!   a controller whose block doesn't check out gets nothing but the request for
//!   it (section 7.1);
//! - a slot's clear, its static colour (with its own bit as the mask, or code 0x20
//!   with every slot's bits), and the colour cycle of section 6 for every slot at
//!   once;
//! - an apply of slots the variant has, never with mask 0 (section 7.3);
//! - the per-LED switch with the bits of the variant's outputs that may get per-LED
//!   data only (never bit 2), or no bits;
//! - per-LED data for the outputs the controller's layout can drive, up to the
//!   LEDs Candela allows on each (the range the controller reports and section 8's
//!   limits).
//!
//! Section 11 is refused because none of it is in this list: the save (0x5E), the
//! persistent-lighting switch (0x47), the calibration (0x33), the LED-count range
//! (0x34), the Dynamic Lighting switch (0x48), the beat switch (0x31), the Gen2
//! scan and its result (0x38–0x3F), every other command byte, and anything that
//! isn't report 0xCC (report 0x5A of the usage-0x10 collection among them).

use super::layout::{Output, Variant};
use super::messages::{
    APPLY, BRIGHTNESS_FULL, COLOUR_CYCLE, COLOUR_CYCLE_AT, EFFECT_COLOUR_CYCLE, EFFECT_STATIC,
    EVERY_SLOT, IDENTIFY, LEDS_PER_MESSAGE, LEN, PER_LED_SWITCH, REPORT_ID, SECOND_BLOCK,
};
use std::fmt::Write as _;

/// Why a report was refused, with its first bytes.
fn refused(report: &[u8], why: &str) -> String {
    let mut hex = String::new();
    for b in report.iter().take(8) {
        let _ = write!(hex, "{b:02X} ");
    }
    format!("not on the allow-list ({why}): {}…", hex.trim_end())
}

/// A controller's allow-list: its variant, and what its identification allows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Gate {
    variant: Variant,
    /// The identification (and on the IT5711 the second block) checked out.
    armed: bool,
    /// The most LEDs each output may get (by [`Output::index`]); 0: none.
    limits: [u16; 6],
}

impl Gate {
    /// A gate for a controller of `variant` that isn't identified yet: only the
    /// identification requests pass.
    pub(super) fn new(variant: Variant) -> Self {
        Self {
            variant,
            armed: false,
            limits: [0; 6],
        }
    }

    /// The identification checked out: lighting messages pass, per-LED data up to
    /// `limits` LEDs per output (by [`Output::index`]) on the variant's outputs.
    pub(super) fn arm(&mut self, limits: [u16; 6]) {
        self.armed = true;
        self.limits = [0; 6];
        for &o in self.variant.outputs() {
            self.limits[o.index()] = limits[o.index()];
        }
    }

    /// Back to the identification requests only, while the controller is
    /// identified again (after a wake, section 7.6).
    pub(super) fn disarm(&mut self) {
        self.armed = false;
        self.limits = [0; 6];
    }

    /// The most LEDs per-LED data may reach on `output` now; 0: none.
    pub(super) fn limit(&self, output: Output) -> u16 {
        self.limits[output.index()]
    }

    /// The per-LED switch bits that may be set: those of the outputs that may get
    /// per-LED data.
    fn switch_bits(&self) -> u8 {
        self.variant
            .outputs()
            .iter()
            .filter(|&&o| self.limit(o) > 0)
            .fold(0, |bits, o| bits | o.switch_bit())
    }

    /// Lets `report` out (report id first, as hidapi takes it), or says why not.
    pub(super) fn check(&self, report: &[u8]) -> Result<(), String> {
        if report.len() != LEN {
            return Err(refused(report, "not 64 bytes"));
        }
        if report[0] != REPORT_ID {
            return Err(refused(report, "not feature report 0xCC"));
        }
        let zero_from = |at: usize| report[at..].iter().all(|&b| b == 0);
        let command = report[1];
        let ok = match command {
            IDENTIFY => zero_from(2),
            SECOND_BLOCK => self.variant == Variant::B && zero_from(2),
            _ if !self.armed => {
                return Err(refused(report, "the identification hasn't checked out"));
            }
            APPLY => {
                let mask = mask(report);
                mask != 0 && mask & !self.variant.all_slots() == 0 && zero_from(6)
            }
            PER_LED_SWITCH => report[2] & !self.switch_bits() == 0 && zero_from(3),
            _ => {
                if let Some(slot) = self.variant.slot_of(command) {
                    self.slot_message(slot, report)
                } else if let Some(output) = Output::from_byte(command) {
                    self.per_led(output, report)
                } else {
                    return Err(refused(report, "a command section 6 doesn't list"));
                }
            }
        };
        if ok {
            Ok(())
        } else {
            Err(refused(report, "not in the shape section 6 gives it"))
        }
    }

    /// A slot's clear, static colour or colour cycle (section 6).
    fn slot_message(&self, slot: u8, m: &[u8]) -> bool {
        let zero = |range: std::ops::Range<usize>| m[range].iter().all(|&b| b == 0);
        if zero(2..LEN) {
            return true;
        }
        let mask = mask(m);
        let every = m[1] == EVERY_SLOT && mask == self.variant.all_slots();
        let own = mask == 1 << slot;
        if !(own || every) || !zero(6..11) {
            return false;
        }
        match m[11] {
            EFFECT_STATIC => m[12] == BRIGHTNESS_FULL && m[13] == 0 && zero(17..LEN),
            EFFECT_COLOUR_CYCLE => {
                every
                    && m[COLOUR_CYCLE_AT..COLOUR_CYCLE_AT + COLOUR_CYCLE.len()] == COLOUR_CYCLE
                    && zero(COLOUR_CYCLE_AT + COLOUR_CYCLE.len()..LEN)
            }
            _ => false,
        }
    }

    /// Per-LED data: whole LEDs, at most 19, within the output's limit (4.7).
    fn per_led(&self, output: Output, m: &[u8]) -> bool {
        let limit = usize::from(self.limits[output.index()]);
        let offset = usize::from(u16::from_le_bytes([m[2], m[3]]));
        let count = usize::from(m[4]);
        limit > 0
            && count > 0
            && count.is_multiple_of(3)
            && count <= 3 * LEDS_PER_MESSAGE
            && offset.is_multiple_of(3)
            && offset / 3 + count / 3 <= limit
            && m[5 + count..].iter().all(|&b| b == 0)
    }
}

/// Bytes 2–5: a slot mask, little-endian.
fn mask(m: &[u8]) -> u32 {
    u32::from_le_bytes([m[2], m[3], m[4], m[5]])
}
