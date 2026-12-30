//! PCI identifiers and addresses, used to recognise graphics cards and chipsets.

use serde::{Deserialize, Serialize};
use std::fmt;

/// Vendor, device and subsystem ids of a PCI function.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PciIds {
    pub vendor: u16,
    pub device: u16,
    pub subsystem_vendor: u16,
    pub subsystem_device: u16,
}

impl fmt::Display for PciIds {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{:04X}:{:04X} (subsystem {:04X}:{:04X})",
            self.vendor, self.device, self.subsystem_vendor, self.subsystem_device
        )
    }
}

/// Bus, device and function of a PCI function (the domain is assumed to be 0).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PciAddress {
    pub bus: u8,
    pub device: u8,
    pub function: u8,
}

impl PciAddress {
    /// Parses `"0000:01:00.0"` (sysfs) or `"01:00.0"`.
    pub fn parse(s: &str) -> Option<Self> {
        let s = s.trim();
        let parts: Vec<&str> = s.split(':').collect();
        let (bus, rest) = match parts.as_slice() {
            [_, bus, rest] | [bus, rest] => (*bus, *rest),
            _ => return None,
        };
        let (device, function) = rest.split_once('.')?;
        Some(Self {
            bus: u8::from_str_radix(bus, 16).ok()?,
            device: u8::from_str_radix(device, 16).ok()?,
            function: u8::from_str_radix(function, 16).ok()?,
        })
    }
}

impl fmt::Display for PciAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:02x}:{:02x}.{}", self.bus, self.device, self.function)
    }
}

/// Device ids of the graphics built into AMD processors (Raven Ridge on): Raven
/// and Picasso, Renoir, Cezanne, Lucienne, Barcelo, Rembrandt, Van Gogh,
/// Mendocino, Raphael (Ryzen 7000), Phoenix and Phoenix 2, Granite Ridge (Ryzen
/// 9000), Strix Point, Strix Halo and Krackan Point. Their subsystem ids are the
/// mainboard's or the laptop's, so on an ASUS board they look like an ASUS card.
const AMD_INTEGRATED: &[u16] = &[
    0x15DD, 0x15D8, 0x1636, 0x1638, 0x164C, 0x15E7, 0x1681, 0x163F, 0x1506, 0x164E, 0x15BF,
    0x15C8, 0x13C0, 0x150E, 0x1586, 0x1114,
];

/// Whether `ids` are the graphics built into the processor (an AMD APU's), not a
/// graphics card: they carry no lighting controller.
pub fn is_integrated_gpu(ids: &PciIds) -> bool {
    ids.vendor == 0x1002 && AMD_INTEGRATED.contains(&ids.device)
}

/// Parses a sysfs id file such as `"0x10de\n"`.
pub fn parse_sysfs_hex(s: &str) -> Option<u16> {
    let s = s.trim();
    let s = s.strip_prefix("0x").unwrap_or(s);
    u16::from_str_radix(s, 16).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_formats_addresses() {
        let a = PciAddress::parse("0000:01:00.0").unwrap();
        assert_eq!(
            a,
            PciAddress {
                bus: 1,
                device: 0,
                function: 0
            }
        );
        assert_eq!(a.to_string(), "01:00.0");
        assert_eq!(PciAddress::parse("0a:1f.3").unwrap().to_string(), "0a:1f.3");
        assert!(PciAddress::parse("01-00.0").is_none());
        assert!(PciAddress::parse("zz:00.0").is_none());
    }

    #[test]
    fn parses_sysfs_ids_and_formats_them() {
        assert_eq!(parse_sysfs_hex("0x10de\n"), Some(0x10DE));
        assert_eq!(parse_sysfs_hex("790b"), Some(0x790B));
        assert_eq!(parse_sysfs_hex("nope"), None);
        let ids = PciIds {
            vendor: 0x10DE,
            device: 0x2B85,
            subsystem_vendor: 0x1043,
            subsystem_device: 0x89E3,
        };
        assert_eq!(ids.to_string(), "10DE:2B85 (subsystem 1043:89E3)");
    }

    #[test]
    fn the_ryzen_7000_graphics_on_an_asus_board_are_integrated_not_a_card() {
        // A ROG STRIX X670E-E with a Ryzen 9 7950X, from an owner's log.
        let igpu = PciIds {
            vendor: 0x1002,
            device: 0x164E,
            subsystem_vendor: 0x1043,
            subsystem_device: 0x8877,
        };
        assert!(is_integrated_gpu(&igpu));
        // The TUF RX 7900 XTX next to it is a card.
        let card = PciIds {
            device: 0x744C,
            subsystem_device: 0x0000,
            ..igpu
        };
        assert!(!is_integrated_gpu(&card));
        assert!(!is_integrated_gpu(&PciIds { vendor: 0x10DE, ..igpu }));
    }
}
