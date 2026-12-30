//! Key ids of feature 0x8081, what they light and where, and the places of zone
//! and cluster LEDs (section 9 of `docs/protocols/logitech-hidpp.md`).
//!
//! Keyboards are drawn on Candela's existing keyboard geometry (the full-size
//! board of [`candela_core::products::keychron`], ANSI or ISO), keyed by key name;
//! the ids a board reports say which keys it has. The places of G-keys, the logo
//! and the media keys are the description's recollection of the products, not a
//! measurement.

use candela_core::products::keychron::{self, Layout};

/// Key ids from presence bitmap page `page` (bytes 6 to 19 of 0x8081 function
/// 0's reply): page p covers ids 112·p to 112·p + 111, low bit first. Every
/// device reports ids 0 and 255, which are never keys.
pub(super) fn present(page: u8, bitmap: &[u8]) -> Vec<u8> {
    let base = 112 * u16::from(page);
    let mut ids = Vec::new();
    for (byte, bits) in (0u16..).zip(bitmap) {
        for bit in 0..8u16 {
            let id = base + byte * 8 + bit;
            if bits & (1 << bit) != 0 && (1..=254).contains(&id) {
                ids.push(id as u8);
            }
        }
    }
    ids
}

/// The id of the key with HID keyboard usage `usage` (section 9): usage − 3 for
/// 0x04 to 0x65, usage − 120 for the modifiers 0xE0 to 0xE7.
#[cfg(test)]
pub(super) fn id_of_usage(usage: u8) -> Option<u8> {
    match usage {
        0x04..=0x65 => Some(usage - 3),
        0xE0..=0xE7 => Some(usage - 120),
        _ => None,
    }
}

/// The name this driver gives the key with HID keyboard usage `usage` (the ids
/// of section 9: usage − 3, or usage − 120 for the modifiers), for G HUB’s
/// per-key pictures in the lighting import; `None` for a usage without a key
/// id.
pub fn name_of_usage(usage: u16) -> Option<String> {
    let id = match usage {
        0x04..=0x65 => usage - 3,
        0xE0..=0xE7 => usage - 120,
        _ => return None,
    };
    Some(name(id as u8))
}

/// What key `id` is called.
pub(super) fn name(id: u8) -> String {
    let fixed = match id {
        1..=26 => return char::from(b'A' + id - 1).to_string(),
        27..=35 => return char::from(b'1' + id - 27).to_string(),
        55..=66 => return format!("F{}", id - 54),
        86..=94 => return format!("KP {}", id - 85),
        180..=188 => return format!("G{}", id - 179),
        36 => "0",
        37 => "Enter",
        38 => "Esc",
        39 => "Backspace",
        40 => "Tab",
        41 => "Space",
        42 => "-",
        43 => "=",
        44 => "[",
        45 => "]",
        46 => "\\",
        47 => "#",
        48 => ";",
        49 => "'",
        50 => "`",
        51 => ",",
        52 => ".",
        53 => "/",
        54 => "Caps Lock",
        67 => "Print Screen",
        68 => "Scroll Lock",
        69 => "Pause",
        70 => "Ins",
        71 => "Home",
        72 => "PgUp",
        73 => "Del",
        74 => "End",
        75 => "PgDn",
        76 => "Right",
        77 => "Left",
        78 => "Down",
        79 => "Up",
        80 => "NumLock",
        81 => "KP /",
        82 => "KP *",
        83 => "KP -",
        84 => "KP +",
        85 => "KP Enter",
        95 => "KP 0",
        96 => "KP .",
        97 => "\\ (ISO)",
        98 => "Menu",
        99 => "Ro",
        100 => "Kana",
        101 => "Yen",
        102 => "Henkan",
        103 => "Muhenkan",
        104 => "Left Ctrl",
        105 => "Left Shift",
        106 => "Left Alt",
        107 => "Left Win",
        108 => "Right Ctrl",
        109 => "Right Shift",
        110 => "Right Alt",
        111 => "Right Win",
        153 => "Lighting",
        155 => "Play/Pause",
        156 => "Mute",
        157 => "Next track",
        158 => "Previous track",
        210 => "Logo",
        _ => return format!("LED {id}"),
    };
    fixed.to_string()
}

/// The key of the keyboard geometry that sits where key `id` (called `name`) does:
/// the same name, but for the keys the Q6's table names after its own functions.
fn cell(id: u8, name: &str) -> &str {
    match id {
        67 => "Print",
        68 => "Cortana",
        69 => "RGB Mod+",
        98 => "Fn (MO)",
        _ => name,
    }
}

/// The light strip some boards have (section 16.4). Their ids overlap with other
/// boards' G keys and with each other's, so the ids a board reports say which it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Strip {
    None,
    /// G713 and G715: 17 LEDs round the sides and the front, ids 160 to 176.
    Edge,
    /// G512 X: this many LEDs along the front edge, left to right, from id 160.
    Front(u8),
    /// G316 X: 30 LEDs above the keys, left to right, ids 160 to 179, 212 to 221.
    Above,
}

const STRIP_FIRST: u8 = 160;
const EDGE_LEDS: u8 = 17;
/// The G512 X 75's bar, whose board has its own right-hand key column.
const FRONT_75: u8 = 33;

impl Strip {
    fn of(ids: &[u8]) -> Self {
        let run = (STRIP_FIRST..=198)
            .take_while(|id| ids.contains(id))
            .count() as u8;
        match run {
            0 => Strip::None,
            _ if ids.contains(&212) => Strip::Above,
            1..=EDGE_LEDS => Strip::Edge,
            n => Strip::Front(n),
        }
    }

    /// Which of the strip's LEDs `id` is, from 0, and how many it has.
    fn led(self, id: u8) -> Option<(u8, u8)> {
        let n = match self {
            Strip::None => return None,
            Strip::Edge => EDGE_LEDS,
            Strip::Front(n) => n,
            Strip::Above => match id {
                160..=179 => return Some((id - STRIP_FIRST, 30)),
                212..=221 => return Some((id - 212 + 20, 30)),
                _ => return None,
            },
        };
        (STRIP_FIRST..STRIP_FIRST + n)
            .contains(&id)
            .then(|| (id - STRIP_FIRST, n))
    }

    /// The top-left corner of LED `k` of `n`, in key units, on a board whose keys
    /// fill `x0, y0, x1, y1`.
    fn place(self, k: u8, n: u8, [x0, y0, x1, y1]: [f32; 4]) -> [f32; 2] {
        let along = |k: u8, n: u8, a: f32, b: f32| a + (b - a) * f32::from(k) / f32::from(n - 1);
        match self {
            Strip::Above => [along(k, n, x0, x1 - 1.0), y0 - 1.0],
            // Top left, down the left side, the front from left to right, up the
            // right side.
            Strip::Edge => match k {
                0..=4 => [x0 - 1.0, along(k, 5, y0, y1)],
                5..=11 => [along(k - 4, 9, x0 - 1.0, x1), y1],
                _ => [x1, along(k - 12, 5, y1, y0)],
            },
            Strip::None | Strip::Front(_) => [along(k, n, x0, x1 - 1.0), y1],
        }
    }
}

/// Whether the media and lighting buttons' ids are 3 lower than the G915's, as on
/// the PRO X TKL, its RAPID version, the G713 and G715 (section 16.4).
fn lowered(ids: &[u8]) -> bool {
    ids.contains(&150) && !ids.contains(&158)
}

/// The id key `id` has on the G915, whose names and places [`name`] and [`extra`]
/// give.
fn as_g915(id: u8, lowered: bool) -> u8 {
    match id {
        150 | 152..=155 if lowered => id + 3,
        _ => id,
    }
}

/// The top-left corner, in key units from Esc, of a key outside the standard
/// layout: G1 to G5 in a column left of the main block, the logo above its left
/// edge with G6 to G9 next to it, the lighting button and media keys above the
/// numeric keypad, or at the top right of a tenkeyless board.
fn extra(id: u8, tenkeyless: bool) -> Option<[f32; 2]> {
    match id {
        180..=184 => Some([-1.5, 1.25 + f32::from(id - 180)]),
        185..=188 => Some([1.25 + f32::from(id - 185), -1.25]),
        210 => Some([0.0, -1.25]),
        153 | 155..=158 => {
            let order = [153, 158, 155, 157, 156];
            let k = order.iter().position(|&o| o == id)? as f32;
            let first = if tenkeyless { 13.25 } else { 17.5 };
            Some([first + k, -1.25])
        }
        _ => None,
    }
}

/// Names and places (0..=1 in the board's box) of a keyboard's keys `ids`, in that
/// order. ISO when the ISO key next to left Shift is there. Keys without a known
/// place (the Japanese keys 99 to 103 and 254 among them) go along the bottom edge.
pub(super) fn keyboard(ids: &[u8]) -> (Vec<String>, Vec<[f32; 2]>) {
    let layout = if ids.contains(&97) {
        Layout::Iso
    } else {
        Layout::Ansi
    };
    let table = keychron::keys(layout);
    let tenkeyless = !ids.iter().any(|id| (80..=96).contains(id));
    let strip = Strip::of(ids);
    let lowered = lowered(ids);
    let names: Vec<String> = ids
        .iter()
        .map(|&id| match (strip, strip.led(id)) {
            (Strip::Edge, Some((k, _))) => format!("Edge light {}", k + 1),
            (_, Some((k, _))) => format!("Light bar {}", k + 1),
            _ => name(as_g915(id, lowered)),
        })
        .collect();
    let column = |id: u8| {
        // The G512 X 75's right-hand column, from the top down.
        let k = [73, 67, 72, 75].iter().position(|&k| k == id)?;
        (strip == Strip::Front(FRONT_75)).then_some([15.25, [0.0, 1.25, 2.25, 3.25][k]])
    };
    let mut rects: Vec<Option<[f32; 4]>> = ids
        .iter()
        .zip(&names)
        .map(|(&id, n)| match column(id).or_else(|| extra(as_g915(id, lowered), tenkeyless)) {
            _ if strip.led(id).is_some() => None,
            Some([x, y]) => Some([x, y, 1.0, 1.0]),
            None => {
                let cell = cell(id, n);
                table
                    .iter()
                    .find(|k| k.name == cell)
                    .map(|k| [k.x, k.y, k.w, k.h])
            }
        })
        .collect();
    // The strip goes round the keys.
    if strip != Strip::None && rects.iter().any(Option::is_some) {
        let keys = bounds(&rects);
        for (&id, rect) in ids.iter().zip(&mut rects) {
            if let Some((k, n)) = strip.led(id) {
                let [x, y] = strip.place(k, n, keys);
                *rect = Some([x, y, 1.0, 1.0]);
            }
        }
    }
    (names, normalise(&rects))
}

/// The box round `rects`: left, top, right, bottom.
fn bounds(rects: &[Option<[f32; 4]>]) -> [f32; 4] {
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for [x, y, w, h] in rects.iter().flatten() {
        x0 = x0.min(*x);
        y0 = y0.min(*y);
        x1 = x1.max(x + w);
        y1 = y1.max(y + h);
    }
    [x0, y0, x1, y1]
}

/// Centres of `rects` (key units) in their bounding box; missing ones along the
/// bottom edge.
fn normalise(rects: &[Option<[f32; 4]>]) -> Vec<[f32; 2]> {
    let [x0, y0, x1, y1] = bounds(rects);
    let (w, h) = ((x1 - x0).max(1.0), (y1 - y0).max(1.0));
    let missing = rects.iter().filter(|r| r.is_none()).count();
    let mut k = 0;
    rects
        .iter()
        .map(|r| match r {
            Some([x, y, rw, rh]) => [(x + rw / 2.0 - x0) / w, (y + rh / 2.0 - y0) / h],
            None => {
                k += 1;
                [k as f32 / (missing + 1) as f32, 1.0]
            }
        })
        .collect()
}

/// `n` places in a row, left to right.
fn row(n: usize) -> Vec<[f32; 2]> {
    (0..n).map(|i| [(i as f32 + 0.5) / n as f32, 0.5]).collect()
}

/// Names and places of a per-key mouse's LEDs `ids` (section 9): the G203
/// LIGHTSYNC's strip of 3 (the G705's too: left, bottom centre, right), the G502 X PLUS's 8 as one source draws them (not
/// confirmed), any other set in a row.
pub(super) fn mouse(ids: &[u8]) -> (Vec<String>, Vec<[f32; 2]>) {
    match ids {
        [1, 2, 3] => (
            vec!["Left".into(), "Centre".into(), "Right".into()],
            vec![[0.2, 0.5], [0.5, 0.5], [0.8, 0.5]],
        ),
        [1, 2, 3, 4, 5, 6, 7, 8] => {
            // Id 3 top left, 2 top right, 4 8 7 6 5 across the middle, 1 lower right.
            let places = [
                [0.75, 0.85],
                [0.75, 0.15],
                [0.25, 0.15],
                [0.1, 0.5],
                [0.9, 0.5],
                [0.7, 0.5],
                [0.5, 0.5],
                [0.3, 0.5],
            ];
            (
                ids.iter().map(|id| format!("LED {id}")).collect(),
                places.to_vec(),
            )
        }
        _ => (
            ids.iter().map(|id| format!("LED {id}")).collect(),
            row(ids.len()),
        ),
    }
}

/// What a zone or cluster with location code `code` is called (section 4.5).
fn location_name(code: u16) -> String {
    match code {
        1 => "Main".into(),
        2 => "Logo".into(),
        3 => "Left edge".into(),
        4 => "Right edge".into(),
        5 => "Whole device".into(),
        6..=11 => format!("Part {}", code - 5),
        _ => format!("Zone {code}"),
    }
}

/// Where a zone with location code `code` sits on the device's box.
fn location_place(code: u16) -> Option<[f32; 2]> {
    match code {
        1 => Some([0.5, 0.4]),
        2 => Some([0.5, 0.75]),
        3 => Some([0.1, 0.5]),
        4 => Some([0.9, 0.5]),
        5 => Some([0.5, 0.5]),
        6..=11 => Some([(f32::from(code - 6) + 0.5) / 6.0, 0.5]),
        _ => None,
    }
}

/// Names and places of a zone device's LEDs from their location codes. The G560's
/// four lamps are front left, front right, rear left and rear right (one source).
/// Zones that share a code, or have none Candela knows, go in a row in zone order.
pub(super) fn spots(locations: &[u16], speaker: bool) -> (Vec<String>, Vec<[f32; 2]>) {
    if speaker && locations.len() == 4 {
        let names = ["Front left", "Front right", "Rear left", "Rear right"];
        let places = [[0.25, 0.75], [0.75, 0.75], [0.25, 0.25], [0.75, 0.25]];
        return (
            names.iter().map(|n| n.to_string()).collect(),
            places.to_vec(),
        );
    }
    let distinct = locations
        .iter()
        .enumerate()
        .all(|(i, c)| !locations[..i].contains(c) && location_place(*c).is_some());
    if distinct {
        let names = locations.iter().map(|&c| location_name(c)).collect();
        let places = locations
            .iter()
            .filter_map(|&c| location_place(c))
            .collect();
        return (names, places);
    }
    let names = locations
        .iter()
        .enumerate()
        .map(|(i, &c)| format!("{} {}", location_name(c), i + 1))
        .collect();
    (names, row(locations.len()))
}
