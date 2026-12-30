//! Who made the sticks, without touching the bus (5.5): the firmware's memory
//! table (SMBIOS type 17) and, on Linux, the SPD files of the kernel's ee1004 and
//! spd5118 drivers. Nothing is read over the bus here; detection probes only for
//! the makers these name.

use super::gate::Memory;

/// One installed stick as the firmware's memory table lists it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MemoryDevice {
    /// Slot name ("DIMM_A2"), offset 0x10.
    pub slot: String,
    /// Memory type, offset 0x12: 0x1A DDR4, 0x22 DDR5.
    pub memory_type: u8,
    /// What kind of stick it is (5.5, "Kind of stick from the memory table").
    pub kind: TableKind,
    /// Manufacturer, offset 0x17 (free text).
    pub maker: String,
    /// Part number, offset 0x1A.
    pub part: String,
    /// Module manufacturer id, offset 0x2C (SMBIOS 3.2 and later): the SPD's two
    /// maker-id bytes, first byte first. `None` where it is missing or 0.
    pub maker_id: Option<[u8; 2]>,
}

/// SMBIOS memory types (5.5).
const SMBIOS_DDR4: u8 = 0x1A;
const SMBIOS_DDR5: u8 = 0x22;

/// The memory table's fields that tell an unbuffered stick from a registered one
/// (5.5, "Kind of stick from the memory table"; section 14, question 45).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TableKind {
    /// Total width in bits, check bits included: offset 0x08, 16 bits.
    pub total_width: u16,
    /// Data width in bits: offset 0x0A, 16 bits.
    pub data_width: u16,
    /// Form factor: offset 0x0E.
    pub form_factor: u8,
    /// Type detail: offset 0x13, a 16-bit word, low byte first.
    pub type_detail: u16,
}

// The type-detail bits that rule a stick out (DMTF DSP0134 section 7.18.3, Table
// 78; 5.5). Bit 14, "unbuffered (unregistered)", is not asked for: Intel desktop
// boards leave it clear (5.5).
/// Bit 12: "non-volatile".
const DETAIL_NON_VOLATILE: u16 = 1 << 12;
/// Bit 13: "registered (buffered)".
const DETAIL_REGISTERED: u16 = 1 << 13;
/// Bit 15: "LRDIMM".
const DETAIL_LRDIMM: u16 = 1 << 15;
/// The widths of a stick without check bits (5.5): 64 bits, or 32 for one DDR5
/// subchannel. 0xFFFF ("unknown") isn't one of them.
const PLAIN_WIDTHS: [u16; 2] = [64, 32];
// Form factors (DSP0134 Table 76; 5.5).
/// "DIMM".
const FORM_DIMM: u8 = 0x09;
/// "SODIMM".
const FORM_SODIMM: u8 = 0x0D;
/// "CUDIMM" (since 3.9.0).
const FORM_CUDIMM: u8 = 0x12;
/// "CSODIMM" (since 3.9.0).
const FORM_CSODIMM: u8 = 0x13;

impl TableKind {
    /// Why the memory table doesn't show an unbuffered stick here, if it doesn't
    /// (5.5): bits 12, 13 and 15 of the type detail clear, the total width equal to
    /// the data width and 64 or 32 bits, and the form factor DIMM, SODIMM, CUDIMM
    /// or CSODIMM. Bit 14 doesn't excuse a failed condition.
    pub(crate) fn not_unbuffered(&self) -> Option<String> {
        let marked = self.type_detail & (DETAIL_NON_VOLATILE | DETAIL_REGISTERED | DETAIL_LRDIMM);
        if marked != 0 {
            Some(format!(
                "its type detail 0x{:04X} marks it registered, load-reduced or non-volatile",
                self.type_detail
            ))
        } else if self.total_width != self.data_width || !PLAIN_WIDTHS.contains(&self.data_width) {
            Some(format!(
                "its widths ({} bits in all, {} of data) aren't those of a stick without check bits",
                self.total_width, self.data_width
            ))
        } else if ![FORM_DIMM, FORM_SODIMM, FORM_CUDIMM, FORM_CSODIMM].contains(&self.form_factor) {
            Some(format!(
                "its form factor 0x{:02X} isn't DIMM, SODIMM, CUDIMM or CSODIMM",
                self.form_factor
            ))
        } else {
            None
        }
    }
}

// SPD byte 3, the module's kind (5.5, "SPD byte 3"): bits 7 to 4 mark a hybrid
// module (0 on a plain stick), bits 3 to 0 give the base module type, whose values
// differ between DDR4 and DDR5 from 0x5 up.
/// Bits 7 to 4: a hybrid module.
const SPD_HYBRID: u8 = 0xF0;
/// The unbuffered base types Kingston's chips may be read on (question 45). DDR4:
/// 0x2 UDIMM, 0x3 SO-DIMM (0x5 there is a registered Mini-RDIMM). DDR5: 0x2
/// UDIMM, 0x3 SO-DIMM, 0x5 CUDIMM, 0x6 CSODIMM.
const SPD_UNBUFFERED_DDR4: [u8; 2] = [0x2, 0x3];
const SPD_UNBUFFERED_DDR5: [u8; 4] = [0x2, 0x3, 0x5, 0x6];

/// Why SPD byte 3 (`byte3`) doesn't show an unbuffered stick of `memory`, if it
/// doesn't. Any other value: nothing is sent at that slot.
pub(crate) fn spd_not_unbuffered(memory: Memory, byte3: u8) -> Option<String> {
    let base = byte3 & !SPD_HYBRID;
    let allowed: &[u8] = match memory {
        Memory::Ddr4 => &SPD_UNBUFFERED_DDR4,
        Memory::Ddr5 => &SPD_UNBUFFERED_DDR5,
    };
    if byte3 & SPD_HYBRID != 0 {
        Some(format!("its SPD byte 3 (0x{byte3:02X}) marks a hybrid module"))
    } else if !allowed.contains(&base) {
        Some(format!(
            "its SPD byte 3 (0x{byte3:02X}) gives a module type other than UDIMM or SO-DIMM{}",
            if memory == Memory::Ddr5 { ", CUDIMM or CSODIMM" } else { "" }
        ))
    } else {
        None
    }
}

/// The installed sticks (type 17 with a size) of a raw SMBIOS table as Windows
/// gives it (`GetSystemFirmwareTable('RSMB')`: an 8-byte header, then the
/// structures). Linux's per-entry files make the same form after an 8-byte header.
pub fn memory_devices(raw: &[u8]) -> Vec<MemoryDevice> {
    let mut out = Vec::new();
    let Some(table) = raw.get(8..) else {
        return out;
    };
    let mut at = 0usize;
    while at + 4 <= table.len() {
        let kind = table[at];
        let len = usize::from(table[at + 1]);
        if len < 4 || at + len > table.len() {
            break;
        }
        // The strings follow the formatted part, each ending in 0, the set in 00.
        let mut end = at + len;
        let mut strings: Vec<String> = Vec::new();
        loop {
            let Some(rel) = table[end..].iter().position(|&b| b == 0) else {
                return out;
            };
            if rel == 0 {
                end += 1;
                if strings.is_empty() {
                    // No strings: the set is two zeros.
                    end += usize::from(table.get(end) == Some(&0));
                }
                break;
            }
            strings.push(
                String::from_utf8_lossy(&table[end..end + rel])
                    .trim()
                    .to_string(),
            );
            end += rel + 1;
        }
        let byte = |offset: usize| (offset < len).then(|| table[at + offset]);
        let word = |offset: usize| u16::from_le_bytes([byte(offset).unwrap_or(0), byte(offset + 1).unwrap_or(0)]);
        let string = |offset: usize| -> String {
            let index = usize::from(byte(offset).unwrap_or(0));
            index
                .checked_sub(1)
                .and_then(|i| strings.get(i))
                .cloned()
                .unwrap_or_default()
        };
        if kind == 17 && len > 0x1A {
            let size = u16::from_le_bytes([table[at + 0x0C], table[at + 0x0D]]);
            if size != 0 {
                let maker_id = match (byte(0x2C), byte(0x2D)) {
                    (Some(a), Some(b)) if (a, b) != (0, 0) => Some([a, b]),
                    _ => None,
                };
                out.push(MemoryDevice {
                    slot: string(0x10),
                    memory_type: byte(0x12).unwrap_or(0),
                    kind: TableKind {
                        total_width: word(0x08),
                        data_width: word(0x0A),
                        form_factor: byte(0x0E).unwrap_or(0),
                        type_detail: word(0x13),
                    },
                    maker: string(0x17),
                    part: string(0x1A),
                    maker_id,
                });
            }
        }
        if kind == 127 {
            break;
        }
        at = end;
    }
    out
}

/// The makers this driver knows (2.3.1, 2.4, 2.6, 5.4). HyperX sticks are
/// Kingston's (2.5): no maker of their own (section 14, question 16). Crucial
/// (Micron) and Patriot sticks are left out (2.10, 2.11): named only so that
/// nothing goes to 0x27 and 0x77 on their boards (question 46).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Maker {
    GSkill,
    TeamGroup,
    Geil,
    Klevv,
    Kingston,
    Corsair,
    Crucial,
    Patriot,
}

/// The SPD maker ids of 5.4 this driver uses: first byte, second byte without bit 7.
/// GeIL's and KLEVV's ids aren't in the description (section 14, question 15), nor
/// is Micron's (question 46).
const IDS: [([u8; 2], Maker); 7] = [
    ([0x04, 0x4D], Maker::GSkill),
    ([0x04, 0x6F], Maker::TeamGroup),
    ([0x01, 0x18], Maker::Kingston),
    ([0x30, 0x10], Maker::Kingston),
    ([0x30, 0x12], Maker::Kingston),
    ([0x02, 0x1E], Maker::Corsair),
    ([0x85, 0x02], Maker::Patriot),
];

/// A maker id that names someone: not missing, not 0 and not blank (0xFF 0xFF,
/// as Patriot's Viper Steel sticks carry, 2.11).
fn real_id(id: [u8; 2]) -> Option<[u8; 2]> {
    (id != [0x00, 0x00] && id != [0xFF, 0xFF]).then_some(id)
}

/// The maker an SPD id names. Kingston's third id is a DDR5 one (5.4).
pub(crate) fn maker_of_id(id: [u8; 2], memory: Option<Memory>) -> Option<Maker> {
    let key = [id[0], id[1] & 0x7F];
    if key == [0x30, 0x12] && memory == Some(Memory::Ddr4) {
        return None;
    }
    IDS.iter().find(|(i, _)| *i == key).map(|(_, m)| *m)
}

/// Letters and digits only, in lower case: "G Skill Intl" and "G.Skill" alike.
fn plain(text: &str) -> String {
    text.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// The maker a manufacturer string names. The strings aren't in the description
/// except "G Skill Intl" and "Kingston" (question 11); the others are matched by
/// the maker's name (section 14, question 15), Crucial's also by "Micron"
/// (question 46).
pub(crate) fn maker_of_text(text: &str) -> Option<Maker> {
    let t = plain(text);
    if t.contains("gskill") {
        Some(Maker::GSkill)
    } else if t.contains("teamgroup") {
        Some(Maker::TeamGroup)
    } else if t.contains("geil") {
        Some(Maker::Geil)
    } else if t.contains("klevv") || t.contains("essencore") {
        Some(Maker::Klevv)
    } else if t.contains("kingston") {
        Some(Maker::Kingston)
    } else if t.contains("corsair") {
        Some(Maker::Corsair)
    } else if t.contains("crucial") || t.contains("micron") {
        Some(Maker::Crucial)
    } else if t.contains("patriot") {
        Some(Maker::Patriot)
    } else {
        None
    }
}

/// Whether a manufacturer string names anyone: not empty, and not one of the
/// words firmware puts there for "not known".
fn names_someone(text: &str) -> bool {
    !matches!(
        plain(text).as_str(),
        "" | "unknown" | "undefined" | "notspecified" | "none" | "na"
    )
}

/// One stick, as the memory table or a kernel SPD file tells it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Stick {
    pub memory: Option<Memory>,
    /// The maker by its SPD id (`None`: missing or not one of [`IDS`]).
    pub by_id: Option<Maker>,
    /// The maker by the manufacturer string (memory table only).
    pub by_text: Option<Maker>,
    pub part: String,
    /// The SPD address (0x50 plus the slot or HID), from a kernel SPD file.
    pub spd: Option<u8>,
    /// Kingston's DDR5 variant and model bytes (SPD 0x243, 0x244), from a file.
    pub kingston_pair: Option<(u8, u8)>,
    /// The maker id as given, whoever it names (`None`: missing, 0 or blank).
    pub id: Option<[u8; 2]>,
    /// The manufacturer string names someone (memory table only).
    pub maker_text: bool,
    /// The memory table's kind of stick (`None` from a kernel file).
    pub kind: Option<TableKind>,
    /// SPD byte 3, the module's kind (`None` from the memory table).
    pub module_type: Option<u8>,
}

impl Stick {
    pub(crate) fn from_table(d: &MemoryDevice) -> Self {
        let memory = match d.memory_type {
            SMBIOS_DDR4 => Some(Memory::Ddr4),
            SMBIOS_DDR5 => Some(Memory::Ddr5),
            _ => None,
        };
        let id = d.maker_id.and_then(real_id);
        Stick {
            memory,
            by_id: id.and_then(|id| maker_of_id(id, memory)),
            by_text: maker_of_text(&d.maker),
            part: d.part.clone(),
            spd: None,
            kingston_pair: None,
            id,
            maker_text: names_someone(&d.maker),
            kind: Some(d.kind),
            module_type: None,
        }
    }

    /// Whether the stick is `maker`'s, by id or by its manufacturer string.
    pub(crate) fn is(&self, maker: Maker) -> bool {
        self.by_id == Some(maker) || self.by_text == Some(maker)
    }

    /// A Corsair DDR4 stick (2.9.2): by id or by its manufacturer string, with
    /// neither naming another maker.
    pub(crate) fn corsair_ddr4(&self) -> bool {
        let fits = |m: Option<Maker>| m.is_none_or(|m| m == Maker::Corsair);
        self.memory == Some(Memory::Ddr4)
            && self.is(Maker::Corsair)
            && fits(self.by_id)
            && fits(self.by_text)
    }

    /// The Corsair DDR4 product with addressable lighting its part number names.
    pub(crate) fn corsair_product(&self) -> Option<(&'static str, usize)> {
        self.corsair_ddr4()
            .then(|| super::protocol::corsair_part(&self.part))
            .flatten()
    }

    /// An ENE DDR4 maker as the move needs it (7.1.4 step 3): G.Skill or
    /// TeamGroup by id, GeIL by its string.
    pub(crate) fn ene_ddr4_for_move(&self) -> bool {
        matches!(self.by_id, Some(Maker::GSkill | Maker::TeamGroup))
            || self.by_text == Some(Maker::Geil)
    }

    /// A Kingston stick and nobody else's (7.1.5, 7.1.6): its id or its string
    /// names Kingston, and neither names another maker or one this driver doesn't
    /// know. The word "HyperX" counts for nothing (section 14, question 16).
    pub(crate) fn kingston_only(&self) -> bool {
        self.is(Maker::Kingston)
            && (self.id.is_none() || self.by_id == Some(Maker::Kingston))
            && (!self.maker_text || self.by_text == Some(Maker::Kingston))
    }

    /// Its maker is named at all: by an id or by a manufacturer string, known to
    /// Candela or not.
    pub(crate) fn has_maker(&self) -> bool {
        self.id.is_some() || self.maker_text || self.by_id.is_some() || self.by_text.is_some()
    }
}

/// The slots Corsair DDR4 lighting may be looked for at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CorsairPlaces {
    /// Every filled slot holds a Corsair stick; the slot search finds them.
    EveryFilledSlot,
    Slots(Vec<u8>),
}

/// What the memory table and the kernel's SPD files say about this board's sticks.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Board {
    /// From the memory table: every installed stick (empty if it couldn't be read).
    pub table: Vec<Stick>,
    /// From the kernel's SPD files on the memory bus (Linux), by SPD address.
    pub files: Vec<Stick>,
    /// The SPD addresses of the kernel's files on the memory bus that couldn't
    /// be read or made no sense.
    pub unread: Vec<u8>,
}

/// Why a board is left out (question 46).
enum LeftOut {
    Crucial,
    Patriot,
    Nameless,
}

/// The kernel's SPD files on one bus: the sticks they tell, and the SPD
/// addresses of those that couldn't be read or made no sense.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SpdFiles {
    pub sticks: Vec<Stick>,
    pub unread: Vec<u8>,
}

impl Board {
    /// The memory type every stick shares, when the sources agree on one.
    pub(crate) fn memory(&self) -> Option<Memory> {
        let mut kinds = self.table.iter().chain(&self.files).map(|s| s.memory);
        let first = kinds.next()??;
        kinds.all(|k| k == Some(first)).then_some(first)
    }

    fn all(&self) -> impl Iterator<Item = &Stick> {
        self.table.iter().chain(&self.files)
    }

    /// Whether any source names `maker`.
    pub(crate) fn names(&self, maker: Maker) -> bool {
        self.all().any(|s| s.is(maker))
    }

    /// Why nothing may go to 0x27 or 0x77 on this board, if it may not (section 14,
    /// question 46): a source names Crucial (Micron) or Patriot, whose sticks wait
    /// there, or a filled slot's maker isn't named at all.
    pub(crate) fn left_out(&self) -> Option<&'static str> {
        self.left_out_why().map(|why| match why {
            LeftOut::Crucial => "a filled slot's maker is Crucial or Micron, whose sticks wait at 0x27",
            LeftOut::Patriot => {
                "a filled slot's maker is Patriot, whose sticks wait at 0x77, where a read can lock up the memory bus"
            }
            LeftOut::Nameless => "a filled slot's maker isn't named",
        })
    }

    /// The names that make [`Board::left_out`] hold, in a few words.
    pub(crate) fn left_out_by(&self) -> Option<&'static str> {
        self.left_out_why().map(|why| match why {
            LeftOut::Crucial => "a filled slot's maker is Crucial or Micron",
            LeftOut::Patriot => "a filled slot's maker is Patriot",
            LeftOut::Nameless => "a filled slot's maker isn't named",
        })
    }

    fn left_out_why(&self) -> Option<LeftOut> {
        if self.all().any(|s| s.is(Maker::Crucial)) {
            Some(LeftOut::Crucial)
        } else if self.all().any(|s| s.is(Maker::Patriot)) {
            Some(LeftOut::Patriot)
        } else if self.filled().iter().any(|s| !s.has_maker()) {
            Some(LeftOut::Nameless)
        } else {
            None
        }
    }

    /// The sticks of the source that lists every filled slot: the memory table,
    /// or the kernel's files without it.
    fn filled(&self) -> &[Stick] {
        if self.table.is_empty() {
            &self.files
        } else {
            &self.table
        }
    }

    /// Every filled slot, in every source, names Kingston alone (7.1.6).
    pub(crate) fn kingston_alone(&self) -> bool {
        !self.filled().is_empty() && self.all().all(Stick::kingston_only)
    }

    /// Every filled slot has a maker of `makers` (7.1.4).
    pub(crate) fn every_slot(&self, test: impl Fn(&Stick) -> bool) -> bool {
        let filled = self.filled();
        !filled.is_empty() && filled.iter().all(test)
    }

    /// One kit: every filled slot shows the same maker and the same part number
    /// (section 14, question 33). Without part numbers it isn't one. An Xtreem
    /// stick can hide behind an ENE stick's answers at 0x77, and TeamGroup makes
    /// both, so the move asks for this.
    pub(crate) fn one_kit(&self) -> bool {
        let filled = self.filled();
        let Some(first) = filled.first() else {
            return false;
        };
        let part = first.part.trim();
        !part.is_empty()
            && filled.iter().all(|s| {
                s.by_id == first.by_id
                    && s.by_text == first.by_text
                    && s.part.trim().eq_ignore_ascii_case(part)
            })
    }

    /// Where Corsair DDR4 lighting may be looked for (2.9.2), or why nowhere.
    pub(crate) fn corsair_places(&self) -> Result<CorsairPlaces, &'static str> {
        if self.table.is_empty() || self.memory() != Some(Memory::Ddr4) {
            return Err("the firmware's memory table doesn't say DDR4 for every filled slot");
        }
        if !self.all().any(|s| s.corsair_product().is_some()) {
            return Err("no part number names a Corsair stick with addressable lighting");
        }
        if !self.files.is_empty() {
            // The kernel's files say which slot holds which stick.
            let named: Vec<u8> = self
                .files
                .iter()
                .filter(|s| s.corsair_product().is_some())
                .filter_map(|s| s.spd.map(|a| a - 0x50))
                .collect();
            return if named.is_empty() {
                Err("the kernel's SPD files name no slot with a lit Corsair stick")
            } else {
                Ok(CorsairPlaces::Slots(named))
            };
        }
        if self.every_slot(Stick::corsair_ddr4) {
            Ok(CorsairPlaces::EveryFilledSlot)
        } else {
            Err("sticks of several makers are fitted, and which slot holds the Corsair ones isn't known")
        }
    }

    /// Whether Kingston's lighting chips may be read at the filled slots (7.1.5;
    /// section 14, questions 36 and 45), or why not. One rule for both sources:
    /// every filled slot holds a Kingston stick, and every one is unbuffered. The
    /// kind-of-stick rule covers 0x58 plus the slot and 0x60 plus the HID alike: a
    /// registered stick's register or power chip may answer there (2.1, 2.4.3),
    /// and on DDR4 another maker's registered stick has one at an address no
    /// document gives (question 45).
    /// - never on a DDR4 board that also names Corsair, whose chips sit there;
    /// - every stick of every source names Kingston alone;
    /// - with the kernel's SPD files, one readable file for every filled slot of
    ///   the memory table, and each file's byte 3 shows an unbuffered stick;
    ///   otherwise the memory table shows every one of them unbuffered.
    pub(crate) fn kingston_places(&self) -> Result<(), String> {
        let Some(memory) = self.memory() else {
            return Err("the memory type isn't known for every stick".into());
        };
        if memory == Memory::Ddr4 && self.names(Maker::Corsair) {
            return Err(
                "the memory table names Corsair too, and Corsair's lighting chips sit where Kingston's are read \
                 (0x58-0x5F)"
                    .into(),
            );
        }
        if self.filled().is_empty() {
            return Err("neither the firmware's memory table nor the kernel's SPD files could be read".into());
        }
        // Where the kernel's files are used, every stick has one (question 45).
        if let Some(a) = self.unread.first() {
            return Err(format!(
                "the kernel's SPD file at 0x{a:02X} couldn't be read, so that stick's maker and kind aren't known"
            ));
        }
        if !self.files.is_empty() && !self.table.is_empty() && self.files.len() != self.table.len() {
            return Err(format!(
                "the memory table lists {} sticks and the kernel's SPD files {}, so not every stick's maker and \
                 kind are known",
                self.table.len(),
                self.files.len()
            ));
        }
        if !self.all().all(Stick::kingston_only) {
            return Err("not every filled slot holds a stick that names Kingston alone".into());
        }
        if !self.files.is_empty() {
            for s in &self.files {
                let why = match s.module_type {
                    Some(byte3) => spd_not_unbuffered(memory, byte3),
                    None => Some("its SPD file gives no byte 3".into()),
                };
                if let Some(why) = why {
                    let at = s.spd.map_or_else(String::new, |a| format!(" at 0x{a:02X}"));
                    return Err(format!(
                        "the kernel's SPD files don't show every stick as unbuffered (the one{at}: {why}), and \
                         on a registered stick another chip can sit where Kingston's chip is read"
                    ));
                }
            }
            return Ok(());
        }
        for (i, s) in self.table.iter().enumerate() {
            let why = match &s.kind {
                Some(kind) => kind.not_unbuffered(),
                None => Some("the table gives no kind of stick".into()),
            };
            if let Some(why) = why {
                return Err(format!(
                    "the memory table doesn't show every stick as unbuffered (entry {}: {why}), and on a \
                     registered stick another chip can sit where Kingston's chip is read",
                    i + 1
                ));
            }
        }
        Ok(())
    }

    /// How many filled slots hold a stick of `maker`, by the source that lists every
    /// filled slot (the memory table, or the kernel's files without it).
    pub(crate) fn count_of(&self, maker: Maker) -> usize {
        self.filled().iter().filter(|s| s.is(maker)).count()
    }

    /// The HIDs the kernel's files name `maker` for (DDR5, 7.1.4).
    pub(crate) fn hids_of(&self, maker: Maker) -> Vec<u8> {
        self.files
            .iter()
            .filter(|s| s.is(maker))
            .filter_map(|s| s.spd.map(|a| a - 0x50))
            .collect()
    }

    /// The slots (DDR4) or HIDs (DDR5) the kernel's files show filled; `None`
    /// without files.
    pub(crate) fn slots(&self) -> Option<Vec<u8>> {
        let mut slots: Vec<u8> = self
            .files
            .iter()
            .filter_map(|s| s.spd.map(|a| a - 0x50))
            .collect();
        slots.sort_unstable();
        slots.dedup();
        (!slots.is_empty()).then_some(slots)
    }
}

/// A kernel SPD file's contents (512 bytes for DDR4, 1024 for DDR5): memory type
/// (byte 2), module type (byte 3), maker id and part number (5.2), and for DDR5
/// Kingston's variant and model bytes (2.4). `spd` is the file's SMBus address. Only Linux has the
/// files; the tests read the parser everywhere.
#[cfg(any(target_os = "linux", test))]
pub(crate) fn spd_file(bytes: &[u8], spd: u8) -> Option<Stick> {
    if !crate::dram_lighting::protocol::SPD.contains(&spd) {
        return None;
    }
    let (memory, id, part) = match bytes.get(2)? {
        0x0C => (Memory::Ddr4, 0x140, 0x149..=0x15C),
        0x12 => (Memory::Ddr5, 0x200, 0x209..=0x226),
        _ => return None,
    };
    let id = [*bytes.get(id)?, *bytes.get(id + 1)?];
    let part = bytes.get(part)?;
    let part = String::from_utf8_lossy(part)
        .trim_matches(|c: char| c == '\0' || c.is_whitespace())
        .to_string();
    let kingston_pair = match memory {
        Memory::Ddr5 => Some((*bytes.get(0x243)?, *bytes.get(0x244)?)),
        Memory::Ddr4 => None,
    };
    let module_type = *bytes.get(3)?;
    let id = real_id(id);
    Some(Stick {
        memory: Some(memory),
        by_id: id.and_then(|id| maker_of_id(id, Some(memory))),
        by_text: None,
        part,
        spd: Some(spd),
        kingston_pair,
        id,
        maker_text: false,
        kind: None,
        module_type: Some(module_type),
    })
}

/// The SMBus address in an I²C device's name (`"1-0051"` on bus 1), if the
/// device sits on bus `adapter`.
#[cfg(any(target_os = "linux", test))]
pub(crate) fn device_address(name: &str, adapter: u32) -> Option<u8> {
    let (bus, addr) = name.split_once('-')?;
    if bus.parse::<u32>().ok()? != adapter {
        return None;
    }
    u8::from_str_radix(addr, 16).ok()
}

#[cfg(target_os = "linux")]
pub(crate) use linux::{read_files, read_table};

#[cfg(target_os = "linux")]
mod linux {
    use super::{SpdFiles, Stick, device_address, spd_file};
    use std::path::Path;

    /// The firmware's memory table from `/sys/firmware/dmi/entries/17-*/raw`
    /// (readable by root only), in the form [`super::memory_devices`] reads.
    pub(crate) fn read_table() -> Option<Vec<u8>> {
        let mut raw = vec![0u8; 8];
        let mut any = false;
        for entry in std::fs::read_dir("/sys/firmware/dmi/entries")
            .ok()?
            .flatten()
        {
            if !entry.file_name().to_string_lossy().starts_with("17-") {
                continue;
            }
            if let Ok(bytes) = std::fs::read(entry.path().join("raw")) {
                raw.extend_from_slice(&bytes);
                any = true;
            }
        }
        any.then_some(raw)
    }

    /// The SPD files the kernel's ee1004 (DDR4) and spd5118 (DDR5) drivers made for
    /// the sticks on bus `adapter`, and those of them that couldn't be read. Reads
    /// files only; the kernel does the paging.
    pub(crate) fn read_files(adapter: u32) -> SpdFiles {
        let mut out = Vec::new();
        let mut unread = Vec::new();
        if let Ok(dir) = std::fs::read_dir("/sys/bus/i2c/drivers/ee1004") {
            for entry in dir.flatten() {
                let name = entry.file_name().to_string_lossy().to_string();
                if let Some(addr) = device_address(&name, adapter) {
                    match read(&entry.path().join("eeprom"), addr) {
                        Some(stick) => out.push(stick),
                        None => unread.push(addr),
                    }
                }
            }
        }
        if let Ok(dir) = std::fs::read_dir("/sys/class/hwmon") {
            for entry in dir.flatten() {
                let hwmon = entry.path();
                let named = std::fs::read_to_string(hwmon.join("name"))
                    .is_ok_and(|n| n.trim() == "spd5118");
                if !named {
                    continue;
                }
                let device = hwmon.join("device");
                let Some(name) = std::fs::canonicalize(&device)
                    .ok()
                    .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
                else {
                    continue;
                };
                if let Some(addr) = device_address(&name, adapter) {
                    match read(&device.join("eeprom"), addr) {
                        Some(stick) => out.push(stick),
                        None => unread.push(addr),
                    }
                }
            }
        }
        out.sort_by_key(|s| s.spd);
        out.dedup_by_key(|s| s.spd);
        unread.sort_unstable();
        unread.dedup();
        SpdFiles { sticks: out, unread }
    }

    fn read(path: &Path, addr: u8) -> Option<Stick> {
        spd_file(&std::fs::read(path).ok()?, addr)
    }
}
