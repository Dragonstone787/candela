//! The boards of section 2.1 of `docs/protocols/msi-mystic-light-2.md` and the
//! areas each one lights.
//!
//! A board is driven only when the BIOS's whole board name is in [`DRIVEN`]: the
//! names in the board table of OpenRGB or of its fork, drivers that owners run on
//! real boards (open questions 22 and 24). The other names of [`ROWS`] come only
//! from a list nobody has tried on a board; those boards, a board with a name no
//! row has and a board outside [`ROWS`] (the ids of section 2.2 included) are
//! listed and sent nothing. The model number alone doesn't settle a board's lights
//! or even its protocol (sections 2.1 and 2.3).
//!
//! One-colour lights on the board only where an open driver run on that board
//! sets them steady: the I/O cover of the MPG B850 EDGE TI WIFI (open question 23).

use Header::*;

/// An addressable header: its LEDs come from per-LED reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Header {
    A1,
    A2,
    A3,
    /// MSI's EZ Conn header.
    Jaf,
}

impl Header {
    pub(crate) const ALL: [Header; 4] = [A1, A2, A3, Jaf];

    /// Its record in the settings report (4.1), and its Gen2 port (4.6).
    pub(crate) fn record(self) -> usize {
        self as usize
    }

    /// Its area in a per-LED report, bytes 2 and 3 (4.4).
    pub(crate) fn area(self) -> [u8; 2] {
        match self {
            A1 => [0x04, 0x00],
            A2 => [0x04, 0x01],
            A3 => [0x04, 0x02],
            Jaf => [0x08, 0x00],
        }
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            A1 => "JARGB_V2_1",
            A2 => "JARGB_V2_2",
            A3 => "JARGB_V2_3",
            Jaf => "JAF",
        }
    }
}

/// An area with one colour: a 12 V header or a light on the board.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Spot {
    /// Its record in the settings report (4.1).
    pub record: usize,
    pub name: &'static str,
}

const fn spot(record: usize, name: &'static str) -> Spot {
    Spot { record, name }
}

const JRGB1: Spot = spot(9, "JRGB1");
const JRGB2: Spot = spot(10, "JRGB2");
const IO: Spot = spot(4, "I/O cover");

/// Boards with the same model number and the same areas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Row {
    /// 0x7E70 is "MS-7E70".
    pub model: u16,
    /// The names the BIOS may give, without the model number.
    pub names: &'static [&'static str],
    pub headers: &'static [Header],
    pub jrgb: &'static [Spot],
    /// Lights on the board itself.
    pub lights: &'static [Spot],
}

const fn row(
    model: u16,
    names: &'static [&'static str],
    headers: &'static [Header],
    jrgb: &'static [Spot],
    lights: &'static [Spot],
) -> Row {
    Row {
        model,
        names,
        headers,
        jrgb,
        lights,
    }
}

const FOUR: &[Header] = &[A1, A2, A3, Jaf];
/// Where the sources disagree about a third header, the shorter list (question 6).
const THREE: &[Header] = &[A1, A2, Jaf];
const TWO: &[Header] = &[A1, Jaf];
const ONE_RGB: &[Spot] = &[JRGB1];

/// Section 2.1, in its order.
#[rustfmt::skip]
pub(crate) const ROWS: &[Row] = &[
    // No steady I/O cover or M.2 light where no open driver run on the board sets
    // one (open question 23): 7E17, 7E19, 7E20, 7E49, the X870E EDGE TI, 7E85.
    row(0x7E17, &["MPG Z890 CARBON WIFI"], FOUR, ONE_RGB, &[]),
    row(0x7E19, &["MPG Z890 EDGE TI WIFI"], FOUR, ONE_RGB, &[]),
    row(0x7E20, &["MEG Z890 UNIFY-X"], FOUR, ONE_RGB, &[]),
    row(0x7E22, &["MEG Z890 ACE"], FOUR, ONE_RGB, &[]),
    row(0x7E32, &["MAG Z890 TOMAHAWK WIFI", "MAG Z890 TOMAHAWK WIFI II", "PRO Z890-A WIFI"], FOUR, ONE_RGB, &[]),
    row(0x7E34, &["Z890 GAMING PLUS WIFI", "Z890 GAMING PLUS WIFI6E", "PRO Z890-P WIFI", "PRO Z890-P"], FOUR, ONE_RGB, &[]),
    row(0x7E39, &["MAG B860 TOMAHAWK WIFI"], FOUR, &[JRGB1, JRGB2], &[]),
    row(0x7E41, &["PRO B860-P WIFI", "B860 GAMING PLUS WIFI", "PRO B860-VC WIFI"], THREE, ONE_RGB, &[]),
    row(0x7E42, &["PRO B860M-A WIFI"], THREE, ONE_RGB, &[]),
    row(0x7E47, &["X870 GAMING PLUS WIFI", "PRO X870-P WIFI"], FOUR, ONE_RGB, &[]),
    // No steady colours for the four logos: no open driver sets them so.
    row(0x7E48, &["MEG X870E GODLIKE", "MEG X870E GODLIKE X EDITION"], TWO, &[], &[]),
    row(0x7E49, &["MPG X870E CARBON WIFI", "MPG X870E CARBON MAX WIFI"], FOUR, ONE_RGB, &[]),
    row(0x7E50, &["MPG X870I EDGE TI EVO WIFI"], TWO, &[], &[]),
    row(0x7E51, &["MAG X870 TOMAHAWK WIFI"], FOUR, ONE_RGB, &[]),
    row(0x7E53, &["MAG B850 TOMAHAWK WIFI"], FOUR, ONE_RGB, &[]),
    row(0x7E54, &["Z890 GAMING WIFI", "PRO Z890-S WIFI", "PRO Z890-S WIFI WHITE", "PRO Z890-S WIFI6E"], FOUR, ONE_RGB, &[]),
    row(0x7E56, &["PRO B850-P WIFI", "B850 GAMING PLUS WIFI", "MAG B850 GAMING PLUS MAX WIFI", "PRO B850-VC WIFI",
        "PRO B850-VC EVO WIFI6E", "PRO B850-V EVO WIFI"], FOUR, ONE_RGB, &[]),
    row(0x7E57, &["PRO B840-P WIFI", "B840 GAMING PLUS WIFI", "PRO B840-VC WIFI"], THREE, ONE_RGB, &[]),
    row(0x7E58, &["PRO Z890-S WIFI PZ"], FOUR, ONE_RGB, &[]),
    row(0x7E59, &["MAG X870E TOMAHAWK WIFI", "MAG X870E TOMAHAWK MAX WIFI"], FOUR, ONE_RGB, &[]),
    row(0x7E59, &["MPG X870E EDGE TI WIFI"], FOUR, ONE_RGB, &[]),
    row(0x7E61, &["MAG B850M MORTAR WIFI"], FOUR, ONE_RGB, &[]),
    row(0x7E62, &["MAG B850 TOMAHAWK MAX WIFI", "MAG B850 TOMAHAWK MAX WIFI II"], FOUR, ONE_RGB, &[]),
    row(0x7E62, &["MPG B850 EDGE TI WIFI"], FOUR, ONE_RGB, &[IO]),
    row(0x7E66, &["B850M GAMING PLUS WIFI", "PRO B850M-A WIFI"], FOUR, ONE_RGB, &[]),
    row(0x7E70, &["X870E GAMING PLUS WIFI", "PRO X870E-P WIFI", "MAG X870E GAMING PLUS MAX WIFI"], FOUR, ONE_RGB, &[]),
    row(0x7E71, &["PRO B850M-P WIFI", "PRO B850M-VC WIFI6E", "PRO B850M-P", "PRO B850M-VC EVO WIFI6E"], FOUR, ONE_RGB, &[]),
    row(0x7E75, &["B850 GAMING PLUS WIFI PZ"], FOUR, ONE_RGB, &[]),
    row(0x7E76, &["B840M GAMING WIFI6E", "PRO B840M-B"], FOUR, ONE_RGB, &[]),
    row(0x7E77, &["B840M GAMING PLUS WIFI6E", "PRO B840M-P WIFI6E"], FOUR, ONE_RGB, &[]),
    row(0x7E78, &["PRO B850M-A WIFI PZ"], FOUR, ONE_RGB, &[]),
    row(0x7E79, &["MPG B850I EDGE TI WIFI"], TWO, &[], &[]),
    row(0x7E80, &["B850 GAMING PLUS WIFI6E", "PRO B850-S WIFI6E"], FOUR, ONE_RGB, &[]),
    row(0x7E81, &["B850M GAMING PLUS WIFI6E"], FOUR, ONE_RGB, &[]),
    row(0x7E82, &["B850M GAMING WIFI", "PRO B850M-G"], FOUR, ONE_RGB, &[]),
    row(0x7E83, &["B850MPOWER"], FOUR, ONE_RGB, &[]),
    row(0x7E84, &["MAG X870E TOMAHAWK MAX WIFI PZ"], FOUR, ONE_RGB, &[]),
    row(0x7E85, &["MEG X870E ACE MAX"], FOUR, ONE_RGB, &[]),
    row(0x7E86, &["PRO X870E-S EVO WIFI", "MAG X870E GAMING MAX WIFI"], FOUR, ONE_RGB, &[]),
    row(0x7E87, &["B850M GAMING WIFI6E"], FOUR, ONE_RGB, &[]),
    row(0x7E88, &["B850M GAMING PRO WIFI6E"], FOUR, ONE_RGB, &[]),
    row(0x7E89, &["B850 GAMING PRO WIFI6E"], FOUR, ONE_RGB, &[]),
    row(0x7E97, &["PRO B850-S EVO WIFI"], FOUR, ONE_RGB, &[]),
];

/// The whole board names Candela drives: those in OpenRGB's board table (marked
/// neither "new" nor "one source" in section 2.1) and two that only its fork adds
/// (open question 24).
#[rustfmt::skip]
pub(crate) const DRIVEN: &[&str] = &[
    "MEG Z890 UNIFY-X", "MAG Z890 TOMAHAWK WIFI",
    "Z890 GAMING PLUS WIFI", "Z890 GAMING PLUS WIFI6E", "PRO Z890-P WIFI",
    "PRO B860-P WIFI",
    "X870 GAMING PLUS WIFI", "PRO X870-P WIFI",
    "MPG X870E CARBON WIFI", "MPG X870I EDGE TI EVO WIFI", "MAG X870 TOMAHAWK WIFI", "MAG B850 TOMAHAWK WIFI",
    "PRO B850-P WIFI", "B850 GAMING PLUS WIFI",
    "PRO B840-P WIFI",
    "MAG X870E TOMAHAWK WIFI", "MAG X870E TOMAHAWK MAX WIFI", "MPG X870E EDGE TI WIFI",
    "MAG B850M MORTAR WIFI", "MAG B850 TOMAHAWK MAX WIFI", "MPG B850 EDGE TI WIFI",
    "B850M GAMING PLUS WIFI", "PRO B850M-A WIFI",
    "X870E GAMING PLUS WIFI", "PRO X870E-P WIFI",
    "PRO B850M-P WIFI", "PRO B850M-VC WIFI6E",
    "B850 GAMING PLUS WIFI PZ", "B840M GAMING WIFI6E", "PRO B850M-A WIFI PZ", "MPG B850I EDGE TI WIFI",
    "B850 GAMING PLUS WIFI6E", "PRO B850-S WIFI6E",
    "B850M GAMING PLUS WIFI6E", "B850M GAMING WIFI", "B850MPOWER", "MAG X870E TOMAHAWK MAX WIFI PZ",
    "MEG X870E ACE MAX",
    "PRO X870E-S EVO WIFI", "MAG X870E GAMING MAX WIFI",
    "B850M GAMING WIFI6E", "B850 GAMING PRO WIFI6E", "PRO B850-S EVO WIFI",
    // Only in OpenRGB's fork, whose owner runs the GODLIKE.
    "MEG X870E GODLIKE", "PRO B850-VC EVO WIFI6E",
];

/// A board Candela drives, with the areas it may write to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Board {
    pub model: u16,
    pub name: String,
    pub headers: &'static [Header],
    /// The one-colour areas: JRGB, then the board's own lights.
    pub spots: Vec<Spot>,
}

/// The board with this model number and BIOS name (the name without the model
/// number), when Candela drives it; otherwise why not, for the user.
pub(crate) fn find(model: u16, name: &str) -> Result<Board, String> {
    let name = name.trim();
    let same = |n: &&str| n.eq_ignore_ascii_case(name);
    let Some(row) = ROWS
        .iter()
        .find(|r| r.model == model && r.names.iter().any(same))
    else {
        let why = if ROWS.iter().any(|r| r.model == model) {
            "this board name isn't in Candela's list, so which lights it has isn't known"
        } else {
            "not in Candela's list of MSI boards"
        };
        return Err(format!("{name} (MS-{model:04X}): {why}; Candela sends it nothing"));
    };
    if !DRIVEN.iter().any(same) {
        return Err(format!(
            "{name} (MS-{model:04X}): no open driver tried on real boards lists this board yet; \
             Candela sends it nothing"
        ));
    }
    Ok(Board {
        model,
        name: name.to_string(),
        headers: row.headers,
        spots: row.jrgb.iter().chain(row.lights).copied().collect(),
    })
}
