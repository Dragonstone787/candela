//! The header layouts Candela can name (section 9), and the temperature labels of
//! the boards whose chips report no source codes (Gigabyte's ITE chips, MSI's EC
//! layout). Headers are numbered as the chip's outputs, from 1 (the EC layout's
//! output 0 is header 1). Boards are matched by their exact SMBIOS product name,
//! ignoring case; only "(all variants)" in section 9 matches a prefix.

use super::chips::BoardName;

/// What a named header is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Use {
    Fan,
    /// A pump channel: never below [`PUMP_FLOOR`] (2.7).
    Pump,
    /// Only its speed is read; no channel (ASUS's "CPU Optional (speed only)").
    SpeedOnly,
}

/// A pump header's floor, in percent.
pub(crate) const PUMP_FLOOR: f32 = 50.0;

/// The lowest duty of the headers that cool the CPU and of those without a name
/// (which may be the CPU's, or a pump's), in percent.
pub(crate) const CPU_FLOOR: f32 = 30.0;

/// One header of a layout: its name and use, `("", Fan)` for "Fan n", `None` for
/// a header the board doesn't wire.
type Spot = Option<(&'static str, Use)>;

const F: Use = Use::Fan;
const P: Use = Use::Pump;

/// One header as Candela shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Header {
    pub n: u8,
    pub name: String,
    pub use_: Use,
}

impl Header {
    /// The lowest duty Candela writes to it, in percent.
    pub(crate) fn lowest(&self) -> f32 {
        if self.use_ == Use::Pump {
            PUMP_FLOOR
        } else if self.name.to_ascii_uppercase().contains("CPU") || self.name == unnamed(self.n) {
            CPU_FLOOR
        } else {
            0.0
        }
    }
}

/// The name of a header the board's layout doesn't name.
fn unnamed(n: u8) -> String {
    format!("Fan {n}")
}

const ASUS: &[(&str, &[Spot])] = &[
    (
        "ROG CROSSHAIR X870E HERO",
        &[
            Some(("Chassis 1", F)),
            Some(("CPU", F)),
            Some(("Chassis 2", F)),
            Some(("Chassis 3", F)),
            Some(("Chassis 4", F)),
            Some(("Water Pump", P)),
            Some(("AIO Pump", P)),
        ],
    ),
    (
        "ROG CROSSHAIR X870E APEX",
        &[
            Some(("Chassis 1", F)),
            Some(("CPU", F)),
            Some(("Chassis 2", F)),
            Some(("Extra Flow", F)),
            None,
            Some(("Water Pump", P)),
            Some(("AIO Pump", P)),
        ],
    ),
    (
        "ROG STRIX X870E-E GAMING WIFI",
        &[
            Some(("Chassis 1", F)),
            Some(("CPU", F)),
            Some(("Chassis 2", F)),
            Some(("Chassis 3", F)),
            Some(("Chassis 4", F)),
            Some(("Chassis 5", F)),
            Some(("AIO Pump", P)),
        ],
    ),
    (
        "PRIME B650-PLUS",
        &[
            Some(("Chassis 1", F)),
            Some(("CPU", F)),
            Some(("Chassis 2", F)),
            Some(("Chassis 3", F)),
            Some(("CPU Optional", Use::SpeedOnly)),
            Some(("AIO Pump", P)),
            None,
        ],
    ),
];

const GB_B650: &[Spot] = &[
    Some(("CPU", F)),
    Some(("System 1", F)),
    Some(("System 2", F)),
    Some(("System 3", F)),
    Some(("System 4 / Pump", P)),
    Some(("CPU Optional", F)),
];
const GB_FIVE: &[Spot] = &[
    Some(("CPU", F)),
    Some(("System 1", F)),
    Some(("System 2", F)),
    Some(("System 3", F)),
    Some(("CPU Optional", F)),
];
const GB_SECOND: &[Spot] = &[
    Some(("System 5 / Pump", P)),
    Some(("System 6 / Pump", P)),
    Some(("System 4", F)),
];

/// A Gigabyte row: products, a prefix match, the first chip and its layout
/// (`None`: not named), the second chip's layout.
struct GbRow {
    products: &'static [&'static str],
    prefix: bool,
    chip: &'static str,
    first: Option<&'static [Spot]>,
    second: Option<&'static [Spot]>,
}

const GIGABYTE: &[GbRow] = &[
    GbRow {
        products: &["B650 AORUS ELITE"],
        prefix: true,
        chip: "IT8689E",
        first: Some(GB_B650),
        second: None,
    },
    GbRow {
        products: &[
            "B650 GAMING X AX",
            "B650E AORUS ELITE AX ICE",
            "B650M AORUS PRO",
            "B650M AORUS ELITE",
        ],
        prefix: false,
        chip: "IT8689E",
        first: Some(GB_B650),
        second: None,
    },
    GbRow {
        products: &["B650 EAGLE AX", "X670E AORUS XTREME"],
        prefix: false,
        chip: "IT8689E",
        first: Some(GB_FIVE),
        second: None,
    },
    GbRow {
        products: &[
            "X870 AORUS ELITE WIFI7",
            "X870 AORUS ELITE WIFI7 ICE",
            "X870E AORUS PRO",
            "X870E AORUS PRO ICE",
            "X870E AORUS XTREME AI TOP",
        ],
        prefix: false,
        chip: "IT8696E",
        first: Some(GB_FIVE),
        second: Some(GB_SECOND),
    },
    GbRow {
        products: &["Z690 AORUS PRO", "Z690 AORUS MASTER", "Z790 AORUS PRO X"],
        prefix: false,
        chip: "IT8689E",
        first: None,
        second: Some(GB_SECOND),
    },
    GbRow {
        products: &[
            "X570 AORUS MASTER",
            "X570 AORUS PRO",
            "X570 AORUS ULTRA",
            "B550 AORUS MASTER",
            "B550 AORUS PRO",
            "B550 VISION D",
        ],
        prefix: false,
        chip: "IT8688E",
        first: None,
        second: Some(GB_SECOND),
    },
];

const MSI_6687: &[Spot] = &[
    Some(("CPU Fan", F)),
    Some(("Pump Fan", P)),
    Some(("System Fan 1", F)),
    Some(("System Fan 2", F)),
    Some(("System Fan 3", F)),
    Some(("System Fan 4", F)),
    Some(("System Fan 5", F)),
    Some(("System Fan 6", F)),
];
/// The NCT6687D-R by channel (4.3's channel table, open questions 47 and 51):
/// header n is channel n - 1. Chipset Fan, EZ-Connect Fan and System Fan 7 are
/// read only; channels 4 to 8 have no header.
const MSI_6687R: &[Spot] = &[
    Some(("CPU Fan", F)),
    Some(("Pump Fan", P)),
    Some(("Chipset Fan", Use::SpeedOnly)),
    Some(("EZ-Connect Fan", Use::SpeedOnly)),
    None,
    None,
    None,
    None,
    None,
    Some(("System Fan 7", Use::SpeedOnly)),
    Some(("System Fan 6", F)),
    Some(("System Fan 5", F)),
    Some(("System Fan 4", F)),
    Some(("System Fan 3", F)),
    Some(("System Fan 2", F)),
    Some(("System Fan 1", F)),
];

const ASROCK: &[(&str, &[Spot])] = &[
    (
        "X870E Taichi",
        &[
            Some(("Water Pump", P)),
            Some(("Chassis 3", F)),
            Some(("Chassis 4", F)),
            Some(("MOS Fan", F)),
        ],
    ),
    (
        "Z790 Taichi",
        &[
            Some(("CPU Fan 1", F)),
            Some(("Chassis 4", F)),
            Some(("CPU Fan 2", F)),
            Some(("Chassis 2", F)),
            Some(("Chassis 1", F)),
            Some(("MOS Fan 1", F)),
        ],
    ),
    (
        "B850I Lightning WiFi",
        &[
            Some(("CPU Fan", F)),
            Some(("AIO Pump", P)),
            Some(("", F)),
            Some(("Chassis Fan", F)),
        ],
    ),
];

fn same(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim())
}

fn gigabyte_row(board: &BoardName) -> Option<&'static GbRow> {
    if !board.maker_is("Gigabyte") {
        return None;
    }
    let product = board.product.trim().to_ascii_uppercase();
    GIGABYTE.iter().find(|row| {
        row.products.iter().any(|p| {
            if row.prefix {
                product.starts_with(&p.to_ascii_uppercase())
            } else {
                same(&product, p)
            }
        })
    })
}

/// The layout section 9 gives for `chip` on `board`, if any.
fn layout(chip: &str, second: bool, board: &BoardName) -> Option<&'static [Spot]> {
    let msi = board.is_msi();
    match chip {
        "NCT6701D" | "NCT6799D" if board.maker_is("ASUS") => ASUS
            .iter()
            .find(|(p, _)| same(&board.product, p))
            .map(|(_, l)| *l),
        "NCT6687D" if msi => Some(MSI_6687),
        "NCT6687D-R" if msi => Some(MSI_6687R),
        "NCT6683D" | "NCT6686D" | "NCT6687D" if board.maker_is("ASRock") => ASROCK
            .iter()
            .find(|(p, _)| same(&board.product, p))
            .map(|(_, l)| *l),
        _ => {
            let row = gigabyte_row(board)?;
            if second {
                row.second
            } else if row.chip == chip {
                row.first
            } else {
                None
            }
        }
    }
}

/// Header `n` (from 1) of `chip` on `board`: the board's name for it, or "Fan n";
/// `None` when the board doesn't wire it.
pub(crate) fn header(chip: &str, second: bool, board: &BoardName, n: u8) -> Option<Header> {
    let spot = layout(chip, second, board)
        .and_then(|l| l.get(usize::from(n) - 1).copied())
        .unwrap_or(Some(("", F)))?;
    let (name, use_) = spot;
    let name = if name.is_empty() {
        unnamed(n)
    } else {
        name.to_string()
    };
    // 2.7: a header named as a pump is a pump, whatever the table says.
    let use_ = if use_ == F && is_pump_name(&name) {
        P
    } else {
        use_
    };
    Some(Header { n, name, use_ })
}

/// 2.7: Pump, AIO Pump, Water Pump, W_PUMP, "System Fan n / Pump".
pub(crate) fn is_pump_name(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    upper.contains("PUMP")
}

/// Temperature `i` (from 0) of an ITE chip on a Gigabyte board of section 9.
pub(crate) fn ite_temp_label(
    chip: &str,
    second: bool,
    board: &BoardName,
    i: usize,
) -> Option<&'static str> {
    gigabyte_row(board)?;
    if second {
        return ["PCIe x4", "External 2", "System 2"].get(i).copied();
    }
    if chip != "IT8689E" && chip != "IT8696E" {
        return None;
    }
    let product = board.product.trim().to_ascii_uppercase();
    let sixth = if product.starts_with("B650") {
        Some("VSoC MOS")
    } else if product.starts_with("X870 AORUS ELITE WIFI7") {
        Some("EC")
    } else {
        None
    };
    match i {
        0 => Some("System"),
        1 => Some("PCH"),
        2 => Some("CPU"),
        3 => Some("PCIe x16"),
        4 => Some("VRM MOS"),
        5 => sixth,
        _ => None,
    }
}

/// Monitoring value `i` of the EC layout on an MSI board (4.2, 4.3).
pub(crate) fn ec_temp_label(chip: &str, board: &BoardName, i: usize) -> Option<&'static str> {
    if !board.is_msi() {
        return None;
    }
    let names: &[&str] = match chip {
        "NCT6687D" => &[
            "CPU",
            "System",
            "VRM MOS",
            "Chipset",
            "CPU socket",
            "PCIe x1",
            "M.2 slot 1",
        ],
        "NCT6687D-R" => &["CPU core", "System", "VRM MOS", "Chipset"],
        _ => &[],
    };
    names.get(i).copied()
}
