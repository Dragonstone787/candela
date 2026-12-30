//! The keyboards this driver opens and how each one's frame is laid out (sections
//! 2, 4 and 16.7 of `docs/protocols/roccat.md`), and the ids it never opens. The
//! wireless devices are in [`super::air`].
//!
//! The generation comes from the product id alone, before anything is sent: report
//! ids mean other things on each (0x11 is the stored lighting on generation 2 and a
//! profile reset on generation 1).

use crate::SupportedDevice;

/// ROCCAT's USB vendor id.
pub(super) const ROCCAT: u16 = 0x1E7D;
/// Turtle Beach's USB vendor id, under which some of the same keyboards come.
pub(super) const TURTLE_BEACH: u16 = 0x10F5;

/// How the colour data of a frame is grouped (section 4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Packing {
    /// Groups of this many LEDs: the reds of a group, then its greens, then its
    /// blues.
    Groups(u8),
    /// Colour planes of this many LEDs: every red, then every green, then every
    /// blue (the Turtle Beach Vulcan II TKL Pro). The same bytes as one group as
    /// large as the frame.
    Planes(u8),
}

impl Packing {
    /// How many LEDs share one run of reds, greens and blues.
    pub fn group(self) -> usize {
        match self {
            Packing::Groups(n) | Packing::Planes(n) => usize::from(n),
        }
    }
}

/// Where the frame length's two bytes go when it takes two (section 4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LengthOrder {
    /// Low byte first up to firmware 1.15, high byte first from 1.16 on.
    ByFirmware,
    /// Low byte first whatever the firmware (the Vulcan II Mini).
    LowFirst,
    /// High byte first whatever the firmware (generation 1, section 16.7).
    HighFirst,
}

/// The two protocols of section 2.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Generation {
    /// The Vulcan 100, 120, 121, 122 and TKL: two switches of their own, and one
    /// header for all seven reports of a frame (section 16.7).
    First,
    /// The Magma's: one switch, and a header on every report.
    Second,
}

/// A key arrangement of section 9.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Family {
    Ansi,
    Iso,
    Jis,
}

impl Family {
    pub fn label(self) -> &'static str {
        match self {
            Family::Ansi => "ANSI",
            Family::Iso => "ISO",
            Family::Jis => "JIS",
        }
    }
}

/// The key tables of section 9.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Board {
    /// The Pyro and the Vulcan Pro, which share their numbers.
    Pyro,
    /// The Vulcan 100, 120, 121 and 122, which share their numbers.
    Vulcan100,
    /// The Vulcan TKL and TKL Pro.
    VulcanTkl,
    /// The Vulcan TKL Pro's Japanese model (`1e7d:3167`, section 16.1).
    VulcanTklJis,
    /// The Vulcan II: the Pyro's numbers and three media keys.
    VulcanII,
    /// The Vulcan II Max: its own numbers, second LEDs under 24 keys and the palm
    /// rest.
    VulcanIIMax,
    /// The Vulcan II Mini's 69 keys on its 107-number frame.
    VulcanIIMini,
    /// The Turtle Beach Vulcan II TKL Pro (`10f5:5001`).
    VulcanIITklPro,
}

impl Board {
    /// The arrangements section 9 has a table for, the one Candela takes when the
    /// keyboard tells nothing usable first.
    pub fn families(self) -> &'static [Family] {
        match self {
            // Section 16.2 gives the ANSI and Japanese numbers.
            Board::Pyro | Board::VulcanTkl | Board::VulcanII => {
                &[Family::Iso, Family::Ansi, Family::Jis]
            }
            Board::VulcanTklJis => &[Family::Jis],
            Board::VulcanIIMax => &[Family::Ansi, Family::Iso, Family::Jis],
            // No Japanese key table is known for these (LED numbers for the Mini).
            Board::Vulcan100 | Board::VulcanIIMini => &[Family::Iso, Family::Ansi],
            // One table.
            Board::VulcanIITklPro => &[Family::Iso],
        }
    }
}

/// What the keyboard lights (section 9).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Lighting {
    /// Five zones from left to right; `compact` for the Magma Mini, which has no
    /// number pad.
    Zones { compact: bool },
    /// One LED per key, from a key table.
    Keys(Board),
}

/// One keyboard of section 2.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Model {
    pub vid: u16,
    pub pid: u16,
    pub vendor: &'static str,
    pub name: &'static str,
    pub generation: Generation,
    /// The frame length of section 4: what the first report's header carries, and
    /// what the number of reports follows from.
    pub frame_len: u16,
    pub packing: Packing,
    pub lighting: Lighting,
    pub order: LengthOrder,
    /// The byte of the information reply that hints at the key arrangement
    /// (section 4); `None` where no source places it.
    pub layout_byte: Option<usize>,
}

impl Model {
    /// 64-byte reports per frame: the frame length divided by 64, rounded up.
    pub fn reports(&self) -> usize {
        usize::from(self.frame_len).div_ceil(64)
    }

    /// The frame length takes two bytes in the first report's header.
    pub fn long(&self) -> bool {
        self.frame_len > 0xFF
    }

    /// Generation 1 (section 16.7).
    pub fn first_generation(&self) -> bool {
        self.generation == Generation::First
    }

    /// The header at the start of every report (of the frame on generation 1):
    /// marker, report number and one or two bytes for the length.
    pub fn header(&self) -> usize {
        if self.long() { 4 } else { 3 }
    }

    /// Colour bytes per report of generation 2.
    pub fn data_per_report(&self) -> usize {
        64 - self.header()
    }

    /// Whether the firmware version decides the length's byte order: only where
    /// the length takes two bytes and the model follows the firmware.
    pub fn needs_firmware(&self) -> bool {
        self.long() && self.order == LengthOrder::ByFirmware
    }

    /// The name Candela shows: maker and product.
    pub fn full_name(&self) -> String {
        format!("{} {}", self.vendor, self.name)
    }

    pub const fn supported(&self, driver: &'static str) -> SupportedDevice {
        SupportedDevice {
            driver,
            vendor: self.vendor,
            name: self.name,
            vid: self.vid,
            pid: Some(self.pid),
            // Any collection of interface 1, where every source finds the control
            // collection; `open` then looks for both collections by their report
            // descriptors (section 17.11), else at section 2's places. On Windows the
            // path detection keeps is so the first collection of interface 1, not the
            // control collection; the ids stay the control collection's (`named_after`).
            interface: Some(super::CONTROL_INTERFACE),
            usage_page: None,
            usage: None,
            collection: None,
            experimental: true,
        }
    }
}

const fn vendor(vid: u16) -> &'static str {
    if vid == TURTLE_BEACH { "Turtle Beach" } else { "ROCCAT" }
}

/// A Magma: one 64-byte report, a one-byte length, five zones in a group of five;
/// byte 5 of its information reply is the physical layout (section 4).
const fn zones(vid: u16, pid: u16, name: &'static str, compact: bool) -> Model {
    Model {
        vid,
        pid,
        vendor: vendor(vid),
        name,
        generation: Generation::Second,
        frame_len: 64,
        packing: Packing::Groups(5),
        lighting: Lighting::Zones { compact },
        order: LengthOrder::ByFirmware,
        layout_byte: Some(5),
    }
}

/// A per-key board; on the boards after the Magma the layout bytes sit one place
/// later (byte 6, section 4).
const fn keys(vid: u16, pid: u16, name: &'static str, frame_len: u16, packing: Packing, board: Board) -> Model {
    Model {
        vid,
        pid,
        vendor: vendor(vid),
        name,
        generation: Generation::Second,
        frame_len,
        packing,
        lighting: Lighting::Keys(board),
        order: LengthOrder::ByFirmware,
        layout_byte: Some(6),
    }
}

/// A first-generation board: the same frame on all of them (section 4). Nothing
/// says that they answer the information request, so no byte hints at the layout.
const fn older(pid: u16, name: &'static str, board: Board) -> Model {
    Model {
        generation: Generation::First,
        order: LengthOrder::HighFirst,
        layout_byte: None,
        ..keys(ROCCAT, pid, name, 436, Packing::Groups(12), board)
    }
}

/// The keyboards on a cable that section 2 says Candela can drive, by their exact USB
/// ids (sections 2, 4 and 16.7).
pub(super) const MODELS: &[Model] = &[
    // The owner's keyboard.
    zones(ROCCAT, 0x3124, "Magma", false),
    zones(TURTLE_BEACH, 0x5024, "Magma", false),
    zones(ROCCAT, 0x69A0, "Magma Mini", true),
    // Not `2c24` or `2cf6`, the Pyra mouse (section 2). Its information reply puts
    // the layout bytes where one project couldn't explain them, so no byte hints.
    Model { layout_byte: None, ..keys(ROCCAT, 0x314C, "Pyro", 378, Packing::Groups(1), Board::Pyro) },
    keys(ROCCAT, 0x30F7, "Vulcan Pro", 384, Packing::Groups(12), Board::Pyro),
    keys(ROCCAT, 0x311A, "Vulcan TKL Pro", 384, Packing::Groups(12), Board::VulcanTkl),
    // The maker's program gives it the name and LED table of `311a`.
    keys(
        ROCCAT,
        0x3167,
        "Vulcan TKL Pro (Japanese)",
        384,
        Packing::Groups(12),
        Board::VulcanTklJis,
    ),
    keys(
        ROCCAT,
        0x2F4E,
        "Vulcan II",
        396,
        Packing::Groups(1),
        Board::VulcanII,
    ),
    keys(
        TURTLE_BEACH,
        0x501B,
        "Vulcan II",
        396,
        Packing::Groups(1),
        Board::VulcanII,
    ),
    // Not `2e22`, the Kone XTD mouse (section 2).
    keys(ROCCAT, 0x2EE2, "Vulcan II Max", 567, Packing::Groups(1), Board::VulcanIIMax),
    keys(TURTLE_BEACH, 0x501C, "Vulcan II Max", 567, Packing::Groups(1), Board::VulcanIIMax),
    // Its frame length always goes low byte first.
    Model { order: LengthOrder::LowFirst, ..keys(ROCCAT, 0x2F09, "Vulcan II Mini", 345, Packing::Groups(1), Board::VulcanIIMini) },
    // Only this id of the two that carry the name: `5009` has another frame layout.
    keys(TURTLE_BEACH, 0x5001, "Vulcan II TKL Pro", 320, Packing::Planes(91), Board::VulcanIITklPro),
    older(0x307A, "Vulcan 100 AIMO", Board::Vulcan100),
    // One id for the three.
    older(0x3098, "Vulcan 120/121/122 AIMO", Board::Vulcan100),
    older(0x2FEE, "Vulcan TKL", Board::VulcanTkl),
];

/// The keyboard with exactly these USB ids, if section 2 lists it as one Candela
/// drives.
pub(super) fn find(vid: u16, pid: u16) -> Option<&'static Model> {
    MODELS.iter().find(|m| m.vid == vid && m.pid == pid)
}

/// Ids this driver never opens, and what they are (section 2): the Turtle Beach
/// Vulcan TKL and the second Turtle Beach Vulcan II TKL Pro id, keyboards with other
/// protocols, ROCCAT's mice that `super::mice` doesn't drive (section 17.1), mats and
/// headset; section 16.1's: the Vulcan 80 and a board nobody names; and the ids
/// devices show while their firmware is written (`roccat-air.md` has those of the
/// wireless ones). The keyboards and the mice share it.
pub(crate) const NEVER_OPEN: &[(u16, u16, &str)] = &[
    (
        TURTLE_BEACH,
        0x5023,
        "the Turtle Beach Vulcan TKL (or Vulcan II TKL), driven as a first-generation keyboard",
    ),
    (
        TURTLE_BEACH,
        0x5009,
        "the second Turtle Beach Vulcan II TKL Pro, whose frame layout isn't described",
    ),
    (
        ROCCAT,
        0x305C,
        "the Vulcan 80 AIMO, a first-generation keyboard",
    ),
    (TURTLE_BEACH, 0x501D, "a Turtle Beach board no source names"),
    (ROCCAT, 0x303E, "the Horde AIMO, which speaks another protocol"),
    (TURTLE_BEACH, 0x503A, "the Turtle Beach KP7 keypad, which speaks another protocol"),
    (ROCCAT, 0x30D4, "the Arvo, an older keyboard with another protocol"),
    (ROCCAT, 0x319C, "the Isku, an older keyboard with another protocol"),
    (ROCCAT, 0x3264, "the Isku FX, an older keyboard with another protocol"),
    (ROCCAT, 0x3138, "the Ryos MK, an older keyboard with another protocol"),
    (ROCCAT, 0x31CE, "the Ryos MK Glow, an older keyboard with another protocol"),
    (ROCCAT, 0x3232, "the Ryos MK Pro, an older keyboard with another protocol"),
    // Section 17.1: the mice on a cable that `super::mice` doesn't drive.
    (ROCCAT, 0x2C8B, KONE_XP),
    (ROCCAT, 0x2CEE, KOVA),
    (ROCCAT, 0x2CEF, KOVA),
    (ROCCAT, 0x2CF0, KOVA),
    (ROCCAT, 0x2CA6, BURST_PRO_AIR),
    (ROCCAT, 0x343A, "the Sense AIMO Mid mousepad"),
    (ROCCAT, 0x343B, "the Sense AIMO XXL mousepad"),
    (ROCCAT, 0x3A34, "the Elo 7.1 headset"),
    (ROCCAT, 0x2CED, "the Kone mouse"),
    (ROCCAT, 0x2D51, "the Kone+ mouse"),
    (ROCCAT, 0x2DBE, "the Kone Pure mouse"),
    (ROCCAT, 0x2DB4, "the Kone Pure Optical mouse"),
    (ROCCAT, 0x2D50, "the Kova+ mouse"),
    (ROCCAT, 0x2C2E, "the Lua mouse"),
    (ROCCAT, 0x2C24, "the Pyra mouse (not the Pyro keyboard)"),
    (ROCCAT, 0x2CF6, "the Pyra wireless mouse (not the Pyro keyboard)"),
    (ROCCAT, 0x2D5A, "the Savu mouse"),
    (ROCCAT, 0xA271, UPDATING),
    (ROCCAT, 0xA272, UPDATING),
    (ROCCAT, 0xA273, UPDATING),
    (ROCCAT, 0xA274, UPDATING),
    (ROCCAT, 0xA275, UPDATING),
    (ROCCAT, 0xA276, UPDATING),
    (ROCCAT, 0xA277, UPDATING),
    (ROCCAT, 0xA278, UPDATING),
    (ROCCAT, 0xA279, UPDATING),
    (ROCCAT, 0xA27A, UPDATING),
    (ROCCAT, 0xA27B, UPDATING),
    (ROCCAT, 0xA27C, UPDATING),
    (ROCCAT, 0xA27D, UPDATING),
    (ROCCAT, 0xA27E, UPDATING),
    (ROCCAT, 0xA2B4, UPDATING),
    (ROCCAT, 0xA2B5, UPDATING),
    (ROCCAT, 0xA2B6, UPDATING),
    (ROCCAT, 0xA2B7, UPDATING),
    (ROCCAT, 0xA2B8, UPDATING),
    (ROCCAT, 0xA2B9, UPDATING),
    (ROCCAT, 0x6979, UPDATING),
    (ROCCAT, 0x697B, UPDATING),
    (ROCCAT, 0x2C8C, UPDATING),
    (ROCCAT, 0x2C8F, UPDATING),
];

/// What an id of the descriptions' firmware-update lists is.
const UPDATING: &str = "a ROCCAT device whose firmware is being updated";
/// Section 17.4: E lights it after page-selector writes, O after a stored write, and
/// both stay forbidden (17.7).
const KONE_XP: &str = "the Kone XP mouse: no source lights it with the switch and frames alone, and \
    the ways the sources use are forbidden (a stored write, the page selector); it needs a test on a mouse";
/// Section 17.3 and question M4: the grey, white and black models.
const KOVA: &str = "a Kova mouse: its live colour comes from one source only, and the same \
    message carries bytes that may change the mouse's own settings";
/// Section 17.1.
const BURST_PRO_AIR: &str = "the Burst Pro Air mouse: nobody knows whether its colour report is \
    stored";

/// Why the device with these USB ids is never opened, if it is one of them.
pub(super) fn never_open(vid: u16, pid: u16) -> Option<String> {
    NEVER_OPEN
        .iter()
        .find(|&&(v, p, _)| (v, p) == (vid, pid))
        .map(|&(v, p, what)| format!("{v:04x}:{p:04x} is {what}; Candela never opens it"))
}
