//! The keyboards (section 2 of `docs/protocols/asus-rog-keyboards.md`).

use super::DRIVER;
use super::layout::{Iso, M1, M2, M3, M4, M5, M6, M7, M8, M9, M10, M11, M12, M13};
use crate::SupportedDevice;
use crate::asus_omni;
use crate::asus_port::Way;

/// What the keyboard lights.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Lights {
    /// Every key: its map, and what an ISO keyboard changes in it.
    Keys(&'static str, Iso),
    /// The first Claymore: keys, a lighting switch and a number block that can sit on
    /// either side (section 4.3).
    Claymore,
    /// Five zones (section 9.3).
    Zones,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Model {
    pub(super) name: &'static str,
    cable: u16,
    dongle: Option<u16>,
    /// Its id behind the Omni receiver.
    omni: Option<u16>,
    interface: i32,
    pub(super) lights: Lights,
    /// Two more LEDs under Space.
    pub(super) wide_space: bool,
    /// Its map has a light strip that it doesn't.
    pub(super) no_strip: bool,
    /// Where the answer about the battery has the percentage.
    pub(super) battery: Option<usize>,
}

const fn keys(name: &'static str, cable: u16, map: &'static str, iso: Iso) -> Model {
    Model {
        name,
        cable,
        dongle: None,
        omni: None,
        interface: 1,
        lights: Lights::Keys(map, iso),
        wide_space: false,
        no_strip: false,
        battery: None,
    }
}

const fn five_zones(name: &'static str, cable: u16) -> Model {
    Model {
        interface: 2,
        lights: Lights::Zones,
        ..keys(name, cable, "", FULL)
    }
}

impl Model {
    /// Wireless, with a dongle of its own.
    const fn air(self, dongle: u16) -> Self {
        Self {
            dongle: Some(dongle),
            battery: Some(5),
            ..self
        }
    }

    /// Wireless through the Omni receiver.
    const fn omni(self, id: u16) -> Self {
        Self {
            omni: Some(id),
            battery: Some(5),
            ..self
        }
    }

    /// The Falchions' place of the battery level.
    const fn falchion(self) -> Self {
        Self {
            battery: Some(10),
            ..self
        }
    }
}

const FULL: Iso = Iso::At(0x0C, 0x6B);
const SMALL: Iso = Iso::At(0x0C, 0x63);
const FALCHION: Iso = Iso::At(0x0B, 0x62);

pub(super) const MODELS: &[Model] = &[
    keys("ROG Strix Scope", 0x18F8, M2, FULL),
    keys("ROG Strix Scope RX", 0x1951, M2, FULL),
    keys("ROG Strix Scope RX EVA Edition", 0x1A55, M2, FULL),
    keys("ROG Strix Scope RX EVA-02 Edition", 0x1B12, M2, FULL),
    keys("ROG Strix Scope NX Wireless Deluxe", 0x19F6, M2, FULL).air(0x19F8),
    keys("ROG Strix Scope TKL", 0x190C, M6, FULL),
    keys("ROG Strix Scope TKL PNK LTD", 0x1954, M6, FULL),
    keys("ROG Strix Scope NX TKL Moonlight White", 0x19D0, M6, FULL),
    keys("ROG Strix Scope RX TKL Wireless Deluxe", 0x1A05, M6, FULL).air(0x1A07),
    keys("ROG Strix Scope II", 0x1AB3, M3, FULL),
    keys("ROG Strix Scope II RX", 0x1AB5, M3, FULL),
    keys("ROG Strix Scope II 96 Wireless", 0x1AAE, M8, SMALL).omni(0x1AB0),
    Model {
        wide_space: true,
        ..keys("ROG Strix Scope II 96 RX Wireless", 0x1B78, M8, SMALL).omni(0x1B7A)
    },
    keys("ROG Strix Flare", 0x1875, M4, FULL),
    keys("ROG Strix Flare PNK LTD", 0x18CF, M4, FULL),
    keys("ROG Strix Flare COD Black Ops 4", 0x18AF, M4, FULL),
    Model {
        no_strip: true,
        ..keys("ROG Strix Flare II", 0x19FE, M5, FULL)
    },
    keys("ROG Strix Flare II Animate", 0x19FC, M5, FULL),
    Model {
        lights: Lights::Claymore,
        ..keys("ROG Claymore", 0x184D, M13, Iso::Claymore)
    },
    // Without its number block, and without the first Claymore's switch: whether it
    // needs that is open (question 5).
    keys("ROG Claymore II", 0x196B, M13, Iso::Claymore),
    keys("ROG Falchion", 0x193C, M9, FALCHION)
        .air(0x193E)
        .falchion(),
    keys("ROG Falchion Ace", 0x1A64, M9, FALCHION),
    keys("ROG Falchion RX Low Profile", 0x1B04, M10, SMALL)
        .omni(0x1B06)
        .falchion(),
    keys("ROG Falchion Ace HFX", 0x1B7E, M10, SMALL),
    keys("ROG Falchion Ace 75 HE", 0x1C7D, M11, SMALL),
    keys("ROG Azoth", 0x1A83, M7, Iso::WithoutEnter)
        .air(0x1A85)
        .omni(0x1A85),
    keys("ROG Azoth Extreme", 0x1B3F, M7, Iso::WithoutEnter).omni(0x1B42),
    keys("ROG Azoth Extreme SE", 0x1CEF, M7, Iso::WithoutEnter).omni(0x1CF1),
    keys("ROG Azoth X", 0x1C24, M7, Iso::WithoutEnter).air(0x1C25),
    five_zones("TUF Gaming K1", 0x1945),
    five_zones("TUF Gaming K5", 0x1899),
    keys("TUF Gaming K3", 0x194B, M1, FULL),
    keys("TUF Gaming K7", 0x18AA, M1, FULL),
    keys("TUF Gaming K3 Gen II", 0x1B30, M12, FULL),
    keys("TUF Gaming K3 Gen II Miku Edition", 0x1C5E, M12, FULL),
    keys("TUF Gaming K3 Gen II Miku Edition", 0x1C60, M12, FULL),
    keys("TX98", 0x1B3A, M12, FULL),
];

/// The keyboard with this id by cable or by its dongle.
pub(super) fn find(pid: u16) -> Option<(&'static Model, Way)> {
    MODELS.iter().find_map(|m| {
        if m.cable == pid {
            Some((m, Way::Cable))
        } else if m.dongle == Some(pid) {
            Some((m, Way::Dongle))
        } else {
            None
        }
    })
}

/// The keyboard among what is paired with an Omni receiver.
pub(super) fn paired(ids: &[u16]) -> Option<&'static Model> {
    ids.iter()
        .find_map(|&id| MODELS.iter().find(|m| m.omni == Some(id)))
}

const fn entry(m: &Model, pid: u16) -> SupportedDevice {
    SupportedDevice {
        driver: DRIVER,
        vendor: "ASUS",
        name: m.name,
        vid: 0x0B05,
        pid: Some(pid),
        interface: Some(m.interface),
        usage_page: Some(0xFF00),
        usage: None,
        collection: None,
        experimental: true,
    }
}

const fn count() -> usize {
    let (mut i, mut n) = (0, MODELS.len() + 1);
    while i < MODELS.len() {
        n += MODELS[i].dongle.is_some() as usize;
        i += 1;
    }
    n
}

/// One entry for each id, and the Omni receiver's keyboard half.
pub(super) const ENTRIES: [SupportedDevice; count()] = {
    let half = asus_omni::entry(
        DRIVER,
        "Keyboard on a ROG Omni receiver",
        asus_omni::KEYBOARD_PAGE,
        2,
    );
    let mut out = [half; count()];
    let (mut i, mut n) = (0, 0);
    while i < MODELS.len() {
        out[n] = entry(&MODELS[i], MODELS[i].cable);
        n += 1;
        if let Some(pid) = MODELS[i].dongle {
            out[n] = entry(&MODELS[i], pid);
            n += 1;
        }
        i += 1;
    }
    out
};
