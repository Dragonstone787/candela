//! Pump and fan control (sections 7.2, 7.5, 8.1 and 8.2, and CONTRIBUTING.md's
//! rules for fans and pumps).
//!
//! A Kraken has no message for "this duty now": it takes a table of duty against
//! its liquid temperature and follows it on its own. A fixed duty, or the duty one
//! of Candela's curves wants now, becomes a table that is flat up to 45 °C and rises
//! in a straight line to 100 % from there ([`RISE_FROM`]); a channel handed back gets
//! Candela's sloped table, as no command brings the factory table back. Every
//! table ends at 100 % for its hottest point (60 °C on A, 59 °C on B), so the
//! cooler goes to full speed by itself if Candela hangs, and no point is ever below
//! the pump floor. The fan controllers (C, D, E) take a direct duty per channel.

use super::variant_a;
use super::variant_b;
use std::time::{Duration, Instant};

/// Pump floors (8.2): nothing below them ever goes out, in a table point or
/// anywhere else. A: the documented minimum; B: what both sources clamp to.
pub(crate) const PUMP_FLOOR_A: u8 = 50;
pub(crate) const PUMP_FLOOR_B: u8 = 20;
/// The A cooler's fan minimum (8.2).
pub(crate) const FAN_MIN_A: u8 = 25;
/// The lowest fan duty where the user hasn't let the fans stop: Candela's usual
/// minimum (as on its Corsair controllers). Only where they may stop does 0 % go
/// out.
pub(crate) const FAN_LOWEST: u8 = 20;
/// Full speed, and the duty of every table's hottest point.
pub(crate) const FULL: u8 = 100;

/// What a Kraken channel is to run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Want {
    /// The same duty up to [`RISE_FROM`], and from there a straight line to 100 % at
    /// the hottest point.
    Flat(u8),
    /// Candela's sloped table, for a channel handed back (7.5: safer than a flat
    /// one, which keeps its duty right up to 58 °C).
    Sloped,
}

/// Above this liquid temperature (°C) a flat table rises: the cooler follows its table
/// alone if Candela dies, and a duty chosen for an idle PC is too low for hot liquid.
/// In a straight line, so nothing is heard to jump around one temperature.
pub(crate) const RISE_FROM: u8 = 45;

/// The hottest points (°C) of A's and B's tables.
pub(crate) const LAST_A: u8 = variant_a::TEMPS[variant_a::POINTS - 1];
pub(crate) const LAST_B: u8 = 20 + variant_b::POINTS as u8 - 1;

/// One step of a sloped table: from this temperature (°C) on, this duty (%).
type Step = (u8, u8);

/// B's pump: 50 % up to 34 °C, 70 % to 44, 85 % to 54, then 100 % (golden packet
/// 10).
const PUMP_SLOPE_B: [Step; 4] = [(20, 50), (35, 70), (45, 85), (55, FULL)];
/// A's pump: the same shape from 60 %, since NZXT CAM offers nothing lower and
/// Candela's own pump settings on A stay at 60 % or more (8.2).
const PUMP_SLOPE_A: [Step; 4] = [(20, 60), (35, 70), (45, 85), (55, FULL)];
/// The fans: 25 % up to 29 °C, 40 % to 39, 65 % to 49, 85 % to 58, then 100 %
/// (golden packet 9).
const FAN_SLOPE: [Step; 5] = [(20, 25), (30, 40), (40, 65), (50, 85), (59, FULL)];

fn sloped(steps: &[Step], temp: u8) -> u8 {
    steps
        .iter()
        .rev()
        .find(|&&(from, _)| temp >= from)
        .map_or(steps[0].1, |&(_, duty)| duty)
}

/// What a flat table for `duty` gives at `temp`, with its hottest point at `last`:
/// rounded up, so never below `duty`.
pub(crate) fn flat_at(duty: u8, temp: u8, last: u8) -> u8 {
    let above = u16::from(temp.clamp(RISE_FROM, last) - RISE_FROM);
    let rise = u16::from(FULL.saturating_sub(duty)) * above;
    duty + rise.div_ceil(u16::from(last - RISE_FROM)) as u8
}

/// The duty of one point at `temp`, within `low`..=100, in a table whose hottest
/// point is at `last`.
fn point(want: Want, steps: &[Step], temp: u8, last: u8, low: u8) -> u8 {
    let duty = match want {
        Want::Flat(d) => flat_at(d.max(low), temp, last),
        Want::Sloped => sloped(steps, temp),
    };
    duty.clamp(low.min(FULL), FULL)
}

/// An A table: the duties of its 36 points ([`variant_a::TEMPS`]), none below
/// `low`, 100 % at 60 °C.
pub(crate) fn table_a(want: Want, pump: bool, low: u8) -> [u8; variant_a::POINTS] {
    let steps: &[Step] = if pump { &PUMP_SLOPE_A } else { &FAN_SLOPE };
    let mut t = variant_a::TEMPS.map(|temp| point(want, steps, temp, LAST_A, low));
    t[variant_a::POINTS - 1] = FULL;
    t
}

/// A B table: the duties for 20 … 59 °C, none below `low`, 100 % at 59 °C.
pub(crate) fn table_b(want: Want, pump: bool, low: u8) -> [u8; variant_b::POINTS] {
    let steps: &[Step] = if pump { &PUMP_SLOPE_B } else { &FAN_SLOPE };
    let mut t = [0u8; variant_b::POINTS];
    for (i, d) in t.iter_mut().enumerate() {
        *d = point(want, steps, 20 + i as u8, LAST_B, low);
    }
    t[variant_b::POINTS - 1] = FULL;
    t
}

/// Changes within this many points of the table the cooler has wait (8.1).
pub(crate) const DEADBAND: u8 = 2;
/// One table follows another no sooner than this.
pub(crate) const MIN_GAP: Duration = Duration::from_secs(3);
/// A rise of this many points or more goes out at once.
pub(crate) const BIG_RISE: u8 = 10;

/// When a Kraken table goes out (8.1). LT warns that a cooler may hang or ignore
/// tables that come too often, and gives no number; so a table goes out only when
/// the wanted duty changes, not within [`DEADBAND`] of the one the cooler has, and
/// not sooner than [`MIN_GAP`] after the last, as Candela's Lian Li cooler driver
/// does. Safety never waits: the first table, full speed, a rise of [`BIG_RISE`]
/// or more and a change between a flat and the sloped table go out at once, and a
/// release writes what waited ([`Pacer::due`] is then skipped). The same pacing
/// serves A, where no source gives a limit but tables of 36 messages should only
/// go out when something changed.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Pacer {
    /// The table the cooler has from Candela, and when it went out.
    written: Option<(Want, Instant)>,
}

impl Pacer {
    /// Whether `want` should go out now.
    pub(crate) fn due(&self, want: Want, now: Instant) -> bool {
        let Some((have, at)) = self.written else {
            return true;
        };
        match (have, want) {
            _ if have == want => false,
            (Want::Flat(have), Want::Flat(want)) => {
                if want == FULL || want >= have.saturating_add(BIG_RISE) {
                    return true;
                }
                if want.abs_diff(have) < DEADBAND {
                    return false;
                }
                now.saturating_duration_since(at) >= MIN_GAP
            }
            _ => true,
        }
    }

    pub(crate) fn wrote(&mut self, want: Want, now: Instant) {
        self.written = Some((want, now));
    }

    /// The table the cooler has from Candela.
    pub(crate) fn has(&self) -> Option<Want> {
        self.written.map(|(w, _)| w)
    }

    /// The cooler may have lost what it had (a wake), or a table is on its way, which
    /// may arrive and report an error all the same: unless that is noted
    /// ([`Self::wrote`]), the next table goes out at once.
    pub(crate) fn forget(&mut self) {
        self.written = None;
    }
}

/// A status's duty agrees with a table when it is within this many points of what
/// the table gives at the reported liquid temperature or at a degree next to it
/// (question 26).
pub(crate) const AGREES: u8 = 2;
/// Statuses in a row that show another duty before the table goes out again.
pub(crate) const DISOWNED_AFTER: u8 = 2;
/// A table goes out again no sooner than this after the last one (question 26); for
/// a cooler that still shows another duty after that, twice as long each time, up
/// to [`AGAIN_MAX`], so that one slow to show a new duty isn't flooded.
pub(crate) const AGAIN_GAP: Duration = Duration::from_secs(2);
pub(crate) const AGAIN_MAX: Duration = Duration::from_secs(30);
/// The same table goes out again this many times at most: a cooler that never shows
/// its duty (an empty fan header, another program driving it) isn't sent it for
/// ever. A new table, or a status that agrees, starts the count afresh.
pub(crate) const RESENDS_MAX: u32 = 6;

/// A B table that went out, and what the cooler's statuses since say about it
/// (question 26). Only a status that came after it counts (question 27).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Sent {
    /// Its duties for 20 … 59 °C.
    pub duties: [u8; variant_b::POINTS],
    /// When it went out.
    pub at: Instant,
    /// Statuses in a row since then whose duty doesn't agree with it.
    pub off: u8,
}

impl Sent {
    pub(crate) fn new(duties: [u8; variant_b::POINTS], at: Instant) -> Self {
        Sent { duties, at, off: 0 }
    }

    /// Whether `duty` is what this table gives at `liquid` °C, the degree below it
    /// (a duty that lags a rising temperature) or the one above, within [`AGREES`]
    /// points. Below 20 °C the first point counts, above 59 the last.
    pub(crate) fn agrees(&self, liquid: f32, duty: u8) -> bool {
        let last = variant_b::POINTS - 1;
        let at = |t: f32| self.duties[(t.max(20.0) as usize).saturating_sub(20).min(last)];
        let low = liquid.floor();
        [at(low - 1.0), at(low), at(low + 1.0)]
            .iter()
            .any(|&d| d.abs_diff(duty) <= AGREES)
    }
}

/// One Kraken channel.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct TableChannel {
    /// What the user wants now; `None` while Candela doesn't manage it.
    pub want: Option<Want>,
    pub pacer: Pacer,
    /// B: the last table that went out (question 26).
    pub sent: Option<Sent>,
    /// Times the same table was sent again because the statuses showed another duty.
    pub again: u32,
    /// The rescue: the last read-back didn't show the duty, so the table goes out
    /// again on the next try (question 26).
    pub doubted: bool,
    /// A table a wake had to leave for later, as the screen's frame data kept it
    /// back: it goes out with the next flush, also on a channel Candela let go.
    pub owed: Option<Want>,
    /// Tables in a row the screen's frame data kept back.
    pub missed: u8,
}

impl TableChannel {
    /// A status that came at `now` shows `duty` at `liquid` °C.
    pub(crate) fn heard(&mut self, liquid: f32, duty: u8, now: Instant) {
        let Some(sent) = &mut self.sent else {
            return;
        };
        if now <= sent.at {
            return;
        }
        if sent.agrees(liquid, duty) {
            sent.off = 0;
            self.again = 0;
        } else {
            sent.off = sent.off.saturating_add(1);
        }
    }

    /// Whether the last table should go out again at `now`: [`DISOWNED_AFTER`]
    /// statuses in a row disagree with it, and it went out [`AGAIN_GAP`] ago or more
    /// (longer after each time it went out again in vain), [`RESENDS_MAX`] times at
    /// most.
    pub(crate) fn disowned(&self, now: Instant) -> bool {
        let Some(sent) = self.sent.filter(|_| self.again < RESENDS_MAX) else {
            return false;
        };
        let wait = AGAIN_GAP
            .saturating_mul(1 << self.again.min(4))
            .min(AGAIN_MAX);
        sent.off >= DISOWNED_AFTER && now.saturating_duration_since(sent.at) >= wait
    }

    /// The table went out again because of [`Self::disowned`].
    pub(crate) fn redone(&mut self) {
        self.again = self.again.saturating_add(1);
    }
}

/// One fan channel of a controller (C, D, E).
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct FanSlot {
    /// The duty the user wants now; `None` while Candela doesn't manage it.
    pub want: Option<u8>,
    /// The duty Candela last sent; C can't read it back.
    pub sent: Option<u8>,
}
