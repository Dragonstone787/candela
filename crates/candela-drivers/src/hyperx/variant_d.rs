//! Variant D (sections 3.4, 4.5 and 10.3): output reports without a report id.
//! The zone colour command `D2`, steady only; on the Dart also the battery read
//! `51` and the events the mouse sends by itself.

use super::models::Zones;
use super::{Pipe, Report};
use candela_core::Rgb;
use candela_core::device::Battery;

/// Bytes of a message; hidapi's buffer is one longer, its byte 0 the report id 00.
pub(super) const LEN: usize = 64;
const ZONE_COLOUR: u8 = 0xD2;
/// Steady colour: the only effect Candela sends.
const STEADY: u8 = 0x00;
/// Full brightness (00–64); Candela scales the colours itself.
const BRIGHTNESS: u8 = 0x64;
/// The reads section 6 allows on the Dart: connection state, hardware
/// information, battery.
const READS: [u8; 3] = [0x46, 0x50, 0x51];
pub(super) const BATTERY: u8 = 0x51;

fn report(head: &[u8]) -> Report {
    let mut bytes = vec![0u8; LEN + 1];
    bytes[1..=head.len()].copy_from_slice(head);
    Report {
        pipe: Pipe::Output,
        bytes,
    }
}

/// `D2 ZZ 00 08 R G B R G B 64 00`: zone `zone` in a steady colour; `repeat`:
/// the colour again in the second-colour place (else 00 there).
pub(super) fn zone(zone: u8, c: Rgb, repeat: bool) -> Report {
    let second = if repeat { c } else { Rgb::BLACK };
    report(&[
        ZONE_COLOUR,
        zone,
        STEADY,
        0x08,
        c.r,
        c.g,
        c.b,
        second.r,
        second.g,
        second.b,
        BRIGHTNESS,
        0x00,
    ])
}

/// A read request: just its command byte.
pub(super) fn read(command: u8) -> Report {
    report(&[command])
}

/// One frame: one message per zone in address order (the Dart: wheel, then
/// logo), or one with the zone byte for every zone when they share a colour.
pub(super) fn frame(z: &Zones, colours: &[Rgb]) -> Vec<Report> {
    let colour = |n: usize| colours.get(n).copied().unwrap_or(Rgb::BLACK);
    if let Some(both) = z.both
        && (1..z.zones.len()).all(|n| colour(n) == colour(0))
    {
        return vec![zone(both, colour(0), z.repeat)];
    }
    z.zones
        .iter()
        .enumerate()
        .map(|(n, &zz)| zone(zz, colour(n), z.repeat))
        .collect()
}

/// The battery reply `51 00 00 03 PP CC` (section 10.3).
pub(super) fn battery_reply(report: &[u8]) -> Option<Battery> {
    if report.len() < 6 || report[..4] != [BATTERY, 0x00, 0x00, 0x03] || report[4] > 100 {
        return None;
    }
    Some(Battery {
        percent: report[4],
        charging: report[5] == 0x01,
    })
}

/// An event the Dart sends by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Event {
    Sleeps,
    Wakes,
}

/// The event report `FF 03 PP CC SS 00 BB KK`: SS 00 going to sleep, 01 waking
/// (the profile, cable and button bytes are ignored).
pub(super) fn event(report: &[u8]) -> Option<Event> {
    if report.len() < 8 || report[..2] != [0xFF, 0x03] || report[5] != 0 {
        return None;
    }
    match report[4] {
        0x00 => Some(Event::Sleeps),
        0x01 => Some(Event::Wakes),
        _ => None,
    }
}

/// Section 11 for variant D: only `D2` with effect 00 (in the shape Candela
/// sends, for this mouse's zones) and the reads `46`, `50` and `51`.
pub(super) fn check(z: &Zones, r: &Report) -> Result<(), String> {
    if r.pipe != Pipe::Output || r.bytes.len() != LEN + 1 || r.bytes[0] != 0 {
        return Err("variant D sends 64-byte output reports without a report id only".into());
    }
    let m = &r.bytes[1..];
    let zero_from = |from: usize| m[from..].iter().all(|&b| b == 0);
    match m[0] {
        ZONE_COLOUR => {
            let known = z.zones.contains(&m[1]) || z.both == Some(m[1]);
            if !known {
                return Err(format!("zone {:02X} is not one of this mouse's", m[1]));
            }
            if m[2] != STEADY {
                return Err(format!(
                    "effect {:02X}: Candela sends the steady colour (00) only",
                    m[2]
                ));
            }
            let second = if z.repeat { [m[4], m[5], m[6]] } else { [0; 3] };
            if m[3] != 0x08 || m[7..10] != second || m[10] != BRIGHTNESS || !zero_from(11) {
                return Err(format!(
                    "the zone colour command is D2 ZZ 00 08 R G B {} 64 00 for this mouse",
                    if z.repeat { "R G B" } else { "00 00 00" }
                ));
            }
            Ok(())
        }
        b if READS.contains(&b) => {
            if !z.battery {
                // Described for the Dart (PD); section 11 lists them among what
                // SR sends the Haste Wireless at open, and Candela sends it none.
                Err(format!("the read {b:02X} goes to the Dart only"))
            } else if zero_from(1) {
                Ok(())
            } else {
                Err(format!("the read {b:02X} is that one byte"))
            }
        }
        b => Err(format!(
            "{b:02X}: variant D sends only D2 and the reads 46, 50 and 51 (DE FF saves, 52, \
             D0, D1 and D3 to D8 are settings)"
        )),
    }
}
