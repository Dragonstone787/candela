//! The screens this driver drives (section 2.3 of the description) and the
//! Corsair ids it never opens (section 2.4).

/// Corsair's USB vendor id.
pub const VID: u16 = 0x1B1C;

/// The screen families of section 2.3 that Candela drives. The iCUE NEXUS (NX)
/// is not one of them: see the module docs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variant {
    /// The iCUE LINK screens (LCD-L): the pump cover of the TITAN coolers and the
    /// XD5 and XD6 ELITE LCD.
    Link,
    /// The ELITE LCD pump caps (LCD-E).
    Elite,
    /// The XC7 ELITE LCD CPU block (LCD-X): a screen, 31 LEDs and the liquid
    /// temperature.
    Xc7,
    /// The NAUTILUS LCD CAP (LCD-N).
    Nautilus,
}

impl Variant {
    /// Byte 2 of every picture piece (section 4.3).
    pub const fn family(self) -> u8 {
        match self {
            Variant::Link => 0x01,
            Variant::Elite | Variant::Xc7 | Variant::Nautilus => 0x00,
        }
    }

    /// Whether it answers the firmware report 05. Section 4.3 lists the XC7 and the
    /// NAUTILUS (and the NEXUS); section 7.3 says every screen's firmware is read at
    /// open. Candela asks only those 4.3 lists (open question 14).
    pub const fn reads_firmware(self) -> bool {
        matches!(self, Variant::Xc7 | Variant::Nautilus)
    }

    /// Whether it has the 31 LEDs and the liquid temperature (the XC7 only).
    pub const fn is_xc7(self) -> bool {
        matches!(self, Variant::Xc7)
    }
}

/// One product id of section 2.3.
#[derive(Debug, PartialEq, Eq)]
pub struct Model {
    pub pid: u16,
    pub name: &'static str,
    pub variant: Variant,
}

const fn model(pid: u16, name: &'static str, variant: Variant) -> Model {
    Model { pid, name, variant }
}

/// Every screen of section 2.3 but the NEXUS. The two ELITE LCD ids and the two
/// NAUTILUS ids aren't told apart by the description, so each pair shares a name.
pub const MODELS: &[Model] = &[
    model(0x0C4E, "iCUE LINK LCD pump cover", Variant::Link),
    model(0x0C43, "iCUE LINK XD5 / XD6 ELITE LCD", Variant::Link),
    model(0x0C33, "ELITE LCD pump cap", Variant::Elite),
    model(0x0C39, "ELITE LCD pump cap", Variant::Elite),
    model(0x0C42, "XC7 ELITE LCD", Variant::Xc7),
    model(0x0C55, "NAUTILUS LCD CAP", Variant::Nautilus),
    model(0x0C57, "NAUTILUS LCD CAP", Variant::Nautilus),
];

/// The iCUE NEXUS (NX): in section 2.3, but its picture interface isn't stated, so
/// it is never opened (open question 13).
pub const NEXUS: u16 = 0x1B8E;

/// Section 2.4: Corsair ids that other protocols use, or Candela's other drivers.
/// Never opened by this driver.
pub const NEVER: &[u16] = &[
    // Asetek-based Hydro coolers.
    0x0C02, 0x0C03, 0x0C07, 0x0C08, 0x0C09, 0x0C0A, 0x0C12, 0x0C13, 0x0C15, 0x0C16,
    // CoolIT-based coolers.
    0x0C04, // Corsair ONE.
    0x0C14,
    // Commander Pro, Lighting Nodes, Commander Core (and ST, XT), iCUE LINK hub:
    // Candela's own drivers.
    0x0C10, 0x0C0B, 0x0C1A, 0x0C1C, 0x0C32, 0x0C2A, 0x0C3F,
    // AXi power supplies: the serial dongle and the vendor-class models.
    0x1C00, 0x1C02, 0x1C0E, 0x1C0F, 0x1C10, 0x1C11, // XENEON EDGE.
    0x1D0D,
];

/// The model with product id `pid` (vendor [`VID`]), if this driver drives it. Ids
/// in [`NEVER`] and the [`NEXUS`] never are.
pub fn find(pid: u16) -> Option<&'static Model> {
    if NEVER.contains(&pid) || pid == NEXUS {
        return None;
    }
    MODELS.iter().find(|m| m.pid == pid)
}
