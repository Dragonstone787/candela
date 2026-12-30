//! Where each LED goes: the zones a board shows (section 2.1's header lists), the
//! frame slots of the per-LED mode (7.3, 9) and the settings records of the zone
//! mode (7.3).

use super::boards::{Board, Drive, Header};
use super::reports::{self, Mode, SLOTS, Target};
use candela_core::products::catalog::ARGB_CHAIN;
use candela_core::{Rgb, ZoneInfo, ZoneLayout};

/// One of the three addressable headers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Argb {
    A1,
    A2,
    Third,
}

impl Argb {
    pub(crate) const ALL: [Argb; 3] = [Argb::A1, Argb::A2, Argb::Third];

    /// The most LEDs it takes, in separate mode (section 8).
    pub(crate) fn max(self) -> usize {
        match self {
            Argb::A1 => 200,
            Argb::A2 | Argb::Third => 240,
        }
    }

    /// The most LEDs it takes in sync mode, where every LED shares one report.
    pub(crate) fn sync_max(self) -> usize {
        match self {
            Argb::A1 | Argb::A2 => 40,
            Argb::Third => 120,
        }
    }

    /// Where its sync-mode slots start, after the board's fixed slots.
    fn sync_offset(self) -> usize {
        match self {
            Argb::A1 => 0,
            Argb::A2 => 40,
            Argb::Third => 80,
        }
    }

    pub(crate) fn target(self) -> Target {
        match self {
            Argb::A1 => Target::A1,
            Argb::A2 => Target::A2,
            Argb::Third => Target::Third,
        }
    }

    /// Whether `board` has this header.
    pub(crate) fn on(self, board: &Board) -> bool {
        match self {
            Argb::A1 => board.has(Header::A1),
            Argb::A2 => board.has(Header::A2),
            Argb::Third => board.third().is_some(),
        }
    }

    /// The board report's slots it uses in sync mode.
    pub(crate) fn sync_slots(self, board: &Board) -> std::ops::Range<usize> {
        let start = board.slots.base() + self.sync_offset();
        start..start + self.sync_max()
    }
}

/// Where a zone's LEDs go.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Place {
    /// Fixed slots of the board report (target 06), from this one on.
    Slots(usize),
    /// An addressable header: after the fixed slots in sync mode, a report of its
    /// own in separate mode.
    Argb(Argb),
    /// One settings record per LED (zone boards).
    Records(Vec<usize>),
}

/// One zone as the user sees it, and where its LEDs go.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Zone {
    pub info: ZoneInfo,
    pub place: Place,
}

fn fixed(name: &str, leds: usize, place: Place) -> Zone {
    let layout = if leds == 1 {
        ZoneLayout::Single
    } else {
        ZoneLayout::Linear
    };
    Zone {
        info: ZoneInfo::new(name, leds, layout),
        place,
    }
}

/// The third header's name: JRAINBOW3 or JCORSAIR.
fn third_name(board: &Board) -> &'static str {
    match board.third() {
        Some(Header::Jc) => "JCORSAIR",
        _ => "JRAINBOW3",
    }
}

fn argb_name(header: Argb, board: &Board) -> &'static str {
    match header {
        Argb::A1 => "JRAINBOW1",
        Argb::A2 => "JRAINBOW2",
        Argb::Third => third_name(board),
    }
}

/// The zones of a driven board, in frame order: onboard LEDs, JPIPE1, JPIPE2,
/// JRGB1, JRGB2, then the addressable headers. A header shows when the board's
/// list has it and, for the groups with a slot count, that count isn't 0 (open
/// question 7: show only what the counts and the list agree on; for zone boards,
/// open question 17).
pub(crate) fn zones(board: &Board) -> Vec<Zone> {
    let s = board.slots;
    let shown = |h: Header, count: usize| board.has(h) && count > 0;
    let mut out = Vec::new();
    match board.drive {
        Drive::PerLed => {
            let jrgb = s.onboard + s.jpipe1 + s.jpipe2;
            if shown(Header::Onboard, s.onboard) {
                out.push(fixed("Onboard LEDs", s.onboard, Place::Slots(0)));
            }
            if shown(Header::Jpipe1, s.jpipe1) {
                out.push(fixed("JPIPE1", s.jpipe1, Place::Slots(s.onboard)));
            }
            if shown(Header::Jpipe2, s.jpipe2) {
                out.push(fixed(
                    "JPIPE2",
                    s.jpipe2,
                    Place::Slots(s.onboard + s.jpipe1),
                ));
            }
            if shown(Header::Jrgb1, s.jrgb) {
                out.push(fixed("JRGB1", 1, Place::Slots(jrgb)));
            }
            if shown(Header::Jrgb2, s.jrgb.saturating_sub(1)) {
                out.push(fixed("JRGB2", 1, Place::Slots(jrgb + 1)));
            }
            for header in Argb::ALL.into_iter().filter(|h| h.on(board)) {
                // How many LEDs hang on a header can't be read: the user sets it.
                let info = ZoneInfo::new(argb_name(header, board), 0, ZoneLayout::Linear)
                    .resizable(0, header.max())
                    .with_product(ARGB_CHAIN);
                out.push(Zone {
                    info,
                    place: Place::Argb(header),
                });
            }
        }
        Drive::Zones => {
            // One colour per record: each onboard LED has one, the strips and the
            // headers one each. The third header's record stays dark in this mode
            // (13 G8), so it isn't shown (open question 17).
            if shown(Header::Onboard, s.onboard) {
                let records = (0..s.onboard.min(reports::ONBOARD_RECORDS))
                    .map(|n| onboard_record(board, n))
                    .collect::<Vec<_>>();
                out.push(fixed(
                    "Onboard LEDs",
                    records.len(),
                    Place::Records(records),
                ));
            }
            if shown(Header::Jpipe1, s.jpipe1) {
                out.push(fixed("JPIPE1", 1, Place::Records(vec![reports::JPIPE1])));
            }
            if shown(Header::Jpipe2, s.jpipe2) {
                out.push(fixed("JPIPE2", 1, Place::Records(vec![reports::JPIPE2])));
            }
            if shown(Header::Jrgb1, s.jrgb) {
                out.push(fixed("JRGB1", 1, Place::Records(vec![reports::JRGB1])));
            }
            if shown(Header::Jrgb2, s.jrgb.saturating_sub(1)) {
                let at = if board.mixed_records() {
                    reports::JRGB2_MIXED
                } else {
                    reports::JRGB2
                };
                out.push(fixed("JRGB2", 1, Place::Records(vec![at])));
            }
            if board.has(Header::A1) {
                out.push(fixed("JRAINBOW1", 1, Place::Records(vec![reports::A1])));
            }
            if board.has(Header::A2) {
                out.push(fixed("JRAINBOW2", 1, Place::Records(vec![reports::A2])));
            }
        }
        Drive::NotDriven => {}
    }
    out
}

/// Onboard LED `n` (from 0) in zone mode: record 84 + 10 × n, except the sixth on
/// boards with mixed records, whose record holds JRGB2: it moves to record 7.
pub(crate) fn onboard_record(board: &Board, n: usize) -> usize {
    if board.mixed_records() && n == 5 {
        reports::RECORD7
    } else {
        reports::ONBOARD + 10 * n
    }
}

/// The mode the user's LED counts need (7.2): sync while every addressable header
/// fits its share of one report.
pub(crate) fn mode(zones: &[Zone]) -> Mode {
    let over = zones.iter().any(|z| match z.place {
        Place::Argb(h) => z.info.led_count > h.sync_max(),
        _ => false,
    });
    if over { Mode::Separate } else { Mode::Sync }
}

/// The frame reports for one frame of a per-LED board, in the order they go out
/// (7.3): in separate mode one per addressable header the board has (also those
/// set to 0 LEDs), then the board report; in sync mode the board report alone.
/// LEDs past a header's count stay black.
pub(crate) fn frames(
    board: &Board,
    zones: &[Zone],
    mode: Mode,
    colors: &[Rgb],
) -> Vec<(Target, [Rgb; SLOTS])> {
    let base = board.slots.base();
    let mut board_slots = [Rgb::BLACK; SLOTS];
    let mut own = [[Rgb::BLACK; SLOTS]; 3];
    let mut at = 0;
    for zone in zones {
        let leds = &colors[at..at + zone.info.led_count];
        at += zone.info.led_count;
        match zone.place {
            Place::Slots(start) => {
                for (slot, c) in board_slots[start..].iter_mut().zip(leds) {
                    *slot = *c;
                }
            }
            Place::Argb(h) => match mode {
                Mode::Sync => {
                    let to = &mut board_slots[h.sync_slots(board)];
                    for (slot, c) in to.iter_mut().zip(leds) {
                        *slot = *c;
                    }
                }
                Mode::Separate => {
                    let to = &mut own[h as usize][..h.max()];
                    for (slot, c) in to.iter_mut().zip(leds) {
                        *slot = *c;
                    }
                }
            },
            Place::Records(_) => {}
        }
    }
    debug_assert!(base <= SLOTS);
    let mut out = Vec::new();
    if mode == Mode::Separate {
        for h in Argb::ALL.into_iter().filter(|h| h.on(board)) {
            out.push((h.target(), own[h as usize]));
        }
    }
    out.push((Target::Board, board_slots));
    out
}

/// The black frames sent before handing a per-LED board back (7.5): one for each
/// addressable header Candela drove. In sync mode they all sit in the board report,
/// which goes out black once (open question 18).
pub(crate) fn black_frames(board: &Board, mode: Mode) -> Vec<Target> {
    let headers: Vec<Argb> = Argb::ALL.into_iter().filter(|h| h.on(board)).collect();
    match mode {
        _ if headers.is_empty() => Vec::new(),
        Mode::Sync => vec![Target::Board],
        Mode::Separate => headers.into_iter().map(Argb::target).collect(),
    }
}

/// The colour of each record a zone board's frame sets.
pub(crate) fn record_colours(zones: &[Zone], colors: &[Rgb]) -> Vec<(usize, Rgb)> {
    let mut out = Vec::new();
    let mut at = 0;
    for zone in zones {
        let leds = &colors[at..at + zone.info.led_count];
        at += zone.info.led_count;
        if let Place::Records(records) = &zone.place {
            out.extend(records.iter().copied().zip(leds.iter().copied()));
        }
    }
    out
}
