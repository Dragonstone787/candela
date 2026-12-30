//! The allow-list for the keys (section 6 of `docs/protocols/via-keymaps.md`): every
//! request passes it right before it is sent.
//!
//! Reads go out within the keyboard's own limits: no cell, layer or knob it doesn't have,
//! no block over 28 bytes or past the end of its map. A write goes out only while
//! [`Gate::write`] names exactly this spot and this number, which happens in one place,
//! right after the rules were asked. Everything else is refused: resets of any kind, the
//! bootloader, writing whole blocks, macros, layout options, which keys are held down
//! (that would be a keylogger), Vial's requests, and Keychron's settings.

use super::{
    BLOCK_MAX, KEYCHRON_FEATURES, KEYCHRON_LAYER, KEYCHRON_PROTOCOL, LAYER_COUNT, MACRO_COUNT, READ_BLOCK, READ_KEY, READ_KNOB,
    REPORT_LEN, VERSION, WRITE_KEY, WRITE_KNOB,
};
use candela_core::keymap::{Board, Cell, Keys, Numbers, Spot, Turn};

/// Keychron, and Lemokey, its gaming brand: firmware with Keychron's own requests.
const KEYCHRONS: [u16; 2] = [0x3434, 0x362D];

/// Whether a vendor's keyboards know Keychron's own requests.
pub(super) fn has_keychrons_own(vendor: u16) -> bool {
    KEYCHRONS.contains(&vendor)
}

/// What the keyboard said of itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Known {
    pub protocol: u16,
    pub layers: u8,
}

impl Known {
    pub(super) fn of(keys: &Keys) -> Self {
        Self { protocol: keys.protocol, layers: keys.map.layers }
    }
}

/// What may go out now.
pub(super) struct Gate<'a> {
    pub vendor: u16,
    pub board: &'a Board,
    /// `None` until it said so: then only what asks for that.
    pub known: Option<Known>,
    /// The one change that may go out.
    pub write: Option<(Spot, u16)>,
}

impl Gate<'_> {
    /// Checks one hidapi buffer: the 00 report number, then the 32 bytes of the request.
    /// `Err` says why it may not go out.
    pub(super) fn check(&self, out: &[u8]) -> Result<(), String> {
        if out.len() != REPORT_LEN + 1 || out[0] != 0 {
            return Err("a request is a 00 report number and 32 bytes".into());
        }
        let p = &out[1..];
        let used = match p[0] {
            VERSION | LAYER_COUNT => 1,
            KEYCHRON_PROTOCOL | KEYCHRON_FEATURES if has_keychrons_own(self.vendor) => 1,
            KEYCHRON_LAYER if has_keychrons_own(self.vendor) && p[1..3] == [0x00, 0xFF] => 3,
            MACRO_COUNT => {
                self.known()?;
                1
            }
            READ_BLOCK => {
                let size = 2 * usize::from(self.known()?.layers) * usize::from(self.board.rows) * usize::from(self.board.cols);
                let (offset, len) = (usize::from(u16::from_be_bytes([p[1], p[2]])), usize::from(p[3]));
                if !(1..=BLOCK_MAX).contains(&len) || offset + len > size {
                    return Err(format!("{len} bytes from {offset} on, of a map of {size}"));
                }
                4
            }
            READ_KEY | READ_KNOB => {
                self.spot(p)?;
                4
            }
            WRITE_KEY | WRITE_KNOB => {
                let write = (self.spot(p)?, u16::from_be_bytes([p[4], p[5]]));
                if self.write != Some(write) {
                    return Err(format!("{:04X} for the {}, which nobody asked for", write.1, write.0));
                }
                6
            }
            command => return Err(format!("{command:02X} isn't on the list of what Candela sends")),
        };
        match p[used..].iter().any(|b| *b != 0) {
            true => Err(format!("{:02X} with more after its {used} bytes", p[0])),
            false => Ok(()),
        }
    }

    fn known(&self) -> Result<Known, String> {
        self.known.filter(|k| Numbers::of(k.protocol).is_some()).ok_or_else(|| "the keyboard hasn't said what it is yet".into())
    }

    /// The spot a request names, if the keyboard has it.
    fn spot(&self, p: &[u8]) -> Result<Spot, String> {
        let layers = self.known()?.layers;
        let (layer, there, spot) = match p[0] {
            READ_KEY | WRITE_KEY => {
                let cell = Cell { row: p[2], col: p[3] };
                (p[1], self.board.has(cell), Spot::Key { layer: p[1], cell })
            }
            _ => {
                let turn = if p[3] == 1 { Turn::Right } else { Turn::Left };
                (p[1], usize::from(p[2]) < self.board.knobs.len() && p[3] <= 1, Spot::Knob { layer: p[1], knob: p[2], turn })
            }
        };
        if layer < layers && there { Ok(spot) } else { Err(format!("this keyboard has no {spot}")) }
    }
}
