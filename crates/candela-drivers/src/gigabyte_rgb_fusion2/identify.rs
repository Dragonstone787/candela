//! The identification block (section 4.2) and the IT5711's second block (4.3):
//! the checks of section 5, and what Candela reads from them.

use super::layout::Output;
use super::messages::{LEN, REPORT_ID};

/// The IT8297 answers with 0x00 in byte 0 instead of 0xCC (section 3).
const REPORT_ID_IT8297: u8 = 0x00;
/// Byte 1 of every published block; liquidctl refuses anything else (4.2).
const PRODUCT_MARKER: u8 = 0x01;
/// The controller's name: bytes 12–39, ASCII, zero-terminated.
const NAME: std::ops::Range<usize> = 12..40;

/// Flag bit 1 of byte 11 (4.2): the firmware has Windows' Dynamic Lighting
/// (LampArray) mode. Bit 0, persistent lighting, matters only to the save Candela
/// never sends.
const FLAG_DYNAMIC_LIGHTING: u8 = 0x02;

/// What the identification block says (section 4.2), once it checked out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Block {
    /// Byte 2: 0 for the board's main controller, 1 for a second one.
    pub controller: u8,
    /// Bytes 4–7, shown as a.b.c.d.
    pub firmware: [u8; 4],
    /// Bytes 8 and 9: the LED-count range codes, low nibble first (9.6).
    pub ranges: [u8; 2],
    /// Byte 11.
    pub flags: u8,
    /// Bytes 12–39: "IT5702-GIGABYTE V1.0.10.0".
    pub name: String,
    /// The byte-order words of outputs 0x58 and 0x59 (bytes 44–51).
    pub words: [[u8; 4]; 2],
    /// Bytes 56–59, little-endian: 0x57020100 on an IT5702.
    pub chip_id: u32,
}

fn word(raw: &[u8], at: usize) -> [u8; 4] {
    [raw[at], raw[at + 1], raw[at + 2], raw[at + 3]]
}

impl Block {
    /// Reads a block and checks it as section 5 says: byte 0 is 0xCC or 0x00,
    /// byte 1 is 0x01, and the name is printable ASCII starting with "IT". Anything
    /// past byte 63 is ignored.
    pub(super) fn parse(raw: &[u8]) -> Result<Block, String> {
        if raw.len() < LEN {
            return Err(format!(
                "the identification block has {} bytes, not 64",
                raw.len()
            ));
        }
        if raw[0] != REPORT_ID && raw[0] != REPORT_ID_IT8297 {
            return Err(format!(
                "the identification block starts with {:02X}, not CC or 00",
                raw[0]
            ));
        }
        if raw[1] != PRODUCT_MARKER {
            return Err(format!(
                "the identification block's byte 1 is {:02X}, not 01",
                raw[1]
            ));
        }
        let field = &raw[NAME];
        let name = &field[..field.iter().position(|&b| b == 0).unwrap_or(field.len())];
        if !name.iter().all(|b| (0x20..=0x7E).contains(b)) || !name.starts_with(b"IT") {
            return Err(format!(
                "the identification block names no ITE controller ({})",
                String::from_utf8_lossy(name)
            ));
        }
        Ok(Block {
            controller: raw[2],
            firmware: word(raw, 4),
            ranges: [raw[8], raw[9]],
            flags: raw[11],
            name: String::from_utf8_lossy(name).into_owned(),
            words: [word(raw, 44), word(raw, 48)],
            chip_id: u32::from_le_bytes(word(raw, 56)),
        })
    }

    /// The firmware version as the description writes it: "1.0.10.0".
    pub(super) fn version(&self) -> String {
        let [a, b, c, d] = self.firmware;
        format!("{a}.{b}.{c}.{d}")
    }

    /// The IT5711's firmware series (byte 7) and its revision (byte 6), for the
    /// built-in strips (9.7).
    pub(super) fn series(&self) -> (u8, u8) {
        (self.firmware[3], self.firmware[2])
    }

    /// The range code of a header output (9.6); built-in strips have none.
    pub(super) fn range_code(&self, output: Output) -> Option<u8> {
        let [low, high] = self.ranges;
        match output {
            Output::Header1 => Some(low & 0x0F),
            Output::Header2 => Some(low >> 4),
            Output::Header3 => Some(high & 0x0F),
            Output::Header4 => Some(high >> 4),
            Output::Strip1 | Output::Strip2 => None,
        }
    }

    /// Flag bit 1: the firmware has Windows' Dynamic Lighting (LampArray) mode.
    pub(super) fn dynamic_lighting(&self) -> bool {
        self.flags & FLAG_DYNAMIC_LIGHTING != 0
    }

    /// The chip's name as the block gives it: "IT5702", "IT8297BX".
    pub(super) fn chip_name(&self) -> &str {
        self.name.split(['-', ' ']).next().unwrap_or(&self.name)
    }
}

/// The IT5711's second block (4.3): the byte-order words of outputs 0x62, 0x63,
/// 0x64 and 0x65.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Second {
    pub words: [[u8; 4]; 4],
}

impl Second {
    /// Reads the second block. Section 4.3 gives its layout but no checks:
    /// Candela asks of it what section 5 asks of the first block's byte 0 (0xCC, or
    /// 0x00), and that bytes 1–3 are zero (question 21).
    pub(super) fn parse(raw: &[u8]) -> Result<Second, String> {
        if raw.len() < LEN {
            return Err(format!("the second block has {} bytes, not 64", raw.len()));
        }
        if raw[0] != REPORT_ID && raw[0] != REPORT_ID_IT8297 {
            return Err(format!(
                "the second block starts with {:02X}, not CC",
                raw[0]
            ));
        }
        if raw[1..4] != [0, 0, 0] {
            return Err("the second block's bytes 1–3 aren't zero".into());
        }
        Ok(Second {
            words: [word(raw, 4), word(raw, 8), word(raw, 12), word(raw, 16)],
        })
    }
}

/// Everything identification read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Identity {
    pub block: Block,
    /// The IT5711's second block.
    pub second: Option<Second>,
}

impl Identity {
    /// The byte-order word the controller reports for `output` (4.2, 4.3).
    pub(super) fn word(&self, output: Output) -> Option<[u8; 4]> {
        match output {
            Output::Header1 => Some(self.block.words[0]),
            Output::Header2 => Some(self.block.words[1]),
            Output::Header3 => self.second.as_ref().map(|s| s.words[0]),
            Output::Header4 => self.second.as_ref().map(|s| s.words[1]),
            Output::Strip1 => self.second.as_ref().map(|s| s.words[2]),
            Output::Strip2 => self.second.as_ref().map(|s| s.words[3]),
        }
    }
}
