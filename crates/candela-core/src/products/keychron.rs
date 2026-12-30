//! Keychron Q6 HE 8K: a full-size magnetic-switch keyboard with one south-facing RGB
//! LED under every key and none under the knob, 446 × 137 mm [src: Keychron].
//!
//! Key positions and names are the ANSI board's (`3434:1060`, matrix 6 × 22), keyed by
//! matrix cell, in key units of 19.05 mm from the top-left of the key field; the
//! bezel is assumed even all round. The keyboard itself says which LED is under
//! each cell (Keychron's `A8 06`), so the driver places LEDs by cell; the demo uses
//! the wireless Q6 HE's order (row by row, left to right), the likely one [guess].
//! The ISO board (`1061`) is the ANSI one with ISO's keys [guess from the wireless
//! Q6 HE ISO]; there is no table for JIS (`1062`).

use super::catalog::Q6_HE_8K;
use super::drawing::{LedSpec, Model, ModelBuilder, PathRole, ProductModel, ZoneSpec};
use super::svg::Path;

pub const CASE_W: f32 = 446.0;
pub const CASE_H: f32 = 137.0;
/// Millimetres per key unit.
pub const U: f32 = 19.05;
/// The key field in key units.
pub const FIELD_U: [f32; 2] = [22.5, 6.25];
/// Bezels, assumed even: (446 − 22.5 u) / 2 and (137 − 6.25 u) / 2.
pub const BEZEL: [f32; 2] = [(CASE_W - FIELD_U[0] * U) / 2.0, (CASE_H - FIELD_U[1] * U) / 2.0];
/// The knob's matrix cell (it has no LED).
pub const KNOB: (u8, u8) = (0, 13);
/// Rows of the matrix.
pub const ROWS: u8 = 6;
pub const ANSI_PID: u16 = 0x1060;
pub const ISO_PID: u16 = 0x1061;

/// One key: matrix cell, name and rectangle in key units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Key {
    pub row: u8,
    pub col: u8,
    pub name: &'static str,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

const fn key(row: u8, col: u8, name: &'static str, x: f32, y: f32, w: f32, h: f32) -> Key {
    Key { row, col, name, x, y, w, h }
}

/// The ANSI board's keys and the knob, row by row.
pub const ANSI: [Key; 109] = [
        key(0, 0, "Esc", 0.0, 0.0, 1.0, 1.0),
        key(0, 1, "F1", 1.25, 0.0, 1.0, 1.0),
        key(0, 2, "F2", 2.25, 0.0, 1.0, 1.0),
        key(0, 3, "F3", 3.25, 0.0, 1.0, 1.0),
        key(0, 4, "F4", 4.25, 0.0, 1.0, 1.0),
        key(0, 5, "F5", 5.5, 0.0, 1.0, 1.0),
        key(0, 6, "F6", 6.5, 0.0, 1.0, 1.0),
        key(0, 7, "F7", 7.5, 0.0, 1.0, 1.0),
        key(0, 8, "F8", 8.5, 0.0, 1.0, 1.0),
        key(0, 9, "F9", 9.75, 0.0, 1.0, 1.0),
        key(0, 10, "F10", 10.75, 0.0, 1.0, 1.0),
        key(0, 11, "F11", 11.75, 0.0, 1.0, 1.0),
        key(0, 12, "F12", 12.75, 0.0, 1.0, 1.0),
        key(0, 13, "Knob", 14.0, 0.0, 1.0, 1.0),
        key(0, 14, "Print", 15.25, 0.0, 1.0, 1.0),
        key(0, 15, "Cortana", 16.25, 0.0, 1.0, 1.0),
        key(0, 16, "RGB Mod+", 17.25, 0.0, 1.0, 1.0),
        key(0, 17, "F13", 18.5, 0.0, 1.0, 1.0),
        key(0, 18, "F14", 19.5, 0.0, 1.0, 1.0),
        key(0, 19, "F15", 20.5, 0.0, 1.0, 1.0),
        key(0, 20, "F16", 21.5, 0.0, 1.0, 1.0),
        key(1, 0, "`", 0.0, 1.25, 1.0, 1.0),
        key(1, 1, "1", 1.0, 1.25, 1.0, 1.0),
        key(1, 2, "2", 2.0, 1.25, 1.0, 1.0),
        key(1, 3, "3", 3.0, 1.25, 1.0, 1.0),
        key(1, 4, "4", 4.0, 1.25, 1.0, 1.0),
        key(1, 5, "5", 5.0, 1.25, 1.0, 1.0),
        key(1, 6, "6", 6.0, 1.25, 1.0, 1.0),
        key(1, 7, "7", 7.0, 1.25, 1.0, 1.0),
        key(1, 8, "8", 8.0, 1.25, 1.0, 1.0),
        key(1, 9, "9", 9.0, 1.25, 1.0, 1.0),
        key(1, 10, "0", 10.0, 1.25, 1.0, 1.0),
        key(1, 11, "-", 11.0, 1.25, 1.0, 1.0),
        key(1, 12, "=", 12.0, 1.25, 1.0, 1.0),
        key(1, 13, "Backspace", 13.0, 1.25, 2.0, 1.0),
        key(1, 14, "Ins", 15.25, 1.25, 1.0, 1.0),
        key(1, 15, "Home", 16.25, 1.25, 1.0, 1.0),
        key(1, 16, "PgUp", 17.25, 1.25, 1.0, 1.0),
        key(1, 17, "NumLock", 18.5, 1.25, 1.0, 1.0),
        key(1, 18, "KP /", 19.5, 1.25, 1.0, 1.0),
        key(1, 19, "KP *", 20.5, 1.25, 1.0, 1.0),
        key(1, 20, "KP -", 21.5, 1.25, 1.0, 1.0),
        key(2, 0, "Tab", 0.0, 2.25, 1.5, 1.0),
        key(2, 1, "Q", 1.5, 2.25, 1.0, 1.0),
        key(2, 2, "W", 2.5, 2.25, 1.0, 1.0),
        key(2, 3, "E", 3.5, 2.25, 1.0, 1.0),
        key(2, 4, "R", 4.5, 2.25, 1.0, 1.0),
        key(2, 5, "T", 5.5, 2.25, 1.0, 1.0),
        key(2, 6, "Y", 6.5, 2.25, 1.0, 1.0),
        key(2, 7, "U", 7.5, 2.25, 1.0, 1.0),
        key(2, 8, "I", 8.5, 2.25, 1.0, 1.0),
        key(2, 9, "O", 9.5, 2.25, 1.0, 1.0),
        key(2, 10, "P", 10.5, 2.25, 1.0, 1.0),
        key(2, 11, "[", 11.5, 2.25, 1.0, 1.0),
        key(2, 12, "]", 12.5, 2.25, 1.0, 1.0),
        key(2, 13, "\\", 13.5, 2.25, 1.5, 1.0),
        key(2, 14, "Del", 15.25, 2.25, 1.0, 1.0),
        key(2, 15, "End", 16.25, 2.25, 1.0, 1.0),
        key(2, 16, "PgDn", 17.25, 2.25, 1.0, 1.0),
        key(2, 17, "KP 7", 18.5, 2.25, 1.0, 1.0),
        key(2, 18, "KP 8", 19.5, 2.25, 1.0, 1.0),
        key(2, 19, "KP 9", 20.5, 2.25, 1.0, 1.0),
        key(2, 20, "KP +", 21.5, 2.25, 1.0, 2.0),
        key(3, 0, "Caps Lock", 0.0, 3.25, 1.75, 1.0),
        key(3, 1, "A", 1.75, 3.25, 1.0, 1.0),
        key(3, 2, "S", 2.75, 3.25, 1.0, 1.0),
        key(3, 3, "D", 3.75, 3.25, 1.0, 1.0),
        key(3, 4, "F", 4.75, 3.25, 1.0, 1.0),
        key(3, 5, "G", 5.75, 3.25, 1.0, 1.0),
        key(3, 6, "H", 6.75, 3.25, 1.0, 1.0),
        key(3, 7, "J", 7.75, 3.25, 1.0, 1.0),
        key(3, 8, "K", 8.75, 3.25, 1.0, 1.0),
        key(3, 9, "L", 9.75, 3.25, 1.0, 1.0),
        key(3, 10, ";", 10.75, 3.25, 1.0, 1.0),
        key(3, 11, "'", 11.75, 3.25, 1.0, 1.0),
        key(3, 12, "Enter", 12.75, 3.25, 2.25, 1.0),
        key(3, 17, "KP 4", 18.5, 3.25, 1.0, 1.0),
        key(3, 18, "KP 5", 19.5, 3.25, 1.0, 1.0),
        key(3, 19, "KP 6", 20.5, 3.25, 1.0, 1.0),
        key(4, 0, "Left Shift", 0.0, 4.25, 2.25, 1.0),
        key(4, 2, "Z", 2.25, 4.25, 1.0, 1.0),
        key(4, 3, "X", 3.25, 4.25, 1.0, 1.0),
        key(4, 4, "C", 4.25, 4.25, 1.0, 1.0),
        key(4, 5, "V", 5.25, 4.25, 1.0, 1.0),
        key(4, 6, "B", 6.25, 4.25, 1.0, 1.0),
        key(4, 7, "N", 7.25, 4.25, 1.0, 1.0),
        key(4, 8, "M", 8.25, 4.25, 1.0, 1.0),
        key(4, 9, ",", 9.25, 4.25, 1.0, 1.0),
        key(4, 10, ".", 10.25, 4.25, 1.0, 1.0),
        key(4, 11, "/", 11.25, 4.25, 1.0, 1.0),
        key(4, 13, "Right Shift", 12.25, 4.25, 2.75, 1.0),
        key(4, 15, "Up", 16.25, 4.25, 1.0, 1.0),
        key(4, 17, "KP 1", 18.5, 4.25, 1.0, 1.0),
        key(4, 18, "KP 2", 19.5, 4.25, 1.0, 1.0),
        key(4, 19, "KP 3", 20.5, 4.25, 1.0, 1.0),
        key(4, 20, "KP Enter", 21.5, 4.25, 1.0, 2.0),
        key(5, 0, "Left Ctrl", 0.0, 5.25, 1.25, 1.0),
        key(5, 1, "Left Win", 1.25, 5.25, 1.25, 1.0),
        key(5, 2, "Left Alt", 2.5, 5.25, 1.25, 1.0),
        key(5, 6, "Space", 3.75, 5.25, 6.25, 1.0),
        key(5, 10, "Right Alt", 10.0, 5.25, 1.25, 1.0),
        key(5, 11, "Right Win", 11.25, 5.25, 1.25, 1.0),
        key(5, 12, "Fn (MO)", 12.5, 5.25, 1.25, 1.0),
        key(5, 13, "Right Ctrl", 13.75, 5.25, 1.25, 1.0),
        key(5, 14, "Left", 15.25, 5.25, 1.0, 1.0),
        key(5, 15, "Down", 16.25, 5.25, 1.0, 1.0),
        key(5, 16, "Right", 17.25, 5.25, 1.0, 1.0),
        key(5, 17, "KP 0", 18.5, 5.25, 2.0, 1.0),
        key(5, 18, "KP .", 20.5, 5.25, 1.0, 1.0),
];

/// Which key layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    Ansi,
    /// The ANSI table with ISO's keys [guess]: a 1.25 u left Shift and the key left
    /// of Z at (4,1), `#` at (3,12) and the ISO Enter at (2,13).
    Iso,
}

impl Layout {
    /// The layout of a Q6 HE 8K by USB product id; `None` without a table (JIS).
    pub fn for_pid(pid: u16) -> Option<Self> {
        match pid {
            ANSI_PID => Some(Layout::Ansi),
            ISO_PID => Some(Layout::Iso),
            _ => None,
        }
    }
}

/// The keys of `layout`, knob included.
pub fn keys(layout: Layout) -> Vec<Key> {
    let mut keys = ANSI.to_vec();
    if layout == Layout::Iso {
        for k in &mut keys {
            match (k.row, k.col) {
                (4, 0) => k.w = 1.25,
                (3, 12) => *k = key(3, 12, "#", 12.75, 3.25, 1.0, 1.0),
                (2, 13) => *k = key(2, 13, "Enter", 13.75, 2.25, 1.25, 2.0),
                _ => {}
            }
        }
        let at = keys.iter().position(|k| (k.row, k.col) == (4, 2)).unwrap_or(keys.len());
        keys.insert(at, key(4, 1, "\\ (ISO)", 1.25, 4.25, 1.0, 1.0));
    }
    keys
}

/// The likely LED order: every key but the knob, row by row, left to right.
pub fn row_major_cells(layout: Layout) -> Vec<(u8, u8)> {
    let mut cells: Vec<(u8, u8)> = keys(layout)
        .iter()
        .map(|k| (k.row, k.col))
        .filter(|c| *c != KNOB)
        .collect();
    cells.sort();
    cells
}

/// The keyboard with the matrix cell of each LED.
#[derive(Clone, Debug, PartialEq)]
pub struct Q6He8k {
    pub layout: Layout,
    /// For each LED, the matrix cell it is under; `None` when it is under no key in
    /// the table (drawn along the bottom edge).
    pub cells: Vec<Option<(u8, u8)>>,
}

impl Q6He8k {
    /// The likely LED order (the demo).
    pub fn guessed(layout: Layout) -> Self {
        Self {
            layout,
            cells: row_major_cells(layout).into_iter().map(Some).collect(),
        }
    }
}

impl ProductModel for Q6He8k {
    fn model(&self) -> Model {
        let mut b = ModelBuilder::new(Q6_HE_8K, [CASE_W, CASE_H]);
        b.variant(match self.layout {
            Layout::Ansi => "ANSI",
            Layout::Iso => "ISO (layout guessed)",
        });
        b.path(PathRole::Body, 1, Path::new().round_rect(0.0, 0.0, CASE_W, CASE_H, 6.0).build());
        let keys = keys(self.layout);
        let rect = |k: &Key| {
            let gap = 0.8;
            [BEZEL[0] + k.x * U + gap, BEZEL[1] + k.y * U + gap, k.w * U - 2.0 * gap, k.h * U - 2.0 * gap]
        };
        let mut caps = Path::new();
        for k in &keys {
            let [x, y, w, h] = rect(k);
            caps = if (k.row, k.col) == KNOB {
                caps.circle(x + w / 2.0, y + h / 2.0, w.min(h) / 2.0)
            } else {
                caps.round_rect(x, y, w, h, 1.8)
            };
        }
        b.path(PathRole::Detail, 2, caps.build());
        let missing = self.cells.iter().filter(|c| c.is_none_or(|c| !keys.iter().any(|k| (k.row, k.col) == c))).count();
        let mut k_missing = 0;
        let mut leds = Vec::with_capacity(self.cells.len());
        let mut names = Vec::with_capacity(self.cells.len());
        for (i, cell) in self.cells.iter().enumerate() {
            match cell.and_then(|c| keys.iter().find(|k| (k.row, k.col) == c)) {
                Some(k) => {
                    let [x, y, w, h] = rect(k);
                    leds.push(LedSpec::key(x + w / 2.0, y + h / 2.0, w, h));
                    names.push(k.name.to_string());
                }
                None => {
                    // An LED under no key in the table: along the bottom edge.
                    k_missing += 1;
                    let x = BEZEL[0] + k_missing as f32 / (missing + 1) as f32 * FIELD_U[0] * U;
                    leds.push(LedSpec::dot(x, CASE_H - BEZEL[1] / 2.0, 3.0));
                    names.push(format!("LED {}", i + 1));
                }
            }
        }
        b.zone(
            ZoneSpec::new("Keys", [BEZEL[0], BEZEL[1], FIELD_U[0] * U, FIELD_U[1] * U], leds)
                .product(Q6_HE_8K)
                .names(names),
        );
        b.build()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::products::testing::assert_consistent;

    #[test]
    fn the_ansi_board_has_108_keys_with_leds_and_a_knob() {
        let keys = keys(Layout::Ansi);
        assert_eq!(keys.len(), 109);
        assert_eq!(row_major_cells(Layout::Ansi).len(), 108);
        let kb = Q6He8k::guessed(Layout::Ansi);
        let m = kb.model();
        assert_consistent(&m);
        assert_eq!(m.zones.len(), 1);
        let z = &m.zones[0];
        assert_eq!((z.name.as_str(), z.led_count), ("Keys", 108));
        // The wireless Q6 HE's order: LED 0 Esc, 13 the first key after the knob,
        // 20 `, 41 Tab, 62 Caps Lock, 78 Left Shift, 95 Left Ctrl, 107 KP . [src].
        for (i, name) in [(0, "Esc"), (13, "Print"), (20, "`"), (41, "Tab"), (62, "Caps Lock"),
                          (78, "Left Shift"), (95, "Left Ctrl"), (107, "KP .")] {
            assert_eq!(z.led_names[i], name, "LED {i}");
        }
        let leds = &m.drawing.leds;
        // Esc's centre: 0.5 u in from the key field's corner; the space bar is 6.25 u wide.
        assert!((leds[0].x - (BEZEL[0] + 0.5 * U)).abs() < 0.01 && (leds[0].y - (BEZEL[1] + 0.5 * U)).abs() < 0.01);
        let space = z.led_names.iter().position(|n| n == "Space").unwrap();
        assert!((leds[space].w - (6.25 * U - 1.6)).abs() < 0.01);
        assert!(leds.iter().all(|l| l.shape == crate::products::LedShape::Key));
        // KP . sits under KP 3, not under KP 2 (the electrical grid's mistake).
        let kp3 = z.led_names.iter().position(|n| n == "KP 3").unwrap();
        assert!((leds[107].x - leds[kp3].x).abs() < 0.01);
    }

    #[test]
    fn leds_follow_the_cells_the_keyboard_reports() {
        // LED 0 under F1, LED 1 under a cell with no key, LED 2 under no cell at all.
        let kb = Q6He8k {
            layout: Layout::Ansi,
            cells: vec![Some((0, 1)), Some((3, 14)), None],
        };
        let m = kb.model();
        assert_consistent(&m);
        assert_eq!(m.zones[0].led_names, ["F1", "LED 2", "LED 3"]);
        assert!(m.drawing.leds[1].y > CASE_H - BEZEL[1]);
        let iso = Q6He8k::guessed(Layout::Iso).model();
        assert_consistent(&iso);
        assert_eq!(iso.zones[0].led_count, 109);
        assert!(iso.zones[0].led_names.iter().any(|n| n == "#"));
        assert_eq!(Layout::for_pid(0x1062), None);
    }
}
