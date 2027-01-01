//! The products this driver opens and what each speaks (section 2 of
//! `docs/protocols/steelseries.md`, and for the headsets' settings section 2 of
//! `docs/protocols/steelseries-headsets.md`), the products it leaves out and why,
//! and those it never opens.

use crate::SupportedDevice;

/// The vendor-defined collection most of the newer products use (section 2).
const FFC0: Collection = Collection::Usage(0xFFC0, 0x0001);
/// The older headsets' collection.
const FF43: Collection = Collection::Usage(0xFF43, 0x0202);

/// Which top-level collection of the interface to open on Windows, where each
/// collection is a device of its own (section 3). On Linux the interface is one
/// hidraw node and this only filters how hidapi lists it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Collection {
    /// Section 2 names none: on Windows the vendor-defined one that declares an
    /// output report (section 3's guess, open question 1).
    Any,
    /// This usage page and usage.
    Usage(u16, u16),
    /// The collection on this usage page that declares output report `id` (the
    /// Pro Omni GameHub, whose interface has two).
    PageWithReport(u16, u8),
}

/// A per-key board's protocol generation (section 4, K1–K4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Gen {
    K1,
    K2,
    K3,
    K4,
}

/// A per-key board's shape (section 9.3): the form follows from the product id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Form {
    Full,
    Tenkeyless,
    /// The Apex 9 Mini and the Apex Pro Mini boards.
    Sixty,
}

/// The key arrangement a product number stands for (section 9.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Family {
    /// US, and the boards section 9.3 lists in the ANSI column.
    Ansi,
    Iso,
    Jis,
}

/// What section 9.3 and section 7 say about one per-key board.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Board {
    /// The generation it speaks; for the boards whose firmware decides, the one
    /// before firmware 1.19.7.
    pub generation: Gen,
    /// From keyboard firmware 1.19.7 on it speaks K3 (section 7).
    pub k3_from_1_19_7: bool,
    pub form: Form,
    /// The 513-byte frame of the Apex 9 TKL, Apex 9 Mini and Apex Pro Mini, which
    /// holds at most 127 entries in either generation.
    pub short_frame: bool,
    /// It answers the region read (the Apex Pro TKL Gen 3 cable only, section 10).
    pub region: bool,
    /// Its product numbers and their layouts; the first is the US one, which
    /// Candela assumes when nothing read tells it another.
    pub numbers: &'static [(u32, Family)],
}

impl Board {
    /// The layout of `number` on this board, if section 9.3 lists it.
    pub fn family_of(&self, number: u32) -> Option<Family> {
        self.numbers
            .iter()
            .find(|(n, _)| *n == number)
            .map(|&(_, f)| f)
    }

    /// The product number assumed without a read (section 9.3: the US board).
    pub fn us_number(&self) -> u32 {
        self.numbers[0].0
    }
}

/// What a product speaks: section 4's message layouts, with the details that
/// change the bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Line {
    /// Rival 100 family: one colour.
    M1,
    /// Rival (2014) and Rival 300 family: logo and wheel.
    M2,
    /// Rival 310, Sensei 310 and Sensei Ten: logo and wheel, each colour a
    /// gradient with one stop.
    M3,
    /// Rival 600: eight LEDs.
    M4,
    /// Rival 3: three LEDs on the strip and the logo.
    M5,
    /// The wired Aerox 3 and 5 and the Rival 3 Gen 2 (three zones, one message
    /// each), the Prime Mini (one zone).
    M6 {
        one_zone: bool,
    },
    /// The Aerox Wireless family, the Prime Wireless and Prime Mini Wireless: on
    /// the cable, or through the receiver, where every command carries bit 6.
    M7 {
        one_zone: bool,
        receiver: bool,
    },
    /// Prime and Prime+: the wheel.
    M9,
    /// Rival 3 Wireless: the wheel, and the battery.
    M10,
    /// Rival 3 Wireless Gen 2 and Rival 650 Wireless: the battery only.
    M10Battery,
    /// A per-key Apex board (K1–K4).
    PerKey(Board),
    /// Apex 3: ten zones.
    K5,
    /// Apex 3 TKL: eight zones.
    K6,
    /// Apex (2013) and Apex 350: five zones.
    K8,
    /// Headsets: the battery (section 4), and the settings of the family the
    /// model names ([`Audio`]).
    H1,
    H2,
    H3,
    H4,
    /// The Nova 4 and Nova 7 families; `quarters`: the level is 0–4 (× 25 %), else
    /// a percentage.
    H5 {
        quarters: bool,
    },
    /// The Nova 3 Wireless and Nova 5 dongles: B0, byte 1 the link (03 connected),
    /// byte 3 the level in percent, byte 4 = 01 charging (section 4.2 of the
    /// headset description, which settles question 16).
    H6,
    H7,
    H8,
    H9,
    H10,
    /// A headset on a cable, or its GameDAC: no battery, settings only.
    Wired,
}

impl Line {
    /// The kind of product, for Candela's lists.
    pub fn kind(self) -> Kind {
        match self {
            Line::M1
            | Line::M2
            | Line::M3
            | Line::M4
            | Line::M5
            | Line::M6 { .. }
            | Line::M7 { .. }
            | Line::M9
            | Line::M10
            | Line::M10Battery => Kind::Mouse,
            Line::PerKey(_) | Line::K5 | Line::K6 | Line::K8 => Kind::Keyboard,
            Line::H1
            | Line::H2
            | Line::H3
            | Line::H4
            | Line::H5 { .. }
            | Line::H6
            | Line::H7
            | Line::H8
            | Line::H9
            | Line::H10
            | Line::Wired => Kind::Headset,
        }
    }

    /// Whether Candela drives its lighting (not the battery-only products).
    pub fn lit(self) -> bool {
        !matches!(self, Line::M10Battery) && self.kind() != Kind::Headset
    }

    /// Whether it reports a battery (section 10).
    pub fn has_battery(self) -> bool {
        matches!(self, Line::M7 { .. } | Line::M10 | Line::M10Battery)
            || (self.kind() == Kind::Headset && self != Line::Wired)
    }

    /// Reached through a mouse receiver (2.4 GHz), where replies take longer.
    pub fn through_receiver(self, pid: u16) -> bool {
        match self {
            Line::M7 { receiver, .. } => receiver,
            // The Rival 3 Wireless has no cable mode; the Rival 650's receiver is 1726.
            Line::M10 => true,
            Line::M10Battery => pid != 0x172B,
            _ => false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Mouse,
    Keyboard,
    Headset,
}

/// A headset's settings family (sections 2 and 6 of
/// `docs/protocols/steelseries-headsets.md`): which of its settings Candela
/// offers, and in which messages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Audio {
    /// The Arctis 1 Wireless family, Arctis 7X and 7P (report 06).
    S1,
    /// The Arctis 7 (report 06).
    S2,
    /// The Arctis 7+ family. `sidetone`: all but the 7P+; `chatmix`: the 7+ and its
    /// Destiny 2 edition.
    S3 { sidetone: bool, chatmix: bool },
    /// The Arctis 9.
    S4,
    /// The Arctis Pro Wireless.
    S5,
    /// The Nova 3 on its cable (report 06).
    S8,
    /// The Nova 3P and 3X Wireless.
    S9,
    /// The Nova 4 and 4X.
    S10,
    /// The Nova 5 family.
    S11,
    /// The first-generation Nova 7; `p`: the 7P, which has neither sidetone nor
    /// ChatMix.
    S12 { p: bool },
    /// The Nova 7 second-generation protocol; `p` as for S12.
    S13 { p: bool },
    /// The Nova Pro Wireless base station (report 06).
    S14,
    /// The wired Nova Pro's GameDAC (report 06).
    S15,
    /// The Nova Elite and Nova Pro Omni GameHubs (report 01); `elite`: the Elite,
    /// whose on-ear microphone has a sidetone of its own.
    S16 { elite: bool },
    /// The GameBuds dongles.
    S17,
}

/// One product this driver opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Model {
    pub pid: u16,
    pub name: &'static str,
    pub line: Line,
    /// The USB interface to open (section 2).
    pub interface: i32,
    pub collection: Collection,
    /// The headsets whose settings Candela changes: their family.
    pub audio: Option<Audio>,
}

impl Model {
    /// Its detection entry. Every SteelSeries product is experimental until it has
    /// been tried on hardware.
    pub const fn supported(&self, driver: &'static str) -> SupportedDevice {
        let (usage_page, usage) = match self.collection {
            Collection::Any => (None, None),
            Collection::Usage(page, usage) => (Some(page), Some(usage)),
            Collection::PageWithReport(page, _) => (Some(page), None),
        };
        SupportedDevice {
            driver,
            vendor: "SteelSeries",
            name: self.name,
            vid: super::VID,
            pid: Some(self.pid),
            interface: Some(self.interface),
            usage_page,
            usage,
            collection: None,
            experimental: true,
        }
    }
}

const fn m(
    pid: u16,
    name: &'static str,
    line: Line,
    interface: i32,
    collection: Collection,
) -> Model {
    Model {
        pid,
        name,
        line,
        interface,
        collection,
        audio: None,
    }
}

/// A headset with settings (`steelseries-headsets.md` section 2).
const fn h(
    pid: u16,
    name: &'static str,
    line: Line,
    interface: i32,
    collection: Collection,
    audio: Audio,
) -> Model {
    Model {
        audio: Some(audio),
        ..m(pid, name, line, interface, collection)
    }
}

const M6: Line = Line::M6 { one_zone: false };
const M6_ONE: Line = Line::M6 { one_zone: true };
const M7_CABLE: Line = Line::M7 {
    one_zone: false,
    receiver: false,
};
const M7_RECEIVER: Line = Line::M7 {
    one_zone: false,
    receiver: true,
};
const M7_ONE_CABLE: Line = Line::M7 {
    one_zone: true,
    receiver: false,
};
const M7_ONE_RECEIVER: Line = Line::M7 {
    one_zone: true,
    receiver: true,
};
const H5_QUARTERS: Line = Line::H5 { quarters: true };
const H5_PERCENT: Line = Line::H5 { quarters: false };
const NOVA_7: Audio = Audio::S12 { p: false };
const NOVA_7P: Audio = Audio::S12 { p: true };
const NOVA_7_GEN_2: Audio = Audio::S13 { p: false };
const NOVA_7P_GEN_2: Audio = Audio::S13 { p: true };
/// The Omni's and the Elite's collection: page FFC0 with output report 01.
const GAMEHUB: Collection = Collection::PageWithReport(0xFFC0, 0x01);

use Family::{Ansi, Iso, Jis};

/// Product numbers and layouts (section 9.3), the US number first. Korean,
/// Taiwanese, Thai and Russian boards stand in the ANSI column there, though
/// their shape isn't described (open question 33).
const APEX_PRO: &[(u32, Family)] = &[
    (64626, Ansi),
    (64630, Ansi),
    (64632, Ansi),
    (64633, Ansi),
    (64634, Iso),
    (64627, Iso),
    (64628, Iso),
    (64631, Iso),
    (64629, Jis),
];
const APEX_PRO_TKL: &[(u32, Family)] = &[
    (64734, Ansi),
    (64739, Iso),
    (64735, Iso),
    (64736, Iso),
    (64738, Iso),
    (64737, Jis),
];
/// 64856 is listed twice by the source, once as a UK first-generation board; its
/// own list calls it US (section 9.3, †).
const APEX_PRO_TKL_2023: &[(u32, Family)] = &[(64856, Ansi), (64861, Jis)];
const APEX_PRO_TKL_2023_WIRELESS: &[(u32, Family)] = &[(64865, Ansi)];
const APEX_PRO_TKL_GEN3: &[(u32, Family)] = &[
    (64740, Ansi),
    (64741, Iso),
    (64743, Iso),
    (64744, Iso),
    (64742, Iso),
    (64745, Jis),
];
const APEX_PRO_TKL_GEN3_WIRELESS: &[(u32, Family)] = &[(64871, Ansi), (64876, Jis)];
/// The full-size Apex Pro of 2024 (section 9.3 lists it among the Gen 3 boards;
/// section 16.2 settles that it is a first-generation board).
const APEX_PRO_2024: &[(u32, Family)] = &[(64660, Ansi)];
const APEX_9_TKL: &[(u32, Family)] = &[
    (64847, Ansi),
    (64848, Iso),
    (64850, Iso),
    (64851, Iso),
    (64849, Iso),
];
const APEX_9_MINI: &[(u32, Family)] = &[
    (64837, Ansi),
    (64838, Iso),
    (64839, Iso),
    (64840, Iso),
    (64841, Iso),
];
const APEX_7: &[(u32, Family)] = &[
    (64636, Ansi),
    (64774, Ansi),
    (64786, Ansi),
    (64640, Ansi),
    (64773, Ansi),
    (64643, Ansi),
    (64776, Ansi),
    (64645, Ansi),
    (64777, Ansi),
    (64642, Ansi),
    (64635, Iso),
    (64778, Iso),
    (64788, Iso),
    (64637, Iso),
    (64770, Iso),
    (64784, Iso),
    (64638, Iso),
    (64771, Iso),
    (64785, Iso),
    (64641, Iso),
    (64775, Iso),
    (64787, Iso),
    (64644, Iso),
    (64639, Jis),
    (64772, Jis),
];
const APEX_7_TKL: &[(u32, Family)] = &[
    (64646, Ansi),
    (64747, Ansi),
    (64758, Ansi),
    (64650, Ansi),
    (64757, Ansi),
    (64652, Iso),
    (64749, Iso),
    (64760, Iso),
    (64647, Iso),
    (64648, Iso),
    (64746, Iso),
    (64651, Iso),
    (64649, Jis),
    (64756, Jis),
];
const APEX_5: &[(u32, Family)] = &[
    (64539, Ansi),
    (64534, Iso),
    (64535, Iso),
    (64536, Iso),
    (64533, Iso),
    (64538, Iso),
    (64537, Jis),
];

const fn board(generation: Gen, form: Form, numbers: &'static [(u32, Family)]) -> Line {
    Line::PerKey(Board {
        generation,
        k3_from_1_19_7: false,
        form,
        short_frame: false,
        region: false,
        numbers,
    })
}

/// The Apex Pro TKL, Apex Pro TKL (2023), Apex 9 TKL, Apex 9 Mini and Apex Pro
/// Mini: K3 from firmware 1.19.7 (sections 7, 16.1 and 16.2).
const fn switching(
    generation: Gen,
    form: Form,
    short_frame: bool,
    numbers: &'static [(u32, Family)],
) -> Line {
    Line::PerKey(Board {
        generation,
        k3_from_1_19_7: true,
        form,
        short_frame,
        region: false,
        numbers,
    })
}

/// Every product this driver opens (section 2), in the order of its tables.
pub(super) const MODELS: &[Model] = &[
    // Mice.
    m(0x1702, "Rival 100", Line::M1, 0, Collection::Any),
    m(
        0x170A,
        "Rival 100 (Dell China)",
        Line::M1,
        0,
        Collection::Any,
    ),
    m(
        0x170B,
        "Rival 100 Dota 2 Edition",
        Line::M1,
        0,
        Collection::Any,
    ),
    m(
        0x170C,
        "Rival 100 Dota 2 Edition (Lenovo)",
        Line::M1,
        0,
        Collection::Any,
    ),
    m(0x1814, "Rival 105", Line::M1, 0, Collection::Any),
    m(0x1816, "Rival 106", Line::M1, 0, Collection::Any),
    m(0x1729, "Rival 110", Line::M1, 0, Collection::Any),
    m(0x1810, "Rival 300S", Line::M1, 0, Collection::Any),
    m(0x1384, "Rival (2014)", Line::M2, 0, Collection::Any),
    m(0x1392, "Rival Dota 2 Edition", Line::M2, 0, Collection::Any),
    m(0x1710, "Rival 300", Line::M2, 0, Collection::Any),
    m(
        0x1712,
        "Rival 300 Fallout 4 Edition",
        Line::M2,
        0,
        Collection::Any,
    ),
    m(
        0x171C,
        "Rival 300 Evil Geniuses Edition",
        Line::M2,
        0,
        Collection::Any,
    ),
    m(
        0x1394,
        "Rival 300 CS:GO Fade Edition",
        Line::M2,
        0,
        Collection::Any,
    ),
    m(
        0x1716,
        "Rival 300 CS:GO Fade Edition",
        Line::M2,
        0,
        Collection::Any,
    ),
    m(
        0x171A,
        "Rival 300 CS:GO Hyper Beast Edition",
        Line::M2,
        0,
        Collection::Any,
    ),
    m(
        0x1714,
        "Rival 300 (Acer Predator)",
        Line::M2,
        0,
        Collection::Any,
    ),
    m(0x1718, "Rival 300 (HP OMEN)", Line::M2, 0, Collection::Any),
    m(0x1720, "Rival 310", Line::M3, 0, Collection::Any),
    m(
        0x171E,
        "Rival 310 CS:GO Howl Edition",
        Line::M3,
        0,
        Collection::Any,
    ),
    m(
        0x1736,
        "Rival 310 PUBG Edition",
        Line::M3,
        0,
        Collection::Any,
    ),
    m(0x1722, "Sensei 310", Line::M3, 0, Collection::Any),
    m(0x1832, "Sensei Ten", Line::M3, 0, Collection::Any),
    m(
        0x1834,
        "Sensei Ten CS:GO Neon Rider Edition",
        Line::M3,
        0,
        Collection::Any,
    ),
    m(0x1724, "Rival 600", Line::M4, 0, Collection::Any),
    m(
        0x172E,
        "Rival 600 Dota 2 Edition",
        Line::M4,
        0,
        Collection::Any,
    ),
    // The Rival 3 changes its id with a firmware update (section 2).
    m(0x1824, "Rival 3", Line::M5, 3, Collection::Any),
    m(0x184C, "Rival 3", Line::M5, 3, Collection::Any),
    m(0x1836, "Aerox 3", M6, 3, FFC0),
    m(0x1850, "Aerox 5", M6, 3, FFC0),
    m(0x1870, "Rival 3 Gen 2", M6, 3, Collection::Any),
    m(0x184D, "Prime Mini", M6_ONE, 3, Collection::Any),
    m(0x183A, "Aerox 3 Wireless (wired)", M7_CABLE, 3, FFC0),
    m(0x1838, "Aerox 3 Wireless (receiver)", M7_RECEIVER, 3, FFC0),
    m(
        0x187A,
        "Aerox 3 Wireless CS2 Dragon Lore Edition (wired)",
        M7_CABLE,
        3,
        FFC0,
    ),
    m(
        0x1878,
        "Aerox 3 Wireless CS2 Dragon Lore Edition (receiver)",
        M7_RECEIVER,
        3,
        FFC0,
    ),
    m(0x1892, "Aerox 3 Wireless Gen 2 (wired)", M7_CABLE, 3, FFC0),
    m(
        0x1890,
        "Aerox 3 Wireless Gen 2 (receiver)",
        M7_RECEIVER,
        3,
        FFC0,
    ),
    m(0x1854, "Aerox 5 Wireless (wired)", M7_CABLE, 3, FFC0),
    m(0x1852, "Aerox 5 Wireless (receiver)", M7_RECEIVER, 3, FFC0),
    m(
        0x185E,
        "Aerox 5 Wireless Destiny 2 Edition (wired)",
        M7_CABLE,
        3,
        FFC0,
    ),
    m(
        0x185C,
        "Aerox 5 Wireless Destiny 2 Edition (receiver)",
        M7_RECEIVER,
        3,
        FFC0,
    ),
    m(
        0x1862,
        "Aerox 5 Wireless Diablo IV Edition (wired)",
        M7_CABLE,
        3,
        FFC0,
    ),
    m(
        0x1860,
        "Aerox 5 Wireless Diablo IV Edition (receiver)",
        M7_RECEIVER,
        3,
        FFC0,
    ),
    m(0x185A, "Aerox 9 Wireless (wired)", M7_CABLE, 3, FFC0),
    m(0x1858, "Aerox 9 Wireless (receiver)", M7_RECEIVER, 3, FFC0),
    m(
        0x1876,
        "Aerox 9 Wireless WOW Edition (wired)",
        M7_CABLE,
        3,
        FFC0,
    ),
    m(
        0x1874,
        "Aerox 9 Wireless WOW Edition (receiver)",
        M7_RECEIVER,
        3,
        FFC0,
    ),
    m(
        0x1842,
        "Prime Wireless (wired)",
        M7_ONE_CABLE,
        3,
        Collection::Any,
    ),
    m(
        0x1840,
        "Prime Wireless (receiver)",
        M7_ONE_RECEIVER,
        3,
        Collection::Any,
    ),
    m(
        0x184A,
        "Prime Mini Wireless (wired)",
        M7_ONE_CABLE,
        3,
        Collection::Any,
    ),
    m(
        0x1848,
        "Prime Mini Wireless (receiver)",
        M7_ONE_RECEIVER,
        3,
        Collection::Any,
    ),
    m(0x182E, "Prime", Line::M9, 0, Collection::Any),
    m(
        0x182A,
        "Prime Rainbow Six Siege Black Ice Edition",
        Line::M9,
        0,
        Collection::Any,
    ),
    m(
        0x1856,
        "Prime CS:GO Neo Noir Edition",
        Line::M9,
        0,
        Collection::Any,
    ),
    m(0x182C, "Prime+", Line::M9, 0, Collection::Any),
    m(0x1830, "Rival 3 Wireless", Line::M10, 3, FFC0),
    m(
        0x1872,
        "Rival 3 Wireless Gen 2",
        Line::M10Battery,
        3,
        Collection::Any,
    ),
    m(
        0x172B,
        "Rival 650 Wireless (wired)",
        Line::M10Battery,
        0,
        Collection::Any,
    ),
    m(
        0x1726,
        "Rival 650 Wireless (receiver)",
        Line::M10Battery,
        0,
        Collection::Any,
    ),
    // Keyboards.
    m(
        0x1612,
        "Apex 7",
        board(Gen::K1, Form::Full, APEX_7),
        1,
        Collection::Any,
    ),
    m(
        0x1618,
        "Apex 7 TKL",
        board(Gen::K1, Form::Tenkeyless, APEX_7_TKL),
        1,
        Collection::Any,
    ),
    m(
        0x161C,
        "Apex 5",
        board(Gen::K1, Form::Full, APEX_5),
        1,
        Collection::Any,
    ),
    m(
        0x1610,
        "Apex Pro",
        board(Gen::K1, Form::Full, APEX_PRO),
        1,
        Collection::Any,
    ),
    // The boards of 2024 that speak the first generation (sections 16.1 and 16.2).
    // Their own product numbers aren't known: the older boards' lists stand in,
    // and another number means the US layout.
    m(
        0x1640,
        "Apex Pro (2024)",
        board(Gen::K1, Form::Full, APEX_PRO_2024),
        1,
        FFC0,
    ),
    m(
        0x1652,
        "Apex 7 (2024)",
        board(Gen::K1, Form::Full, APEX_7),
        1,
        FFC0,
    ),
    m(
        0x1650,
        "Apex 5 (2024)",
        board(Gen::K1, Form::Full, APEX_5),
        1,
        FFC0,
    ),
    m(
        0x1614,
        "Apex Pro TKL",
        switching(Gen::K1, Form::Tenkeyless, false, APEX_PRO_TKL),
        1,
        Collection::Any,
    ),
    m(
        0x1634,
        "Apex 9 TKL",
        switching(Gen::K2, Form::Tenkeyless, true, APEX_9_TKL),
        1,
        Collection::Any,
    ),
    m(
        0x1620,
        "Apex 9 Mini",
        switching(Gen::K2, Form::Sixty, true, APEX_9_MINI),
        1,
        Collection::Any,
    ),
    // The Apex Pro Mini boards (section 16.1). Their product numbers aren't known;
    // no read tells them on these generations, so the sister board's US one stands
    // for the layout.
    m(
        0x161E,
        "Apex Pro Mini",
        switching(Gen::K2, Form::Sixty, true, APEX_9_MINI),
        1,
        FFC0,
    ),
    // K3 by its id: its firmware's number is below 1.19.7 all the same.
    m(
        0x1648,
        "Apex Pro Mini Gen 3",
        Line::PerKey(Board {
            generation: Gen::K3,
            k3_from_1_19_7: false,
            form: Form::Sixty,
            short_frame: true,
            region: false,
            numbers: APEX_9_MINI,
        }),
        1,
        FFC0,
    ),
    m(
        0x1624,
        "Apex Pro Mini Wireless (receiver)",
        board(Gen::K4, Form::Sixty, APEX_9_MINI),
        3,
        FFC0,
    ),
    m(
        0x1626,
        "Apex Pro Mini Wireless",
        board(Gen::K4, Form::Sixty, APEX_9_MINI),
        3,
        FFC0,
    ),
    // From firmware 1.19.7 on 3B is one of its settings, no longer the release
    // (section 16.2), so its firmware decides like the boards' above.
    m(
        0x1628,
        "Apex Pro TKL (2023)",
        switching(Gen::K2, Form::Tenkeyless, false, APEX_PRO_TKL_2023),
        1,
        Collection::Any,
    ),
    m(
        0x1630,
        "Apex Pro TKL (2023) Wireless (receiver)",
        board(Gen::K4, Form::Tenkeyless, APEX_PRO_TKL_2023_WIRELESS),
        3,
        FFC0,
    ),
    m(
        0x1632,
        "Apex Pro TKL (2023) Wireless",
        board(Gen::K4, Form::Tenkeyless, APEX_PRO_TKL_2023_WIRELESS),
        3,
        FFC0,
    ),
    m(
        0x1642,
        "Apex Pro TKL Gen 3",
        Line::PerKey(Board {
            generation: Gen::K3,
            k3_from_1_19_7: false,
            form: Form::Tenkeyless,
            short_frame: false,
            region: true,
            numbers: APEX_PRO_TKL_GEN3,
        }),
        1,
        Collection::Any,
    ),
    // The region read is described for 1642 alone, so these aren't asked.
    m(
        0x1660,
        "Apex Pro TKL Gen 3 Special Edition",
        board(Gen::K3, Form::Tenkeyless, APEX_PRO_TKL_GEN3),
        1,
        FFC0,
    ),
    m(
        0x1662,
        "Apex Pro TKL Gen 3 Special Edition",
        board(Gen::K3, Form::Tenkeyless, APEX_PRO_TKL_GEN3),
        1,
        FFC0,
    ),
    m(
        0x1644,
        "Apex Pro TKL Gen 3 Wireless (receiver)",
        board(Gen::K4, Form::Tenkeyless, APEX_PRO_TKL_GEN3_WIRELESS),
        3,
        FFC0,
    ),
    m(
        0x1646,
        "Apex Pro TKL Gen 3 Wireless",
        board(Gen::K4, Form::Tenkeyless, APEX_PRO_TKL_GEN3_WIRELESS),
        3,
        FFC0,
    ),
    m(0x161A, "Apex 3", Line::K5, 3, Collection::Any),
    m(0x1622, "Apex 3 TKL", Line::K6, 1, FFC0),
    m(0x1202, "Apex (2013)", Line::K8, 0, Collection::Any),
    m(0x1206, "Apex 350", Line::K8, 0, Collection::Any),
    // Headsets, dongles and base stations: the battery, and the settings of
    // `steelseries-headsets.md`, whose section 2 gives each id its family.
    h(0x12B3, "Arctis 1 Wireless", Line::H1, 3, FF43, Audio::S1),
    h(0x12B6, "Arctis 1 Wireless for Xbox", Line::H1, 3, FF43, Audio::S1),
    h(
        0x12D0,
        "Arctis 1 Wireless Cyberpunk 2077 Edition",
        Line::H1,
        3,
        FF43,
        Audio::S1,
    ),
    h(
        0x12D2,
        "Arctis 1 Wireless Cyberpunk 2077 Edition",
        Line::H1,
        3,
        FF43,
        Audio::S1,
    ),
    h(0x12D7, "Arctis 7X", Line::H1, 3, FF43, Audio::S1),
    h(0x12D5, "Arctis 7P", Line::H1, 3, FF43, Audio::S1),
    // Interface 5, as question 10 of the headset description says.
    h(0x1260, "Arctis 7 (2017)", Line::H2, 5, FF43, Audio::S2),
    h(0x12AD, "Arctis 7 (2019)", Line::H2, 5, FF43, Audio::S2),
    h(0x12C2, "Arctis 9", Line::H3, 0, Collection::Any, Audio::S4),
    h(
        0x1290,
        "Arctis Pro Wireless",
        Line::H4,
        0,
        Collection::Any,
        Audio::S5,
    ),
    h(0x2202, "Arctis Nova 7", H5_QUARTERS, 3, FFC0, NOVA_7),
    h(0x2206, "Arctis Nova 7", H5_QUARTERS, 3, FFC0, NOVA_7),
    h(0x223A, "Arctis Nova 7", H5_QUARTERS, 3, FFC0, NOVA_7),
    // The sources disagree on its battery scale; its settings are the first
    // generation's (it becomes 22AD with the upgrade), which reads nothing back.
    h(0x2258, "Arctis Nova 7", H5_PERCENT, 3, FFC0, NOVA_7),
    h(0x227A, "Arctis Nova 7", H5_QUARTERS, 3, FFC0, NOVA_7),
    h(0x227E, "Arctis Nova 7", H5_PERCENT, 3, FFC0, NOVA_7_GEN_2),
    h(0x229E, "Arctis Nova 7", H5_PERCENT, 3, FFC0, NOVA_7_GEN_2),
    h(0x22A1, "Arctis Nova 7", H5_PERCENT, 3, FFC0, NOVA_7_GEN_2),
    // Battery only: which side of the 7X's upgrade this id is, is disputed.
    m(0x22A4, "Arctis Nova 7", H5_QUARTERS, 3, FFC0),
    h(0x22A5, "Arctis Nova 7", H5_PERCENT, 3, FFC0, NOVA_7_GEN_2),
    h(0x22A9, "Arctis Nova 7", H5_PERCENT, 3, FFC0, NOVA_7_GEN_2),
    h(0x22AB, "Arctis Nova 7", H5_PERCENT, 3, FFC0, NOVA_7_GEN_2),
    h(0x22AD, "Arctis Nova 7", H5_PERCENT, 3, FFC0, NOVA_7_GEN_2),
    h(0x220A, "Arctis Nova 7P", H5_QUARTERS, 3, FFC0, NOVA_7P),
    h(0x2298, "Arctis Nova 7P", H5_PERCENT, 3, FFC0, NOVA_7P_GEN_2),
    h(0x22A7, "Arctis Nova 7P", H5_PERCENT, 3, FFC0, NOVA_7P_GEN_2),
    h(0x12F2, "Arctis Nova 4", H5_QUARTERS, 3, FFC0, Audio::S10),
    h(0x12F6, "Arctis Nova 4X", H5_QUARTERS, 3, FFC0, Audio::S10),
    // Section 2 lists the 7+, 7P+, 7X+ and Destiny 2 edition in this order, and
    // their ids in this order: Candela takes the two lists as pairs (question
    // 19 there).
    h(
        0x220E,
        "Arctis 7+",
        Line::H7,
        3,
        FFC0,
        Audio::S3 {
            sidetone: true,
            chatmix: true,
        },
    ),
    h(
        0x2212,
        "Arctis 7+",
        Line::H7,
        3,
        FFC0,
        Audio::S3 {
            sidetone: false,
            chatmix: false,
        },
    ),
    h(
        0x2216,
        "Arctis 7+",
        Line::H7,
        3,
        FFC0,
        Audio::S3 {
            sidetone: true,
            chatmix: false,
        },
    ),
    h(
        0x2236,
        "Arctis 7+",
        Line::H7,
        3,
        FFC0,
        Audio::S3 {
            sidetone: true,
            chatmix: true,
        },
    ),
    h(0x2269, "Arctis Nova 3P Wireless", Line::H6, 3, FFC0, Audio::S9),
    h(0x226D, "Arctis Nova 3X Wireless", Line::H6, 3, FFC0, Audio::S9),
    h(0x2232, "Arctis Nova 5", Line::H6, 3, FFC0, Audio::S11),
    h(0x2253, "Arctis Nova 5X", Line::H6, 3, FFC0, Audio::S11),
    h(0x2264, "Arctis Nova 5X", Line::H6, 3, FFC0, Audio::S11),
    h(0x2255, "Arctis Nova 5", Line::H6, 3, FFC0, Audio::S11),
    h(0x12EC, "Arctis Nova 3", Line::Wired, 4, FFC0, Audio::S8),
    // Requests on FFC0:0001; the base pushes on FF00:0001 of the same interface
    // (section 2 of the headset description), so on Windows the collection is
    // named rather than chosen.
    h(
        0x12E0,
        "Arctis Nova Pro Wireless base station",
        Line::H8,
        4,
        FFC0,
        Audio::S14,
    ),
    h(
        0x12E5,
        "Arctis Nova Pro Wireless base station",
        Line::H8,
        4,
        FFC0,
        Audio::S14,
    ),
    h(
        0x225D,
        "Arctis Nova Pro Wireless base station",
        Line::H8,
        4,
        FFC0,
        Audio::S14,
    ),
    h(
        0x12CB,
        "Arctis Nova Pro GameDAC",
        Line::Wired,
        4,
        FFC0,
        Audio::S15,
    ),
    h(
        0x12FA,
        "Arctis Nova Pro GameDAC",
        Line::Wired,
        4,
        FFC0,
        Audio::S15,
    ),
    h(
        0x12CD,
        "Arctis Nova Pro GameDAC",
        Line::Wired,
        4,
        FFC0,
        Audio::S15,
    ),
    h(
        0x2290,
        "Arctis Nova Pro Omni GameHub",
        Line::H9,
        3,
        GAMEHUB,
        Audio::S16 { elite: false },
    ),
    h(
        0x2244,
        "Arctis Nova Elite GameHub",
        Line::H9,
        3,
        GAMEHUB,
        Audio::S16 { elite: true },
    ),
    h(
        0x2270,
        "Arctis Nova Elite GameHub",
        Line::H9,
        3,
        GAMEHUB,
        Audio::S16 { elite: true },
    ),
    h(
        0x2272,
        "Arctis Nova Elite GameHub",
        Line::H9,
        3,
        GAMEHUB,
        Audio::S16 { elite: true },
    ),
    h(
        0x2246,
        "Arctis Nova Elite GameHub",
        Line::H9,
        3,
        GAMEHUB,
        Audio::S16 { elite: true },
    ),
    h(0x230A, "Arctis GameBuds dongle", Line::H10, 3, FFC0, Audio::S17),
    h(0x2317, "Arctis GameBuds dongle", Line::H10, 3, FFC0, Audio::S17),
];

/// The product with this id, if this driver opens it.
pub(super) fn find(pid: u16) -> Option<&'static Model> {
    MODELS.iter().find(|m| m.pid == pid)
}

/// A headset family's firmware-update mode (`steelseries-headsets.md` section 2).
const BOOTLOADER: &str = "a SteelSeries headset, dongle or base station updating its firmware: \
    leave it alone and don't unplug it until the update ends";

/// Products that carry SteelSeries' vendor id but speak other protocols, or none
/// Candela may use: never opened, whatever matched them (section 2, last table;
/// section 11; and the "never open" tables of section 2 of
/// `steelseries-headsets.md`).
/// MSI's laptop keyboard controller has a driver of its own, `msi_laptop_keyboard`.
pub(crate) const NEVER_OPEN: &[(u16, &str)] = &[
    (0x1410, "the SRW-S1 steering wheel, which speaks another protocol"),
    (
        0x1122,
        "an MSI laptop's keyboard lighting controller, which speaks another protocol",
    ),
    (
        0x1161,
        "an MSI laptop's light bar controller, which speaks another protocol",
    ),
    // Bootloaders, family by family.
    (0x12B4, BOOTLOADER),
    (0x12B7, BOOTLOADER),
    (0x12D1, BOOTLOADER),
    (0x12D3, BOOTLOADER),
    (0x1261, BOOTLOADER),
    (0x12AE, BOOTLOADER),
    (0x12C3, BOOTLOADER),
    (0x1291, BOOTLOADER),
    (0x1281, BOOTLOADER),
    (0x220F, BOOTLOADER),
    (0x2213, BOOTLOADER),
    (0x2217, BOOTLOADER),
    (0x2237, BOOTLOADER),
    (0x12ED, BOOTLOADER),
    (0x226A, BOOTLOADER),
    (0x226E, BOOTLOADER),
    (0x12F3, BOOTLOADER),
    (0x12F7, BOOTLOADER),
    (0x2233, BOOTLOADER),
    (0x2254, BOOTLOADER),
    (0x2265, BOOTLOADER),
    (0x2203, BOOTLOADER),
    (0x2207, BOOTLOADER),
    (0x223B, BOOTLOADER),
    (0x227B, BOOTLOADER),
    (0x2259, BOOTLOADER),
    (0x220B, BOOTLOADER),
    (0x227F, BOOTLOADER),
    (0x229F, BOOTLOADER),
    (0x2299, BOOTLOADER),
    (0x12E1, BOOTLOADER),
    (0x12E7, BOOTLOADER),
    (0x225F, BOOTLOADER),
    (0x12CC, BOOTLOADER),
    (0x12FB, BOOTLOADER),
    (0x12CF, BOOTLOADER),
    (0x2245, BOOTLOADER),
    (0x2271, BOOTLOADER),
    (0x2291, BOOTLOADER),
    (0x230B, BOOTLOADER),
    (0x2318, BOOTLOADER),
    (0x230D, BOOTLOADER),
    (0x231B, BOOTLOADER),
    // The other ids of that section.
    (
        0x1294,
        "the Arctis Pro Wireless's audio device, not its control device",
    ),
    (0x1282, "the GameDAC's chat audio device, not its control device"),
    (
        0x12C0,
        "the Arctis 9 headset itself, not its dongle; it carries pairing",
    ),
    (0x12C1, BOOTLOADER),
    (
        0x2247,
        "the Arctis Nova Elite in its Xbox mode, which speaks another protocol",
    ),
    (
        0x2292,
        "the Arctis Nova Pro Omni in its USB-2 mode, where its control protocol stays silent",
    ),
    (
        0x2293,
        "the Arctis Nova Pro Omni in its Xbox mode, which speaks another protocol",
    ),
    (
        0x220C,
        "an Arctis 7+ revision whose protocol isn't confirmed",
    ),
];

/// Products section 2 describes that this driver leaves out, and why (the tests
/// check that nothing opens them; no device rule may take them either,
/// [`crate::rules::NEVER_OPEN`]).
pub(crate) const LEFT_OUT: &[(u16, &str)] = &[
    (
        0x1252,
        "Arctis Pro (2019): taken for the wired Arctis Pro, which has no battery to ask",
    ),
    (
        0x1280,
        "Arctis Pro with GameDAC: taken for the GameDAC, which works differently from the headsets",
    ),
    (
        0x183C,
        "Rival 5: whether it saves every colour is disputed (section 11)",
    ),
    (0x183E, "Rival 5 Destiny 2 Edition: as above"),
    (
        0x150A,
        "QcK Prism Cloth: nobody knows whether the mat saves every colour",
    ),
    (0x150D, "QcK Prism Cloth XL: as above"),
    (0x151E, "QcK Prism Cloth XL Destiny Edition: as above"),
    (
        0x1520,
        "QcK Prism Cloth XL Destiny 2 Lightfall Edition: as above",
    ),
    (
        0x1514,
        "QcK Prism Cloth XL CS:GO Neon Rider Edition: as above",
    ),
    (
        0x151C,
        "QcK Prism Cloth XL CS:GO Neo Noir Edition: as above",
    ),
    (
        0x1512,
        "QcK Prism Cloth Dota 2 Edition: as above, or whether it works like the others",
    ),
    (0x1516, "QcK Prism Cloth 3XL: as above"),
    (0x1518, "QcK Prism Cloth 4XL: as above"),
    (0x151A, "QcK Prism Cloth 5XL: as above"),
    (0x0616, "Apex M750: the messages that turn its lighting on aren't understood"),
    (
        0x0617,
        "Apex M750 TKL: as above, and which LED is under which key is a guess",
    ),
    (0x0619, "Apex M750 TKL PUBG Edition: as above"),
    (0x170E, "Rival 500: the known descriptions of its lighting disagree"),
    (0x1700, "Rival 700: the known descriptions of its lighting disagree"),
    (0x1730, "Rival 710: the known descriptions of its lighting disagree"),
    (0x12C4, "Arctis 9, later revision: nobody has confirmed how it works"),
    (
        0x1250,
        "Arctis 5: how its lighting is set isn't understood, and its settings go \
         straight into its sound chip",
    ),
    (0x12AA, "Arctis 5: as above"),
    (0x1251, "Arctis 5: its settings go straight into its sound chip"),
    (0x12A8, "Arctis 5 or wired Arctis Pro: as above"),
    (
        0x1229,
        "Siberia 350: how its lighting is set isn't understood",
    ),
    (0x2249, "Arctis Nova Elite: only one description of it, which nobody has confirmed"),
    (0x230C, "GameBuds charging case: nothing in it to control is known"),
    (0x231A, "GameBuds X charging case: nothing in it to control is known"),
];
