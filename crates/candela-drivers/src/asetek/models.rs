//! The coolers of section 2: the nine Corsair ids Candela drives, the H80i PRO it only
//! reads, and the one id it recognises and never opens (section 2.3).

use super::DRIVER;
use crate::SupportedDevice;

/// Corsair's USB vendor id.
pub(crate) const CORSAIR: u16 = 0x1B1C;
/// The id of the EVGA CLC and the old NZXT Krakens (section 2.3): two message sets
/// that can't be told apart, so it is listed and never opened.
pub(crate) const RECOGNISED_ONLY: (u16, u16) = (0x2433, 0xB200);

/// The two message sets (sections 2.1 and 2.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Variant {
    /// Fifth generation: one configuration, curve, pump and status message each,
    /// every one answered with the 32-byte status report.
    G5,
    /// Sixth generation (PRO): short requests and replies, one command byte each.
    G6,
}

/// One cooler of section 2.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Model {
    pub pid: u16,
    pub name: &'static str,
    pub variant: Variant,
    /// Its fan channels: one header for both fans on G5, one per fan on G6.
    pub fans: u8,
    /// Only read, never set (the H80i PRO: one source, on Windows only; instruction 7).
    pub reads_only: bool,
}

impl Model {
    /// The bulk OUT and IN endpoints of interface 0 (section 3.1).
    pub fn endpoints(&self) -> (u8, u8) {
        match self.variant {
            Variant::G5 => (0x02, 0x82),
            Variant::G6 => (0x01, 0x81),
        }
    }
}

const fn g5(pid: u16, name: &'static str) -> Model {
    Model {
        pid,
        name,
        variant: Variant::G5,
        fans: 1,
        reads_only: false,
    }
}

const fn g6(pid: u16, name: &'static str, fans: u8) -> Model {
    Model {
        pid,
        name,
        variant: Variant::G6,
        fans,
        reads_only: false,
    }
}

const fn read_only(m: Model) -> Model {
    Model {
        reads_only: true,
        ..m
    }
}

/// The Corsair coolers of section 2, one row per product id.
pub(crate) const MODELS: &[Model] = &[
    g5(0x0C02, "Hydro H80i GT"),
    g5(0x0C03, "Hydro H100i GTX"),
    g5(0x0C07, "Hydro H110i GTX"),
    g5(0x0C08, "Hydro H80i v2"),
    g5(0x0C09, "Hydro H100i v2"),
    // "H110i GT V2" to one source; two of three call it H115i.
    g5(0x0C0A, "Hydro H115i"),
    g6(0x0C12, "Hydro H150i PRO", 3),
    g6(0x0C13, "Hydro H115i PRO", 2),
    g6(0x0C15, "Hydro H100i PRO", 2),
    read_only(g6(0x0C16, "Hydro H80i PRO", 2)),
];

/// The model of `vid:pid`, if it is one of the ten Corsair coolers; never another id.
pub(crate) fn model_of(vid: u16, pid: u16) -> Option<&'static Model> {
    MODELS.iter().find(|m| vid == CORSAIR && m.pid == pid)
}

const fn entry(m: &Model) -> SupportedDevice {
    SupportedDevice {
        driver: DRIVER,
        vendor: "Corsair",
        name: m.name,
        vid: CORSAIR,
        pid: Some(m.pid),
        interface: None,
        usage_page: None,
        usage: None,
        collection: None,
        experimental: true,
    }
}

/// The devices of section 2. They are raw USB, not HID: [`super::detect`] finds
/// them. The last entry is the EVGA CLC and old NZXT Kraken id, listed as not driven
/// ([`super::driven`]) and never opened. Every entry is experimental: none of these
/// coolers has been tried with Candela.
pub const SUPPORTED: &[SupportedDevice] = &entries::<{ MODELS.len() + 1 }>();

const fn entries<const N: usize>() -> [SupportedDevice; N] {
    let mut out = [entry(&MODELS[0]); N];
    let mut i = 0;
    while i < MODELS.len() {
        out[i] = entry(&MODELS[i]);
        i += 1;
    }
    out[MODELS.len()] = SupportedDevice {
        vendor: "EVGA and NZXT",
        name: "CLC 120 to 360, Kraken X31 to X61",
        vid: RECOGNISED_ONLY.0,
        pid: Some(RECOGNISED_ONLY.1),
        ..entry(&MODELS[0])
    };
    out
}
