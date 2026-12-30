//! A frame's LEDs: the zones the board has, in zone order, each with exactly the LED
//! count stored on the board (4.3, 7.3, 9), each colour in its zone's order (4.8);
//! and the zone stream's eight colours (4.4).

use super::messages::ZONES;
use super::tables;
use candela_core::{Rgb, ZoneInfo, ZoneLayout};

/// One zone of the board, as frames carry it and as Candela shows it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Zone {
    /// Its number on the controller, 0 to 7 (4.1).
    pub id: usize,
    /// The LEDs a frame carries for it: the count stored on the board, or a known
    /// board's (7.1 step 4). Never changed by Candela.
    pub stored: usize,
    /// What Candela shows of it. An ARGB header's count is the user's, at most
    /// `stored`; the LEDs after it get black (7.3).
    pub info: ZoneInfo,
    /// Its colours go out red, green, blue (`true`) or green, red, blue (4.8).
    pub red_first: bool,
    /// The default of `red_first`, from the board's swap bit.
    pub red_first_default: bool,
}

/// The zones a frame carries, from each zone's count in a frame (0: not on the
/// board) and the swap bits. `third_argb`: zone 07 is known to be a third ARGB
/// header.
pub(crate) fn zones(counts: &[u8; ZONES], swap: u8, third_argb: bool) -> Vec<Zone> {
    counts
        .iter()
        .enumerate()
        .filter(|&(_, &c)| c > 0)
        .map(|(id, &c)| {
            let stored = usize::from(c);
            let name = tables::zone_name(id, third_argb);
            let layout = if stored == 1 || tables::one_colour(id) {
                ZoneLayout::Single
            } else {
                ZoneLayout::Linear
            };
            let mut info = ZoneInfo::new(name, stored, layout);
            if tables::addressable(id) {
                info = info.resizable(0, stored);
            }
            let red_first = tables::red_first(swap, id);
            Zone {
                id,
                stored,
                info,
                red_first,
                red_first_default: red_first,
            }
        })
        .collect()
}

/// A colour's three bytes as they go out (4.8).
pub(crate) fn wire(c: Rgb, red_first: bool) -> [u8; 3] {
    if red_first {
        [c.r, c.g, c.b]
    } else {
        [c.g, c.r, c.b]
    }
}

/// A frame's LEDs in order: every zone with its stored count, the user's colours
/// first and black after them (7.3). `colors` holds the user's LEDs of every zone
/// in zone order, as [`candela_core::Device::write_frame`] gets them.
pub(crate) fn leds(zones: &[Zone], colors: &[Rgb]) -> Vec<[u8; 3]> {
    let mut out = Vec::with_capacity(zones.iter().map(|z| z.stored).sum());
    let mut at = 0;
    for z in zones {
        let own = colors.get(at..at + z.info.led_count).unwrap_or(&[]);
        at += z.info.led_count;
        out.extend((0..z.stored).map(|i| {
            let c = own.get(i).copied().unwrap_or(Rgb::BLACK);
            wire(c, z.red_first)
        }));
    }
    out
}

/// The zone stream's colours for zones 00 to 07: each zone's LEDs averaged (in
/// this mode Candela's engine already gives a zone one colour), black for a zone
/// without LEDs and for the zones the board doesn't have (4.4).
pub(crate) fn zone_colours(zones: &[Zone], colors: &[Rgb]) -> [[u8; 3]; ZONES] {
    let mut out = [[0u8; 3]; ZONES];
    let mut at = 0;
    for z in zones {
        let own = colors.get(at..at + z.info.led_count).unwrap_or(&[]);
        at += z.info.led_count;
        out[z.id] = wire(average(own), z.red_first);
    }
    out
}

/// The average of `colors`, rounded; black for none.
fn average(colors: &[Rgb]) -> Rgb {
    if colors.is_empty() {
        return Rgb::BLACK;
    }
    let n = colors.len() as u32;
    let mean = |f: fn(&Rgb) -> u8| -> u8 {
        let sum: u32 = colors.iter().map(|c| u32::from(f(c))).sum();
        ((sum + n / 2) / n) as u8
    };
    Rgb::new(mean(|c| c.r), mean(|c| c.g), mean(|c| c.b))
}
