//! The mice before the Harpe II (sections 2.1 and 2.2 of
//! `docs/protocols/asus-rog-mice.md`). Left out: the mice of its sections 2.3 and 2.4,
//! whose identity or messages aren't settled, and every Bluetooth id.

use super::DRIVER;
use crate::SupportedDevice;
use crate::asus_port::Way;

/// How the mouse gives its battery level.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Level {
    /// 0 to 4.
    Quarters,
    Percent,
}

/// A mouse with its ids and lights.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Model {
    pub(super) name: &'static str,
    cable: Option<u16>,
    dongle: Option<u16>,
    /// The ids it has behind the Omni receiver.
    omni: &'static [u16],
    interface: i32,
    /// Its zones: 0 logo, 1 scroll wheel, 2 underglow.
    pub(super) zones: &'static [u8],
    /// Its brightest: 4 for the mice of section 2.1, which report all zones in one
    /// reply, 100 for those of 2.2, which are asked zone by zone.
    pub(super) brightest: u8,
    /// One message may light all zones. Not where a mouse doesn't take it, nor where
    /// the sources disagree about its zones: such a message could light one that
    /// Candela doesn't hand back.
    pub(super) together: bool,
    /// LEDs with colours of their own: the zone and how many, in LED order. Only where
    /// that is more than the zones: else the zone message does, which is known to be
    /// handed back.
    pub(super) leds: &'static [(u8, usize)],
    pub(super) battery: Option<Level>,
}

/// The first mice, brightness 0 to 4.
const fn old(name: &'static str, cable: u16, interface: i32, zones: &'static [u8]) -> Model {
    Model {
        name,
        cable: Some(cable),
        dongle: None,
        omni: &[],
        interface,
        zones,
        brightest: 4,
        together: true,
        leds: &[],
        battery: None,
    }
}

/// The later ones, brightness 0 to 100.
const fn new(name: &'static str, cable: u16, zones: &'static [u8]) -> Model {
    Model {
        brightest: 100,
        ..old(name, cable, 0, zones)
    }
}

impl Model {
    /// Wireless, with a dongle of its own.
    const fn air(self, dongle: u16, level: Level) -> Self {
        Self {
            dongle: Some(dongle),
            battery: Some(level),
            ..self
        }
    }

    /// Wireless through the Omni receiver.
    const fn omni(self, ids: &'static [u16]) -> Self {
        Self {
            omni: ids,
            battery: Some(Level::Percent),
            ..self
        }
    }

    /// See [`Model::together`].
    const fn zone_by_zone(self) -> Self {
        Self {
            together: false,
            ..self
        }
    }

    const fn per_led(self, leds: &'static [(u8, usize)]) -> Self {
        Self { leds, ..self }
    }

    /// The colours of a frame.
    pub(super) fn led_count(&self) -> usize {
        if self.leds.is_empty() {
            self.zones.len()
        } else {
            self.leds.iter().map(|l| l.1).sum()
        }
    }
}

const ALL: &[u8] = &[0, 1, 2];
const LOGO_WHEEL: &[u8] = &[0, 1];
const LOGO: &[u8] = &[0];
const WHEEL: &[u8] = &[1];

use Level::{Percent, Quarters};

pub(super) const MODELS: &[Model] = &[
    old("ROG Gladius II", 0x1845, 2, ALL),
    old("ROG Gladius II Origin", 0x1877, 2, ALL),
    old("ROG Gladius II Origin COD Black Ops 4", 0x18B1, 2, ALL),
    old("ROG Gladius II Core", 0x18DD, 0, LOGO_WHEEL),
    // By cable it has an id whose identity is open (section 2.3).
    Model {
        cable: None,
        ..old("ROG Gladius II Wireless", 0, 2, LOGO_WHEEL).air(0x18A0, Quarters)
    },
    old("ROG Chakram", 0x18E3, 0, ALL).air(0x18E5, Quarters),
    // One source lists a third light.
    old("ROG Chakram Core", 0x1958, 0, LOGO_WHEEL).zone_by_zone(),
    old("ROG Pugio", 0x1846, 2, ALL),
    old("ROG Pugio II", 0x1906, 0, ALL).air(0x1908, Quarters),
    old("ROG Strix Impact", 0x1847, 2, LOGO).zone_by_zone(),
    old("ROG Strix Impact II", 0x18E1, 0, ALL),
    old("ROG Strix Impact II Electro Punk", 0x1956, 0, ALL),
    old("ROG Strix Impact II Moonlight White", 0x19D2, 0, ALL),
    old("ROG Strix Impact II Wireless", 0x1947, 0, LOGO_WHEEL).air(0x1949, Quarters),
    old("ROG Keris", 0x195C, 0, LOGO_WHEEL),
    old("ROG Keris Wireless", 0x195E, 0, LOGO_WHEEL).air(0x1960, Quarters),
    old("ROG Keris Wireless EVA Edition", 0x1A57, 0, LOGO_WHEEL).air(0x1A59, Quarters),
    old("TUF Gaming M3", 0x1910, 1, LOGO),
    old("TUF Gaming M5", 0x1898, 2, LOGO),
    new("ROG Gladius III", 0x197B, ALL),
    new("ROG Gladius III Core", 0x1C8D, LOGO_WHEEL),
    new("ROG Gladius III Wireless", 0x197D, ALL).air(0x197F, Percent),
    // The sources disagree about the wheel and the underglow (question 1).
    new("ROG Gladius III Wireless AimPoint", 0x1A70, LOGO)
        .air(0x1A72, Percent)
        .omni(&[0x1A72])
        .zone_by_zone(),
    new("ROG Gladius III AimPoint EVA-02", 0x1B0A, LOGO)
        .air(0x1B0C, Percent)
        .zone_by_zone(),
    new("ROG Chakram X", 0x1A18, ALL)
        .air(0x1A1A, Percent)
        .per_led(&[(2, 7), (0, 1), (1, 1)]),
    // Its dock, zone 4, is left out: whether a zone message ends the LEDs' own colours
    // is open (question 2).
    new("ROG Spatha X", 0x1977, ALL)
        .air(0x1979, Percent)
        .per_led(&[(0, 1), (1, 1), (2, 3)]),
    new("ROG Strix Impact III", 0x1A88, LOGO_WHEEL),
    Model {
        cable: None,
        ..new("ROG Strix Impact III Wireless", 0, WHEEL).omni(&[0x1AD7])
    },
    new("ROG Keris Wireless AimPoint", 0x1A66, LOGO)
        .air(0x1A68, Percent)
        .omni(&[0x1A68, 0x1A6A]),
    new("ROG Harpe Ace Aim Lab Edition", 0x1A92, WHEEL)
        .air(0x1A94, Percent)
        .omni(&[0x1A94]),
    new("ROG Harpe Ace Extreme", 0x1B67, WHEEL).omni(&[0x1B68, 0x1B69]),
    new("ROG Harpe Ace Mini", 0x1B63, WHEEL).omni(&[0x1B65]),
    new("ROG Harpe Mini Core", 0x1C8F, WHEEL),
    new("ROG Keris II Ace", 0x1B16, LOGO).omni(&[0x1B18, 0x1B1A]),
    new("ROG Keris II Origin", 0x1C0C, ALL).omni(&[0x1C0E]),
    new("ROG Keris II Origin KJP", 0x1D4C, ALL).omni(&[0x1D4E]),
    Model {
        interface: 2,
        ..new("TUF Gaming M3 Gen II", 0x1A9B, LOGO)
    },
    new("TUF Gaming Mini Miku Edition", 0x1C56, LOGO).air(0x1C57, Percent),
];

/// The mouse with this id by cable or by its dongle.
pub(super) fn find(pid: u16) -> Option<(&'static Model, Way)> {
    MODELS.iter().find_map(|m| {
        if m.cable == Some(pid) {
            Some((m, Way::Cable))
        } else if m.dongle == Some(pid) {
            Some((m, Way::Dongle))
        } else {
            None
        }
    })
}

/// The mouse among what is paired with an Omni receiver.
pub(super) fn paired(ids: &[u16]) -> Option<&'static Model> {
    ids.iter()
        .find_map(|id| MODELS.iter().find(|m| m.omni.contains(id)))
}

const fn count() -> usize {
    let (mut i, mut n) = (0, 0);
    while i < MODELS.len() {
        n += MODELS[i].cable.is_some() as usize + MODELS[i].dongle.is_some() as usize;
        i += 1;
    }
    n
}

const fn entry(m: &Model, pid: u16) -> SupportedDevice {
    SupportedDevice {
        driver: DRIVER,
        vendor: "ASUS",
        name: m.name,
        vid: 0x0B05,
        pid: Some(pid),
        interface: Some(m.interface),
        usage_page: Some(0xFF01),
        usage: None,
        collection: None,
        experimental: true,
    }
}

/// Their entries: one for each id.
pub(super) const ENTRIES: [SupportedDevice; count()] = {
    let mut out = [entry(&MODELS[0], 0); count()];
    let (mut i, mut n) = (0, 0);
    while i < MODELS.len() {
        if let Some(pid) = MODELS[i].cable {
            out[n] = entry(&MODELS[i], pid);
            n += 1;
        }
        if let Some(pid) = MODELS[i].dongle {
            out[n] = entry(&MODELS[i], pid);
            n += 1;
        }
        i += 1;
    }
    out
};

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn every_id_is_listed_once_and_the_unclear_ones_never() {
        let supported = super::super::SUPPORTED;
        let ids: BTreeSet<u16> = supported.iter().filter_map(|e| e.pid).collect();
        assert_eq!(ids.len(), supported.len());
        // Sections 2.3 (another message, an unknown mouse, Bluetooth), 2.4 and 2.5.
        for id in [
            0x18CD, 0x189E, 0x1981, 0x1A74, 0x1962, 0x1A6A, 0x181C, 0x1824, 0x185B, 0x18B4, 0x1816,
            0x1A03, 0x19F4, 0x1A8D, 0x1AF3, 0x1AF5, 0x1A24, 0x1CD3, 0x1CD5,
        ] {
            assert!(!ids.contains(&id), "{id:04X}");
        }
        assert!(ENTRIES.iter().all(|e| e.experimental));
    }

    #[test]
    fn mice_are_found_by_cable_dongle_and_omni_receiver() {
        let (m, way) = find(0x18E5).unwrap();
        assert_eq!((m.name, way), ("ROG Chakram", Way::Dongle));
        assert_eq!(find(0x1845).unwrap().1, Way::Cable);
        assert!(find(0x1AD7).is_none());
        // A keyboard first, then a mouse.
        let m = paired(&[0x1A85, 0x1AD7]).unwrap();
        assert_eq!((m.name, m.zones), ("ROG Strix Impact III Wireless", WHEEL));
        assert!(paired(&[0x1A85]).is_none());
        for m in MODELS {
            assert!(m.leds.iter().all(|(z, n)| m.zones.contains(z) && *n > 0));
            assert!(m.dongle.is_none() && m.omni.is_empty() || m.battery.is_some());
        }
    }
}
