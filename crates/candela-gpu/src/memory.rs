//! The memory chips on a graphics card: how many, on which side of the board,
//! and where they sit around the GPU, for the GPU page's thermal map.
//!
//! What the drivers state:
//!
//! - NVIDIA: the memory bus width (NVML's `nvmlDeviceGetMemoryBusWidth`) and the
//!   video memory (`nvmlDeviceGetMemoryInfo`), on Windows and Linux.
//! - AMD: the video memory and its type (ADLX's `IADLXGPU::TotalVRAM` and
//!   `VRAMType`), Windows only. ADLX states no bus width: it comes from the table
//!   below, by the card's PCI device id.
//!
//! From those: each GDDR chip has a 32-bit interface, so the bus width over 32
//! is the number of chip positions. When the memory is more than one chip of the
//! largest size this card's memory comes in per position, every position has a
//! second chip on the back of the board (a "clamshell" board: the RTX 3090, the
//! RTX 4060 Ti 16 GB, most workstation cards).
//!
//! Where the chips sit comes from [`TABLE`], one entry per GPU chip with the
//! reference board's placement (`docs/protocols/gpu-memory-layout.md` cites each
//! entry). An unknown chip gets its positions spread evenly around the GPU.
//! Nothing here is a temperature: the map shows the driver's one memory value.

use serde::Serialize;

/// What a backend read about the card's memory.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MemoryFacts {
    /// The memory bus width in bits, where the driver states it (NVML).
    pub bus_width_bits: Option<u32>,
    /// The video memory in MiB, as the driver states it (NVML reports a little
    /// less than the chips hold on some cards: 32,607 MiB on an RTX 5090).
    pub vram_mb: Option<f64>,
    /// The memory type as the driver names it ("GDDR6"), where it does (ADLX).
    pub memory_type: Option<String>,
    /// The GPU's PCI vendor and device id, for the table.
    pub pci_id: Option<(u16, u16)>,
}

/// The chips at each side of the GPU, on the front of the board, with the PCI
/// Express edge at the bottom and the display outputs at the left (as reviews
/// photograph boards). The back of a clamshell board has the same, mirrored.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Placement {
    pub top: u8,
    pub left: u8,
    pub right: u8,
    pub bottom: u8,
}

impl Placement {
    pub const fn new(top: u8, left: u8, right: u8, bottom: u8) -> Self {
        Self {
            top,
            left,
            right,
            bottom,
        }
    }

    pub fn count(self) -> u32 {
        u32::from(self.top) + u32::from(self.left) + u32::from(self.right) + u32::from(self.bottom)
    }

    /// `n` positions spread evenly around the GPU: up to four at its left and
    /// right, more in turn at the left, right, top and bottom (6: two at each
    /// side, one above and one below).
    pub fn spread(n: u32) -> Self {
        let n = n.min(4 * 8);
        if n <= 4 {
            return Self::new(0, n.div_ceil(2) as u8, (n / 2) as u8, 0);
        }
        let mut sides = [0u8; 4]; // left, right, top, bottom
        for i in 0..n {
            sides[(i % 4) as usize] += 1;
        }
        Self::new(sides[2], sides[0], sides[1], sides[3])
    }
}

/// GDDR generations, for the largest chip each comes in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemType {
    Gddr5,
    Gddr5x,
    Gddr6,
    Gddr6x,
    Gddr7,
    Hbm,
}

impl MemType {
    pub fn name(self) -> &'static str {
        match self {
            MemType::Gddr5 => "GDDR5",
            MemType::Gddr5x => "GDDR5X",
            MemType::Gddr6 => "GDDR6",
            MemType::Gddr6x => "GDDR6X",
            MemType::Gddr7 => "GDDR7",
            MemType::Hbm => "HBM",
        }
    }

    /// From a driver's name for it ("GDDR6", "gddr6x", "HBM2e").
    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim().to_ascii_uppercase();
        Some(match s.as_str() {
            "GDDR5" => MemType::Gddr5,
            "GDDR5X" => MemType::Gddr5x,
            "GDDR6" => MemType::Gddr6,
            "GDDR6X" => MemType::Gddr6x,
            "GDDR7" => MemType::Gddr7,
            _ if s.starts_with("HBM") => MemType::Hbm,
            _ => return None,
        })
    }

    /// The largest chip of this type in GB (JEDEC's densities as shipped: 8 Gbit
    /// GDDR5, 16 Gbit GDDR6 and GDDR6X, 24 Gbit GDDR7). A position holding more
    /// has a second chip on the back.
    pub fn largest_gb(self) -> f64 {
        match self {
            MemType::Gddr5 | MemType::Gddr5x => 1.0,
            MemType::Gddr6 | MemType::Gddr6x => 2.0,
            MemType::Gddr7 => 3.0,
            MemType::Hbm => f64::INFINITY,
        }
    }
}

/// How a table entry knows the bus width.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bus {
    /// The driver states it (NVIDIA): the table gives none.
    Driver,
    /// The chip's full bus in bits. A cut-down card with less memory (the RX
    /// 7900 XT's 20 GB on Navi 31's 384 bits) has as many positions as its
    /// memory fills with chips of the entry's size; more memory than the full bus
    /// takes is a clamshell board (the RX 7600 XT's 16 GB on 128 bits).
    Full(u32),
}

/// One GPU chip (or one card of it that differs from the chip's others).
#[derive(Clone, Copy, Debug)]
pub struct ChipDef {
    pub vendor: u16,
    /// The PCI device ids of the cards this entry covers.
    pub devices: &'static [u16],
    /// "GA102".
    pub chip: &'static str,
    pub bus: Bus,
    pub memory: MemType,
    /// The largest chip these cards carry per position, in GB (decides clamshell
    /// for the driver's bus width; the chips' size for [`Bus::Full`]).
    pub chip_gb: f64,
    /// Where the chips sit on the boards photographed, one placement per
    /// number of chips (the RTX 3090's twelve, the 3080's ten): the one with as
    /// many as the card has is used.
    pub fronts: &'static [Placement],
}

const NVIDIA: u16 = 0x10DE;
const AMD: u16 = 0x1002;
const INTEL: u16 = 0x8086;

/// Candela's chips, each with its cards' PCI device ids (the PCI ID
/// repository's), the memory its cards carry and where the chips sit on the
/// boards TechPowerUp photographed. Sources for every entry:
/// `docs/protocols/gpu-memory-layout.md`.
pub const TABLE: &[ChipDef] = &[
    // GA102: RTX 3090 (24 × 8 Gbit GDDR6X, 12 on each side), 3080 Ti, 3080
    // 12 GB, 3080 (10 of the board's 12 places filled: none at the top left).
    ChipDef {
        vendor: NVIDIA,
        devices: &[0x2204, 0x2205, 0x2206, 0x2208, 0x220A, 0x2216],
        chip: "GA102",
        bus: Bus::Driver,
        memory: MemType::Gddr6x,
        chip_gb: 1.0,
        fronts: &[Placement::new(3, 4, 4, 1), Placement::new(1, 4, 4, 1)],
    },
    // RTX 3090 Ti: 12 × 16 Gbit, all on the front.
    ChipDef {
        vendor: NVIDIA,
        devices: &[0x2203],
        chip: "GA102",
        bus: Bus::Driver,
        memory: MemType::Gddr6x,
        chip_gb: 2.0,
        fronts: &[Placement::new(3, 4, 4, 1)],
    },
    // GA104: RTX 3070, 3060 Ti (8 Gbit GDDR6).
    ChipDef {
        vendor: NVIDIA,
        devices: &[0x2484, 0x2486, 0x2488],
        chip: "GA104",
        bus: Bus::Driver,
        memory: MemType::Gddr6,
        chip_gb: 1.0,
        fronts: &[Placement::new(2, 0, 3, 3)],
    },
    // RTX 3070 Ti: GA104 with 8 Gbit GDDR6X.
    ChipDef {
        vendor: NVIDIA,
        devices: &[0x2482],
        chip: "GA104",
        bus: Bus::Driver,
        memory: MemType::Gddr6x,
        chip_gb: 1.0,
        fronts: &[Placement::new(2, 0, 3, 3)],
    },
    // AD102: RTX 4090, 12 × 16 Gbit GDDR6X on the front.
    ChipDef {
        vendor: NVIDIA,
        devices: &[0x2684, 0x2685],
        chip: "AD102",
        bus: Bus::Driver,
        memory: MemType::Gddr6x,
        chip_gb: 2.0,
        fronts: &[Placement::new(3, 4, 4, 1)],
    },
    // AD103: RTX 4080, 4080 Super, 4070 Ti Super.
    ChipDef {
        vendor: NVIDIA,
        devices: &[0x2702, 0x2704, 0x2705],
        chip: "AD103",
        bus: Bus::Driver,
        memory: MemType::Gddr6x,
        chip_gb: 2.0,
        fronts: &[Placement::new(3, 2, 3, 0)],
    },
    // AD104: RTX 4070 Ti, 4070 Super, 4070 (6 of the board's 8 places).
    ChipDef {
        vendor: NVIDIA,
        devices: &[0x2782, 0x2783, 0x2786],
        chip: "AD104",
        bus: Bus::Driver,
        memory: MemType::Gddr6x,
        chip_gb: 2.0,
        fronts: &[Placement::new(0, 0, 3, 3)],
    },
    // AD106: RTX 4060 Ti 8 GB and 16 GB (the 16 GB a clamshell board).
    ChipDef {
        vendor: NVIDIA,
        devices: &[0x2803, 0x2805],
        chip: "AD106",
        bus: Bus::Driver,
        memory: MemType::Gddr6,
        chip_gb: 2.0,
        fronts: &[Placement::new(2, 0, 2, 0)],
    },
    // GB202: RTX 5090 and 5090 D, 16 × 16 Gbit GDDR7 on the front.
    ChipDef {
        vendor: NVIDIA,
        devices: &[0x2B85, 0x2B87],
        chip: "GB202",
        bus: Bus::Driver,
        memory: MemType::Gddr7,
        chip_gb: 3.0,
        fronts: &[Placement::new(4, 5, 5, 2)],
    },
    // GB203: RTX 5080, 5070 Ti.
    ChipDef {
        vendor: NVIDIA,
        devices: &[0x2C02, 0x2C05],
        chip: "GB203",
        bus: Bus::Driver,
        memory: MemType::Gddr7,
        chip_gb: 3.0,
        fronts: &[Placement::new(4, 2, 2, 0)],
    },
    // GB205: RTX 5070.
    ChipDef {
        vendor: NVIDIA,
        devices: &[0x2F04],
        chip: "GB205",
        bus: Bus::Driver,
        memory: MemType::Gddr7,
        chip_gb: 3.0,
        fronts: &[Placement::new(4, 0, 2, 0)],
    },
    // GB206: RTX 5060 Ti (the 16 GB a clamshell board), 5060.
    ChipDef {
        vendor: NVIDIA,
        devices: &[0x2D04, 0x2D05],
        chip: "GB206",
        bus: Bus::Driver,
        memory: MemType::Gddr7,
        chip_gb: 2.0,
        fronts: &[Placement::new(2, 0, 2, 0)],
    },
    // Navi 31: RX 7900 XTX (12 × 16 Gbit GDDR6), XT (10), GRE.
    ChipDef {
        vendor: AMD,
        devices: &[0x744C],
        chip: "Navi 31",
        bus: Bus::Full(384),
        memory: MemType::Gddr6,
        chip_gb: 2.0,
        fronts: &[Placement::new(4, 0, 4, 4), Placement::new(4, 0, 4, 2)],
    },
    // Navi 32: RX 7800 XT, 7700 XT.
    ChipDef {
        vendor: AMD,
        devices: &[0x747E],
        chip: "Navi 32",
        bus: Bus::Full(256),
        memory: MemType::Gddr6,
        chip_gb: 2.0,
        fronts: &[Placement::new(2, 0, 3, 3)],
    },
    // Navi 33: RX 7600 (the 7600 XT's 16 GB a clamshell board).
    ChipDef {
        vendor: AMD,
        devices: &[0x7480],
        chip: "Navi 33",
        bus: Bus::Full(128),
        memory: MemType::Gddr6,
        chip_gb: 2.0,
        fronts: &[Placement::new(2, 0, 2, 0)],
    },
    // Navi 48: RX 9070 XT, 9070, 9070 GRE (a partner board AMD's reference
    // is reported to match).
    ChipDef {
        vendor: AMD,
        devices: &[0x7550],
        chip: "Navi 48",
        bus: Bus::Full(256),
        memory: MemType::Gddr6,
        chip_gb: 2.0,
        fronts: &[Placement::new(2, 3, 3, 0)],
    },
    // Navi 44: RX 9060 XT (the 16 GB a clamshell board).
    ChipDef {
        vendor: AMD,
        devices: &[0x7590],
        chip: "Navi 44",
        bus: Bus::Full(128),
        memory: MemType::Gddr6,
        chip_gb: 2.0,
        fronts: &[Placement::new(2, 0, 2, 0)],
    },
    // BMG-G21: Arc B580 (Candela has no Intel backend yet; for the record).
    ChipDef {
        vendor: INTEL,
        devices: &[0xE20B],
        chip: "BMG-G21",
        bus: Bus::Full(192),
        memory: MemType::Gddr6,
        chip_gb: 2.0,
        fronts: &[Placement::new(4, 0, 2, 0)],
    },
];

/// The table's entry for a PCI vendor and device id.
pub fn chip_of(vendor: u16, device: u16) -> Option<&'static ChipDef> {
    TABLE
        .iter()
        .find(|c| c.vendor == vendor && c.devices.contains(&device))
}

/// Where a value came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum From {
    /// The driver stated it.
    Driver,
    /// Candela's table for this GPU chip (cited in the docs).
    Table,
    /// Worked out from the other values (an even spread around the GPU).
    Count,
}

/// What the website gets: the card's memory as far as Candela can tell, each
/// value `null` where it can't.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MemoryLayout {
    pub bus_width_bits: Option<u32>,
    pub bus_width_from: Option<From>,
    pub vram_mb: Option<f64>,
    /// "GDDR6X": the driver's name where it gives one, else the table's.
    #[serde(rename = "type")]
    pub memory_type: Option<String>,
    /// The GPU chip ("GA102"), where the table knows the card.
    pub chip: Option<&'static str>,
    /// Memory chips in all, both sides of the board.
    pub chips: Option<u32>,
    /// The size of each chip in GB.
    pub chip_gb: Option<f64>,
    /// Chips on the front: the bus width over 32.
    pub per_side: Option<u32>,
    /// A second chip behind each one, on the back of the board.
    pub clamshell: Option<bool>,
    /// Where the front's chips sit; the back's are the same, mirrored.
    pub front: Option<Placement>,
    pub front_from: Option<From>,
}

/// Whole GB from the driver's MiB (31.8 GB of an RTX 5090 is its 32 GB).
fn whole_gb(mb: f64) -> Option<f64> {
    let gb = (mb / 1024.0).round();
    (mb.is_finite() && gb >= 1.0).then_some(gb)
}

/// The card's memory from what the driver read and the table. `None` when
/// nothing at all is known.
pub fn layout(facts: &MemoryFacts) -> Option<MemoryLayout> {
    let def = facts.pci_id.and_then(|(v, d)| chip_of(v, d));
    let driver_type = facts.memory_type.as_deref().and_then(MemType::parse);
    let mem_type = driver_type.or(def.map(|d| d.memory));
    let type_name = facts
        .memory_type
        .clone()
        .filter(|s| !s.trim().is_empty())
        .or(mem_type.map(|t| t.name().to_string()));
    let gb = facts.vram_mb.and_then(whole_gb);
    let driver_bus = facts.bus_width_bits.filter(|b| *b > 0);

    let mut out = MemoryLayout {
        bus_width_bits: None,
        bus_width_from: None,
        vram_mb: facts.vram_mb.filter(|mb| mb.is_finite() && *mb > 0.0),
        memory_type: type_name,
        chip: def.map(|d| d.chip),
        chips: None,
        chip_gb: None,
        per_side: None,
        clamshell: None,
        front: None,
        front_from: None,
    };

    // HBM sits in stacks on the GPU's package, not around it.
    let hbm = mem_type == Some(MemType::Hbm) || driver_bus.is_some_and(|b| b >= 1024);
    if hbm {
        out.bus_width_bits = driver_bus;
        out.bus_width_from = driver_bus.map(|_| From::Driver);
        out.memory_type.get_or_insert_with(|| "HBM".into());
        return Some(out);
    }

    // The positions (chips on one side) and whether the back has as many.
    let largest = def
        .map(|d| d.chip_gb)
        .or(mem_type.map(MemType::largest_gb))
        .unwrap_or(2.0);
    let (bus, from, clamshell) = match (driver_bus, def.map(|d| d.bus)) {
        (Some(bus), _) => {
            let per_side = f64::from(bus / 32);
            let clamshell = gb.map(|gb| per_side > 0.0 && gb / per_side > largest + 0.01);
            (Some(bus), Some(From::Driver), clamshell)
        }
        (None, Some(Bus::Full(full))) => match gb {
            Some(gb) => {
                let chips = (gb / largest).round() as u32;
                let full_chips = full / 32;
                if chips > full_chips {
                    (Some(full), Some(From::Table), Some(true))
                } else {
                    (Some(chips.max(1) * 32), Some(From::Table), Some(false))
                }
            }
            None => (Some(full), Some(From::Table), None),
        },
        _ => (None, None, None),
    };
    out.bus_width_bits = bus;
    out.bus_width_from = from;
    let Some(bus) = bus.filter(|b| b % 32 == 0 && (32..=1024).contains(b)) else {
        return Some(out);
    };
    let per_side = bus / 32;
    out.per_side = Some(per_side);
    out.clamshell = clamshell;
    if let Some(clamshell) = clamshell {
        let chips = per_side * if clamshell { 2 } else { 1 };
        out.chips = Some(chips);
        out.chip_gb = gb.map(|gb| gb / f64::from(chips));
    }
    match def.and_then(|d| d.fronts.iter().copied().find(|p| p.count() == per_side)) {
        Some(p) => {
            out.front = Some(p);
            out.front_from = Some(From::Table);
        }
        None => {
            out.front = Some(Placement::spread(per_side));
            out.front_from = Some(From::Count);
        }
    }
    Some(out)
}

/// The PCI vendor and device id in a Windows PnP id
/// (`PCI\VEN_1002&DEV_744C&SUBSYS_...&REV_C8\...`), as ADLX states it.
pub fn pnp_ids(pnp: &str) -> Option<(u16, u16)> {
    let up = pnp.to_ascii_uppercase();
    let hex = |key: &str| {
        let at = up.find(key)? + key.len();
        u16::from_str_radix(up.get(at..at + 4)?, 16).ok()
    };
    Some((hex("VEN_")?, hex("DEV_")?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts(bus: Option<u32>, mb: Option<f64>, id: Option<(u16, u16)>) -> MemoryFacts {
        MemoryFacts {
            bus_width_bits: bus,
            vram_mb: mb,
            memory_type: None,
            pci_id: id,
        }
    }

    #[test]
    fn rtx_3090_is_clamshell() {
        // As NVML reports the dev server's RTX 3090s: 384 bits, 24,576 MiB.
        let m = layout(&facts(Some(384), Some(24576.0), Some((NVIDIA, 0x2204)))).unwrap();
        assert_eq!(m.chip, Some("GA102"));
        assert_eq!(m.memory_type.as_deref(), Some("GDDR6X"));
        assert_eq!(
            (m.per_side, m.clamshell, m.chips),
            (Some(12), Some(true), Some(24))
        );
        assert_eq!(m.chip_gb, Some(1.0));
        assert_eq!(m.front, Some(Placement::new(3, 4, 4, 1)));
        assert_eq!(
            (m.bus_width_from, m.front_from),
            (Some(From::Driver), Some(From::Table))
        );
        // The RTX 3080: ten of GA102's twelve places, none at the top left.
        let m = layout(&facts(Some(320), Some(10240.0), Some((NVIDIA, 0x2206)))).unwrap();
        assert_eq!(
            (m.chips, m.clamshell, m.front),
            (Some(10), Some(false), Some(Placement::new(1, 4, 4, 1)))
        );
    }

    #[test]
    fn rtx_3090_ti_and_4090_are_one_sided() {
        let ti = layout(&facts(Some(384), Some(24564.0), Some((NVIDIA, 0x2203)))).unwrap();
        assert_eq!(
            (ti.clamshell, ti.chips, ti.chip_gb),
            (Some(false), Some(12), Some(2.0))
        );
        let ada = layout(&facts(Some(384), Some(24564.0), Some((NVIDIA, 0x2684)))).unwrap();
        assert_eq!(
            (ada.chip, ada.clamshell, ada.chips),
            (Some("AD102"), Some(false), Some(12))
        );
    }

    #[test]
    fn rtx_5090_has_sixteen_chips_on_the_front() {
        // NVML states 32,607 MiB for the 32 GB.
        let m = layout(&facts(Some(512), Some(32607.0), Some((NVIDIA, 0x2B85)))).unwrap();
        assert_eq!(
            (m.per_side, m.clamshell, m.chips),
            (Some(16), Some(false), Some(16))
        );
        assert_eq!(m.chip_gb, Some(2.0));
        assert_eq!(m.front, Some(Placement::new(4, 5, 5, 2)));
    }

    #[test]
    fn small_bus_with_much_memory_is_clamshell() {
        // An RTX 4060 Ti 16 GB: 128 bits, 16 GB of 16 Gbit chips.
        let m = layout(&facts(Some(128), Some(16380.0), Some((NVIDIA, 0x2805)))).unwrap();
        assert_eq!(
            (m.per_side, m.clamshell, m.chips),
            (Some(4), Some(true), Some(8))
        );
        // A workstation card the table doesn't know: 48 GB on 384 bits of GDDR6.
        let mut f = facts(Some(384), Some(49140.0), None);
        f.memory_type = Some("GDDR6".into());
        let m = layout(&f).unwrap();
        assert_eq!(
            (m.clamshell, m.chips, m.chip_gb),
            (Some(true), Some(24), Some(2.0))
        );
        assert_eq!(m.front_from, Some(From::Count));
    }

    #[test]
    fn amd_counts_from_the_memory_and_the_chips_full_bus() {
        let id = Some((AMD, 0x744C));
        let xtx = layout(&facts(None, Some(24560.0), id)).unwrap();
        assert_eq!(
            (xtx.bus_width_bits, xtx.bus_width_from),
            (Some(384), Some(From::Table))
        );
        assert_eq!((xtx.chips, xtx.clamshell), (Some(12), Some(false)));
        assert_eq!(xtx.front, Some(Placement::new(4, 0, 4, 4)));
        // The XT: 20 GB on ten chips, 320 bits, two places at the bottom empty.
        let xt = layout(&facts(None, Some(20464.0), id)).unwrap();
        assert_eq!((xt.bus_width_bits, xt.chips), (Some(320), Some(10)));
        assert_eq!(xt.front, Some(Placement::new(4, 0, 4, 2)));
        // The GRE: 16 GB, eight chips; no board photographed: spread.
        let gre = layout(&facts(None, Some(16368.0), id)).unwrap();
        assert_eq!(
            (gre.bus_width_bits, gre.front_from),
            (Some(256), Some(From::Count))
        );
        // The RX 7600 XT: 16 GB on Navi 33's 128 bits, a clamshell board.
        let n33 = layout(&facts(None, Some(16368.0), Some((AMD, 0x7480)))).unwrap();
        assert_eq!(
            (n33.bus_width_bits, n33.chips, n33.clamshell),
            (Some(128), Some(8), Some(true))
        );
        // The driver's memory type wins over the table's.
        let mut f = facts(None, Some(24560.0), id);
        f.memory_type = Some("GDDR6".into());
        assert_eq!(layout(&f).unwrap().memory_type.as_deref(), Some("GDDR6"));
    }

    #[test]
    fn unknown_cards() {
        // A bus width alone: positions, but no telling the back.
        let m = layout(&facts(Some(192), None, None)).unwrap();
        assert_eq!((m.per_side, m.clamshell, m.chips), (Some(6), None, None));
        assert_eq!(m.front, Some(Placement::new(1, 2, 2, 1)));
        // Memory alone, no table entry: no positions.
        let m = layout(&facts(None, Some(8192.0), Some((AMD, 0x1234)))).unwrap();
        assert_eq!((m.per_side, m.front, m.vram_mb), (None, None, Some(8192.0)));
        // HBM: no chips around the GPU.
        let m = layout(&facts(Some(5120), Some(81920.0), None)).unwrap();
        assert_eq!((m.memory_type.as_deref(), m.per_side), (Some("HBM"), None));
        // Nonsense bus widths give no positions.
        assert_eq!(
            layout(&facts(Some(100), None, None)).unwrap().per_side,
            None
        );
    }

    #[test]
    fn spreads_evenly() {
        assert_eq!(Placement::spread(4), Placement::new(0, 2, 2, 0));
        assert_eq!(Placement::spread(5), Placement::new(1, 2, 1, 1));
        assert_eq!(Placement::spread(8), Placement::new(2, 2, 2, 2));
        assert_eq!(Placement::spread(10), Placement::new(2, 3, 3, 2));
        for n in 1..=16 {
            assert_eq!(Placement::spread(n).count(), n);
        }
    }

    #[test]
    fn every_table_entry_adds_up() {
        for c in TABLE {
            if let Bus::Full(bus) = c.bus {
                assert!(
                    c.fronts.iter().any(|p| p.count() == bus / 32),
                    "{}: the full chip",
                    c.chip
                );
            }
            assert!(
                c.chip_gb > 0.0 && !c.devices.is_empty() && !c.fronts.is_empty(),
                "{}",
                c.chip
            );
        }
        // No device id in two entries.
        let mut ids: Vec<_> = TABLE
            .iter()
            .flat_map(|c| c.devices.iter().map(|d| (c.vendor, *d)))
            .collect();
        let n = ids.len();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), n);
    }

    /// The demo cards reach the website with their chips (the RTX 5090-like one
    /// through its PCI id, the RX 7900 XTX-like one through ADLX's facts).
    #[test]
    fn the_demo_cards_have_their_chips() {
        use crate::GpuBackend;
        let mut demo = crate::fake::FakeBackend::demo();
        let listing = crate::Listing {
            gpus: demo.read(),
            ..Default::default()
        };
        let views = crate::views(&listing, crate::Context::default(), &Default::default());
        let nv = views[0].memory.as_ref().unwrap();
        assert_eq!((nv.chip, nv.chips), (Some("GB202"), Some(16)));
        assert_eq!(nv.front, Some(Placement::new(4, 5, 5, 2)));
        let amd = views[1].memory.as_ref().unwrap();
        assert_eq!(
            (amd.chip, amd.bus_width_bits, amd.chips),
            (Some("Navi 31"), Some(384), Some(12))
        );
        assert_eq!(amd.memory_type.as_deref(), Some("GDDR6"));
    }

    #[test]
    fn pnp_ids_of_adlx() {
        assert_eq!(
            pnp_ids(r"PCI\VEN_1002&DEV_744C&SUBSYS_0E3B1002&REV_C8\6&2AD8D7F5&0&00000019"),
            Some((0x1002, 0x744C))
        );
        assert_eq!(pnp_ids("pci\\ven_1002&dev_7550"), Some((0x1002, 0x7550)));
        assert_eq!(pnp_ids("garbage"), None);
    }

    #[test]
    fn serializes_for_the_website() {
        let m = layout(&facts(Some(384), Some(24576.0), Some((NVIDIA, 0x2204)))).unwrap();
        let v = serde_json::to_value(&m).unwrap();
        assert_eq!(v["type"], "GDDR6X");
        assert_eq!(v["bus_width_from"], "driver");
        assert_eq!(
            v["front"],
            serde_json::json!({"top": 3, "left": 4, "right": 4, "bottom": 1})
        );
        assert_eq!(v["front_from"], "table");
    }
}
