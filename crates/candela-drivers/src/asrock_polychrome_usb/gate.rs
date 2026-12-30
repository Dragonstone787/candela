//! The allow-list. Every report passes [`Gate::check`] in [`super::Port::send`],
//! the only place this driver writes, before anything goes out; whatever the gate
//! doesn't know is refused. It lets out section 6 and nothing else, each of the 64
//! bytes as section 4 gives it:
//!
//! - `14 00 tt` for tables 01, 02 and 03, and `11 00 zz` for zones 00 to 07, with
//!   00 in bytes 3 to 63 (4.5, 4.6);
//! - once the tables are read ([`Gate::set_shape`]), the two live streams:
//!   - the per-LED stream (4.3), only when the board's zones hold at most 303 LEDs:
//!     a first packet `10 00 FF E3 00 00 2F 01`, then the fifteen continuation
//!     packets `10 00 FF E4` in order; colour bytes only in the slots the board's
//!     LEDs fill, 00 everywhere else (bytes 62 and 63 of the first packet, 61 to
//!     63 of the others, every slot after the last LED);
//!   - the zone stream (4.4): `10 00 07 E2`, colours only for the zones the board
//!     has, 00 from byte 28 on.
//!
//! Every report is 65 bytes long for hidapi: the report id 00, then the 64 bytes.
//! After [`Gate::close`] nothing goes out at all. Section 11 lists what must never
//! go out (zone settings, table writes, 0x12, the firmware channel, every other
//! first byte); the tests try each row and every first byte.

use super::messages::{
    COLOURS_AT, COLOURS_END, EVERY_ZONE, FIRST, FIRST_AT, FIRST_HEAD, FIRST_LEDS, FRAME_LEDS,
    LAST_ZONE, NEXT, NEXT_AT, NEXT_LEDS, PACKETS, READ_TABLE, READ_ZONE, REPORT_LEN, SET, TABLES,
    WHOLE_BOARD, ZONE_STREAM, ZONES,
};

/// What the streams carry: each zone's LED count in a per-LED frame, 0 for the
/// zones the board doesn't have (7.1 step 4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Shape {
    pub counts: [u8; ZONES],
}

impl Shape {
    /// The LEDs of a per-LED frame.
    pub(crate) fn total(&self) -> usize {
        self.counts.iter().map(|&c| usize::from(c)).sum()
    }

    /// Whether the board has zone `zone`.
    pub(crate) fn has(&self, zone: usize) -> bool {
        self.counts.get(zone).is_some_and(|&c| c > 0)
    }

    /// Whether one per-LED frame holds every LED (4.3: at most 303). If not, only
    /// the zone stream goes out (7.1 step 5).
    pub(crate) fn fits(&self) -> bool {
        self.total() <= FRAME_LEDS
    }
}

/// Why a report was refused, with its first bytes.
fn refused(report: &[u8], why: &str) -> String {
    let head: Vec<String> = report
        .iter()
        .skip(1)
        .take(6)
        .map(|b| format!("{b:02X}"))
        .collect();
    format!(
        "refused to send {} ({} bytes): {why}",
        head.join(" "),
        report.len()
    )
}

/// What may go out, given what went out before.
#[derive(Clone, Debug, Default)]
pub(crate) struct Gate {
    /// The zones and counts the streams carry; `None` until the tables are read.
    shape: Option<Shape>,
    /// The continuation packet that may go out next (1 to 15), right after the
    /// first packet of a frame or the continuation before it.
    next: Option<usize>,
    /// Why nothing goes out any more.
    closed: Option<String>,
}

impl Gate {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// The tables are read: the streams may go out, carrying `shape`.
    pub(crate) fn set_shape(&mut self, shape: Shape) {
        self.shape = Some(shape);
        self.next = None;
    }

    /// Nothing goes out any more (section 5: after a failed read, close the device
    /// and send nothing more).
    pub(crate) fn close(&mut self, why: &str) {
        self.closed.get_or_insert_with(|| why.to_string());
        self.next = None;
    }

    /// Lets `report` through, or says why not. A per-LED packet that goes through
    /// allows the next continuation packet; anything else ends the frame.
    pub(crate) fn check(&mut self, report: &[u8]) -> Result<(), String> {
        let next = self.next.take();
        if let Some(why) = &self.closed {
            return Err(refused(report, why));
        }
        if report.len() != REPORT_LEN {
            return Err(refused(
                report,
                "a report is 65 bytes for hidapi: the report id 00, then 64 bytes",
            ));
        }
        if report[0] != 0x00 {
            return Err(refused(
                report,
                "the controller numbers no reports: the report id must be 00",
            ));
        }
        let m = &report[1..];
        let result = match m[0] {
            READ_TABLE => read(
                m,
                TABLES.contains(&m[2]),
                "only tables 01, 02 and 03 are read",
            ),
            READ_ZONE => read(m, m[2] <= LAST_ZONE, "only zones 00 to 07 are read"),
            SET => self.stream(m, next),
            _ => Err(
                "only 10 (as a stream), 11 and 14 go out; zone settings, table writes, 12 and the \
                 firmware channel never do"
                    .to_string(),
            ),
        };
        result.map_err(|why| refused(report, &why))
    }

    /// A 0x10 message: only the streams of 4.3 and 4.4.
    fn stream(&mut self, m: &[u8], next: Option<usize>) -> Result<(), String> {
        if m[1] != 0x00 {
            return Err("byte 1 of 10 is always 00".into());
        }
        let Some(shape) = self.shape else {
            return Err("no stream goes out before the tables are read".into());
        };
        match (m[2], m[3]) {
            (WHOLE_BOARD, FIRST) => {
                if !shape.fits() {
                    return Err(format!(
                        "the board's zones hold {} LEDs, more than a per-LED frame carries (303)",
                        shape.total()
                    ));
                }
                if m[4..8] != FIRST_HEAD {
                    return Err("bytes 4 to 7 of a first packet are 00 00 2F 01".into());
                }
                let end = FIRST_AT + 3 * FIRST_LEDS;
                if m[end..].iter().any(|&b| b != 0) {
                    return Err("bytes 62 and 63 of a first packet are 00".into());
                }
                dark_after(&m[FIRST_AT..end], 0, shape.total())?;
                self.next = Some(1);
                Ok(())
            }
            (WHOLE_BOARD, NEXT) => {
                let Some(k) = next.filter(|k| (1..PACKETS).contains(k)) else {
                    return Err(
                        "a continuation packet goes out only right after the first packet of its \
                         frame or the continuation before it"
                            .into(),
                    );
                };
                let end = NEXT_AT + 3 * NEXT_LEDS;
                if m[end..].iter().any(|&b| b != 0) {
                    return Err("bytes 61 to 63 of a continuation packet are 00".into());
                }
                let first = FIRST_LEDS + (k - 1) * NEXT_LEDS;
                dark_after(&m[NEXT_AT..end], first, shape.total())?;
                self.next = (k + 1 < PACKETS).then_some(k + 1);
                Ok(())
            }
            // Section 11's row for zone settings (`10 00 zz ee`, zz 00 to 07, ee any)
            // reads as if it took this packet in too, while section 6 uses it: it goes
            // out in this form only, and every other `10 00 07 ee` stays refused (open
            // question 16).
            (EVERY_ZONE, ZONE_STREAM) => {
                if m[COLOURS_END..].iter().any(|&b| b != 0) {
                    return Err("bytes 28 to 63 of the zone stream are 00".into());
                }
                for zone in (0..ZONES).filter(|&z| !shape.has(z)) {
                    let at = COLOURS_AT + 3 * zone;
                    if m[at..at + 3].iter().any(|&b| b != 0) {
                        return Err(format!(
                            "zone {zone:02X} isn't on this board: its colour is 00 00 00"
                        ));
                    }
                }
                Ok(())
            }
            (WHOLE_BOARD | EVERY_ZONE, _) => Err(
                "a stream packet in a form section 6 doesn't give (FF goes with E3 or E4, 07 \
                 with E2)"
                    .into(),
            ),
            _ => {
                Err("10 goes out only as a stream (target FF or 07); zone settings never do".into())
            }
        }
    }
}

/// A read: `ok` for its table or zone, 00 in bytes 1 and 3 to 63.
fn read(m: &[u8], ok: bool, which: &str) -> Result<(), String> {
    if m[1] != 0x00 {
        return Err("byte 1 of a read is 00".into());
    }
    if !ok {
        return Err(which.into());
    }
    if m[3..].iter().any(|&b| b != 0) {
        return Err("bytes 3 to 63 of a read are 00".into());
    }
    Ok(())
}

/// The LED slots of one packet, whose first is LED `first` of the frame: only the
/// first `total` LEDs of a frame may carry colour.
fn dark_after(slots: &[u8], first: usize, total: usize) -> Result<(), String> {
    let lit = total.saturating_sub(first).min(slots.len() / 3);
    if slots[3 * lit..].iter().any(|&b| b != 0) {
        return Err(format!(
            "colour after the board's last LED (it has {total}): the rest of a frame is 00"
        ));
    }
    Ok(())
}
