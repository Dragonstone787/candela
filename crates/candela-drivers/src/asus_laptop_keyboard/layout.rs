//! Which slot of a per-key frame lights what, by model family (section 9.2 of
//! `docs/protocols/asus-laptop.md`). The positions are Candela's own, in key
//! widths: the description gives rows and orders.

use super::boards::{Areas, Laptop};
use super::messages::REAR;
use candela_core::{ZoneInfo, ZoneLayout};

/// A family of keyboards with the same keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Family {
    Strix15,
    Strix2019,
    Scar15,
    Scar15Of2021,
    Strix16,
    Strix17,
    Strix18,
    Zephyrus,
}

use Family::{Scar15, Scar15Of2021, Strix15, Strix16, Strix17, Strix18, Strix2019, Zephyrus};

pub(super) const FAMILIES: [(&str, Family); 8] = [
    ("Strix 15", Strix15),
    ("Strix 2019", Strix2019),
    ("SCAR 15", Scar15),
    ("SCAR 15 (2021)", Scar15Of2021),
    ("Strix 16", Strix16),
    ("Strix 17", Strix17),
    ("Strix 18", Strix18),
    ("Zephyrus", Zephyrus),
];

/// The families by model name; the first that fits counts.
const MODELS: &[(&str, Family)] = &[
    ("G814", Strix18),
    ("G815", Strix18),
    ("G834", Strix18),
    ("G835", Strix18),
    ("G614", Strix16),
    ("G615", Strix16),
    ("G634", Strix16),
    ("G635", Strix16),
    ("G533Q", Scar15Of2021),
    ("G533", Scar15),
    ("G713", Strix17),
    ("G733P", Strix17),
    ("GX502", Strix2019),
    ("G532", Strix2019),
    ("G531", Strix2019),
    ("GL531", Strix2019),
    ("G731", Strix2019),
    ("G512", Strix2019),
    ("GX531", Zephyrus),
    ("GX550", Zephyrus),
    ("GX551", Zephyrus),
    ("GX650", Zephyrus),
    ("GX701", Zephyrus),
];

impl Family {
    /// By the laptop's name; the 15-inch Strix's keys where it says nothing.
    pub(super) fn of(laptop: &Laptop) -> Self {
        MODELS
            .iter()
            .find(|m| laptop.named(m.0))
            .map_or(Strix15, |m| m.1)
    }

    /// The light bar's slots, left to right.
    fn bar(self) -> &'static [u8] {
        match self {
            Strix15 | Scar15 | Scar15Of2021 | Strix17 => &[174, 173, 172, 171, 170, 169],
            Strix16 => &[173, 172, 170, 169],
            Strix18 => &[176, 174, 173, 172, 171, 170, 169, 177],
            Strix2019 | Zephyrus => &[],
        }
    }

    /// Whether its ISO keyboards are described: the others are drawn as ANSI.
    pub(super) fn knows_iso(self) -> bool {
        matches!(self, Strix16 | Strix18 | Zephyrus)
    }
}

/// Where one LED of Candela's frame goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Place {
    Slot(u8),
    /// An LED of the rear strip, from 0.
    Rear(u8),
}

#[derive(Default)]
struct Board(Vec<(u8, String, (f32, f32))>);

impl Board {
    fn put(&mut self, slot: u8, name: &str, x: f32, y: f32) {
        self.0.push((slot, name.to_string(), (x, y)));
    }

    /// Keys next to each other whose slots count up from `first`.
    fn row(&mut self, first: u8, names: &[&str], x: f32, y: f32) {
        for (i, name) in names.iter().enumerate() {
            self.put(first + i as u8, name, x + i as f32, y);
        }
    }

    /// One wide key with several LEDs, `step` apart.
    fn wide(&mut self, first: u8, count: u8, name: &str, x: f32, step: f32, y: f32) {
        for i in 0..count {
            let name = match i {
                0 => name.to_string(),
                i => format!("{name} ({})", i + 1),
            };
            self.put(first + i, &name, x + f32::from(i) * step, y);
        }
    }
}

const MEDIA: f32 = 0.0;
const FUNCTION: f32 = 0.8;
const NUMBERS: f32 = 1.8;
const TOP: f32 = 2.8;
const HOME: f32 = 3.8;
const BOTTOM: f32 = 4.8;
const SPACE: f32 = 5.8;
/// The column right of the keys, and the number pad's first.
const COLUMN: f32 = 15.5;

fn keys(family: Family, iso: bool) -> Vec<(u8, String, (f32, f32))> {
    let mut b = Board::default();
    let with_pad = matches!(family, Strix17 | Strix18);
    if family != Zephyrus {
        let media = ["Volume down", "Volume up", "Mic mute", "Fan", "ROG"];
        b.row(2, &media, 2.0, MEDIA);
    }

    b.put(21, "Esc", 0.0, FUNCTION);
    b.row(23, &["F1", "F2", "F3", "F4"], 1.6, FUNCTION);
    b.row(28, &["F5", "F6", "F7", "F8"], 6.0, FUNCTION);
    b.row(33, &["F9", "F10", "F11", "F12"], 10.4, FUNCTION);
    if with_pad {
        let end = ["Delete", "Pause", "Print Screen", "Home"];
        b.row(38, &end, COLUMN, FUNCTION);
    } else {
        b.put(37, "Delete", 14.4, FUNCTION);
    }
    if family == Zephyrus {
        // The two keys at 39 and 40 have no names in the description.
        b.row(38, &["ROG", "Key 39", "Key 40"], COLUMN, FUNCTION);
    }

    let numbers = [
        "`", "1", "2", "3", "4", "5", "6", "7", "8", "9", "0", "-", "=",
    ];
    b.row(42, &numbers, 0.0, NUMBERS);
    b.wide(55, 3, "Backspace", 13.0, 0.5, NUMBERS);

    b.put(63, "Tab", 0.2, TOP);
    let top = ["Q", "W", "E", "R", "T", "Y", "U", "I", "O", "P", "[", "]"];
    b.row(64, &top, 1.5, TOP);
    let backslash = if iso { "# (ISO)" } else { "\\" };
    let at = if family == Scar15Of2021 { 78 } else { 76 };
    b.put(at, backslash, 13.7, TOP);

    b.put(84, "Caps Lock", 0.3, HOME);
    let home = ["A", "S", "D", "F", "G", "H", "J", "K", "L", ";", "'"];
    b.row(85, &home, 1.75, HOME);
    b.wide(97, 3, "Enter", 13.0, 0.5, HOME);

    let right_shift = match family {
        Strix15 | Strix2019 | Strix17 | Zephyrus => 4,
        Scar15 | Scar15Of2021 | Strix16 | Strix18 => 3,
    };
    b.put(105, "Left Shift", if iso { 0.2 } else { 0.6 }, BOTTOM);
    if iso {
        b.put(106, "\\ (ISO)", 1.25, BOTTOM);
    }
    let bottom = ["Z", "X", "C", "V", "B", "N", "M", ",", ".", "/"];
    b.row(107, &bottom, 2.25, BOTTOM);
    b.wide(117, right_shift, "Right Shift", 12.25, 0.5, BOTTOM);

    b.row(
        126,
        &["Left Ctrl", "Fn", "Left Win", "Left Alt"],
        0.0,
        SPACE,
    );
    b.wide(130, 5, "Space", 4.5, 1.0, SPACE);
    b.put(135, "Right Alt", 9.7, SPACE);
    let right_ctrl = if family == Zephyrus { 138 } else { 137 };
    b.put(right_ctrl, "Right Ctrl", 11.7, SPACE);
    let print = match family {
        Strix15 | Strix2019 | Scar15Of2021 | Strix16 | Strix18 => Some(136),
        Scar15 => Some(142),
        Strix17 | Zephyrus => None,
    };
    if let Some(slot) = print {
        // The Strix 18's tables give the key twice (question 42).
        let name = if with_pad {
            "Print Screen (space row)"
        } else {
            "Print Screen"
        };
        b.put(slot, name, 10.7, SPACE);
    }
    // Left, up, down, right; up is in the row above beside a short Shift, else
    // over Down.
    let (left, up, down, right) = match family {
        Strix15 | Strix2019 | Scar15 | Strix17 => (159, 139, 160, 161),
        Scar15Of2021 | Strix16 => (140, 120, 141, 142),
        Strix18 => (141, 121, 142, 143),
        Zephyrus => (159, 140, 160, 161),
    };
    let up_y = if right_shift == 3 {
        BOTTOM
    } else {
        SPACE - 0.25
    };
    b.put(left, "Left", 12.8, SPACE);
    b.put(up, "Up", 13.8, up_y);
    b.put(down, "Down", 13.8, SPACE + 0.25);
    b.put(right, "Right", 14.8, SPACE);
    if matches!(family, Strix15 | Strix2019) {
        b.put(142, "Right Fn", COLUMN + 0.3, SPACE);
    }

    if with_pad {
        let mut pad = |first, names: &[&str], y| b.row(first, names, COLUMN, y);
        pad(59, &["Num Lock", "KP /", "KP *", "KP -"], NUMBERS);
        pad(80, &["KP 7", "KP 8", "KP 9", "KP +"], TOP);
        pad(101, &["KP 4", "KP 5", "KP 6"], HOME);
        pad(122, &["KP 1", "KP 2", "KP 3", "KP Enter"], BOTTOM);
        b.put(144, "KP 0", COLUMN + 0.5, SPACE + 0.25);
        b.put(145, "KP .", COLUMN + 2.0, SPACE + 0.25);
    } else if family != Zephyrus {
        let column = if family == Strix2019 {
            ["Home", "Page Up", "Page Down", "End"]
        } else {
            ["Play", "Stop", "Previous", "Next"]
        };
        for ((slot, name), y) in [58, 79, 100, 121]
            .into_iter()
            .zip(column)
            .zip([NUMBERS, TOP, HOME, BOTTOM])
        {
            b.put(slot, name, COLUMN, y);
        }
    }
    b.0
}

/// A per-key keyboard as Candela sees it: its zones, and where each LED goes.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Layout {
    pub zones: Vec<ZoneInfo>,
    pub places: Vec<Place>,
}

impl Layout {
    pub(super) fn per_key(family: Family, iso: bool, areas: Areas) -> Self {
        let mut keys = keys(family, iso && family.knows_iso());
        keys.sort_by(|(_, _, a), (_, _, b)| a.1.total_cmp(&b.1).then(a.0.total_cmp(&b.0)));
        let far = |axis: usize| {
            keys.iter()
                .map(|k| [k.2.0, k.2.1][axis])
                .fold(1.0, f32::max)
        };
        let (width, height) = (far(0), far(1));
        let points = keys
            .iter()
            .map(|k| [k.2.0 / width, k.2.1 / height])
            .collect();
        let mut zone = ZoneInfo::new("Keys", keys.len(), ZoneLayout::Points { points });
        zone.led_names = keys.iter().map(|k| k.1.clone()).collect();
        let mut layout = Self {
            zones: vec![zone],
            places: keys.iter().map(|k| Place::Slot(k.0)).collect(),
        };
        let bar = family.bar();
        // Not told: as the family is drawn (section 14, question 32).
        let has_bar = areas.bar.unwrap_or(true);
        layout.part("Light bar", if has_bar { bar } else { &[] });
        if family == Zephyrus {
            layout.part("Top strips", &[0, 19]);
        }
        layout.part("Logo", if areas.logo { &[167] } else { &[] });
        let in_bar = has_bar && bar.contains(&176);
        layout.part(
            "Lid edges",
            if areas.lid && !in_bar {
                &[176, 177]
            } else {
                &[]
            },
        );
        if areas.rear {
            // Which end its first LED sits at isn't known (question 3).
            layout
                .zones
                .push(ZoneInfo::new("Rear glow", REAR, ZoneLayout::Linear));
            layout.places.extend((0..REAR as u8).map(Place::Rear));
        }
        layout
    }

    fn part(&mut self, name: &str, slots: &[u8]) {
        let layout = match slots.len() {
            0 => return,
            1 => ZoneLayout::Single,
            _ => ZoneLayout::Linear,
        };
        self.zones.push(ZoneInfo::new(name, slots.len(), layout));
        self.places.extend(slots.iter().map(|&s| Place::Slot(s)));
    }
}

/// The four zones of a keyboard, with its light bar.
pub(super) fn four_zones(bar: bool) -> Vec<ZoneInfo> {
    let mut keys = ZoneInfo::new("Keyboard", 4, ZoneLayout::Linear);
    keys.led_names = ["Left", "Centre left", "Centre right", "Right"]
        .map(String::from)
        .to_vec();
    let mut zones = vec![keys];
    if bar {
        zones.push(ZoneInfo::new("Light bar", 6, ZoneLayout::Linear));
    }
    zones
}
