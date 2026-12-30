//! Zotac's cards, GeForce RTX 20 to RTX 50.
//!
//! **Experimental and untested.** Built in Candela's clean-room process from the
//! protocols called Z1, Z2 and Z3 in `docs/protocols/gpu-lighting.md` alone.
//!
//! # Three controllers
//!
//! - RTX 20 (Z1, [`one_colour`]): one colour for the card, in 8-byte packets at 0x49.
//! - RTX 30 and 40 (Z2, [`packets`]): one colour or effect for the card's zones
//!   together ([`zones`]), in 21-byte packets at 0x49, as OpenRGB sends them.
//! - RTX 50 (Z3, one-byte registers at 0x4B): listed, but nothing is sent. Candela's
//!   driver wrote them the way Zotac's program does, and the one public driver writes
//!   them another way, which Candela doesn't have yet (the third check, item 63).
//!
//! # They keep every change
//!
//! None of them has a save command: what they are told they show again after a power
//! cut, so every packet may wear out their memory. Candela reads what a card has before
//! each change and tells it only what differs: a still colour, or the start of one of its
//! own effects. At stop it gets nothing.
//!
//! The way back to the maker's lighting, the switch for on and off and what Zotac's
//! program tells the card about load and sound never go out. A card that is switched
//! off is left alone, but for Z2: there the packet of a lighting switches it on.
//!
//! # Which card it is
//!
//! The PCI ids say which controller to look for, and its own words which it is: a
//! version that OpenRGB doesn't know by its whole text is left alone. That goes for
//! Manli's RTX 4090 Gallardo too, whose PCI ids don't say whose card it is, and asking
//! it is a write already.

mod one_colour;
mod packets;
mod zones;

use crate::bus::SharedBus;
use crate::card_light::{Card, CardLight, Identified, Lighting, Link, STILL, unidentified};
use crate::conflicts;
use crate::pci::PciIds;
use candela_core::{DeviceError, DeviceResult, ZoneInfo};
use zones::Layout;

/// Driver name, used in device ids and `disabled_drivers`.
pub const DRIVER: &str = "zotac_gpu";

const NVIDIA: u16 = 0x10DE;
/// Zotac's PCI subsystem vendor id.
const ZOTAC: u16 = 0x19DA;
/// Where the RTX 50 cards' controller (Z3) answers.
const RTX_50_ADDRESS: u8 = 0x4B;

const fn card(device: u16, subsystem: u16, address: u8, name: &'static str) -> Card {
    Card {
        name,
        vendor: NVIDIA,
        device,
        subsystem_vendor: ZOTAC,
        subsystem,
        address,
    }
}

/// The cards of section 2. The RTX 3090 Ti AMP Extreme Holo (`2203` / `4666`), from
/// SignalRGB's list alone, left it in the third check (item 62); the RTX 50 cards stay
/// listed and get nothing ([`drives`]).
#[rustfmt::skip]
pub const SUPPORTED: &[Card] = &[
    card(0x1E07, 0x1503, 0x49, "Zotac GeForce RTX 2080 Ti"),
    card(0x1E81, 0x9500, 0x49, "Zotac GeForce RTX 2080 SUPER"),
    card(0x1E84, 0x7500, 0x49, "Zotac GeForce RTX 2070 SUPER"),
    card(0x1E87, 0x3500, 0x49, "Zotac GeForce RTX 2080"),
    card(0x2204, 0x1613, 0x49, "Zotac GeForce RTX 3090"),
    card(0x2204, 0x1619, 0x49, "Zotac GeForce RTX 3090"),
    card(0x2206, 0x1612, 0x49, "Zotac GeForce RTX 3080"),
    card(0x2206, 0x3612, 0x49, "Zotac GeForce RTX 3080"),
    card(0x2207, 0xC612, 0x49, "Zotac GeForce RTX 3070 Ti"),
    card(0x2208, 0x2612, 0x49, "Zotac GeForce RTX 3080 Ti"),
    card(0x220A, 0xB612, 0x49, "Zotac GeForce RTX 3080 12GB"),
    card(0x2216, 0x1612, 0x49, "Zotac GeForce RTX 3080"),
    card(0x2216, 0x3612, 0x49, "Zotac GeForce RTX 3080"),
    card(0x2482, 0x1653, 0x49, "Zotac GeForce RTX 3070 Ti"),
    card(0x2488, 0x8617, 0x49, "Zotac GeForce RTX 3070"),
    card(0x2684, 0x3675, 0x49, "Zotac GeForce RTX 4090"),
    card(0x2684, 0x4675, 0x49, "Zotac GeForce RTX 4090"),
    card(0x2704, 0x1688, 0x49, "Zotac GeForce RTX 4080"),
    card(0x2704, 0x2688, 0x49, "Zotac GeForce RTX 4080"),
    card(0x2782, 0x1696, 0x49, "Zotac GeForce RTX 4070 Ti"),
    card(0x2782, 0x5696, 0x49, "Zotac GeForce RTX 4070 Ti"),
    card(0x2B85, 0x1761, RTX_50_ADDRESS, "Zotac GeForce RTX 5090"),
    card(0x2B87, 0x2761, RTX_50_ADDRESS, "Zotac GeForce RTX 5090 D"),
    card(0x2C02, 0x1762, RTX_50_ADDRESS, "Zotac GeForce RTX 5080"),
];

/// Whether Candela drives the lighting of a card of [`SUPPORTED`]: all but the RTX 50
/// ones (Z3), which are found and named and get nothing.
pub fn drives(card: &Card) -> bool {
    card.address != RTX_50_ADDRESS
}

/// Whether `ids` is a Zotac card with an NVIDIA GPU, for the note naming cards that
/// aren't in [`SUPPORTED`].
pub fn is_zotac_card(ids: &PciIds) -> bool {
    ids.vendor == NVIDIA && ids.subsystem_vendor == ZOTAC
}

/// Why a card gets nothing whose lighting only a command that Candela doesn't send
/// would switch on.
const SWITCHED_OFF: &str = "its lighting is switched off in FireStorm";

fn switched_off<T>() -> DeviceResult<T> {
    Err(DeviceError::Io(format!(
        "{SWITCHED_OFF}; Candela sends nothing until it is on"
    )))
}

/// A controller that said which one it is.
struct Known {
    link: Link,
    lighting: Box<dyn Lighting>,
    zones: Vec<ZoneInfo>,
    /// The version it told.
    firmware: Option<String>,
    /// Whether its lighting is switched on.
    on: bool,
}

/// The version text at the start of a reply, up to the zeros, spaces or `FF` that fill
/// it up.
fn text(reply: &[u8]) -> String {
    let letters = reply.iter().take_while(|b| b.is_ascii_graphic());
    letters.map(|&b| char::from(b)).collect()
}

/// The zones of the version whose whole text is `told`. `Err` is a note for the user.
fn layout(card: &Card, told: &str, versions: &[(&str, Layout)]) -> Result<Layout, String> {
    if told.is_empty() {
        return Err(unidentified(card.name, None));
    }
    let version = versions.iter().find(|&&(version, _)| told == version);
    version.map(|&(_, layout)| layout).ok_or_else(|| {
        format!(
            "{}: Candela doesn't know lighting controllers of version {told}; left alone",
            card.name
        )
    })
}

/// Asks the controller which one it is and builds the device. `Err` is a note for the
/// user; the card then got nothing but the question, and an RTX 50 card not even that.
pub(crate) fn open(
    bus: &SharedBus,
    card: &'static Card,
    key: &str,
    location: &str,
) -> Result<CardLight, String> {
    if !drives(card) {
        return Err(format!(
            "{}: Candela doesn't drive the lighting of Zotac's RTX 50 cards yet; nothing sent, \
             left alone",
            card.name
        ));
    }
    // The two controllers at 0x49 go by the GPU.
    let known = match card.device >> 8 {
        0x1E => one_colour::identify(bus, card),
        _ => packets::identify(bus, card),
    }?;
    tracing::info!(
        "{} ({location}): lighting controller {}, {} zone(s)",
        card.name,
        known.firmware.as_deref().unwrap_or("found"),
        known.zones.len()
    );
    if !known.on {
        return Err(format!("{}: {SWITCHED_OFF}; left alone", card.name));
    }
    let identified = Identified {
        driver: DRIVER,
        maker: "Zotac",
        name: card.name,
        key,
        location,
        firmware: known.firmware,
        zones: known.zones,
        output: STILL,
        clash: conflicts::zotac_gpu_clash,
    };
    Ok(CardLight::new(identified, known.link, known.lighting))
}

#[cfg(test)]
mod tests;
