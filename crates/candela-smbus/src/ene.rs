//! ASUS graphics cards with an ENE (ASUS Aura) lighting controller.
//!
//! What the controller expects, learned from OpenRGB's ENE SMBus driver and its
//! GPU detector, and cross-checked against SignalRGB's ASUS GPU plugin:
//!
//! - It sits at I²C address 0x67 on the card's I²C port 1 and exposes a 16-bit
//!   register space. A word write to command 0x00 sets the register pointer, with
//!   the register's high byte first on the wire.
//! - Command 0x81 reads the byte at the pointer, 0x01 writes one, 0x03 writes an
//!   SMBus block starting there (OpenRGB sends at most 3 bytes per block and sets
//!   the pointer before every block).
//! - 0x1000: version string; 0x1030: "Micron" on Micron memory, which is skipped;
//!   0x1C00: 64-byte configuration table with per-group LED counts at bytes
//!   3..=10 and channel ids from byte 0x1B (0x13 on some parts).
//! - 0x8020 = 1 selects direct mode, 0x8020 = 0 hands control back to the
//!   controller's own effect; 0x80A0 = 0x01 applies either.
//! - 0x8100: direct colours, 3 bytes per LED in R, B, G order.
//! - 0x80A0 = 0xAA saves the current settings to flash. This driver refuses to
//!   write anything but 0x01 to that register.
//!
//! Every write is two transactions (pointer, then data). If another program talks
//! to the controller in between, the data lands in whatever register that program
//! pointed at, so nothing else may drive the card while Candela does. Three things
//! guard that: both transactions go in one hold of the bus ([`at_register`]), which
//! keeps out everything that takes the same lock (on Windows also the programs that
//! take the mutex hardware tools share, [`crate::ports::NVIDIA_MUTEX`]);
//! while the card runs, the programs known to write to it
//! ([`crate::conflicts::GPU_CONFLICTS`]) are looked for every few seconds, by
//! process name only, and when one runs Candela hands the card back and sends
//! nothing until it is gone ([`Card::look`]); and no colour byte goes out as 0xAA, the
//! value that saves to flash at the apply register ([`safe_color`]).
//!
//! # Layout
//!
//! The configuration table's LED groups say how many LEDs there are, not where. On
//! the ROG Astral RTX 5090 they are one straight light bar along the card's top edge
//! (see [`candela_core::products::asus::astral_rtx5090`]): the groups
//! share that bar in register order, and the `led1_at` option says which end LED 1
//! is at (not documented). Other cards keep one straight zone per group.

use crate::bus::{Op, Reply, SharedBus, bus_seconds, paced_fps};
use crate::conflicts;
use crate::pci::PciIds;
use candela_core::products::asus::astral_rtx5090::Astral5090;
use candela_core::products::asus::tuf_rx7900xtx::TufRx7900Xtx;
use candela_core::products::{Drawing, Model as BuiltModel, ProductModel};
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceOption, DeviceResult, Rgb,
    ZoneInfo, ZoneLayout,
};
use candela_core::Resend;
use serde_json::Value;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Driver name, used in device ids and `disabled_drivers`.
pub const DRIVER: &str = "asus_ene_gpu";
/// Where the controller sits on the card's I²C port.
pub const GPU_ADDRESS: u8 = 0x67;

pub(crate) const CMD_POINTER: u8 = 0x00;
pub(crate) const CMD_READ: u8 = 0x81;
pub(crate) const CMD_WRITE: u8 = 0x01;
pub(crate) const CMD_WRITE_BLOCK: u8 = 0x03;

pub const REG_VERSION: u16 = 0x1000;
pub const REG_MICRON: u16 = 0x1030;
pub const REG_CONFIG: u16 = 0x1C00;
pub const REG_DIRECT: u16 = 0x8020;
pub const REG_APPLY: u16 = 0x80A0;
pub const REG_COLORS: u16 = 0x8100;
/// The only value ever written to [`REG_APPLY`]. (0xAA would save to flash.)
pub const APPLY: u8 = 0x01;
/// Colours of the controller's own effects start here, right after the direct ones.
pub(crate) const REG_EFFECT_COLORS: u16 = 0x8160;
/// Most LEDs whose direct colours fit before the effect colours.
pub const MAX_LEDS: usize = ((REG_EFFECT_COLORS - REG_COLORS) / 3) as usize;
/// Bytes per block write, as OpenRGB sends them.
pub(crate) const MAX_BLOCK: usize = 3;
const CONFIG_LEN: usize = 64;
const GROUPS: usize = 8;
const CONFIG_LED_COUNTS: usize = 0x03;

/// GPU controller versions that OpenRGB drives in direct mode, with the
/// configuration-table offset of their channel ids. All use the colour registers
/// at 0x8100 and per-group LED counts from configuration byte 3.
pub const KNOWN_VERSIONS: &[(&str, usize)] = &[
    ("AUMA0-E6K5-0107", 0x1B),
    ("AUMA0-E6K5-1107", 0x1B),
    ("AUMA0-E6K5-1110", 0x1B),
    ("AUMA0-E6K5-1111", 0x1B),
    ("AUMA0-E6K5-1113", 0x1B), // ROG Astral RTX 5080 (OpenRGB)
    ("AUMA0-E6K5-1114", 0x1B), // ROG Matrix Platinum RTX 5090 (OpenRGB)
    ("AUMA0-E6K5-0008", 0x13),
];

/// Versions OpenRGB knows from motherboards and memory modules, never from
/// graphics cards. Refused on a card like unknown ones, with a clearer note.
const NON_GPU_VERSIONS: &[&str] = &[
    "LED-0116",
    "DIMM_LED-0102",
    "DIMM_LED-0103",
    "AUDA0-E6K5-0101",
    "AUMA0-E6K5-0104",
    "AUMA0-E6K5-0105",
    "AUMA0-E6K5-0106",
    "AUMA0-E8K4-0101",
];

pub const NVIDIA: u16 = 0x10DE;
pub const AMD: u16 = 0x1002;
pub const ASUS: u16 = 0x1043;

/// A graphics card known to carry an ENE controller at [`GPU_ADDRESS`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AsusGpu {
    pub name: &'static str,
    /// PCI vendor id of the GPU: [`NVIDIA`] or [`AMD`].
    pub vendor: u16,
    /// PCI device id of the GPU.
    pub device: u16,
    /// ASUS PCI subsystem id.
    pub subsystem: u16,
}

const RTX_5090: u16 = 0x2B85;

const NAVI31: u16 = 0x744C;
/// The TUF Gaming Radeon RX 7900 XTX (OC Edition)'s subsystem id.
pub const TUF_RX7900XTX_SUBSYSTEM: u16 = 0x0506;
/// The air-cooled ROG Astral RTX 5090s' subsystem ids: the OC, the plain one (two ids),
/// the OC White and the OC BTF (two ids).
const ASTRAL_5090_SUBSYSTEMS: [u16; 6] = [0x89E3, 0x89E4, 0x89E5, 0x8A2E, 0x8A3C, 0x8A5A];

const fn card(name: &'static str, device: u16, subsystem: u16) -> AsusGpu {
    AsusGpu {
        name,
        vendor: NVIDIA,
        device,
        subsystem,
    }
}

const fn radeon(name: &'static str, device: u16, subsystem: u16) -> AsusGpu {
    AsusGpu {
        name,
        vendor: AMD,
        device,
        subsystem,
    }
}

/// ASUS GeForce RTX 30 to 50 and Radeon RX 6000/7000/9000 cards (the ids that say which
/// cards have this controller come from OpenRGB, the RTX 30 and 40 cards' through
/// section 2 of docs/protocols/gpu-lighting.md; the names are Candela's, see
/// [`crate::gpu_cards`]; all at [`GPU_ADDRESS`]). An id only says where to
/// look: a card is driven once its controller names a version of [`KNOWN_VERSIONS`]. Three
/// Astral cards come from the Power Detector+ notes instead
/// (docs/research/asus-astral-power-detector.md, section 7). In the order of the ids.
pub const SUPPORTED_GPUS: &[AsusGpu] = &[
    card("ASUS GeForce RTX 3090 Ti", 0x2203, 0x8870),
    card("ASUS GeForce RTX 3090 Ti", 0x2203, 0x8874),
    card("ASUS GeForce RTX 3090 Ti", 0x2203, 0x8875),
    card("ASUS GeForce RTX 3090", 0x2204, 0x87AD),
    card("ASUS GeForce RTX 3090", 0x2204, 0x87AF),
    card("ASUS GeForce RTX 3090", 0x2204, 0x87B3),
    card("ASUS GeForce RTX 3090", 0x2204, 0x87B5),
    card("ASUS GeForce RTX 3090", 0x2204, 0x87C5),
    card("ASUS GeForce RTX 3090", 0x2204, 0x87CD),
    card("ASUS GeForce RTX 3090", 0x2204, 0x87D9),
    card("ASUS GeForce RTX 3090", 0x2204, 0x8886),
    card("ASUS GeForce RTX 3080", 0x2206, 0x87AA),
    card("ASUS GeForce RTX 3080", 0x2206, 0x87AC),
    card("ASUS GeForce RTX 3080", 0x2206, 0x87B0),
    card("ASUS GeForce RTX 3080", 0x2206, 0x87B2),
    card("ASUS GeForce RTX 3080", 0x2206, 0x87C4),
    card("ASUS GeForce RTX 3080", 0x2206, 0x87CE),
    card("ASUS GeForce RTX 3080", 0x2206, 0x87D1),
    card("ASUS GeForce RTX 3070 Ti", 0x2207, 0x88BC),
    card("ASUS GeForce RTX 3070 Ti", 0x2207, 0x88BD),
    card("ASUS GeForce RTX 3080 Ti", 0x2208, 0x8802),
    card("ASUS GeForce RTX 3080 Ti", 0x2208, 0x8803),
    card("ASUS GeForce RTX 3080 Ti", 0x2208, 0x8807),
    card("ASUS GeForce RTX 3080 Ti", 0x2208, 0x8809),
    card("ASUS GeForce RTX 3080 12GB", 0x220A, 0x886B),
    card("ASUS GeForce RTX 3080 12GB", 0x220A, 0x886C),
    card("ASUS GeForce RTX 3080 12GB", 0x220A, 0x886E),
    card("ASUS GeForce RTX 3080 12GB", 0x220A, 0x886F),
    card("ASUS GeForce RTX 3080 12GB", 0x220A, 0x8887),
    card("ASUS GeForce RTX 3080", 0x2216, 0x8822),
    card("ASUS GeForce RTX 3080", 0x2216, 0x8823),
    card("ASUS GeForce RTX 3080", 0x2216, 0x882B),
    card("ASUS GeForce RTX 3080", 0x2216, 0x882E),
    card("ASUS GeForce RTX 3080", 0x2216, 0x882F),
    card("ASUS GeForce RTX 3080", 0x2216, 0x8830),
    card("ASUS GeForce RTX 3070 Ti", 0x2482, 0x880E),
    card("ASUS GeForce RTX 3070 Ti", 0x2482, 0x8812),
    card("ASUS GeForce RTX 3070 Ti", 0x2482, 0x8813),
    card("ASUS GeForce RTX 3070", 0x2484, 0x87B8),
    card("ASUS GeForce RTX 3070", 0x2484, 0x87B9),
    card("ASUS GeForce RTX 3070", 0x2484, 0x87BE),
    card("ASUS GeForce RTX 3070", 0x2484, 0x87C1),
    card("ASUS GeForce RTX 3070", 0x2484, 0x87C2),
    card("ASUS GeForce RTX 3070", 0x2484, 0x87E0),
    card("ASUS GeForce RTX 3060 Ti", 0x2486, 0x87BA),
    card("ASUS GeForce RTX 3060 Ti", 0x2486, 0x87C6),
    card("ASUS GeForce RTX 3060 Ti", 0x2486, 0x87CA),
    card("ASUS GeForce RTX 3060 Ti", 0x2486, 0x87CB),
    card("ASUS GeForce RTX 3060", 0x2487, 0x8865),
    card("ASUS GeForce RTX 3070", 0x2488, 0x8825),
    card("ASUS GeForce RTX 3070", 0x2488, 0x882C),
    card("ASUS GeForce RTX 3070", 0x2488, 0x882D),
    card("ASUS GeForce RTX 3070", 0x2488, 0x8832),
    card("ASUS GeForce RTX 3070", 0x2488, 0x8842),
    card("ASUS GeForce RTX 3070", 0x2488, 0x8843),
    card("ASUS GeForce RTX 3060 Ti", 0x2489, 0x8827),
    card("ASUS GeForce RTX 3060 Ti", 0x2489, 0x8834),
    card("ASUS GeForce RTX 3060 Ti", 0x2489, 0x8835),
    card("ASUS GeForce RTX 3060 Ti", 0x2489, 0x883E),
    card("ASUS GeForce RTX 3060 Ti", 0x24C9, 0x88AC),
    card("ASUS GeForce RTX 3060", 0x2503, 0x87F3),
    card("ASUS GeForce RTX 3060", 0x2503, 0x87F4),
    card("ASUS GeForce RTX 3060", 0x2503, 0x87F5),
    card("ASUS GeForce RTX 3060", 0x2503, 0x87FB),
    card("ASUS GeForce RTX 3060", 0x2504, 0x8816),
    card("ASUS GeForce RTX 3060", 0x2504, 0x8818),
    card("ASUS GeForce RTX 3060", 0x2504, 0x8821),
    card("ASUS GeForce RTX 3050", 0x2507, 0x8872),
    card("ASUS GeForce RTX 4090", 0x2684, 0x889A),
    card("ASUS GeForce RTX 4090", 0x2684, 0x889B),
    card("ASUS GeForce RTX 4090", 0x2684, 0x889C),
    card("ASUS GeForce RTX 4090", 0x2684, 0x889D),
    card("ASUS GeForce RTX 4090", 0x2684, 0x88C3),
    card("ASUS GeForce RTX 4090", 0x2684, 0x88C4),
    card("ASUS GeForce RTX 4090", 0x2684, 0x88E2),
    card("ASUS GeForce RTX 4090", 0x2684, 0x88E3),
    card("ASUS GeForce RTX 4090", 0x2684, 0x88E6),
    card("ASUS GeForce RTX 4090", 0x2684, 0x88E8),
    card("ASUS GeForce RTX 4090", 0x2684, 0x88EF),
    card("ASUS GeForce RTX 4090", 0x2684, 0x88F0),
    card("ASUS GeForce RTX 4090", 0x2684, 0x88F1),
    card("ASUS GeForce RTX 4090", 0x2684, 0x88F2),
    card("ASUS GeForce RTX 4090", 0x2684, 0x890C),
    card("ASUS GeForce RTX 4090", 0x2684, 0x8932),
    card("ASUS GeForce RTX 4090", 0x2684, 0x8933),
    card("ASUS GeForce RTX 4090", 0x2684, 0x8934),
    card("ASUS GeForce RTX 4070 Ti SUPER", 0x2689, 0x89B0),
    card("ASUS GeForce RTX 4080 SUPER", 0x2702, 0x8962),
    card("ASUS GeForce RTX 4080 SUPER", 0x2702, 0x8963),
    card("ASUS GeForce RTX 4080 SUPER", 0x2702, 0x8964),
    card("ASUS GeForce RTX 4080 SUPER", 0x2702, 0x8968),
    card("ASUS GeForce RTX 4080 SUPER", 0x2702, 0x8969),
    card("ASUS GeForce RTX 4080 SUPER", 0x2702, 0x89C9),
    card("ASUS GeForce RTX 4080", 0x2704, 0x889F),
    card("ASUS GeForce RTX 4080", 0x2704, 0x88A1),
    card("ASUS GeForce RTX 4080", 0x2704, 0x88A2),
    card("ASUS GeForce RTX 4080", 0x2704, 0x88BF),
    card("ASUS GeForce RTX 4080", 0x2704, 0x88C0),
    card("ASUS GeForce RTX 4080", 0x2704, 0x88C8),
    card("ASUS GeForce RTX 4080", 0x2704, 0x88C9),
    card("ASUS GeForce RTX 4080", 0x2704, 0x88CA),
    card("ASUS GeForce RTX 4080", 0x2704, 0x88CB),
    card("ASUS GeForce RTX 4070 Ti SUPER", 0x2705, 0x8957),
    card("ASUS GeForce RTX 4070 Ti SUPER", 0x2705, 0x8958),
    card("ASUS GeForce RTX 4070 Ti SUPER", 0x2705, 0x895B),
    card("ASUS GeForce RTX 4070 Ti SUPER", 0x2705, 0x896B),
    card("ASUS GeForce RTX 4070 Ti SUPER", 0x2705, 0x896D),
    card("ASUS GeForce RTX 4070 Ti", 0x2782, 0x88A3),
    card("ASUS GeForce RTX 4070 Ti", 0x2782, 0x88A4),
    card("ASUS GeForce RTX 4070 Ti", 0x2782, 0x88A6),
    card("ASUS GeForce RTX 4070 Ti", 0x2782, 0x88A7),
    card("ASUS GeForce RTX 4070 Ti", 0x2782, 0x88DC),
    card("ASUS GeForce RTX 4070 Ti", 0x2782, 0x88DD),
    card("ASUS GeForce RTX 4070 Ti", 0x2782, 0x88E5),
    card("ASUS GeForce RTX 4070 Ti", 0x2782, 0x8935),
    card("ASUS GeForce RTX 4070 SUPER", 0x2783, 0x8952),
    card("ASUS GeForce RTX 4070 SUPER", 0x2783, 0x8972),
    card("ASUS GeForce RTX 4070 SUPER", 0x2783, 0x8973),
    card("ASUS GeForce RTX 4070", 0x2786, 0x88DE),
    card("ASUS GeForce RTX 4070", 0x2786, 0x88DF),
    card("ASUS GeForce RTX 4070", 0x2786, 0x88EB),
    card("ASUS GeForce RTX 4070", 0x2786, 0x88EC),
    card("ASUS GeForce RTX 4070", 0x2786, 0x88F3),
    card("ASUS GeForce RTX 4060 Ti", 0x2803, 0x88F6),
    card("ASUS GeForce RTX 4060 Ti", 0x2803, 0x88FB),
    card("ASUS GeForce RTX 4060", 0x2882, 0x8908),
    card("ASUS ROG Astral GeForce RTX 5090", 0x2B85, 0x89E3),
    card("ASUS ROG Astral GeForce RTX 5090", 0x2B85, 0x89E4),
    card("ASUS ROG Astral GeForce RTX 5090", 0x2B85, 0x89E5),
    card("ASUS ROG Astral LC GeForce RTX 5090", 0x2B85, 0x89EC),
    card("ASUS ROG Astral LC GeForce RTX 5090", 0x2B85, 0x89ED),
    card("ASUS GeForce RTX 5090", 0x2B85, 0x89EE),
    card("ASUS GeForce RTX 5090", 0x2B85, 0x89EF),
    card("ASUS ROG Astral GeForce RTX 5090", 0x2B85, 0x8A2E),
    card("ASUS ROG Astral GeForce RTX 5090", 0x2B85, 0x8A3C),
    card("ASUS ROG Astral GeForce RTX 5090", 0x2B85, 0x8A5A),
    card("ASUS GeForce RTX 5090", 0x2B85, 0x8A61),
    card("ASUS ROG Astral GeForce RTX 5090 D", 0x2B87, 0x89EA),
    card("ASUS GeForce RTX 5080", 0x2C02, 0x89D7),
    card("ASUS ROG Astral GeForce RTX 5080", 0x2C02, 0x89DE),
    card("ASUS ROG Astral GeForce RTX 5080", 0x2C02, 0x89DF),
    card("ASUS ROG Astral GeForce RTX 5080", 0x2C02, 0x8A2B),
    card("ASUS ROG Astral GeForce RTX 5080", 0x2C02, 0x8A2C),
    card("ASUS ROG Astral GeForce RTX 5080", 0x2C02, 0x8A45),
    card("ASUS GeForce RTX 5070 Ti", 0x2C05, 0x89F4),
    card("ASUS GeForce RTX 5070 Ti", 0x2C05, 0x8A0C),
    card("ASUS GeForce RTX 5070 Ti", 0x2C05, 0x8A0D),
    card("ASUS GeForce RTX 5070 Ti", 0x2C05, 0x8A37),
    card("ASUS GeForce RTX 5070 Ti", 0x2C05, 0x8A53),
    card("ASUS GeForce RTX 5060 Ti", 0x2D04, 0x8A08),
    card("ASUS GeForce RTX 5060", 0x2D05, 0x8A1A),
    card("ASUS GeForce RTX 5070", 0x2F04, 0x89F2),
    card("ASUS GeForce RTX 5070", 0x2F04, 0x8A18),
    radeon("ASUS Radeon RX 6950 XT", 0x73A5, 0x0504),
    radeon("ASUS Radeon RX 6950 XT", 0x73A5, 0x05E9),
    radeon("ASUS Radeon RX 6900 XT", 0x73AF, 0x04FC),
    radeon("ASUS Radeon RX 6900 XT", 0x73AF, 0x04FE),
    radeon("ASUS Radeon RX 6800 XT", 0x73BF, 0x04F0),
    radeon("ASUS Radeon RX 6800 XT", 0x73BF, 0x04F2),
    radeon("ASUS Radeon RX 6800", 0x73BF, 0x04F4),
    radeon("ASUS Radeon RX 6800", 0x73BF, 0x04F6),
    radeon("ASUS Radeon RX 6900 XT", 0x73BF, 0x04F8),
    radeon("ASUS Radeon RX 6900 XT", 0x73BF, 0x04FA),
    radeon("ASUS Radeon RX 6700 XT", 0x73DF, 0x05C7),
    radeon("ASUS Radeon RX 6700 XT", 0x73DF, 0x05C9),
    radeon("ASUS Radeon RX 6750 XT", 0x73DF, 0x05E5),
    radeon("ASUS Radeon RX 6650 XT", 0x73EF, 0x05E1),
    radeon("ASUS Radeon RX 6600 XT", 0x73FF, 0x05D1),
    radeon("ASUS TUF Gaming Radeon RX 7900 XTX", 0x744C, TUF_RX7900XTX_SUBSYSTEM),
    radeon("ASUS Radeon RX 7900 GRE", 0x744C, 0x050C),
    radeon("ASUS Radeon RX 7900 XT", 0x744C, 0x05ED),
    radeon("ASUS Radeon RX 7700 XT", 0x747E, 0x0512),
    radeon("ASUS Radeon RX 7800 XT", 0x747E, 0x05FD),
    radeon("ASUS Radeon RX 7800 XT", 0x747E, 0x0601),
    radeon("ASUS Radeon RX 7800 XT", 0x747E, 0x0606),
    radeon("ASUS Radeon RX 7600 XT", 0x7480, 0x0607),
    radeon("ASUS Radeon RX 9070 XT", 0x7550, 0x0613),
    radeon("ASUS Radeon RX 9070", 0x7550, 0x0614),
    radeon("ASUS Radeon RX 9060 XT", 0x7590, 0x0620),
];

/// The supported card with these PCI ids, if any.
pub fn find_gpu(ids: &PciIds) -> Option<&'static AsusGpu> {
    if ids.subsystem_vendor != ASUS {
        return None;
    }
    SUPPORTED_GPUS.iter().find(|c| {
        c.vendor == ids.vendor && c.device == ids.device && c.subsystem == ids.subsystem_device
    })
}

/// Whether `ids` is an ASUS card of a vendor whose cards Candela probes (NVIDIA or
/// AMD), for the note naming cards that aren't in [`SUPPORTED_GPUS`].
pub fn is_asus_gpu(ids: &PciIds) -> bool {
    ids.subsystem_vendor == ASUS && (ids.vendor == NVIDIA || ids.vendor == AMD)
}

/// The transaction that points the controller at `reg`.
fn pointer_op(addr: u8, reg: u16) -> Op {
    // The SMBus word goes out low byte first, so swapping puts the register's
    // high byte on the wire first.
    Op::WriteWordData { addr, cmd: CMD_POINTER, value: reg.swap_bytes() }
}

/// Points the controller at `reg` and runs `then` there, as one sequence
/// ([`SharedBus::execute_all`]): nothing else from this bus, and nothing from a
/// program that shares the bus's lock, comes between the register address and
/// the data. Refuses a sequence whose first data byte for [`REG_APPLY`] is not
/// [`APPLY`] (0xAA there saves to flash), whatever the caller checked.
fn at_register(bus: &SharedBus, addr: u8, reg: u16, then: Vec<Op>) -> DeviceResult<Vec<Reply>> {
    let first = then.first().and_then(|op| match op {
        Op::WriteByteData { value, .. } => Some(*value),
        Op::WriteBlockData { data, .. } => data.first().copied(),
        _ => None,
    });
    if reg == REG_APPLY && first.is_some_and(|v| v != APPLY) {
        return Err(DeviceError::Protocol(format!(
            "refusing to write 0x{:02x} to the apply register (0xAA saves to flash)",
            first.unwrap_or_default()
        )));
    }
    let mut ops = Vec::with_capacity(then.len() + 1);
    ops.push(pointer_op(addr, reg));
    ops.extend(then);
    let mut replies = bus.execute_all(ops)?;
    replies.remove(0);
    Ok(replies)
}

/// Reads one register.
pub fn read_register(bus: &SharedBus, addr: u8, reg: u16) -> DeviceResult<u8> {
    at_register(bus, addr, reg, vec![Op::ReadByteData { addr, cmd: CMD_READ }])?
        .pop()
        .ok_or_else(|| DeviceError::Protocol("the bus returned no reply".into()))?
        .into_byte()
}

/// Writes one register. Refuses any value but [`APPLY`] for [`REG_APPLY`].
pub fn write_register(bus: &SharedBus, addr: u8, reg: u16, value: u8) -> DeviceResult<()> {
    at_register(bus, addr, reg, vec![Op::WriteByteData { addr, cmd: CMD_WRITE, value }]).map(|_| ())
}

/// The value that saves to flash when it is the byte written to [`REG_APPLY`].
const SAVE: u8 = 0xAA;

/// A colour byte as it goes out: never [`SAVE`], one step brighter instead (not
/// visible). Should another program move the controller's register pointer to
/// the apply register between Candela's register address and its colours (it
/// can where the bus has no lock both programs take), the colours then can't
/// save anything to flash.
fn safe_color(v: u8) -> u8 {
    if v == SAVE { SAVE + 1 } else { v }
}

/// Writes up to 3 bytes of direct colours at `reg`. Writes outside the direct
/// colour registers are refused, and no byte goes out as 0xAA ([`safe_color`]).
/// If the adapter cannot do SMBus block writes, the bytes go out one by one (the
/// controller advances its pointer), as OpenRGB does.
pub fn write_colors(bus: &SharedBus, addr: u8, reg: u16, data: &[u8]) -> DeviceResult<()> {
    let end = usize::from(reg) + data.len();
    if data.is_empty()
        || data.len() > MAX_BLOCK
        || reg < REG_COLORS
        || end > usize::from(REG_EFFECT_COLORS)
    {
        return Err(DeviceError::Protocol(format!(
            "refusing a {}-byte colour write at 0x{reg:04x}",
            data.len()
        )));
    }
    let data: Vec<u8> = data.iter().map(|&v| safe_color(v)).collect();
    let block = Op::WriteBlockData { addr, cmd: CMD_WRITE_BLOCK, data: data.clone() };
    match at_register(bus, addr, reg, vec![block]) {
        // From the register address again: where a refused block left the
        // pointer isn't known.
        Err(DeviceError::Unsupported(_)) => {
            let bytes = data.iter().map(|&value| Op::WriteByteData { addr, cmd: CMD_WRITE, value }).collect();
            at_register(bus, addr, reg, bytes).map(|_| ())
        }
        other => other.map(|_| ()),
    }
}

fn read_registers(bus: &SharedBus, addr: u8, reg: u16, len: usize) -> DeviceResult<Vec<u8>> {
    (0..len)
        .map(|i| read_register(bus, addr, reg + i as u16))
        .collect()
}

/// The text before the first NUL.
pub(crate) fn c_string(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}

/// OpenRGB's identification of an ENE controller, done before anything else is
/// sent: something must answer at `addr` (a receive-byte read, or a read of
/// register 0x00 if that fails), registers 0xA0..=0xAF must read back
/// 0x00..=0x0F, and the part must not be a Micron memory module.
pub fn probe(bus: &SharedBus, addr: u8) -> DeviceResult<bool> {
    let answers = bus.read_byte(addr).is_ok() || bus.read_byte_data(addr, 0x00).is_ok();
    if !answers {
        return Ok(false);
    }
    for cmd in 0xA0..=0xAFu8 {
        match bus.read_byte_data(addr, cmd) {
            Ok(v) if v == cmd - 0xA0 => {}
            _ => return Ok(false),
        }
    }
    let micron = read_registers(bus, addr, REG_MICRON, 16)?;
    Ok(c_string(&micron) != "Micron")
}

/// Version string and configuration table of a controller.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Identity {
    pub version: String,
    pub config: [u8; CONFIG_LEN],
}

/// Reads the version string (16 bytes, the last forced to NUL) and the
/// configuration table, as OpenRGB does when it sets up a controller.
pub fn read_identity(bus: &SharedBus, addr: u8) -> DeviceResult<Identity> {
    let version = read_registers(bus, addr, REG_VERSION, 16)?;
    let table = read_registers(bus, addr, REG_CONFIG, CONFIG_LEN)?;
    let mut config = [0u8; CONFIG_LEN];
    config.copy_from_slice(&table);
    Ok(Identity {
        version: c_string(&version[..15]),
        config,
    })
}

/// Configuration-table offset of the channel ids for `version`, if the version is
/// one Candela will drive (a known one or one the user listed as trusted).
pub fn channel_offset(version: &str, trusted: &[String]) -> Option<usize> {
    KNOWN_VERSIONS
        .iter()
        .find(|(v, _)| *v == version)
        .map(|&(_, offset)| offset)
        .or_else(|| trusted.iter().any(|t| t.trim() == version).then_some(0x1B))
}

fn channel_name(id: u8) -> &'static str {
    match id {
        0x82 | 0x83 => "Center",
        0x84 => "Audio",
        0x85 => "Back I/O",
        0x86 => "RGB header",
        0x87 => "RGB header 2",
        0x88 => "Backplate",
        0x05 | 0x0E | 0x8A => "DRAM",
        0x8B => "PCIe",
        0x91 => "RGB header 3",
        _ => "LEDs",
    }
}

/// One zone per LED group in the configuration table, in register order (the
/// group's LEDs follow the previous group's in the colour registers).
pub fn zones_from_config(config: &[u8; CONFIG_LEN], channel_offset: usize) -> Vec<ZoneInfo> {
    let mut zones = Vec::new();
    let mut seen: Vec<&str> = Vec::new();
    for group in 0..GROUPS {
        let leds = usize::from(config[CONFIG_LED_COUNTS + group]);
        if leds == 0 {
            continue;
        }
        let base = channel_name(config[channel_offset + group]);
        let repeats = seen.iter().filter(|&&s| s == base).count();
        seen.push(base);
        let name = if repeats == 0 {
            base.to_string()
        } else {
            format!("{base} ({})", repeats + 1)
        };
        let layout = if leds == 1 {
            ZoneLayout::Single
        } else {
            ZoneLayout::Linear
        };
        zones.push(ZoneInfo::new(name, leds, layout));
    }
    zones
}

/// Highest frame rate for `leds` LEDs: each LED is a pointer write plus a 3-byte
/// block, assumed at 100 kHz with 0.3 ms of driver overhead per transaction;
/// a full frame may use half of the port's time, and never more than 10 a second,
/// as on a Gigabyte card: the driver's own work runs on this bus too.
pub fn max_fps(leds: usize) -> f32 {
    let ops: Vec<Op> = (0..leds)
        .flat_map(|_| {
            [
                Op::WriteWordData {
                    addr: GPU_ADDRESS,
                    cmd: CMD_POINTER,
                    value: 0,
                },
                Op::WriteBlockData {
                    addr: GPU_ADDRESS,
                    cmd: CMD_WRITE_BLOCK,
                    data: vec![0; MAX_BLOCK],
                },
            ]
        })
        .collect();
    paced_fps(bus_seconds(&ops, 100_000.0, 0.0003), 0.5, 5.0, 10.0)
}

/// Where a supported card was found.
#[derive(Clone, Debug)]
pub struct GpuCard {
    pub model: &'static AsusGpu,
    /// Stable part of the device id, from the PCI address when known
    /// (`"pci-01:00.0"`).
    pub key: String,
    /// Human-readable location of the card's I²C port.
    pub location: String,
}

/// Identifies the controller on `card` and builds the device. `Err` is a note for
/// the user explaining why the card is not driven; in that case nothing was
/// written except register-pointer updates for reads.
pub fn open(bus: SharedBus, card: &GpuCard, trusted_versions: &[String]) -> Result<EneGpu, String> {
    let addr = GPU_ADDRESS;
    let at = format!("{} ({})", card.model.name, card.location);
    match probe(&bus, addr) {
        Ok(true) => {}
        Ok(false) => {
            return Err(format!(
                "{at}: no ENE lighting controller answered at I2C address 0x{addr:02X}"
            ));
        }
        Err(e) => return Err(format!("{at}: probing address 0x{addr:02X} failed: {e}")),
    }
    let identity = read_identity(&bus, addr)
        .map_err(|e| format!("{at}: reading the lighting controller's version failed: {e}"))?;
    tracing::info!("{at}: ENE controller version {:?}", identity.version);
    let Some(offset) = channel_offset(&identity.version, trusted_versions) else {
        let known_as = if NON_GPU_VERSIONS.contains(&identity.version.as_str()) {
            "which OpenRGB only knows from motherboards and memory"
        } else {
            "which neither OpenRGB nor Candela knows"
        };
        return Err(format!(
            "{at}: the lighting controller reports version {:?}, {known_as}, so Candela refuses \
             direct mode to protect it. Please report this version string. (If you have checked \
             that it behaves like AUMA0-E6K5-1113, you can list it in \
             smbus.trusted_ene_versions.)",
            identity.version
        ));
    };
    let zones = led_zones(&identity.config, offset).map_err(|total| {
        format!(
            "{at}: controller {:?} reports {total} LEDs (1 to {MAX_LEDS} expected); not driving it",
            identity.version
        )
    })?;
    Ok(EneGpu::new(bus, card, identity.version, zones))
}

/// The zones to drive: every LED group if they fit in the direct colour
/// registers, else only the first group (the LEDs OpenRGB's full-frame update
/// covers on graphics cards). `Err` holds the implausible LED count.
pub fn led_zones(config: &[u8; CONFIG_LEN], channel_offset: usize) -> Result<Vec<ZoneInfo>, usize> {
    let zones = zones_from_config(config, channel_offset);
    let total: usize = zones.iter().map(|z| z.led_count).sum();
    if (1..=MAX_LEDS).contains(&total) {
        return Ok(zones);
    }
    let first = usize::from(config[CONFIG_LED_COUNTS]);
    if total > MAX_LEDS && (1..=MAX_LEDS).contains(&first) {
        tracing::warn!("LED groups add up to {total} LEDs; driving only the first group ({first})");
        return Ok(zones.into_iter().take(1).collect());
    }
    Err(total)
}

/// Whether `card` is an air-cooled ROG Astral RTX 5090, whose light bar Candela
/// knows (the LC models are a different design).
pub fn is_astral_5090(card: &AsusGpu) -> bool {
    card.vendor == NVIDIA && card.device == RTX_5090 && ASTRAL_5090_SUBSYSTEMS.contains(&card.subsystem)
}

/// Whether `card` is the TUF Gaming Radeon RX 7900 XTX, whose drawing Candela has.
pub fn is_tuf_7900_xtx(card: &AsusGpu) -> bool {
    card.vendor == AMD && card.device == NAVI31 && card.subsystem == TUF_RX7900XTX_SUBSYSTEM
}

/// The drawing of a card Candela knows, for the controller's LED groups.
fn card_layout(card: &AsusGpu, groups: Vec<usize>) -> Option<Box<dyn ProductModel>> {
    if is_astral_5090(card) {
        Some(Box::new(Astral5090::new(groups)))
    } else if is_tuf_7900_xtx(card) {
        Some(Box::new(TufRx7900Xtx::new(groups)))
    } else {
        None
    }
}

/// How often the programs that write to the card too are looked for while it runs.
const WATCH_EVERY: Duration = Duration::from_secs(3);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether Candela has the card, and who else writes to it.
#[derive(Default)]
struct Lit {
    /// In direct mode: Candela's colours show.
    started: bool,
    /// The programs that write to the card too, as of the last look.
    clash: Vec<&'static str>,
}

/// The card as the device and its watcher share it. The card is opened only
/// while no program that writes to it runs, but one can start later: the
/// watcher looks for them every [`WATCH_EVERY`] while the card runs (process
/// names only), and hands the card back when one shows up.
struct Card {
    bus: SharedBus,
    addr: u8,
    name: String,
    /// The names of the running processes.
    running: Mutex<Box<dyn Fn() -> Vec<String> + Send>>,
    /// Held for every sequence of writes, so a frame and a hand-back never mix.
    lit: Mutex<Lit>,
    /// Tells the watcher to end.
    stop: AtomicBool,
}

impl Card {
    /// Looks for the programs that write to the card too. If one runs while
    /// Candela has the card, the card goes back to its own effect, once.
    fn look(&self) -> Vec<&'static str> {
        let names = (lock(&self.running))();
        let clash = conflicts::find(&names, conflicts::GPU_CONFLICTS);
        let mut lit = lock(&self.lit);
        if !clash.is_empty() && lit.started {
            tracing::warn!("{}: {} started; handing the card's lighting back", self.name, clash.join(", "));
            let _ = self.hand_back(&mut lit);
        } else if clash.is_empty() && !lit.clash.is_empty() {
            tracing::info!("{}: {} is gone; taking the card's lighting again", self.name, lit.clash.join(", "));
        }
        lit.clash.clone_from(&clash);
        clash
    }

    /// Direct mode off, then apply: the controller resumes its own effect.
    /// Nothing is saved.
    fn hand_back(&self, lit: &mut Lit) -> DeviceResult<()> {
        lit.started = false;
        let off = write_register(&self.bus, self.addr, REG_DIRECT, 0x00);
        let apply = write_register(&self.bus, self.addr, REG_APPLY, APPLY);
        off.and(apply)
    }
}

/// The watcher's thread: a look every `every` until told to stop.
fn watch(card: &Card, every: Duration) {
    let step = every.min(Duration::from_millis(100));
    loop {
        let until = Instant::now() + every;
        while Instant::now() < until {
            if card.stop.load(Ordering::SeqCst) {
                return;
            }
            std::thread::sleep(step);
        }
        if card.stop.load(Ordering::SeqCst) {
            return;
        }
        card.look();
    }
}

/// What the device's page shows while another program has the card.
fn left_note(clash: &[&str]) -> DeviceError {
    DeviceError::Io(format!(
        "{} is running and writes to this card's lighting too. Candela handed the card back and          sends it nothing, as two writers can harm its controller; it takes the card again once          that program is closed.",
        clash.join(", ")
    ))
}

/// An ASUS graphics card's lighting, driven through its ENE controller.
pub struct EneGpu {
    info: DeviceInfo,
    zones: Vec<ZoneInfo>,
    /// The light bar and drawing of a card Candela knows (the Astral RTX 5090, the
    /// TUF RX 7900 XTX).
    layout: Option<(Box<dyn ProductModel>, BuiltModel)>,
    card: Arc<Card>,
    /// What each LED shows, as far as we know; `None` forces a write.
    shown: Vec<Option<Rgb>>,
    max_fps: f32,
    notes: Vec<String>,
    /// How often the watcher looks (`None`: no watcher, tests step it).
    watch_every: Option<Duration>,
    watcher: Option<std::thread::JoinHandle<()>>,
}

impl EneGpu {
    fn new(bus: SharedBus, card: &GpuCard, version: String, zones: Vec<ZoneInfo>) -> Self {
        let total: usize = zones.iter().map(|z| z.led_count).sum();
        let addr = GPU_ADDRESS;
        let notes = vec![
            "Experimental: not yet tested on real hardware.".to_string(),
            format!("Lighting controller {version} at I2C address 0x{addr:02X}."),
            "Close Armoury Crate, GPU Tweak, OpenRGB, SignalRGB and any other RGB software for this card \
             first: every write takes two steps (register address, then data), and another \
             program writing in between can send data to the wrong register."
                .to_string(),
            "Never saves to the card; stopping hands the lighting back to the card's own effect."
                .to_string(),
        ];
        let layout = card_layout(card.model, zones.iter().map(|z| z.led_count).collect()).map(|bar| {
            let built = bar.model();
            (bar, built)
        });
        let zones = layout.as_ref().map_or(zones, |(_, built)| built.zones.clone());
        // Tests name the running programs themselves and step the watcher.
        let running: Box<dyn Fn() -> Vec<String> + Send> =
            if cfg!(test) { Box::new(Vec::new) } else { Box::new(conflicts::running_processes) };
        Self {
            info: DeviceInfo {
                id: format!("{DRIVER}:{}", card.key),
                name: card.model.name.to_string(),
                vendor: "ASUS".into(),
                kind: DeviceKind::Gpu,
                driver: DRIVER.into(),
                location: format!("{}, address 0x{addr:02X}", card.location),
                serial: None,
                firmware: Some(version),
                product: layout.as_ref().map(|(_, b)| b.drawing.product.id.clone()),
            },
            zones,
            layout,
            card: Arc::new(Card {
                bus,
                addr,
                name: card.model.name.to_string(),
                running: Mutex::new(running),
                lit: Mutex::new(Lit::default()),
                stop: AtomicBool::new(false),
            }),
            shown: vec![None; total],
            max_fps: max_fps(total),
            notes,
            watch_every: (!cfg!(test)).then_some(WATCH_EVERY),
            watcher: None,
        }
    }

    /// Starts the watcher, if it doesn't run.
    fn watch(&mut self) {
        let Some(every) = self.watch_every else { return };
        if self.watcher.as_ref().is_some_and(|t| !t.is_finished()) {
            return;
        }
        self.card.stop.store(false, Ordering::SeqCst);
        let card = Arc::clone(&self.card);
        self.watcher = std::thread::Builder::new()
            .name("ene-gpu-watch".into())
            .spawn(move || watch(&card, every))
            .map_err(|e| tracing::warn!("{}: can't watch for other lighting programs: {e}", self.info.name))
            .ok();
    }

    /// Ends the watcher and waits for it (a tenth of a second at most).
    fn unwatch(&mut self) {
        self.card.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.watcher.take() {
            let _ = t.join();
        }
    }
}

impl Drop for EneGpu {
    fn drop(&mut self) {
        self.unwatch();
    }
}

impl Device for EneGpu {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn drawing(&self) -> Option<Drawing> {
        self.layout.as_ref().map(|(_, built)| built.drawing.clone())
    }

    fn options(&self) -> Vec<DeviceOption> {
        self.layout.as_ref().map(|(bar, _)| bar.options()).unwrap_or_default()
    }

    fn set_option(&mut self, key: &str, value: &Value) -> DeviceResult<()> {
        let Some((bar, built)) = &mut self.layout else {
            return Err(DeviceError::Unsupported(format!("no option {key}")));
        };
        bar.set_option(key, value)?;
        *built = bar.model();
        self.zones = built.zones.clone();
        Ok(())
    }

    fn capabilities(&self) -> Capabilities {
        self.notes
            .iter()
            .fold(Capabilities::live(self.max_fps), |c, n| {
                c.with_note(n.clone())
            })
    }

    fn start(&mut self) -> DeviceResult<()> {
        self.shown.fill(None);
        // Not while another program writes to the card: nothing is sent.
        let clash = self.card.look();
        if !clash.is_empty() {
            return Err(left_note(&clash));
        }
        let card = Arc::clone(&self.card);
        let mut lit = lock(&card.lit);
        let result = write_register(&card.bus, card.addr, REG_DIRECT, 0x01)
            .and_then(|()| write_register(&card.bus, card.addr, REG_APPLY, APPLY));
        match result {
            Ok(()) => {
                lit.started = true;
                drop(lit);
                self.watch();
                Ok(())
            }
            Err(e) => {
                // A failed start is not followed by stop(): hand the card back to
                // its own effect now, in case the first write got through.
                let _ = card.hand_back(&mut lit);
                Err(e)
            }
        }
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        if colors.len() != self.shown.len() {
            return Err(DeviceError::Protocol(format!(
                "frame has {} colours for {} LEDs",
                colors.len(),
                self.shown.len()
            )));
        }
        let card = Arc::clone(&self.card);
        let mut lit = lock(&card.lit);
        // Another program writes to the card (the watcher handed it back, the
        // device's page shows this): nothing is sent.
        if !lit.clash.is_empty() {
            self.shown.fill(None);
            return Err(left_note(&lit.clash));
        }
        if !lit.started {
            // Handed back to a program that is gone again.
            drop(lit);
            self.start()?;
            lit = lock(&card.lit);
        }
        let (bus, addr) = (&card.bus, card.addr);
        // Only LEDs that changed are sent: each LED is its own pointer + block
        // write, exactly what OpenRGB sends when it updates a single LED.
        for (i, &c) in colors.iter().enumerate() {
            if self.shown[i] == Some(c) {
                continue;
            }
            let reg = REG_COLORS + (3 * i) as u16;
            if let Err(e) = write_colors(bus, addr, reg, &[c.r, c.b, c.g]) {
                self.shown[i] = None;
                return Err(e);
            }
            self.shown[i] = Some(c);
        }
        drop(lit);
        Ok(())
    }

    /// The SMBus is slow and the sensors read it too: a still frame goes out again
    /// a second after the last change, then every 30 s. That puts right an LED
    /// whose pointer and colours another program's write came between.
    fn resend(&self) -> Resend {
        Resend::SLOW
    }

    fn forget_shown(&mut self) {
        self.shown.fill(None);
    }

    fn lost_because(&self) -> Option<String> {
        self.card.bus.lost_because()
    }

    fn stop(&mut self) -> DeviceResult<()> {
        self.unwatch();
        self.shown.fill(None);
        let card = Arc::clone(&self.card);
        let mut lit = lock(&card.lit);
        if !lit.started {
            return Ok(());
        }
        card.hand_back(&mut lit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock::{MockBus, SimEne};
    use serde_json::json;

    const ASTRAL_OC: PciIds = PciIds {
        vendor: 0x10DE,
        device: 0x2B85,
        subsystem_vendor: 0x1043,
        subsystem_device: 0x89E3,
    };

    /// A configuration table with LED groups `counts` and channel ids `channels`
    /// at offset 0x1B.
    fn config(counts: &[u8], channels: &[u8]) -> [u8; CONFIG_LEN] {
        let mut c = [0u8; CONFIG_LEN];
        c[3..3 + counts.len()].copy_from_slice(counts);
        c[0x1B..0x1B + channels.len()].copy_from_slice(channels);
        c
    }

    fn rig(version: &str, cfg: &[u8]) -> (MockBus, SimEne, SharedBus) {
        let mock = MockBus::new("NVAPI GPU 0 (PCI 01:00.0), I2C port 1");
        let ene = SimEne::new(version, cfg);
        mock.attach(GPU_ADDRESS, ene.clone());
        let bus = SharedBus::spawn(Box::new(mock.clone()), &[GPU_ADDRESS]).unwrap();
        (mock, ene, bus)
    }

    fn astral() -> GpuCard {
        GpuCard {
            model: find_gpu(&ASTRAL_OC).unwrap(),
            key: "pci-01:00.0".into(),
            location: "NVAPI GPU 0 (PCI 01:00.0), I2C port 1".into(),
        }
    }

    const A: u8 = GPU_ADDRESS;

    fn pointer(reg: u16) -> Op {
        Op::WriteWordData {
            addr: A,
            cmd: 0x00,
            value: reg.swap_bytes(),
        }
    }

    fn read_reg(reg: u16) -> [Op; 2] {
        [pointer(reg), Op::ReadByteData { addr: A, cmd: 0x81 }]
    }

    fn write_reg(reg: u16, value: u8) -> [Op; 2] {
        [
            pointer(reg),
            Op::WriteByteData {
                addr: A,
                cmd: 0x01,
                value,
            },
        ]
    }

    /// Bytes on the wire after the address byte, low byte of a word first.
    fn wire(op: &Op) -> Vec<u8> {
        match op {
            Op::WriteWordData { cmd, value, .. } => vec![*cmd, *value as u8, (*value >> 8) as u8],
            Op::WriteByteData { cmd, value, .. } => vec![*cmd, *value],
            Op::WriteBlockData { cmd, data, .. } => {
                let mut v = vec![*cmd, data.len() as u8];
                v.extend(data);
                v
            }
            other => panic!("not a write: {other:?}"),
        }
    }

    #[test]
    fn register_access_byte_sequences() {
        let (mock, ene, bus) = rig("AUMA0-E6K5-1113", &[]);
        ene.state().regs[0x1234] = 0x77;
        assert_eq!(read_register(&bus, A, 0x1234).unwrap(), 0x77);
        write_register(&bus, A, 0x8021, 0x05).unwrap();
        write_colors(&bus, A, 0x8100, &[1, 2, 3]).unwrap();
        let log = mock.take_log();
        assert_eq!(
            log,
            vec![
                Op::WriteWordData {
                    addr: A,
                    cmd: 0x00,
                    value: 0x3412
                },
                Op::ReadByteData { addr: A, cmd: 0x81 },
                Op::WriteWordData {
                    addr: A,
                    cmd: 0x00,
                    value: 0x2180
                },
                Op::WriteByteData {
                    addr: A,
                    cmd: 0x01,
                    value: 0x05
                },
                Op::WriteWordData {
                    addr: A,
                    cmd: 0x00,
                    value: 0x0081
                },
                Op::WriteBlockData {
                    addr: A,
                    cmd: 0x03,
                    data: vec![1, 2, 3]
                },
            ]
        );
        // Register address high byte first on the wire.
        assert_eq!(wire(&log[0]), [0x00, 0x12, 0x34]);
        assert_eq!(wire(&log[4]), [0x00, 0x81, 0x00]);
        assert_eq!(wire(&log[5]), [0x03, 3, 1, 2, 3]);
        assert_eq!(ene.reg(0x8021), 0x05);
        assert_eq!(
            [ene.reg(0x8100), ene.reg(0x8101), ene.reg(0x8102)],
            [1, 2, 3]
        );
    }

    #[test]
    fn refuses_flash_save_and_writes_outside_the_colour_registers() {
        let (mock, _ene, bus) = rig("AUMA0-E6K5-1113", &[]);
        assert!(write_register(&bus, A, REG_APPLY, 0xAA).is_err());
        assert!(write_colors(&bus, A, REG_APPLY, &[1]).is_err());
        assert!(write_colors(&bus, A, 0x80FF, &[1, 2]).is_err());
        assert!(write_colors(&bus, A, 0x815E, &[1, 2, 3]).is_err());
        assert!(write_colors(&bus, A, 0x8100, &[1, 2, 3, 4]).is_err());
        assert!(mock.log().is_empty(), "nothing may reach the bus");
        write_colors(&bus, A, 0x815D, &[1, 2, 3]).unwrap();
    }

    #[test]
    fn falls_back_to_byte_writes_when_blocks_are_unsupported() {
        let (mock, ene, bus) = rig("AUMA0-E6K5-1113", &[]);
        ene.state().block_writes = false;
        write_colors(&bus, A, 0x8103, &[9, 8, 7]).unwrap();
        assert_eq!(
            mock.log(),
            vec![
                pointer(0x8103),
                Op::WriteBlockData {
                    addr: A,
                    cmd: 0x03,
                    data: vec![9, 8, 7]
                },
                pointer(0x8103),
                Op::WriteByteData {
                    addr: A,
                    cmd: 0x01,
                    value: 9
                },
                Op::WriteByteData {
                    addr: A,
                    cmd: 0x01,
                    value: 8
                },
                Op::WriteByteData {
                    addr: A,
                    cmd: 0x01,
                    value: 7
                },
            ]
        );
        assert_eq!(
            [ene.reg(0x8103), ene.reg(0x8104), ene.reg(0x8105)],
            [9, 8, 7]
        );
    }

    /// Everything detection sends to a known controller, in order.
    fn detection_sequence() -> Vec<Op> {
        let mut ops = vec![Op::ReadByte { addr: A }];
        ops.extend((0xA0..=0xAF).map(|cmd| Op::ReadByteData { addr: A, cmd }));
        for base in [(0x1030u16, 16u16), (0x1000, 16), (0x1C00, 64)] {
            for i in 0..base.1 {
                ops.extend(read_reg(base.0 + i));
            }
        }
        ops
    }

    #[test]
    fn detects_a_known_controller_with_reads_only() {
        let cfg = config(&[22], &[0x8B]);
        let (mock, _ene, bus) = rig("AUMA0-E6K5-1113", &cfg);
        let dev = open(bus, &astral(), &[]).unwrap();
        let log = mock.log();
        assert_eq!(log, detection_sequence());
        assert_eq!(log.len(), 1 + 16 + 2 * (16 + 16 + 64));
        // Pointer updates are the only writes.
        assert!(
            log.iter()
                .filter(|op| op.is_write())
                .all(|op| matches!(op, Op::WriteWordData { cmd: 0x00, .. }))
        );
        assert_eq!(dev.info().id, "asus_ene_gpu:pci-01:00.0");
        assert_eq!(dev.info().name, "ASUS ROG Astral GeForce RTX 5090");
        assert_eq!(dev.info().firmware.as_deref(), Some("AUMA0-E6K5-1113"));
        assert_eq!(dev.info().kind, DeviceKind::Gpu);
        assert_eq!(dev.zones().len(), 1);
        // An Astral RTX 5090: the group is the light bar, whatever ENE calls it.
        assert_eq!(dev.zones()[0].name, "Light bar");
        assert_eq!(dev.total_leds(), 22);
        assert_eq!(dev.info().product.as_deref(), Some("asus.rog_astral_rtx5090"));
        let drawing = dev.drawing().unwrap();
        assert_eq!(drawing.leds.len(), 22);
        assert!(drawing.leds[0].x < drawing.leds[21].x, "LED 1 at the bracket end");
        assert_eq!(dev.options()[0].key, "led1_at");
        let caps = dev.capabilities();
        assert!(caps.notes.iter().any(|n| n.contains("Armoury Crate")));
        assert!(caps.notes.iter().any(|n| n.contains("AUMA0-E6K5-1113")));
        let fps = caps.output.max_fps().unwrap();
        assert!((5.0..=10.0).contains(&fps), "{fps}");
    }

    #[test]
    fn only_air_cooled_astral_5090s_get_the_light_bar() {
        let by_sub = |sub: u16| SUPPORTED_GPUS.iter().find(|g| g.subsystem == sub).unwrap();
        assert!(is_astral_5090(by_sub(0x89E3)));
        assert!(is_astral_5090(by_sub(0x8A2E)), "OC White");
        assert_eq!(SUPPORTED_GPUS.iter().filter(|c| is_astral_5090(c)).count(), ASTRAL_5090_SUBSYSTEMS.len());
        assert!(!is_astral_5090(by_sub(0x89EC)), "LC");
        assert!(!is_astral_5090(by_sub(0x89DE)), "Astral 5080");
        assert!(!is_astral_5090(by_sub(0x89EE)), "TUF");
    }

    #[test]
    fn falls_back_to_reading_register_zero_for_presence() {
        let (mock, ene, bus) = rig("AUMA0-E6K5-1114", &config(&[4], &[0x8B]));
        ene.state().answers_receive_byte = false;
        assert!(probe(&bus, A).unwrap());
        let log = mock.log();
        assert_eq!(log[0], Op::ReadByte { addr: A });
        assert_eq!(log[1], Op::ReadByteData { addr: A, cmd: 0x00 });
        assert_eq!(log[2], Op::ReadByteData { addr: A, cmd: 0xA0 });
    }

    #[test]
    fn nothing_at_the_address_means_two_reads_and_no_device() {
        let mock = MockBus::new("empty port");
        let bus = SharedBus::spawn(Box::new(mock.clone()), &[A]).unwrap();
        let note = open(bus, &astral(), &[]).err().unwrap();
        assert!(note.contains("no ENE lighting controller"), "{note}");
        assert_eq!(
            mock.log(),
            vec![
                Op::ReadByte { addr: A },
                Op::ReadByteData { addr: A, cmd: 0x00 }
            ]
        );
    }

    #[test]
    fn stops_at_the_first_wrong_signature_byte() {
        let mock = MockBus::new("other chip");
        mock.attach(A, |op: &Op| match op {
            Op::ReadByte { .. } => Ok(crate::bus::Reply::Byte(0)),
            Op::ReadByteData { cmd: 0xA3, .. } => Ok(crate::bus::Reply::Byte(0x42)),
            Op::ReadByteData { cmd, .. } => Ok(crate::bus::Reply::Byte(cmd.wrapping_sub(0xA0))),
            other => panic!("unexpected {other:?}"),
        });
        let bus = SharedBus::spawn(Box::new(mock.clone()), &[A]).unwrap();
        assert!(open(bus, &astral(), &[]).is_err());
        let mut expected = vec![Op::ReadByte { addr: A }];
        expected.extend((0xA0..=0xA3).map(|cmd| Op::ReadByteData { addr: A, cmd }));
        assert_eq!(mock.log(), expected);
    }

    #[test]
    fn skips_micron_modules() {
        let (mock, ene, bus) = rig("AUMA0-E6K5-1113", &config(&[4], &[0x8B]));
        ene.state().regs[0x1030..0x1036].copy_from_slice(b"Micron");
        assert!(!probe(&bus, A).unwrap());
        assert!(
            mock.log()
                .iter()
                .all(|op| !matches!(op, Op::WriteByteData { .. }))
        );
    }

    #[test]
    fn refuses_unknown_versions_and_names_them() {
        let (mock, ene, bus) = rig("AUMA0-E6K5-1199", &config(&[22], &[0x8B]));
        let note = open(bus, &astral(), &[]).err().unwrap();
        assert!(note.contains("\"AUMA0-E6K5-1199\""), "{note}");
        assert!(note.contains("refuses direct mode"), "{note}");
        // Only reads happened: no data byte or block was written.
        assert_eq!(mock.log(), detection_sequence());
        assert_eq!(ene.reg(REG_DIRECT), 0);
    }

    #[test]
    fn motherboard_versions_are_refused_with_their_own_note() {
        let (_mock, _ene, bus) = rig("AUMA0-E6K5-0104", &config(&[22], &[0x8B]));
        let note = open(bus, &astral(), &[]).err().unwrap();
        assert!(note.contains("only knows from motherboards"), "{note}");
    }

    #[test]
    fn a_failed_start_hands_the_card_back() {
        let (mock, ene, bus) = rig("AUMA0-E6K5-1113", &config(&[2], &[0x8B]));
        let mut dev = open(bus, &astral(), &[]).unwrap();
        mock.take_log();
        // Every write of 0x01 after the first fails: start's apply and the clean-up's.
        let failed = std::sync::atomic::AtomicBool::new(false);
        mock.set_hook(move |op| match op {
            Op::WriteByteData { value: 0x01, .. }
                if !failed.swap(true, std::sync::atomic::Ordering::SeqCst) =>
            {
                None
            }
            Op::WriteByteData { value: 0x01, .. } => Some(Err(DeviceError::Io("nack".into()))),
            _ => None,
        });
        assert!(dev.start().is_err());
        mock.clear_hook();
        let mut expected = Vec::new();
        expected.extend(write_reg(REG_DIRECT, 1));
        expected.extend(write_reg(REG_APPLY, 1));
        expected.extend(write_reg(REG_DIRECT, 0));
        expected.extend(write_reg(REG_APPLY, 1));
        assert_eq!(mock.take_log(), expected);
        assert_eq!(ene.reg(REG_DIRECT), 0);
        // Not started, so stop() has nothing to undo.
        dev.stop().unwrap();
        assert!(mock.take_log().is_empty());
    }

    #[test]
    fn a_trusted_version_is_driven_like_the_known_ones() {
        let (_mock, _ene, bus) = rig("AUMA0-E6K5-1199", &config(&[22], &[0x8B]));
        let dev = open(bus, &astral(), &[" AUMA0-E6K5-1199 ".to_string()]).unwrap();
        assert_eq!(dev.total_leds(), 22);
    }

    #[test]
    fn implausible_led_counts_fall_back_to_the_first_group_or_are_refused() {
        // Groups too large together: only the first group is driven.
        let (_mock, _ene, bus) = rig("AUMA0-E6K5-1113", &config(&[30, 10], &[0x8B, 0x88]));
        let dev = open(bus, &astral(), &[]).unwrap();
        assert_eq!(dev.total_leds(), 30);
        assert_eq!(dev.zones().len(), 1);
        // A first group that cannot fit, or no LEDs at all: refused.
        let (_mock, _ene, bus) = rig("AUMA0-E6K5-1113", &config(&[40], &[0x8B]));
        assert!(open(bus, &astral(), &[]).err().unwrap().contains("40 LEDs"));
        let (_mock, _ene, bus) = rig("AUMA0-E6K5-1113", &config(&[0, 5, 30], &[0, 0x8B, 0x88]));
        assert!(open(bus, &astral(), &[]).err().unwrap().contains("35 LEDs"));
        let (_mock, _ene, bus) = rig("AUMA0-E6K5-1113", &config(&[], &[]));
        assert!(open(bus, &astral(), &[]).err().unwrap().contains("0 LEDs"));
    }

    #[test]
    fn zones_follow_the_led_groups_in_register_order() {
        let cfg = config(&[6, 1, 0, 4], &[0x8B, 0x88, 0x00, 0x8B]);
        let zones = zones_from_config(&cfg, 0x1B);
        let summary: Vec<(String, usize)> = zones
            .iter()
            .map(|z| (z.name.clone(), z.led_count))
            .collect();
        assert_eq!(
            summary,
            [
                ("PCIe".into(), 6),
                ("Backplate".into(), 1),
                ("PCIe (2)".into(), 4)
            ]
        );
        assert_eq!(zones[1].layout, ZoneLayout::Single);
        // Version 0008 keeps its channel ids at 0x13.
        assert_eq!(channel_offset("AUMA0-E6K5-0008", &[]), Some(0x13));
        assert_eq!(channel_offset("AUMA0-E6K5-1113", &[]), Some(0x1B));
        assert_eq!(channel_offset("LED-0116", &[]), None);
    }

    /// A card whose bus is lost tells why: the driver invalidated the handle, or
    /// a transaction missed its deadline and the bus was closed. Nothing more
    /// reaches the bus either way.
    #[test]
    fn a_lost_bus_says_why() {
        let (mock, _ene, bus) = rig("AUMA0-E6K5-1113", &config(&[2], &[0x8B]));
        let mut dev = open(bus, &astral(), &[]).unwrap();
        dev.start().unwrap();
        let red = Rgb::new(0xFF, 0, 0);
        dev.write_frame(&[red, red]).unwrap();
        assert_eq!(dev.lost_because(), None);
        mock.take_log();
        mock.lose(&crate::nvapi::lost_because(-10).unwrap());
        let blue = Rgb::new(0, 0, 0xFF);
        assert!(matches!(dev.write_frame(&[blue, blue]), Err(DeviceError::Disconnected)));
        let why = dev.lost_because().unwrap();
        assert!(why.contains("NVAPI status -10") && why.contains("handle invalidated"), "{why}");
        assert!(mock.log().is_empty());

        // A transaction that hangs: the bus is closed, and says so.
        let mock = MockBus::new("NVAPI GPU 0 (PCI 01:00.0), I2C port 1");
        mock.attach(GPU_ADDRESS, SimEne::new("AUMA0-E6K5-1113", &config(&[2], &[0x8B])));
        let bus = SharedBus::spawn_with_timeout(Box::new(mock.clone()), &[GPU_ADDRESS], Duration::from_millis(50)).unwrap();
        let mut dev = open(bus, &astral(), &[]).unwrap();
        dev.start().unwrap();
        mock.set_hook(|op| {
            if op.is_write() {
                std::thread::sleep(Duration::from_millis(200));
            }
            None
        });
        assert!(matches!(dev.write_frame(&[blue, blue]), Err(DeviceError::Timeout)));
        mock.clear_hook();
        assert!(matches!(dev.write_frame(&[red, red]), Err(DeviceError::Disconnected)));
        let why = dev.lost_because().unwrap();
        assert!(why.contains("took longer than") && why.contains("closed the bus"), "{why}");
    }

    #[test]
    fn start_frames_and_stop_byte_sequences() {
        let (mock, ene, bus) = rig("AUMA0-E6K5-1113", &config(&[2], &[0x8B]));
        let mut dev = open(bus, &astral(), &[]).unwrap();
        mock.take_log();

        dev.start().unwrap();
        let mut expected = Vec::new();
        expected.extend(write_reg(REG_DIRECT, 1));
        expected.extend(write_reg(REG_APPLY, 1));
        assert_eq!(mock.take_log(), expected);
        assert_eq!(ene.reg(REG_DIRECT), 1);

        let red = Rgb::new(0xFF, 0x00, 0x00);
        let teal = Rgb::new(0x00, 0x80, 0x90);
        dev.write_frame(&[red, teal]).unwrap();
        assert_eq!(
            mock.take_log(),
            vec![
                pointer(0x8100),
                Op::WriteBlockData {
                    addr: A,
                    cmd: 0x03,
                    data: vec![0xFF, 0x00, 0x00]
                },
                pointer(0x8103),
                // R, B, G order.
                Op::WriteBlockData {
                    addr: A,
                    cmd: 0x03,
                    data: vec![0x00, 0x90, 0x80]
                },
            ]
        );

        // Unchanged LEDs are not sent again.
        dev.write_frame(&[red, Rgb::new(1, 2, 3)]).unwrap();
        assert_eq!(
            mock.take_log(),
            vec![
                pointer(0x8103),
                Op::WriteBlockData {
                    addr: A,
                    cmd: 0x03,
                    data: vec![1, 3, 2]
                }
            ]
        );
        dev.write_frame(&[red, Rgb::new(1, 2, 3)]).unwrap();
        assert!(mock.take_log().is_empty());
        assert!(dev.write_frame(&[red]).is_err());

        dev.stop().unwrap();
        let mut expected = Vec::new();
        expected.extend(write_reg(REG_DIRECT, 0));
        expected.extend(write_reg(REG_APPLY, 1));
        assert_eq!(mock.take_log(), expected);
        assert_eq!(ene.reg(REG_DIRECT), 0);
        // A second stop does nothing.
        dev.stop().unwrap();
        assert!(mock.take_log().is_empty());

        // After a restart every LED is written again.
        dev.start().unwrap();
        mock.take_log();
        dev.write_frame(&[red, Rgb::new(1, 2, 3)]).unwrap();
        assert_eq!(mock.take_log().len(), 4);
    }

    #[test]
    fn a_resend_writes_every_led_again_and_nothing_else() {
        let (mock, _ene, bus) = rig("AUMA0-E6K5-1113", &config(&[2], &[0x8B]));
        let mut dev = open(bus, &astral(), &[]).unwrap();
        dev.start().unwrap();
        mock.take_log();
        let frame = [Rgb::new(0xFF, 0, 0), Rgb::new(0, 0x80, 0x90)];
        dev.write_frame(&frame).unwrap();
        let first = mock.take_log();
        assert_eq!(first.len(), 4);
        dev.write_frame(&frame).unwrap();
        assert!(mock.take_log().is_empty());
        dev.forget_shown();
        dev.write_frame(&frame).unwrap();
        // Each LED's pointer and colours, as the first time: no mode, no apply.
        assert_eq!(mock.take_log(), first);
        assert_eq!(dev.resend(), Resend::SLOW);
    }

    #[test]
    fn a_failed_write_is_retried_on_the_next_frame() {
        let (mock, _ene, bus) = rig("AUMA0-E6K5-1113", &config(&[2], &[0x8B]));
        let mut dev = open(bus, &astral(), &[]).unwrap();
        dev.start().unwrap();
        mock.set_hook(|op| match op {
            Op::WriteBlockData { data, .. } if data == &vec![9, 9, 9] => {
                Some(Err(DeviceError::Io("nack".into())))
            }
            _ => None,
        });
        let c = Rgb::new(9, 9, 9);
        assert!(dev.write_frame(&[Rgb::BLACK, c]).is_err());
        mock.clear_hook();
        mock.take_log();
        dev.write_frame(&[Rgb::BLACK, c]).unwrap();
        assert_eq!(
            mock.take_log(),
            vec![
                pointer(0x8103),
                Op::WriteBlockData {
                    addr: A,
                    cmd: 0x03,
                    data: vec![9, 9, 9]
                }
            ]
        );
    }

    #[test]
    fn the_apply_register_only_ever_sees_0x01() {
        let (mock, _ene, bus) = rig("AUMA0-E6K5-1113", &config(&[3], &[0x8B]));
        let mut dev = open(bus, &astral(), &[]).unwrap();
        dev.start().unwrap();
        for i in 0..20u8 {
            dev.write_frame(&[Rgb::new(0xAA, i, 0xAA); 3]).unwrap();
        }
        dev.stop().unwrap();
        let log = mock.log();
        for pair in log.windows(2) {
            if pair[0] == pointer(REG_APPLY) {
                assert_eq!(
                    pair[1],
                    Op::WriteByteData {
                        addr: A,
                        cmd: 0x01,
                        value: 0x01
                    }
                );
            }
        }
        assert!(dev.set_option("x", &json!(1)).is_err());
    }

    /// Another program that moves the controller's register pointer to the apply
    /// register whenever it gets the bus: with the register address and the data
    /// in one hold it never comes between the two, so every colour lands in its
    /// own register and the apply register keeps what it had.
    #[test]
    fn the_register_address_and_its_data_go_in_one_hold() {
        let (mock, ene, bus) = rig("AUMA0-E6K5-1113", &config(&[3], &[0x8B]));
        let mut dev = open(bus, &astral(), &[]).unwrap();
        dev.start().unwrap();
        mock.take_log();
        let other = ene.clone();
        mock.set_between(move || other.state().pointer = REG_APPLY);
        dev.write_frame(&[Rgb::new(1, 2, 3), Rgb::new(4, 5, 6), Rgb::new(7, 8, 9)]).unwrap();
        assert_eq!(ene.reg(REG_APPLY), APPLY);
        let colors: Vec<u8> = (0..9).map(|i| ene.reg(REG_COLORS + i)).collect();
        assert_eq!(colors, [1, 3, 2, 4, 6, 5, 7, 9, 8], "red, blue, green of each LED");
        let holds = mock.holds();
        assert_eq!(holds.len(), 3);
        assert!(holds.iter().all(|h| h.len() == 2 && matches!(h[0], Op::WriteWordData { cmd: 0x00, .. })), "{holds:?}");
        // Reads and single registers likewise.
        mock.take_log();
        assert_eq!(read_register(&dev.card.bus, A, REG_COLORS).unwrap(), 1);
        dev.stop().unwrap();
        assert!(mock.holds().iter().all(|h| h.len() == 2));
    }

    /// 0xAA saves to flash when it is written to the apply register. No colour
    /// byte goes out as 0xAA, so colours can't do that wherever another program
    /// has left the register pointer.
    #[test]
    fn no_colour_byte_goes_out_as_the_value_that_saves_to_flash() {
        let (mock, ene, bus) = rig("AUMA0-E6K5-1113", &config(&[2], &[0x8B]));
        let mut dev = open(bus, &astral(), &[]).unwrap();
        dev.start().unwrap();
        mock.take_log();
        dev.write_frame(&[Rgb::new(0xAA, 0xAA, 0xAA), Rgb::new(0xA9, 0xAB, 0xAA)]).unwrap();
        let sent: Vec<u8> = mock
            .log()
            .iter()
            .flat_map(|op| match op {
                Op::WriteBlockData { data, .. } => data.clone(),
                Op::WriteByteData { value, .. } => vec![*value],
                _ => Vec::new(),
            })
            .collect();
        assert_eq!(sent, [0xAB, 0xAB, 0xAB, 0xA9, 0xAB, 0xAB]);
        assert_eq!(ene.reg(REG_COLORS), 0xAB);
        // And the write path itself refuses 0xAA for the apply register.
        mock.take_log();
        let save = Op::WriteByteData { addr: A, cmd: CMD_WRITE, value: 0xAA };
        assert!(at_register(&dev.card.bus, A, REG_APPLY, vec![save]).is_err());
        let block = Op::WriteBlockData { addr: A, cmd: CMD_WRITE_BLOCK, data: vec![0xAA, 1, 2] };
        assert!(at_register(&dev.card.bus, A, REG_APPLY, vec![block]).is_err());
        assert!(mock.log().is_empty(), "nothing may reach the bus");
    }

    /// A program that writes to the card's lighting starts while Candela has the
    /// card: the card is handed back once, nothing more is sent and the error says
    /// why; once the program is gone the card is taken and lit again.
    #[test]
    fn the_card_is_left_to_another_program_that_starts_later() {
        let (mock, ene, bus) = rig("AUMA0-E6K5-1113", &config(&[2], &[0x8B]));
        let mut dev = open(bus, &astral(), &[]).unwrap();
        let running = Arc::new(Mutex::new(vec!["explorer.exe".to_string()]));
        let seen = Arc::clone(&running);
        *dev.card.running.lock().unwrap() = Box::new(move || seen.lock().unwrap().clone());
        assert_eq!(dev.capabilities().keepalive_ms, None);
        dev.start().unwrap();
        let red = Rgb::new(255, 0, 0);
        dev.write_frame(&[red; 2]).unwrap();
        assert!(dev.card.look().is_empty());
        assert_eq!(ene.reg(REG_DIRECT), 1);
        mock.take_log();

        // The watcher's next look finds it.
        running.lock().unwrap().push("lightingservice.EXE".into());
        assert_eq!(dev.card.look(), ["LightingService.exe"]);
        let mut handed = Vec::new();
        handed.extend(write_reg(REG_DIRECT, 0));
        handed.extend(write_reg(REG_APPLY, 1));
        assert_eq!(mock.take_log(), handed, "handed back once");
        // Nothing more goes out, whatever is asked: frames, looks, a new start, a
        // stop.
        let e = dev.write_frame(&[Rgb::new(0, 255, 0); 2]).unwrap_err().to_string();
        assert!(e.contains("LightingService.exe is running") && e.contains("handed the card back"), "{e}");
        dev.card.look();
        assert!(dev.start().is_err());
        dev.stop().unwrap();
        assert!(mock.take_log().is_empty());

        // Gone again: the next frame takes the card and shows.
        running.lock().unwrap().pop();
        dev.card.look();
        dev.write_frame(&[red; 2]).unwrap();
        assert_eq!(ene.reg(REG_DIRECT), 1);
        assert_eq!([ene.reg(REG_COLORS), ene.reg(REG_COLORS + 3)], [255, 255]);
        let log = mock.take_log();
        assert_eq!(log[..4], [write_reg(REG_DIRECT, 1), write_reg(REG_APPLY, 1)].concat());
        assert_eq!(log.len(), 8, "direct mode, apply and both LEDs: {log:?}");
    }

    /// The watcher itself: with the lighting standing still (no frames at all) a
    /// program that starts is found within its interval, and the card handed back.
    #[test]
    fn the_watcher_hands_the_card_back_without_a_frame() {
        let (_mock, ene, bus) = rig("AUMA0-E6K5-1113", &config(&[2], &[0x8B]));
        let mut dev = open(bus, &astral(), &[]).unwrap();
        dev.watch_every = Some(Duration::from_millis(10));
        let running = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&running);
        *dev.card.running.lock().unwrap() = Box::new(move || seen.lock().unwrap().clone());
        dev.start().unwrap();
        assert_eq!(ene.reg(REG_DIRECT), 1);
        running.lock().unwrap().push("SignalRgb.exe".to_string());
        let since = Instant::now();
        while ene.reg(REG_DIRECT) != 0 {
            assert!(since.elapsed() < Duration::from_secs(5), "not handed back");
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(dev.write_frame(&[Rgb::WHITE; 2]).is_err());
        dev.stop().unwrap();
        assert!(dev.watcher.is_none(), "the watcher ends with the device");
    }

    #[test]
    fn pci_table_finds_the_astral_and_nothing_else() {
        assert_eq!(
            find_gpu(&ASTRAL_OC).unwrap().name,
            "ASUS ROG Astral GeForce RTX 5090"
        );
        let mut other = ASTRAL_OC;
        other.subsystem_vendor = 0x1462;
        assert!(find_gpu(&other).is_none());
        other = ASTRAL_OC;
        other.subsystem_device = 0x0001;
        assert!(find_gpu(&other).is_none());
        assert_eq!(SUPPORTED_GPUS.iter().filter(|c| c.vendor == NVIDIA).count(), 153);
        let astral_5090 = SUPPORTED_GPUS
            .iter()
            .filter(|c| c.device == 0x2B85 && c.name.contains("Astral"))
            .count();
        assert_eq!(astral_5090, 8);
        // The 5090 D is another GPU: nothing says its light bar is the same.
        let other = |device, subsystem_device| PciIds { device, subsystem_device, ..ASTRAL_OC };
        let d = find_gpu(&other(0x2B87, 0x89EA)).unwrap();
        assert!(d.name.contains("5090 D") && !is_astral_5090(d));
        assert!(find_gpu(&other(0x2B85, 0x89EA)).is_none());
        assert!(find_gpu(&other(0x2C02, 0x8A45)).is_some());
        assert!(find_gpu(&other(0x2B85, 0x89FF)).is_none(), "one owner's report only");
        // An RTX 30 and an RTX 40 card.
        assert_eq!(find_gpu(&other(0x2204, 0x87D9)).unwrap().name, "ASUS GeForce RTX 3090");
        assert_eq!(find_gpu(&other(0x2684, 0x88C3)).unwrap().name, "ASUS GeForce RTX 4090");
    }

    const TUF_7900_XTX: PciIds = PciIds {
        vendor: 0x1002,
        device: 0x744C,
        subsystem_vendor: 0x1043,
        subsystem_device: 0x0506,
    };

    #[test]
    fn pci_table_finds_radeon_cards_by_vendor_too() {
        let tuf = find_gpu(&TUF_7900_XTX).unwrap();
        assert_eq!(tuf.name, "ASUS TUF Gaming Radeon RX 7900 XTX");
        assert!(is_tuf_7900_xtx(tuf) && !is_astral_5090(tuf));
        // The same ids under NVIDIA's vendor id are not this card.
        let mut nv = TUF_7900_XTX;
        nv.vendor = NVIDIA;
        assert!(find_gpu(&nv).is_none());
        assert!(is_asus_gpu(&nv) && is_asus_gpu(&TUF_7900_XTX));
        let mut intel = TUF_7900_XTX;
        intel.vendor = 0x8086;
        assert!(!is_asus_gpu(&intel));
        // The 7900 XT shares the family but not the drawing.
        let xt = SUPPORTED_GPUS.iter().find(|c| c.subsystem == 0x05ED).unwrap();
        assert!(!is_tuf_7900_xtx(xt));
        for (i, c) in SUPPORTED_GPUS.iter().enumerate() {
            assert!(
                SUPPORTED_GPUS[..i].iter().all(|o| (o.vendor, o.device, o.subsystem) != (c.vendor, c.device, c.subsystem)),
                "duplicate {}",
                c.name
            );
        }
    }

    #[test]
    fn the_tuf_7900_xtx_gets_its_light_bar() {
        let cfg = config(&[10, 4], &[0x82, 0x83]);
        let mock = MockBus::new("AMD ADL adapter 0 (PCI 03:00.0), OEM I2C line");
        let ene = SimEne::new("AUMA0-E6K5-0107", &cfg);
        mock.attach(GPU_ADDRESS, ene.clone());
        let bus = SharedBus::spawn(Box::new(mock.clone()), &[GPU_ADDRESS]).unwrap();
        let card = GpuCard {
            model: find_gpu(&TUF_7900_XTX).unwrap(),
            key: "pci-03:00.0".into(),
            location: "AMD ADL adapter 0 (PCI 03:00.0), OEM I2C line".into(),
        };
        let mut dev = open(bus, &card, &[]).unwrap();
        assert_eq!(mock.log(), detection_sequence(), "reads only, like the NVIDIA cards");
        assert_eq!(dev.info().product.as_deref(), Some("asus.tuf_rx7900xtx"));
        let names: Vec<&str> = dev.zones().iter().map(|z| z.name.as_str()).collect();
        assert_eq!(names, ["Light bar (part 1)", "Light bar (part 2)"]);
        assert_eq!(dev.total_leds(), 14);
        let d = dev.drawing().unwrap();
        assert!(d.leds[0].x < d.leds[13].x);
        dev.set_option("led1_at", &json!("Far end")).unwrap();
        let d = dev.drawing().unwrap();
        assert!(d.leds[0].x > d.leds[13].x, "flipped");
        assert_eq!(dev.zones().len(), 2);
    }

    #[test]
    fn frame_rate_follows_the_led_count_up_to_10_a_second() {
        assert!((5.0..10.0).contains(&max_fps(2 * MAX_LEDS)));
        assert_eq!(max_fps(1), 10.0, "never more on a graphics card's bus");
        assert_eq!(MAX_LEDS, 32);
    }
}
