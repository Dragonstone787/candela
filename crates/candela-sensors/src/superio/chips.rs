//! The chips this driver knows (section 2), by the id they answer with, and what
//! Candela does with each: read it, control its headers, or only name it.
//!
//! One id can be two chips (2.6): the name then depends on the board, never the
//! register map, which [`nuvoton`] picks from the whole id and revision, never
//! from the first byte alone.

use serde::{Deserialize, Serialize};

/// Which register map a chip has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Layout {
    /// Nuvoton's banked map (4.1): NCT6779D to NCT6799D, NCT6701D, NCT5585D.
    Classic,
    /// Nuvoton's older banked chips (NCT6776F, NCT6771F): fan counts elsewhere,
    /// not described; named only (open question 37).
    ClassicOld,
    /// Nuvoton's chips with firmware behind a page window (4.2): read only but on
    /// the MSI boards of open question 47 ([`EcMap`]).
    Ec,
    /// ITE (4.4).
    Ite,
    /// Fintek (4.5): read only.
    Fintek,
    /// Fintek chips the description names without a map Candela may use (the
    /// F71811, the chips only Linux knows): named only (open question 37).
    FintekNamed,
}

impl Layout {
    /// The chip's sensors are read (on Windows; Linux reads hwmon).
    pub(crate) fn readable(self) -> bool {
        !matches!(self, Layout::ClassicOld | Layout::FintekNamed)
    }
}

/// Which temperature registers a classic Nuvoton chip has (4.1.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Temps {
    /// The description gives no temperature table for this chip: none is read
    /// (open question 15).
    None,
    /// LHM's table for the NCT6798D and NCT6799D (and the chips sharing their ids).
    Table,
    /// The same, without the calibrated PECI registers (NCT6796D-S, 2.6).
    TableNoCalibrated,
    /// The NCT6701D: the table without the TSENSOR slot, whose register is a
    /// direct reading there, plus 0x409 and 0xC2F (4.1.5).
    Nct6701,
}

/// How Candela may drive a chip's headers on Windows (section 1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Drive {
    /// Read only, for this reason.
    No(&'static str),
    /// Nuvoton classic: mode and manual duty registers (7.3.1).
    Nuvoton,
    /// ITE with 8-bit duty registers, first chip (7.3.2).
    Ite,
    /// The EC layout's fan engine (7.3.3.1): the NCT6687D, and only on the boards
    /// whose identity gives one of the two maps of open question 47 ([`ec_map`]).
    Ec,
}

/// Which channel map an MSI board's NCT6687D has (4.2, 4.3, open question 47).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum EcMap {
    /// Customer id 0x0200, 0x0201 or 0x0207 on a board without the 800-series
    /// words: channels 0 to 7.
    Plain,
    /// The NCT6687D-R: customer id 0x020D on an 800-series board.
    R,
}

impl EcMap {
    /// The channels Candela may drive on this map: the kernel's set (7.3.3.1
    /// identity point 5). Chipset Fan, EZ-Connect Fan and System Fan 7 (channels
    /// 2, 3 and 9 of the NCT6687D-R) are read only.
    pub(crate) fn drives(self, channel: u8) -> bool {
        match self {
            EcMap::Plain => channel <= 7,
            EcMap::R => matches!(channel, 0 | 1 | 10..=15),
        }
    }
}

/// The NCT6687D's chip id word (identity point 1 of 7.3.3.1: exactly, as LHM).
pub(crate) const NCT6687D_ID: u16 = 0xD592;
/// The customer ids of the plain map and of the NCT6687D-R (identity point 3).
pub(crate) const PLAIN_CUSTOMERS: [u16; 3] = [0x0200, 0x0201, 0x0207];
pub(crate) const R_CUSTOMER: u16 = 0x020D;

/// The identity of 7.3.3.1 (points 1, 3 and 4) for an EC-layout chip: the map
/// when the chip id, the customer id and the board's maker and name all agree,
/// else why the chip is only read (open question 47's "anything else" row).
pub(crate) fn ec_map(
    chip: &Chip,
    id: u16,
    customer: Option<u16>,
    board: &BoardName,
) -> Result<EcMap, String> {
    let msi = board.is_msi();
    let map = match customer {
        _ if chip.layout != Layout::Ec || chip.drive != Drive::Ec || id != NCT6687D_ID => None,
        _ if !msi => None,
        Some(R_CUSTOMER) if is_6687r(board) => Some(EcMap::R),
        Some(c) if PLAIN_CUSTOMERS.contains(&c) && !is_6687r(board) => Some(EcMap::Plain),
        _ => None,
    };
    map.ok_or_else(|| {
        format!(
            "no fan control: this board isn't one the public drivers control (chip id 0x{id:04X}, customer id {}, board \"{} {}\"); readings only",
            customer.map_or_else(|| "unknown".to_string(), |c| format!("0x{c:04X}")),
            board.maker.trim(),
            board.product.trim()
        )
    })
}

/// ITE details (4.4).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct IteParts {
    /// Bank in register 0x06 bits 5 and 6 (3.3).
    pub banked: bool,
    /// Bank 0 is checked before every read, not only once per step (IT8665E,
    /// IT8655E: "bank 0 before every read").
    pub bank_every_read: bool,
    /// The index port gives the register number back (all but the IT8688E).
    pub echo: bool,
    /// Register 0x00 bit 4 must read 1 (all but the IT8655E and IT8665E).
    pub config_bit4: bool,
    /// The control registers of outputs 1 to 6.
    pub control: [u8; 6],
    /// Fan 6's count, low and high byte.
    pub fan6: (u8, u8),
    /// Fan 6 counts when 0x0B bit 3 is set (IT8665E), instead of 0x0C bit 2.
    pub fan6_in_0b: bool,
    /// Voltage gain in mV per count.
    pub gain_mv: f64,
    /// Temperatures 4 to 6 at 0x2C to 0x2E: the IT8689E and IT8696E only, the
    /// chips section 9 gives six labels (open question 22).
    pub six_temps: bool,
    /// Separate 8-bit duty registers.
    pub duty8: bool,
    /// The second chip on Gigabyte boards (0x4E): found unlocked, never locked,
    /// read only.
    pub second: bool,
    /// Old 8-bit fan counters before this version (IT8705F: 3, IT8712F: 8); its
    /// fans aren't read then (4.4: "not detailed").
    pub counters16_from: u8,
    /// What Candela does with the on/off bits of register 0x13 (4.4).
    pub main: MainBits,
    /// The outputs Candela may drive, bit n - 1 for output n (open question 39).
    pub drive_mask: u8,
    /// Outputs 2 and 3 exist per configuration registers 0x27 and 0x29, read with
    /// device 0x07 selected (the IT8613E, open question 39).
    pub gpio_pins: bool,
}

/// Register 0x13's bits 0 to 2 (output n follows its control register) on one
/// chip (4.4, open questions 39 and 40).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MainBits {
    /// Set when clear at the take-over, put back at the hand-back (LHM).
    Set,
    /// Never written: the out-of-tree it87 leaves them alone on this chip. An
    /// output whose bit reads clear isn't driven (the lead's decision on question
    /// 40).
    Never,
    /// The chip has no on/off bits (both Linux drivers on the IT8613E): never
    /// read or written.
    Absent,
}

const ITE_CONTROL: [u8; 6] = [0x15, 0x16, 0x17, 0x7F, 0xA7, 0xAF];
const ITE_CONTROL_8665: [u8; 6] = [0x15, 0x16, 0x17, 0x1E, 0x1F, 0x92];
/// The 8-bit duty registers of outputs 1 to 6.
pub(crate) const ITE_DUTY: [u8; 6] = [0x63, 0x6B, 0x73, 0x7B, 0xA3, 0xAB];

const fn ite(banked: bool, gain_mv: f64, duty8: bool) -> IteParts {
    IteParts {
        banked,
        bank_every_read: false,
        echo: true,
        config_bit4: true,
        control: ITE_CONTROL,
        fan6: (0x4C, 0x4D),
        fan6_in_0b: false,
        gain_mv,
        six_temps: false,
        duty8,
        second: false,
        counters16_from: 0,
        main: MainBits::Set,
        drive_mask: 0x3F,
        gpio_pins: false,
    }
}

/// One chip of section 2.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Chip {
    pub name: &'static str,
    pub maker: &'static str,
    /// Nuvoton and Fintek: id byte << 8 | revision byte; ITE and Fintek: the id word.
    pub id: u16,
    /// Bits of the id that must match (a revision written "0x6?" ignores the low
    /// nibble).
    pub mask: u16,
    pub layout: Layout,
    /// Fan inputs and outputs (2.1 to 2.4).
    pub fans: u8,
    pub outputs: u8,
    /// The hardware monitor's logical device.
    pub device: u8,
    /// Nuvoton NCT6791D and later: the I/O lock bit (0x28 bit 4).
    pub lock_bit: bool,
    /// Classic: the temperature registers it has.
    pub temps: Temps,
    /// Classic: in9 to in11 at 16 mV (NCT6798D and NCT6799D), in15 to in17
    /// (NCT6799D).
    pub wide_volts: bool,
    pub extra_volts: bool,
    /// Classic: how its pins say which fans and outputs exist (10.2).
    pub pins: Pins,
    pub drive: Drive,
    pub ite: Option<IteParts>,
    /// Classic NCT6701D: its base may sit at 0x64/0x65, and its direct registers
    /// read 0x00, 0xA0 or 0x7E to 0x80 for "no reading".
    pub nct6701: bool,
    /// Fintek: its temperatures use another format (F71858): not read.
    pub fintek_temps: u8,
}

/// Which pin rules of section 10.2 apply.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pins {
    /// NCT6799D, NCT6701D, NCT6796D-S.
    Nct6799,
    /// NCT6798D, and the chips Linux treats as one (NCT6796D-R, NCT5585D).
    Nct6798,
    /// No rules in the description: outputs 1 to 5 (6 and 7 where 2.1 says so),
    /// and a header that never shows a speed or a duty change is hidden.
    Guess,
    /// Not a classic chip.
    None,
}

const NUVOTON: &str = "Nuvoton";

#[allow(clippy::too_many_arguments)]
const fn classic(
    name: &'static str,
    id: u16,
    mask: u16,
    fans_outputs: u8,
    lock_bit: bool,
    temps: Temps,
    wide_volts: bool,
    pins: Pins,
) -> Chip {
    Chip {
        name,
        maker: NUVOTON,
        id,
        mask,
        layout: Layout::Classic,
        fans: fans_outputs,
        outputs: fans_outputs,
        device: 0x0B,
        lock_bit,
        temps,
        wide_volts,
        extra_volts: false,
        pins,
        drive: Drive::Nuvoton,
        ite: None,
        nct6701: false,
        fintek_temps: 0,
    }
}

const fn named(
    name: &'static str,
    maker: &'static str,
    id: u16,
    mask: u16,
    layout: Layout,
    device: u8,
) -> Chip {
    Chip {
        name,
        maker,
        id,
        mask,
        layout,
        fans: 0,
        outputs: 0,
        device,
        lock_bit: false,
        temps: Temps::None,
        wide_volts: false,
        extra_volts: false,
        pins: Pins::None,
        drive: Drive::No("this chip is only named in this version"),
        ite: None,
        nct6701: false,
        fintek_temps: 0,
    }
}

const fn ec(name: &'static str, id: u16, drive: Drive) -> Chip {
    Chip {
        fans: 16,
        outputs: 8,
        drive,
        ..named(name, NUVOTON, id, 0xFFFF, Layout::Ec, 0x0B)
    }
}

const fn ite_chip(name: &'static str, id: u16, fans: u8, outputs: u8, parts: IteParts) -> Chip {
    Chip {
        fans,
        outputs,
        drive: if parts.duty8 && !parts.second {
            Drive::Ite
        } else if parts.second {
            Drive::No("the second ITE chip is read only (open question 11)")
        } else {
            Drive::No("this ITE chip has no 8-bit duty registers: read only")
        },
        ite: Some(parts),
        ..named(name, "ITE", id, 0xFFFF, Layout::Ite, 0x04)
    }
}

const fn fintek(name: &'static str, id: u16, fans: u8, temps: u8) -> Chip {
    Chip {
        fans,
        fintek_temps: temps,
        drive: Drive::No("Fintek chips are read only in this version (open question 3)"),
        ..named(name, "Fintek", id, 0xFFFF, Layout::Fintek, 0x04)
    }
}

/// Nuvoton chips (2.1, 2.2), id byte << 8 | revision.
pub(crate) const NUVOTON_CHIPS: &[Chip] = &[
    Chip {
        nct6701: true,
        extra_volts: true,
        ..classic(
            "NCT6701D",
            0xD806,
            0xFFFF,
            7,
            true,
            Temps::Nct6701,
            true,
            Pins::Nct6799,
        )
    },
    Chip {
        extra_volts: true,
        ..classic(
            "NCT6799D",
            0xD802,
            0xFFFF,
            7,
            true,
            Temps::Table,
            true,
            Pins::Nct6799,
        )
    },
    classic(
        "NCT6798D",
        0xD42B,
        0xFFFF,
        7,
        true,
        Temps::Table,
        true,
        Pins::Nct6798,
    ),
    classic(
        "NCT6796D-R",
        0xD42A,
        0xFFFF,
        7,
        true,
        Temps::Table,
        true,
        Pins::Nct6798,
    ),
    classic(
        "NCT6797D",
        0xD451,
        0xFFFF,
        7,
        true,
        Temps::None,
        false,
        Pins::Guess,
    ),
    // 7 / 7 on Linux, 6 / 6 in LHM: the seventh header is left out (open question 16).
    classic(
        "NCT6796D",
        0xD423,
        0xFFFF,
        6,
        true,
        Temps::None,
        false,
        Pins::Guess,
    ),
    classic(
        "NCT6795D",
        0xD352,
        0xFFFF,
        6,
        true,
        Temps::None,
        false,
        Pins::Guess,
    ),
    classic(
        "NCT6793D",
        0xD121,
        0xFFFF,
        6,
        true,
        Temps::None,
        false,
        Pins::Guess,
    ),
    classic(
        "NCT6792D",
        0xC911,
        0xFFFF,
        6,
        true,
        Temps::None,
        false,
        Pins::Guess,
    ),
    classic(
        "NCT6792D-A",
        0xC913,
        0xFFFF,
        6,
        true,
        Temps::None,
        false,
        Pins::Guess,
    ),
    classic(
        "NCT6791D",
        0xC803,
        0xFFFF,
        6,
        true,
        Temps::None,
        false,
        Pins::Guess,
    ),
    classic(
        "NCT6779D",
        0xC560,
        0xFFF0,
        5,
        false,
        Temps::None,
        false,
        Pins::Guess,
    ),
    named(
        "NCT6776F",
        NUVOTON,
        0xC330,
        0xFFF0,
        Layout::ClassicOld,
        0x0B,
    ),
    named(
        "NCT6771F",
        NUVOTON,
        0xB470,
        0xFFF0,
        Layout::ClassicOld,
        0x0B,
    ),
    // Open question 47: the NCT6683D and the NCT6686D stay read only; the
    // NCT6687D is driven on the MSI boards whose identity gives a map ([`ec_map`]).
    ec(
        "NCT6683D",
        0xC732,
        Drive::No("fan control of the NCT6683D is left out (open question 47)"),
    ),
    ec(
        "NCT6686D",
        0xD440,
        Drive::No("fan control of the NCT6686D is left out for now (open question 47)"),
    ),
    ec(
        "NCT6686D",
        0xD441,
        Drive::No("fan control of the NCT6686D is left out for now (open question 47)"),
    ),
    ec("NCT6687D", NCT6687D_ID, Drive::Ec),
];

/// Fintek chips (2.4), by id word; the vendor word at 0x23 must read 0x1934.
pub(crate) const FINTEK_CHIPS: &[Chip] = &[
    fintek("F71882FG", 0x0541, 4, 3),
    fintek("F71889F", 0x0723, 3, 3),
    fintek("F71889ED", 0x0909, 3, 3),
    fintek("F71889AD", 0x1005, 3, 3),
    fintek("F71878AD", 0x1106, 3, 3),
    fintek("F71869", 0x0814, 3, 3),
    fintek("F71869A", 0x1007, 3, 3),
    fintek("F71862", 0x0601, 3, 3),
    fintek("F71808E", 0x0901, 3, 2),
    fintek("F71808A", 0x1001, 3, 3),
    // Its temperatures have another format (not detailed): fans and voltages only.
    Chip {
        device: 0x02,
        ..fintek("F71858", 0x0507, 4, 0)
    },
    named(
        "F71811",
        "Fintek",
        0x1118,
        0xFFFF,
        Layout::FintekNamed,
        0x04,
    ),
    named("F8000", "Fintek", 0x0581, 0xFFFF, Layout::FintekNamed, 0x04),
    named(
        "F81768D",
        "Fintek",
        0x1210,
        0xFFFF,
        Layout::FintekNamed,
        0x04,
    ),
    named(
        "F81865",
        "Fintek",
        0x0704,
        0xFFFF,
        Layout::FintekNamed,
        0x04,
    ),
    named(
        "F81866",
        "Fintek",
        0x1010,
        0xFFFF,
        Layout::FintekNamed,
        0x04,
    ),
    named(
        "F71858AD",
        "Fintek",
        0x0903,
        0xFFFF,
        Layout::FintekNamed,
        0x04,
    ),
    named(
        "F81966",
        "Fintek",
        0x1502,
        0xFFFF,
        Layout::FintekNamed,
        0x04,
    ),
    named(
        "F81968",
        "Fintek",
        0x1806,
        0xFFFF,
        Layout::FintekNamed,
        0x04,
    ),
];

/// The Fintek vendor word at 0x23/0x24.
pub(crate) const FINTEK_VENDOR: u16 = 0x1934;

const BANKED: IteParts = IteParts {
    main: MainBits::Never,
    ..ite(true, 12.0, true)
};
const PLAIN12: IteParts = ite(false, 12.0, true);
const OLD: IteParts = ite(false, 16.0, false);
const SECOND: IteParts = IteParts {
    second: true,
    ..ite(false, 11.0, true)
};

/// ITE chips (2.3), by id word.
pub(crate) const ITE_CHIPS: &[Chip] = &[
    ite_chip(
        "IT8696E",
        0x8696,
        6,
        6,
        IteParts {
            six_temps: true,
            ..BANKED
        },
    ),
    // No voltage gain in the description: voltages aren't read (open question 17).
    ite_chip(
        "IT8698E",
        0x8698,
        6,
        6,
        IteParts {
            gain_mv: 0.0,
            ..BANKED
        },
    ),
    ite_chip(
        "IT8689E",
        0x8689,
        6,
        6,
        IteParts {
            six_temps: true,
            ..BANKED
        },
    ),
    ite_chip(
        "IT8688E",
        0x8688,
        6,
        5,
        IteParts {
            echo: false,
            ..BANKED
        },
    ),
    ite_chip("IT8686E", 0x8686, 6, 5, BANKED),
    ite_chip(
        "IT8665E",
        0x8665,
        6,
        6,
        IteParts {
            bank_every_read: true,
            config_bit4: false,
            control: ITE_CONTROL_8665,
            fan6: (0x93, 0x94),
            fan6_in_0b: true,
            gain_mv: 10.9,
            ..BANKED
        },
    ),
    ite_chip(
        "IT8655E",
        0x8655,
        3,
        3,
        IteParts {
            bank_every_read: true,
            config_bit4: false,
            gain_mv: 10.9,
            ..BANKED
        },
    ),
    ite_chip("IT8628E", 0x8628, 6, 6, PLAIN12),
    ite_chip(
        "IT8625E",
        0x8625,
        6,
        6,
        IteParts {
            control: ITE_CONTROL_8665,
            fan6: (0x93, 0x94),
            gain_mv: 11.0,
            main: MainBits::Never,
            ..PLAIN12
        },
    ),
    ite_chip("IT8620E", 0x8620, 5, 5, PLAIN12),
    // The sources disagree on this chip's outputs 1, 4 and 5 and on register 0x13:
    // only outputs 2 and 3 are driven, and 0x13 is left alone (open question 39).
    ite_chip(
        "IT8613E",
        0x8613,
        5,
        4,
        IteParts {
            main: MainBits::Absent,
            drive_mask: 0b0110,
            gpio_pins: true,
            ..PLAIN12
        },
    ),
    ite_chip("IT8631E", 0x8631, 2, 2, PLAIN12),
    ite_chip("IT8638E", 0x8638, 2, 2, PLAIN12),
    ite_chip("IT8772E", 0x8772, 3, 3, PLAIN12),
    // 8-bit duty registers per Linux, not per LHM: read only on Windows (open
    // question 18).
    ite_chip(
        "IT8771E",
        0x8771,
        3,
        3,
        IteParts {
            duty8: false,
            ..PLAIN12
        },
    ),
    ite_chip("IT8721F", 0x8721, 5, 3, PLAIN12),
    ite_chip("IT8728F", 0x8728, 5, 3, PLAIN12),
    ite_chip("IT8716F", 0x8716, 5, 3, OLD),
    ite_chip("IT8718F", 0x8718, 5, 3, OLD),
    ite_chip("IT8720F", 0x8720, 5, 3, OLD),
    ite_chip("IT8726F", 0x8726, 5, 3, OLD),
    ite_chip(
        "IT8705F",
        0x8705,
        3,
        3,
        IteParts {
            counters16_from: 3,
            ..OLD
        },
    ),
    ite_chip(
        "IT8712F",
        0x8712,
        3,
        3,
        IteParts {
            counters16_from: 8,
            ..OLD
        },
    ),
    // The second chips, at 0x4E. The IT8790E's gain isn't given: voltages aren't read.
    ite_chip(
        "IT8790E",
        0x8790,
        3,
        3,
        IteParts {
            gain_mv: 0.0,
            ..SECOND
        },
    ),
    ite_chip("IT8792E", 0x8733, 3, 3, SECOND),
    ite_chip("IT87952E", 0x8695, 3, 3, SECOND),
];

/// The id the IT8883 bridge answers with at 0x4E (2.6).
pub(crate) const IT8883: u16 = 0x8883;

/// The Nuvoton chip answering with this id byte and revision.
pub(crate) fn nuvoton(id: u8, revision: u8) -> Option<&'static Chip> {
    let word = u16::from(id) << 8 | u16::from(revision);
    NUVOTON_CHIPS.iter().find(|c| word & c.mask == c.id)
}

/// The Fintek chip with this id word.
pub(crate) fn fintek_chip(word: u16) -> Option<&'static Chip> {
    FINTEK_CHIPS.iter().find(|c| c.id == word)
}

/// The ITE chip with this id word. The bridge isn't a chip.
pub(crate) fn ite_chip_of(word: u16) -> Option<&'static Chip> {
    ITE_CHIPS.iter().find(|c| c.id == word)
}

/// What the board is, as SMBIOS names it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BoardName {
    pub maker: String,
    pub product: String,
}

impl BoardName {
    pub fn new(maker: impl Into<String>, product: impl Into<String>) -> Self {
        Self {
            maker: maker.into(),
            product: product.into(),
        }
    }

    fn product_has(&self, words: &[&str]) -> bool {
        let p = self.product.to_ascii_uppercase();
        words.iter().any(|w| p.contains(w))
    }

    pub(crate) fn maker_is(&self, maker: &str) -> bool {
        self.maker
            .to_ascii_uppercase()
            .contains(&maker.to_ascii_uppercase())
    }

    /// An MSI board: the maker is "MSI" or starts with "Micro-Star" (letter case
    /// and surrounding spaces aside), not any maker whose name holds those letters.
    pub(crate) fn is_msi(&self) -> bool {
        let maker = self.maker.trim().to_ascii_uppercase();
        maker == "MSI" || maker.starts_with("MICRO-STAR")
    }
}

/// The chip as it is on this board. One id can be two chips (2.6): the
/// NCT6796D-S on two ASRock boards (no calibrated PECI registers there), the
/// NCT5585D on one, the NCT6687D-R on MSI's 800-series boards (the system fans
/// on another map, 4.3). The name is LHM's test (maker and product words); fan
/// control also needs the customer id to agree ([`ec_map`]).
pub(crate) fn on_board(chip: &Chip, board: &BoardName) -> Chip {
    let asrock = board.maker_is("ASRock");
    let mut out = *chip;
    match chip.name {
        "NCT6799D" if asrock && board.product_has(&["X870E NOVA WIFI", "B650M HDV/M.2"]) => {
            out.name = "NCT6796D-S";
            out.temps = Temps::TableNoCalibrated;
        }
        "NCT6796D-R" if asrock && board.product_has(&["X870E NOVA WIFI"]) => out.name = "NCT5585D",
        "NCT6687D" if is_6687r(board) => out.name = "NCT6687D-R",
        _ => {}
    }
    out
}

/// Gigabyte boards with an IT8689E, or an IT8688E of version 2 or later: manual
/// control isn't confirmed in Candela's form there (open question 41), so these
/// chips get no fan channels.
pub(crate) fn gigabyte_unconfirmed(chip: &Chip, version: Option<u8>, board: &BoardName) -> bool {
    board.maker_is("Gigabyte")
        && (chip.name == "IT8689E" || (chip.name == "IT8688E" && version.is_some_and(|v| v >= 2)))
}

/// An MSI board whose name holds B840, B850, B860, X870 or Z890 (2.2).
pub(crate) fn is_6687r(board: &BoardName) -> bool {
    board.is_msi() && board.product_has(&["B840", "B850", "B860", "X870", "Z890"])
}
