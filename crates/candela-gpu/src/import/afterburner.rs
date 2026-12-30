//! MSI Afterburner's card profile files (description 3.1, 4.1 to 4.6 and 5.1):
//! one INI-like text file per card ever seen, named after the card's PCI
//! identity, with a start-up set, five slots and the captured defaults, each
//! set holding plain keys and a hex encoded binary V/F curve.

use crate::model::{Pci, Vendor};

/// The sections the user can import from, in the order they are shown:
/// what Afterburner applies at its start, then the five slots (4.1).
pub const OFFERED: [&str; 6] = ["Startup", "Profile1", "Profile2", "Profile3", "Profile4", "Profile5"];

/// Every section that holds a set; `Defaults` and the pre-sleep copy only
/// serve as a stock copy (7.4), never as an import.
const SET_SECTIONS: [&str; 8] = [
    "Startup",
    "Profile1",
    "Profile2",
    "Profile3",
    "Profile4",
    "Profile5",
    "Defaults",
    "PreSuspendedMode",
];

/// How a set's section is called on the page.
pub fn section_label(section: &str) -> String {
    match section {
        "Startup" => "Applied by Afterburner at its start".to_string(),
        s => match s.strip_prefix("Profile") {
            Some(n) => format!("Slot {n}"),
            None => s.to_string(),
        },
    }
}

/// Whether a file in the profiles folder may be a card's profile: a `.cfg`
/// that isn't the global settings or one of the slot marker files (3.1).
pub fn is_card_file(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let Some(stem) = lower.strip_suffix(".cfg") else {
        return false;
    };
    let marker = stem
        .strip_prefix("profile")
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    stem != "msiafterburner" && !marker
}

/// The card a file's name names (5.1):
/// `VEN_vvvv&DEV_dddd&SUBSYS_ssssssss&REV_rr&BUS_b&DEV_d&FN_f.cfg`, the ids
/// in hex, the bus, device and function in **decimal**.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileCard {
    pub vendor: u16,
    pub device: u16,
    pub subsystem_device: u16,
    pub subsystem_vendor: u16,
    pub bus: u8,
    pub slot: u8,
    pub function: u8,
}

impl FileCard {
    /// The maker by PCI vendor id; `None` for others.
    pub fn maker(&self) -> Option<Vendor> {
        match self.vendor {
            0x10DE => Some(Vendor::Nvidia),
            0x1002 => Some(Vendor::Amd),
            _ => None,
        }
    }

    /// Whether `pci` has the same four ids (the revision isn't compared: NVML
    /// doesn't report it, 5.1 step 1).
    pub fn same_ids(&self, pci: &Pci) -> bool {
        self.vendor == pci.vendor
            && self.device == pci.device_id
            && self.subsystem_vendor == pci.subsystem_vendor
            && self.subsystem_device == pci.subsystem_device
    }

    /// Whether `pci` is also at the same place on the bus (5.1 step 2).
    pub fn same_place(&self, pci: &Pci) -> bool {
        self.bus == pci.bus && self.slot == pci.device && self.function == pci.function
    }

    /// Whether a Windows hardware id (`PCI\VEN_1002&DEV_747E&SUBSYS_53261849&REV_C8\...`)
    /// has the same four ids (AMD, whose reading has no PCI address: 5.1 step 5).
    pub fn same_hardware_id(&self, id: &str) -> bool {
        let up = id.to_ascii_uppercase();
        let hex = |key: &str, len: usize| -> Option<u32> {
            let at = up.find(key)? + key.len();
            u32::from_str_radix(up.get(at..at + len)?, 16).ok()
        };
        let (Some(vendor), Some(device), Some(sub)) =
            (hex("VEN_", 4), hex("DEV_", 4), hex("SUBSYS_", 8))
        else {
            return false;
        };
        vendor == u32::from(self.vendor)
            && device == u32::from(self.device)
            && sub == (u32::from(self.subsystem_device) << 16 | u32::from(self.subsystem_vendor))
    }
}

/// The card file `name` belongs to; the reason when it names none (another
/// file, a renamed copy, or the placeholder with device 0000).
pub fn file_card(name: &str) -> Result<FileCard, String> {
    let not = || format!("{name} isn't named after a card's PCI identity");
    let up = name.to_ascii_uppercase();
    let stem = up.strip_suffix(".CFG").ok_or_else(not)?;
    let parts: Vec<&str> = stem.split('&').collect();
    let [ven, dev, subsys, rev, bus, slot, func] = parts.as_slice() else {
        return Err(not());
    };
    let hex = |part: &str, key: &str, len: usize| -> Option<u32> {
        let v = part.strip_prefix(key)?;
        (v.len() == len).then(|| u32::from_str_radix(v, 16).ok())?
    };
    let dec = |part: &str, key: &str, max: u32| -> Option<u8> {
        let v = part.strip_prefix(key)?;
        let n: u32 = (!v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()))
            .then(|| v.parse().ok())??;
        (n <= max).then_some(n as u8)
    };
    let card = (|| {
        hex(rev, "REV_", 2)?;
        let sub = hex(subsys, "SUBSYS_", 8)?;
        Some(FileCard {
            vendor: hex(ven, "VEN_", 4)? as u16,
            device: hex(dev, "DEV_", 4)? as u16,
            subsystem_device: (sub >> 16) as u16,
            subsystem_vendor: (sub & 0xFFFF) as u16,
            bus: dec(bus, "BUS_", 255)?,
            slot: dec(slot, "DEV_", 31)?,
            function: dec(func, "FN_", 7)?,
        })
    })()
    .ok_or_else(not)?;
    if card.device == 0 {
        return Err(format!("{name} is Afterburner's placeholder, not a card"));
    }
    Ok(card)
}

/// One point of a curve as stored: its voltage, the "base" clock read when the
/// set was saved and the user's offset there (4.3). The point's clock is base
/// plus offset.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CurvePoint {
    pub mv: f64,
    pub base: f64,
    pub offset: f64,
}

impl CurvePoint {
    /// The clock Afterburner runs the card at on this point's voltage.
    pub fn clock(&self) -> f64 {
        self.base + self.offset
    }
}

/// A set's `VFCurve` block (4.3): only the points in use.
#[derive(Clone, Debug, PartialEq)]
pub struct Curve {
    pub version: u32,
    /// The word at offset 8: 0 on every NVIDIA file seen; its meaning is open
    /// (description 14.3).
    pub word8: u32,
    pub points: Vec<CurvePoint>,
}

/// The block's layout versions and their lengths in bytes (4.3).
const LAYOUTS: [(u32, usize); 2] = [(0x0002_0000, 3224), (0x0002_0001, 3228)];

/// Room for 256 points from offset 12.
const MAX_POINTS: usize = 256;

/// The voltages a point may have (5.3).
const VOLTS: std::ops::RangeInclusive<f64> = 400.0..=1300.0;

/// A `VFCurve` value read, or why it can't be (5.3). `vendor` decides the
/// point counts that are known (2).
pub fn curve(hex: &str, vendor: Vendor) -> Result<Curve, String> {
    let hex = hex.trim();
    let hex = hex.strip_suffix(['h', 'H']).unwrap_or(hex);
    if !hex.len().is_multiple_of(2) || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("its curve isn't hex text".into());
    }
    let bytes: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).expect("checked hex"))
        .collect();
    let word = |at: usize| {
        bytes
            .get(at..at + 4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    };
    let float = |at: usize| word(at).map(|w| f64::from(f32::from_bits(w)));
    let version = word(0).ok_or("its curve is too short")?;
    let Some((_, len)) = LAYOUTS.iter().find(|(v, _)| *v == version) else {
        return Err(format!("its curve has an unknown layout ({version:#010x})"));
    };
    if bytes.len() != *len {
        return Err(format!(
            "its curve is {} bytes long, not {len}",
            bytes.len()
        ));
    }
    let count = word(4).expect("long enough") as usize;
    let known: &[usize] = match vendor {
        Vendor::Nvidia => &[80, 127, 128],
        Vendor::Amd => &[2, 8],
    };
    if !known.contains(&count) || count > MAX_POINTS {
        return Err(format!("its curve has {count} points, a number not seen on these cards"));
    }
    let word8 = word(8).expect("long enough");
    let mut points = Vec::with_capacity(count);
    for n in 0..count {
        let at = 12 + 12 * n;
        let (Some(mv), Some(base), Some(offset)) = (float(at), float(at + 4), float(at + 8)) else {
            return Err("its curve is cut short".into());
        };
        if !(mv.is_finite() && base.is_finite() && offset.is_finite()) {
            return Err(format!("its curve's point {n} isn't a number"));
        }
        if !VOLTS.contains(&mv) {
            return Err(format!("its curve's point {n} is at {mv} mV, outside 400 to 1300 mV"));
        }
        if points.last().is_some_and(|p: &CurvePoint| mv <= p.mv) {
            return Err(format!("its curve's voltages don't rise at point {n}"));
        }
        points.push(CurvePoint { mv, base, offset });
    }
    Ok(Curve {
        version,
        word8,
        points,
    })
}

/// One set's values as stored (4.2), the units as the file has them. `None`:
/// the key is missing or empty ("not set").
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Set {
    /// NVIDIA: percent of the default power limit; AMD: a percent offset.
    pub power: Option<i64>,
    /// NVIDIA: the temperature limit, °C.
    pub thermal: Option<i64>,
    /// NVIDIA: the core clock offset slider, kHz.
    pub core_boost_khz: Option<i64>,
    /// NVIDIA: the memory clock offset slider, kHz in Afterburner's unit (half
    /// the effective rate).
    pub mem_boost_khz: Option<i64>,
    /// NVIDIA: the voltage boost slider, percent. Never imported.
    pub voltage_boost: Option<i64>,
    /// AMD: the highest core clock, kHz (NVIDIA: unknown, skipped).
    pub core_clock_khz: Option<i64>,
    /// AMD: the highest memory clock, kHz.
    pub mem_clock_khz: Option<i64>,
    /// AMD: the core voltage, mV.
    pub core_voltage_mv: Option<i64>,
    /// The fan keys that are set, as `key=value`. Never imported.
    pub fans: Vec<String>,
    pub curve: Option<Curve>,
}

impl Set {
    /// Whether the set holds the card's stock curve: a curve and every offset 0
    /// (within 0.5 MHz) with no core offset key (7.4 step 2).
    pub fn is_stock(&self) -> bool {
        self.curve
            .as_ref()
            .is_some_and(|c| c.points.iter().all(|p| p.offset.abs() <= 0.5))
            && self.core_boost_khz.unwrap_or(0) == 0
    }
}

/// A set section as read.
#[derive(Clone, Debug, PartialEq)]
pub enum SetRead {
    /// No value besides `Format` (a slot never saved; the start-up set while
    /// Afterburner applies nothing at start): not offered.
    Empty,
    /// The set can't be used, and why (5.3).
    Refused(String),
    Read(Box<Set>),
}

/// A card file's set sections in file order (first of a name only).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CardFile {
    pub sets: Vec<(String, SetRead)>,
}

impl CardFile {
    /// Section `name`'s set.
    pub fn set(&self, name: &str) -> Option<&SetRead> {
        self.sets.iter().find(|(n, _)| n == name).map(|(_, s)| s)
    }

    /// Whether some set couldn't be read: the file may have been caught while
    /// Afterburner saved it (3.1), worth one more read.
    pub fn has_refused(&self) -> bool {
        self.sets.iter().any(|(_, s)| matches!(s, SetRead::Refused(_)))
    }
}

/// A card file's text (3.1, 4.1): `[Section]` lines, then `Key=Value` lines,
/// LF or CR LF, a byte order mark allowed. `vendor` is the maker the file's
/// name gives.
pub fn parse(bytes: &[u8], vendor: Vendor) -> Result<CardFile, String> {
    if bytes.len() as u64 > super::MAX_BYTES {
        return Err("the file is larger than 1 MB: not a profile".into());
    }
    let text = super::text(bytes).ok_or("the file isn't text")?;
    let mut sections: Vec<(String, Vec<(String, String)>)> = Vec::new();
    for line in text.lines() {
        let line = line.trim_end_matches('\r').trim();
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            sections.push((name.to_string(), Vec::new()));
        } else if let (Some((key, value)), Some((_, keys))) = (line.split_once('='), sections.last_mut())
        {
            keys.push((key.to_string(), value.to_string()));
        }
    }
    let mut file = CardFile::default();
    for (name, keys) in &sections {
        if !SET_SECTIONS.contains(&name.as_str()) || file.set(name).is_some() {
            continue;
        }
        file.sets.push((name.clone(), read_set(keys, vendor)));
    }
    Ok(file)
}

/// One set's keys (4.2): unknown keys are ignored, an empty value is "not set".
fn read_set(keys: &[(String, String)], vendor: Vendor) -> SetRead {
    let value = |key: &str| {
        keys.iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.trim())
            .filter(|v| !v.is_empty())
    };
    if !keys.iter().any(|(k, v)| k != "Format" && !v.trim().is_empty()) {
        return SetRead::Empty;
    }
    if value("Format") != Some("2") {
        return SetRead::Refused("its layout (Format) isn't the one known (2)".into());
    }
    let number = |key: &str| -> Result<Option<i64>, String> {
        value(key)
            .map(|v| v.parse::<i64>().map_err(|_| format!("its {key} value {v:?} isn't a number")))
            .transpose()
    };
    let read = || -> Result<Set, String> {
        let mut fans = Vec::new();
        for key in ["FanMode", "FanSpeed", "FanMode2", "FanSpeed2"] {
            if let Some(v) = number(key)? {
                fans.push(format!("{key}={v}"));
            }
        }
        Ok(Set {
            power: number("PowerLimit")?,
            thermal: number("ThermalLimit")?,
            core_boost_khz: number("CoreClkBoost")?,
            mem_boost_khz: number("MemClkBoost")?,
            voltage_boost: number("CoreVoltageBoost")?,
            core_clock_khz: number("CoreClk")?,
            mem_clock_khz: number("MemClk")?,
            core_voltage_mv: number("CoreVoltage")?,
            fans,
            curve: value("VFCurve").map(|v| curve(v, vendor)).transpose()?,
        })
    };
    // Read to check every number; ThermalPrioritize is only checked.
    match number("ThermalPrioritize").and_then(|_| read()) {
        Ok(set) => SetRead::Read(Box::new(set)),
        Err(why) => SetRead::Refused(why),
    }
}
