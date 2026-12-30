//! The allow-list. Every control transfer is checked here right before it goes
//! out ([`super::wire::Wire`]); a request that is not one of description section
//! 6's forms for the model, with its exact type, request, value, index and length,
//! never reaches the device.
//!
//! On top of the requests themselves, a write must:
//! - come at least a second after the device was opened (section 7.1 step 6);
//! - start from a full-length read of the same block made since the last write to
//!   it, and send back exactly as many bytes as that read returned;
//! - change only the bytes and bits of the settings being set;
//! - leave alone what section 11 forbids: phantom power, the bytes and bits marked
//!   unknown, disputed or kept, the ClipGuard bits while the firmware is unknown,
//!   and every byte of a setting this version leaves out.
//!
//! The rest of section 11 (saves, commits, other blocks, vendor requests to class
//! models, alternate settings, resets, detaching drivers, update-mode ids) are
//! requests that simply aren't in the list, or calls the USB link never makes.

use std::collections::HashMap;
use std::time::Instant;

use super::models::{Firmware, MK2_NEW, Model, PRO_DESCRIBED};
use super::wire::{self, Setup, block, len};

pub struct Gate {
    model: Model,
    /// The bank of a form C model once known; the Dock MK.2 probes its two
    /// candidates until then, and nothing is written meanwhile.
    bank: Option<u8>,
    firmware: Option<Firmware>,
    /// The last full-length read of each block that may be written, by block
    /// number (the Neo's block is 0), until a write to it.
    fresh: HashMap<u16, Vec<u8>>,
    /// No write before this moment.
    writes_from: Instant,
}

impl Gate {
    pub fn new(model: Model, writes_from: Instant) -> Self {
        let bank = match model.banks() {
            [only] => Some(*only),
            _ => None,
        };
        Self { model, bank, firmware: None, fresh: HashMap::new(), writes_from }
    }

    pub fn bank(&self) -> Option<u8> {
        self.bank
    }

    /// The Dock MK.2's probe found its bank (kept until the device goes away).
    pub fn set_bank(&mut self, bank: u8) {
        if self.model.banks().contains(&bank) {
            self.bank = Some(bank);
        }
    }

    pub fn set_firmware(&mut self, firmware: Option<Firmware>) {
        self.firmware = firmware;
    }

    /// Every read the model may send now.
    pub fn reads(&self) -> Vec<Setup> {
        match self.model {
            Model::WaveXlr => vec![
                wire::class_read(block::ZERO, len::WAVE_XLR),
                wire::class_read(block::INFO, len::INFO_XLR),
            ],
            // Nor the XLR Dock's (section 14, question 18).
            Model::XlrDock => vec![wire::class_read(block::ZERO, len::DOCK_ASK)],
            Model::Wave3 => vec![
                wire::class_read(block::ZERO, len::WAVE3),
                wire::class_read(block::INFO, len::INFO_WAVE3),
                wire::wave3_gain_read(),
            ],
            // The Wave:1's information block isn't read: where its firmware sits
            // isn't described. Nor its feature unit, which section 6 lists for the
            // Wave:3 only (section 14, question 17).
            Model::Wave1 => vec![wire::class_read(block::ZERO, len::WAVE3)],
            Model::Neo => vec![wire::neo_read()],
            Model::Wave3Mk2 | Model::XlrMk2 | Model::DockMk2 => {
                let banks: Vec<u8> = match self.bank {
                    Some(b) => vec![b],
                    None => self.model.banks().to_vec(),
                };
                let mut out = Vec::new();
                for b in banks {
                    out.push(wire::vendor_read(b, block::SETTINGS, len::MK2_SETTINGS));
                    out.push(wire::vendor_read(b, block::LEVELS, len::MK2_HEADPHONES));
                    out.push(wire::vendor_read(b, block::MIX, len::MK2_MIX));
                }
                if let Some(b) = self.bank {
                    out.push(wire::vendor_read(b, block::ZERO, len::IDENTITY));
                    if self.model == Model::XlrMk2 {
                        out.push(wire::vendor_read(b, block::METERS, len::MK2_METERS));
                        out.push(wire::vendor_read(b, block::STATUS, len::MK2_STATUS));
                    }
                }
                out
            }
            Model::Pro => vec![
                wire::vendor_read(0x01, block::ZERO, len::IDENTITY),
                wire::vendor_read(0x01, block::SETTINGS, len::PRO_SETTINGS),
                wire::vendor_read(0x01, block::LEVELS, len::PRO_LEVELS),
            ],
        }
    }

    /// Every write the model may send now (before the length check against the
    /// block's last read).
    pub fn writes(&self) -> Vec<Setup> {
        match self.model {
            Model::WaveXlr => vec![wire::class_write(len::WAVE_XLR)],
            Model::XlrDock => vec![wire::class_write(len::DOCK_ASK), wire::class_write(len::DOCK_SHORT)],
            Model::Wave3 | Model::Wave1 => vec![wire::class_write(len::WAVE3)],
            Model::Neo => vec![wire::neo_write()],
            Model::Wave3Mk2 | Model::XlrMk2 | Model::DockMk2 => match self.bank {
                Some(b) => vec![
                    wire::vendor_write(b, block::SETTINGS, len::MK2_SETTINGS),
                    wire::vendor_write(b, block::LEVELS, len::MK2_HEADPHONES),
                    wire::vendor_write(b, block::MIX, len::MK2_MIX),
                ],
                None => Vec::new(),
            },
            Model::Pro => vec![
                wire::vendor_write(0x01, block::SETTINGS, len::PRO_SETTINGS),
                wire::vendor_write(0x01, block::LEVELS, len::PRO_LEVELS),
            ],
        }
    }

    pub fn check_read(&self, setup: &Setup) -> Result<(), String> {
        if self.reads().contains(setup) {
            Ok(())
        } else {
            Err(refused(setup, "not a read Candela makes on this model"))
        }
    }

    pub fn check_write(&self, setup: &Setup, data: &[u8], may_change: &[(usize, u8)]) -> Result<(), String> {
        if !self.writes().contains(setup) {
            return Err(refused(setup, "not a write Candela makes on this model"));
        }
        if Instant::now() < self.writes_from {
            return Err(refused(setup, "too soon after the device appeared"));
        }
        if data.len() != usize::from(setup.length) {
            return Err(refused(setup, "the data's length is not the request's"));
        }
        let Some(last) = self.fresh.get(&block_of(setup)) else {
            return Err(refused(setup, "the block was not read since it was last written"));
        };
        if last.len() != data.len() {
            return Err(refused(setup, "the block would not go back with the length it was read with"));
        }
        let key = block_of(setup);
        for &(at, mask) in may_change {
            if at >= data.len() || mask & self.forbidden(key, at) != 0 {
                return Err(refused(setup, &format!("byte {at} is not one Candela may change")));
            }
        }
        for (at, (new, old)) in data.iter().zip(last).enumerate() {
            let diff = new ^ old;
            if diff == 0 {
                continue;
            }
            let allowed = may_change.iter().filter(|(i, _)| *i == at).fold(0u8, |m, (_, b)| m | b);
            if diff & !allowed != 0 {
                return Err(refused(setup, &format!("byte {at} changes outside the setting being set")));
            }
            if diff & self.forbidden(key, at) != 0 {
                return Err(refused(setup, &format!("byte {at} holds something Candela never changes")));
            }
        }
        Ok(())
    }

    /// Keeps a full-length read of a block that may be written, for the next write.
    pub fn note_read(&mut self, setup: &Setup, reply: &[u8]) {
        // The read of a block a write goes to (the identity, information and
        // feature unit reads share no block with a write).
        let writable = self.writes().iter().any(|w| w.value == setup.value && w.index == setup.index);
        let full = match (self.model, setup.length) {
            // The XLR Dock is asked for 64 and its answer's length is the block's.
            (Model::XlrDock, len::DOCK_ASK) => {
                reply.len() == usize::from(len::DOCK_ASK) || reply.len() == usize::from(len::DOCK_SHORT)
            }
            _ => reply.len() == usize::from(setup.length),
        };
        if writable && full {
            self.fresh.insert(block_of(setup), reply.to_vec());
        }
    }

    /// After a write (or an attempt) the block must be read afresh.
    pub fn note_write(&mut self, setup: &Setup) {
        self.fresh.remove(&block_of(setup));
    }

    /// The bits of byte `at` of `block` that Candela never changes on this model,
    /// from section 11 and from the settings this version leaves out. This list
    /// doesn't depend on the settings table: a mistake there can't open these bits.
    pub fn forbidden(&self, block: u16, at: usize) -> u8 {
        const ALL: u8 = 0xFF;
        let fw = self.firmware;
        match (self.model, block) {
            // 6 phantom power; 2–3, 7–8 (a disputed low cut), 11, 27, 28 (gain lock),
            // 32 unknown or kept.
            (Model::WaveXlr, block::ZERO) => match at {
                2 | 3 | 6 | 7 | 8 | 11 | 27 | 28 | 32 => ALL,
                _ => 0,
            },
            // Only the gain, mute, headphone level and low impedance are the Dock's:
            // 6 is phantom power, the rest unknown (in a 64-byte block too).
            (Model::XlrDock, block::ZERO) => match at {
                0 | 1 | 4 | 9 | 10 | 33 => 0,
                _ => ALL,
            },
            // 2, 3, 6, 13–15 unknown or disputed.
            (Model::Wave3, block::ZERO) => match at {
                2 | 3 | 6 | 13..=15 => ALL,
                _ => 0,
            },
            // As the Wave:3, and its ClipGuard (5), headphone mute (9) and mix
            // (10–11) are not confirmed on the Wave:1.
            (Model::Wave1, block::ZERO) => match at {
                2 | 3 | 5 | 6 | 9..=11 | 13..=15 => ALL,
                _ => 0,
            },
            // 2, 3, 5, 6, 10–15 and 18 always read 0 and are unknown.
            (Model::Neo, block::ZERO) => match at {
                0 | 1 | 4 | 7 | 8 | 9 | 16 | 17 => 0,
                _ => ALL,
            },
            (Model::Wave3Mk2 | Model::XlrMk2 | Model::DockMk2, block::SETTINGS) => {
                self.input_forbidden(at, fw)
            }
            (Model::Wave3Mk2 | Model::XlrMk2 | Model::DockMk2, block::LEVELS) => match at {
                0 => 0,
                // Bit 1 is the low impedance of the two XLR models.
                1 if self.model != Model::Wave3Mk2 => !0x02,
                _ => ALL,
            },
            // Byte 0 is the mix; byte 4 is routing, the rest unknown.
            (Model::Wave3Mk2 | Model::XlrMk2 | Model::DockMk2, block::MIX) => match at {
                0 => 0,
                _ => ALL,
            },
            (Model::Pro, block::SETTINGS) => match at {
                0..=37 => self.input_forbidden(at, fw),
                38..=75 => self.input_forbidden(at - 38, fw),
                // Line In gain, and USB Aux level.
                76 | 79 => 0,
                // Bit 2 locks USB Aux, bit 3 Line In.
                77 => !0x0C,
                _ => ALL,
            },
            // Headphones 1, Headphones 2 and Line Out; the others read 0 (and the
            // low impedance bit is left out until tested).
            (Model::Pro, block::LEVELS) => match at {
                0 | 2 | 4 => 0,
                _ => ALL,
            },
            _ => ALL,
        }
    }

    /// One input's 38-byte structure on the MK.2 family and the Pro.
    fn input_forbidden(&self, at: usize, fw: Option<Firmware>) -> u8 {
        const ALL: u8 = 0xFF;
        let model = self.model;
        // The equaliser and the dynamics only where they run on the unit.
        let processing = model.processing_on_unit(fw);
        match at {
            0 => 0,
            1 => {
                // Bits 2–3 are unknown. Bit 1 is phantom power, except on the Wave:3
                // MK.2 where it is the low cut and bit 4 is never written.
                let unknown = 0x0C;
                let model_bits = match model {
                    Model::Wave3Mk2 => 0x10,
                    _ => 0x02,
                };
                // Bit 5 the expander, bit 7 the compressor: kept as read where the
                // dynamics don't run on the unit (section 14, question 19).
                let dynamics = if processing { 0 } else { 0xA0 };
                unknown | model_bits | dynamics
            }
            2 => !byte2_allowed(model, fw),
            // The expander's (3–9) and compressor's (11–17) own settings: whole bytes
            // on the MK.2 family where the dynamics run on the unit, and nowhere
            // else; the Pro's are left out (section 14, questions 28 and 29).
            3..=9 | 11..=17 => {
                if model.dynamics_settings(fw) {
                    0
                } else {
                    ALL
                }
            }
            // Voice tune strength.
            10 => 0,
            18..=37 if !processing => ALL,
            // Equaliser bands: in each flag byte only bit 0 (on) and bits 1–3 (the
            // type) are known; bits 4–5 are kept, 6–7 not described (section 14,
            // question 24).
            18 | 23 | 28 | 33 => 0xF0,
            19..=37 => 0,
            _ => ALL,
        }
    }
}

/// The bits of settings byte 2 Candela may change: the equaliser switch, and the
/// ClipGuard and gain-lock bits only once the firmware says which is which.
fn byte2_allowed(model: Model, fw: Option<Firmware>) -> u8 {
    let Some(version) = fw else { return 0 };
    let equaliser = if model.processing_on_unit(fw) { 0x01 } else { 0 };
    let clipguard = match model {
        // From 1.0.15 bits 3–4 are ClipGuard's mode and bit 2 the gain lock.
        Model::XlrMk2 | Model::DockMk2 if version >= MK2_NEW => 0x18 | 0x04,
        // Before, bit 2 set is ClipGuard off, and switching it on clears 3–4 too.
        Model::XlrMk2 | Model::DockMk2 => 0x1C,
        Model::Wave3Mk2 => 0x04,
        Model::Pro if version == PRO_DESCRIBED => 0x04,
        _ => 0,
    };
    equaliser | clipguard
}

/// The block a request is about (the Neo has one, number 0).
fn block_of(setup: &Setup) -> u16 {
    setup.value
}

fn refused(setup: &Setup, why: &str) -> String {
    format!("{setup}: {why}")
}
