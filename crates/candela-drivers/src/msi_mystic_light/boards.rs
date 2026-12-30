//! The board table: which MSI boards Candela drives, how, and with which headers
//! (section 2 of `docs/protocols/msi-mystic-light.md`).
//!
//! This table is the only source of what Candela does with a board. A board that
//! isn't in [`BOARDS`], or is in it as [`Drive::NotDriven`], gets nothing at all,
//! not even a read: its settings report's layout isn't known, and a report of the
//! wrong layout has bricked these controllers.

use Header::*;

/// What Candela does with a board.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Drive {
    /// Every LED live: one settings report switches the controller into its
    /// per-LED mode, then frames (feature report 0x53) carry the colours.
    PerLed,
    /// One colour per zone, each change a whole settings report (0x52).
    Zones,
    /// Listed for the user; nothing is sent.
    NotDriven,
}

/// A header (or the board's own LEDs) as the user sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Header {
    /// 12 V header, one colour.
    Jrgb1,
    Jrgb2,
    /// Light strips on the board.
    Jpipe1,
    Jpipe2,
    /// LEDs on the board itself.
    Onboard,
    /// 5 V addressable headers: JRAINBOW1 and JRAINBOW2.
    A1,
    A2,
    /// The third addressable header is JRAINBOW3 on some boards and JCORSAIR on
    /// others: the same slot in every report.
    A3,
    Jc,
}

/// The four groups of fixed frame slots in per-LED mode, in frame order. They fix
/// where each group starts in a frame even when the board's header list doesn't
/// show the group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Slots {
    pub onboard: usize,
    pub jpipe1: usize,
    pub jpipe2: usize,
    pub jrgb: usize,
}

impl Slots {
    /// Every fixed slot: the synchronised ARGB slots start here.
    pub(crate) const fn base(&self) -> usize {
        self.onboard + self.jpipe1 + self.jpipe2 + self.jrgb
    }
}

/// How a board shows up on USB.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ids {
    /// `1462:<model number>`.
    Pid,
    /// `0DB0:0076`, the model number in the first four characters of the serial.
    /// Never by a `1462` id, even where Linux permission rules name one: no public
    /// driver opens a device under those (section 2.1's notes, open question 21).
    Serial,
}

/// One board of section 2.1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Board {
    /// MSI's model number: `MS-7C75` on the board, `1462:7C75` on USB.
    pub model: u16,
    /// The retail name (several boards can share one model number).
    pub name: &'static str,
    pub drive: Drive,
    pub slots: Slots,
    /// The headers shown to the user, as the description lists them.
    pub headers: &'static [Header],
    pub ids: Ids,
    /// The lowest firmware version byte the board is driven with (section 7.1).
    pub min_firmware: Option<u8>,
    /// Why a board Candela doesn't drive isn't driven, where there is more to say.
    pub why: Option<&'static str>,
}

impl Board {
    pub(crate) fn has(&self, header: Header) -> bool {
        self.headers.contains(&header)
    }

    /// The third addressable header, if the board has one.
    pub(crate) fn third(&self) -> Option<Header> {
        [A3, Jc].into_iter().find(|h| self.has(*h))
    }

    /// Whether the board's settings report uses the "mixed records" of section 4.2:
    /// JRGB2 through record 134 and the sixth onboard LED through record 64. The
    /// description gives the rule by model number; among the zone boards only 7E28
    /// has one this high.
    pub(crate) fn mixed_records(&self) -> bool {
        self.model >= 0x7D03
    }

    pub(crate) const fn by_pid(&self) -> bool {
        matches!(self.ids, Ids::Pid)
    }
}

const fn board(
    model: u16,
    name: &'static str,
    drive: Drive,
    [onboard, jpipe1, jpipe2, jrgb]: [usize; 4],
    headers: &'static [Header],
) -> Board {
    Board {
        model,
        name,
        drive,
        slots: Slots {
            onboard,
            jpipe1,
            jpipe2,
            jrgb,
        },
        headers,
        ids: Ids::Pid,
        min_firmware: None,
        why: None,
    }
}

impl Board {
    const fn ids(self, ids: Ids) -> Self {
        Board { ids, ..self }
    }

    const fn min_firmware(self, version: u8) -> Self {
        Board {
            min_firmware: Some(version),
            ..self
        }
    }

    const fn why(self, why: &'static str) -> Self {
        Board {
            why: Some(why),
            ..self
        }
    }
}

use Drive::{NotDriven, PerLed, Zones};

/// Section 2.1: the boards with 185-byte settings reports, in the description's
/// order. Counts are frame slots (onboard · JPIPE1 · JPIPE2 · JRGB).
#[rustfmt::skip]
pub(crate) const BOARDS: &[Board] = &[
    board(0x7B93, "MPG X570 GAMING PRO CARBON WIFI", Zones, [6, 1, 0, 1], &[Jrgb1, Jpipe1, Onboard, A1, A2, Jc]),
    // MSI's manual (M7C02v3.1) lists two 12 V headers and no addressable one.
    board(0x7C02, "B450 TOMAHAWK MAX / MAX II", PerLed, [6, 0, 0, 2], &[Jrgb1, Jrgb2, Onboard]),
    board(0x7C34, "MEG X570 GODLIKE", Zones, [0, 1, 1, 1], &[Jrgb1, Jpipe1, Jpipe2, A1, A2, Jc]),
    board(0x7C35, "MEG X570 ACE", Zones, [0, 1, 0, 1], &[Jrgb1, Jpipe1, A1, A2, Jc]),
    board(0x7C36, "PRESTIGE X570 CREATION", Zones, [6, 1, 0, 1], &[Jrgb1, Jpipe1, Onboard, A1, A2, Jc]),
    board(0x7C37, "MPG X570 GAMING PLUS", Zones, [6, 0, 0, 2], &[Jrgb1, Jrgb2, Onboard, A1, A2]),
    board(0x7C56, "MPG B550 GAMING PLUS", PerLed, [6, 0, 0, 1], &[Jrgb1, Onboard, A1, A2]).min_firmware(0x06),
    board(0x7C59, "CREATOR TRX40", NotDriven, [0, 8, 0, 1], &[Jrgb1, Jpipe1, A1, A2, Jc]),
    board(0x7C60, "TRX40-A PRO", PerLed, [6, 0, 0, 1], &[Jrgb1, A1, A2, Jc]),
    board(0x7C67, "MAG B365M MORTAR", PerLed, [6, 0, 0, 1], &[Jrgb1, A1]),
    board(0x7C71, "MEG Z490 ACE", PerLed, [6, 6, 0, 1], &[Jrgb1, Jpipe1, Onboard, A1, A2, Jc]),
    board(0x7C73, "MPG Z490 GAMING CARBON WIFI", PerLed, [6, 4, 0, 1], &[Jrgb1, Jpipe1, Onboard, A1, A2, Jc]),
    board(0x7C75, "MPG Z490 GAMING PLUS", PerLed, [6, 0, 0, 1], &[Jrgb1, Onboard, A1, A2]),
    board(0x7C76, "MPG Z490M GAMING EDGE", NotDriven, [6, 0, 0, 2], &[Jrgb1, Jrgb2, Onboard, A1, A2]),
    board(0x7C77, "MEG Z490I UNIFY", PerLed, [0, 0, 0, 0], &[A1, A2]),
    board(0x7C79, "MPG Z490 GAMING EDGE WIFI", PerLed, [6, 0, 0, 2], &[Jrgb1, Jrgb2, Onboard, A1, A2]),
    board(0x7C80, "MAG Z490 TOMAHAWK", PerLed, [6, 0, 0, 2], &[Jrgb1, Jrgb2, Onboard, A1, A2]),
    board(0x7C81, "MAG B460 TOMAHAWK", PerLed, [6, 0, 0, 2], &[Jrgb1, Jrgb2, Onboard, A1, A2]),
    board(0x7C82, "MAG B460M MORTAR WIFI", PerLed, [6, 0, 0, 1], &[Jrgb1, A1]),
    board(0x7C83, "B460M PRO-VDH WIFI", NotDriven, [6, 0, 0, 1], &[Jrgb1, A1]),
    board(0x7C84, "MAG X570 TOMAHAWK WIFI", Zones, [6, 0, 0, 2], &[Jrgb1, Jrgb2, Onboard, A1, A2]),
    board(0x7C86, "MPG B460I GAMING EDGE", NotDriven, [6, 0, 0, 1], &[Jrgb1, A1]),
    board(0x7C87, "B450M BAZOOKA MAX WIFI", PerLed, [6, 0, 0, 2], &[Jrgb1, Jrgb2, A1, A2]),
    board(0x7C90, "MPG B550 GAMING CARBON WIFI", PerLed, [6, 4, 0, 1], &[Jrgb1, Jpipe1, Onboard, A1, A2, Jc]),
    board(0x7C91, "MAG B550 TOMAHAWK", PerLed, [6, 0, 0, 2], &[Jrgb1, Jrgb2, Onboard, A1, A2]),
    board(0x7C92, "MPG B550I GAMING EDGE WIFI", PerLed, [6, 0, 0, 0], &[A1]),
    board(0x7C94, "MAG B550M MORTAR", PerLed, [6, 0, 0, 1], &[Jrgb1, A1, A2]),
    board(0x7C95, "B550M PRO-VDH WIFI", PerLed, [6, 0, 0, 2], &[Jrgb1, Jrgb2, Onboard, A1, A2]),
    board(0x7C98, "Z490 PLUS", PerLed, [6, 0, 0, 1], &[Jrgb1, A1]),
    board(0x7D03, "MPG Z590 GODLIKE", PerLed, [0, 15, 18, 1], &[Jrgb1, Jpipe1, Jpipe2, A1, A2, Jc]),
    board(0x7D06, "MPG Z590 GAMING FORCE", PerLed, [4, 4, 0, 1], &[Jrgb1, Jpipe1, Onboard, A1, A2, Jc]),
    board(0x7D07, "MPG Z590 GAMING EDGE WIFI", PerLed, [4, 5, 0, 2], &[Jrgb1, Jrgb2, Jpipe1, Onboard, A1, A2]),
    board(0x7D08, "MAG Z590 TOMAHAWK", PerLed, [6, 0, 0, 2], &[Jrgb1, Jrgb2, Onboard, A1, A2]),
    board(0x7D09, "Z590-A PRO WIFI", PerLed, [6, 0, 0, 2], &[Jrgb1, A1, A2]),
    board(0x7D13, "MEG B550 UNIFY", PerLed, [6, 0, 0, 1], &[Jrgb1, A1, A2, Jc]),
    board(0x7D14, "A520M PRO", PerLed, [6, 0, 0, 1], &[Jrgb1, A1]),
    board(0x7D15, "MAG B560 TOMAHAWK WIFI", PerLed, [6, 0, 0, 2], &[Jrgb1, Jrgb2, Onboard, A1, A2]),
    board(0x7D17, "MAG B560M MORTAR", PerLed, [6, 0, 0, 2], &[Jrgb1, A1, A2]),
    board(0x7D18, "MAG B560M PRO-VDH", PerLed, [6, 0, 0, 2], &[Jrgb1, A1]),
    board(0x7D19, "MPG B560I GAMING EDGE WIFI", PerLed, [6, 0, 0, 2], &[Jrgb1, A1]),
    board(0x7D20, "MAG B560M PRO", PerLed, [6, 0, 0, 2], &[Jrgb1, A1]),
    board(0x7D25, "PRO Z690-A WIFI DDR4", PerLed, [6, 0, 0, 2], &[Jrgb1, A1, A2]),
    board(0x7D27, "MEG Z690 ACE", PerLed, [6, 0, 0, 2], &[Jrgb1, A1, A2, Jc]),
    board(0x7D28, "MEG Z690 UNIFY-X", PerLed, [6, 0, 0, 1], &[Jrgb1, A1, A2, Jc]),
    board(0x7D29, "MEG Z690I UNIFY", PerLed, [6, 0, 0, 0], &[A1]),
    board(0x7D30, "MPG Z690 CARBON WIFI", PerLed, [6, 6, 0, 2], &[Jrgb1, Jpipe1, Onboard, A1, A2, Jc]),
    // The description gives OpenRGB's name; probably MPG Z690 EDGE WIFI DDR4.
    board(0x7D31, "MPG EDGE WIFI DDR4", PerLed, [4, 8, 0, 2], &[Jrgb1, Jpipe1, Onboard, A1, A2, A3]),
    board(0x7D32, "MAG Z690 TOMAHAWK WIFI DDR4", PerLed, [1, 0, 0, 1], &[Jrgb1, A1, A2, A3]),
    board(0x7D33, "PRO Z790-VC WIFI", PerLed, [6, 0, 0, 2], &[Jrgb1, A1]),
    board(0x7D36, "PRO Z690-P DDR4", PerLed, [6, 0, 0, 2], &[Jrgb1, A1]),
    board(0x7D37, "PRO B760M-VC WIFI", PerLed, [6, 0, 0, 2], &[Jrgb1, A1, A2]),
    board(0x7D38, "MEG Z590 UNIFY-X", PerLed, [0, 0, 0, 1], &[Jrgb1, A1, A2, Jc]),
    board(0x7D40, "MPG B760I EDGE WIFI DDR4", PerLed, [0, 0, 0, 1], &[Jrgb1, A1]),
    board(0x7D41, "MAG B660M TOMAHAWK WIFI DDR4", PerLed, [6, 0, 0, 2], &[Jrgb1, Jrgb2, A1, A2]),
    board(0x7D42, "MAG B660 MORTAR WIFI DDR4", PerLed, [6, 0, 0, 2], &[Jrgb1, A1, A2]),
    board(0x7D43, "PRO B660M-A WIFI DDR4", PerLed, [0, 0, 0, 2], &[Jrgb1, A1, A2]),
    // No JRGB slot, so no JRGB1 although OpenRGB lists one (open question 7).
    board(0x7D46, "PRO H610M-G DDR4", PerLed, [0, 1, 1, 0], &[A1, A2]),
    board(0x7D50, "MEG X570S ACE MAX", PerLed, [6, 12, 0, 1], &[Jrgb1, Jpipe1, Onboard, A1, A2, Jc]),
    board(0x7D51, "MEG X570S UNIFY-X MAX", PerLed, [6, 0, 0, 2], &[Jrgb1, A1, A2, Jc]),
    board(0x7D52, "MPG X570S CARBON EK X", PerLed, [6, 14, 0, 1], &[Jrgb1, Jpipe1, Onboard, A1, A2, Jc]),
    board(0x7D53, "MPG X570S EDGE MAX WIFI", PerLed, [6, 0, 0, 2], &[Jrgb1, Jrgb2, Onboard, A1, A2]),
    board(0x7D54, "MAG X570S TOMAHAWK MAX WIFI", PerLed, [6, 0, 0, 2], &[Jrgb1, Jrgb2, Onboard, A1, A2]),
    board(0x7D59, "PRO B660-A DDR4", PerLed, [0, 0, 0, 2], &[Jrgb1, A1, A2]),
    board(0x7D67, "PRO X670-P WIFI", PerLed, [0, 0, 0, 1], &[Jrgb1, A1, A2]),
    board(0x7D69, "MEG X670E ACE", PerLed, [9, 2, 4, 1], &[Jrgb1, Jpipe1, Jpipe2, Onboard, A1, A2, A3]),
    board(0x7D70, "MPG X670E CARBON WIFI", PerLed, [0, 6, 0, 1], &[Jrgb1, Jpipe1, A1, A2, Jc]),
    board(0x7D73, "MPG B650I EDGE WIFI", PerLed, [1, 0, 0, 0], &[A1]),
    board(0x7D74, "MPG B650 CARBON WIFI", PerLed, [0, 6, 0, 1], &[Jrgb1, Jpipe1, A1, A2, A3]),
    board(0x7D75, "MAG B650 TOMAHAWK WIFI", PerLed, [0, 0, 0, 2], &[Jrgb1, Jrgb2, A1, A2]),
    board(0x7D76, "MAG B650M MORTAR WIFI", PerLed, [0, 0, 0, 2], &[Jrgb1, Jrgb2, A1, A2]),
    board(0x7D77, "PRO B650M-A WIFI", PerLed, [0, 0, 0, 2], &[Jrgb1, Jrgb2, A1, A2]),
    board(0x7D78, "PRO B650-P WIFI", PerLed, [0, 0, 0, 2], &[Jrgb1, Jrgb2, A1, A2]),
    board(0x7D86, "MEG Z790 ACE", PerLed, [0, 18, 4, 1], &[Jrgb1, Jpipe1, Jpipe2, A1, A2, A3]),
    // OpenRGB lists it but sends it nothing: its list has no LEDs and no ARGB
    // header (7.3, open question 20).
    board(0x7D88, "MPG Z790-S WIFI", NotDriven, [0, 0, 0, 1], &[Jrgb1])
        .why("no open driver puts this board's lighting into the mode Candela uses"),
    board(0x7D89, "MPG Z790 CARBON WIFI", PerLed, [0, 6, 0, 1], &[Jrgb1, Jpipe1, A1, A2, A3]),
    // Also sold as PRO B760M-G DDR4.
    board(0x7D90, "B760M BOMBER DDR4", PerLed, [0, 0, 0, 1], &[Jrgb1, A1, A2]),
    board(0x7D91, "MAG Z790 TOMAHAWK WIFI", PerLed, [1, 0, 0, 1], &[Jrgb1, A1, A2, A3]),
    board(0x7D93, "Z790 GAMING PRO WIFI", PerLed, [6, 0, 0, 1], &[Jrgb1, Onboard, A1, A2]),
    board(0x7D96, "MAG B760 TOMAHAWK WIFI DDR5", PerLed, [0, 0, 0, 2], &[Jrgb1, Jrgb2, A1, A2]),
    board(0x7D97, "MAG B660 MORTAR MAX WIFI DDR4", PerLed, [6, 0, 0, 2], &[Jrgb1, A1, A2]),
    board(0x7D98, "PRO B760-P WIFI DDR4", PerLed, [0, 0, 0, 1], &[Jrgb1, A1, A2]),
    board(0x7D99, "PRO B760M-A WIFI DDR4", PerLed, [6, 0, 0, 1], &[Jrgb1, A1, A2]),
    board(0x7E01, "MAG B760M MORTAR MAX", PerLed, [0, 0, 0, 1], &[Jrgb1, A1, A2]),
    board(0x7E03, "MPG Z790I EDGE WIFI", PerLed, [6, 0, 0, 0], &[A1]),
    board(0x7E06, "PRO Z790-P WIFI DDR4", PerLed, [0, 0, 0, 2], &[Jrgb1, A1, A2]),
    board(0x7E07, "PRO Z790-A WIFI DDR4", PerLed, [0, 0, 0, 2], &[Jrgb1, A1, A2, A3]),
    board(0x7E09, "B650M PROJECT ZERO", PerLed, [0, 0, 0, 0], &[A1, A2, A3]),
    board(0x7E10, "MPG B650 EDGE WIFI", PerLed, [0, 6, 0, 2], &[Jrgb1, Jrgb2, Jpipe1, A1, A2]),
    board(0x7E12, "MAG X670E TOMAHAWK WIFI", PerLed, [0, 0, 0, 2], &[Jrgb1, Jrgb2, A1, A2]).ids(Ids::Serial),
    board(0x7E16, "X670E GAMING PLUS WIFI", PerLed, [0, 0, 0, 2], &[Jrgb1, Jrgb2, A1, A2]).ids(Ids::Serial),
    board(0x7E24, "B650M GAMING PLUS WIFI", PerLed, [0, 0, 0, 2], &[Jrgb1, Jrgb2, A1, A2]).ids(Ids::Serial),
    board(0x7E25, "MAG Z790 TOMAHAWK MAX WIFI", PerLed, [1, 0, 0, 1], &[Jrgb1, A1, A2, A3]).ids(Ids::Serial),
    board(0x7E26, "B650 GAMING PLUS WIFI", PerLed, [0, 0, 0, 2], &[Jrgb1, Jrgb2, A1, A2]).ids(Ids::Serial),
    board(0x7E27, "PRO B650M-P", PerLed, [0, 0, 0, 2], &[Jrgb1, Jrgb2, A1, A2]).ids(Ids::Serial),
    board(0x7E28, "PRO A620M-B", Zones, [6, 0, 0, 2], &[Jrgb1, Jrgb2, Jpipe1, Jpipe2, Onboard, A1, A2, Jc]).ids(Ids::Serial),
    board(0x7E30, "B650M GAMING WIFI", PerLed, [0, 0, 0, 2], &[Jrgb1, Jrgb2, A1, A2]),
];

/// The one vendor id most boards use: the product id is the model number.
pub(crate) const MSI: u16 = 0x1462;
/// The id newer boards share; the serial number names the board.
pub(crate) const SHARED: (u16, u16) = (0x0DB0, 0x0076);

/// Boards of section 2.1 that are only known on their own `1462` id: a newer
/// revision of the MAG B550 TOMAHAWK has the shared id and the 800-series boards'
/// protocol (section 2.3 of part 2), so its model number there proves nothing.
pub(crate) const OWN_ID_ONLY: &[u16] = &[0x7C91];

/// Section 2.2: ids that answer to this protocol but have no known layout. Listed
/// for the user, sent nothing.
pub(crate) const UNKNOWN: &[u16] = &[
    0x3EA4, 0x4459, 0x7B10, 0x7B94, 0x7B96, 0x7C42, 0x7C70, 0x7C85, 0x7C88, 0x7C89, 0x7C96, 0x7C99,
    0x905D, 0x7D04, // Guessed to be a 112-byte (variant D) board.
    0x7B16,
];

/// Section 2.3: boards with 162-byte settings reports. Whether their reports are
/// stored is unknown, so they are listed and sent nothing.
pub(crate) const VARIANT_C: &[(u16, &str)] = &[
    (0x1720, "MPG Z390 GAMING EDGE AC"),
    (0x7B12, "MEG Z390 ACE"),
    (0x7B17, "MPG Z390 GAMING PRO CARBON"),
    (0x7B18, "MAG Z390 TOMAHAWK"),
    (0x7B50, "MPG Z390M GAMING EDGE AC"),
    (0x7B85, "B450 GAMING PRO CARBON"),
    (0x7B92, "MEG X399 CREATION"),
    (0xB926, "MPG B460 TRIDENT AS"),
];

/// Never opened, whatever matches them (a device rule included): the 1462 ids of
/// the boards with other reports altogether (2.2, variant X), and other MSI
/// products and protocols on the same vendor ids (2.5).
pub(crate) const NEVER_OPENED: &[(u16, u16)] = &[
    (MSI, 0x7E20),
    (MSI, 0x7E32),
    (MSI, 0x7E34),
    (MSI, 0x7E59),
    (MSI, 0x7E66),
    (MSI, 0x7E70),
    (MSI, 0x7E76),
    (MSI, 0x7E80),
    (MSI, 0x7E81),
    (MSI, 0x7E86),
    (MSI, 0x1562),
    (MSI, 0x1563),
    (MSI, 0x1564),
    (MSI, 0x1601),
    (MSI, 0x3FA4),
    (0x0DB0, 0x0B30),
    (0x0DB0, 0x0D11),
    (0x1038, 0x1122),
    (0x1038, 0x1161),
];

/// The vendor-defined collection of `0DB0:0076`: the 800-series boards' other
/// protocol (section 2.5), which only [`super::series800`] opens.
pub(crate) const OTHER_PROTOCOL_PAGE: u16 = 0xFF00;

/// The board with this model number, from anywhere in section 2.1.
pub(crate) fn find(model: u16) -> Option<&'static Board> {
    BOARDS.iter().find(|b| b.model == model)
}

/// The model number at the start of a `0DB0:0076` controller's serial number:
/// "7D9022120204" is board MS-7D90. `None` when the serial is shorter or doesn't
/// start with four hexadecimal digits.
pub(crate) fn model_from_serial(serial: &str) -> Option<u16> {
    let head = serial.trim().get(..4)?;
    if !head.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u16::from_str_radix(head, 16).ok()
}

/// The model number at the end of an MSI DMI board name: "PRO B760M-G DDR4
/// (MS-7D90)" is MS-7D90. `None` when the name doesn't end that way.
pub(crate) fn model_from_dmi(name: &str) -> Option<u16> {
    let name = name.trim();
    let inner = name.strip_suffix(')')?;
    let at = inner.rfind("(MS-")?;
    let digits = &inner[at + 4..];
    if digits.len() != 4 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u16::from_str_radix(digits, 16).ok()
}
