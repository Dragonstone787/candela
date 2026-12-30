//! The messages Candela sends (section 6), as hidapi takes them: the 8291's and the
//! light bar's control messages and the 8291's rows as `00` (no report id) and their
//! bytes, the 829x's with their report id CC.

use candela_core::Rgb;

/// A control message of the 8291 and the light bar: `00` and 8 data bytes (3.1;
/// the `00` on Windows is question 6).
pub(super) const CONTROL_LEN: usize = 9;
/// A row of the 8291: `00` and 64 data bytes (3.1, 4.3).
pub(super) const ROW_LEN: usize = 65;
/// A message of the 829x: report id CC and 5 bytes (3.2).
pub(super) const KEY_LEN: usize = 6;
/// The 829x's report id.
pub(super) const KEY_REPORT: u8 = 0xCC;

/// The 8291's rows and columns (9.1); the 829x's columns (9.2).
pub(super) const ROWS: u8 = 6;
pub(super) const COLUMNS_8291: u8 = 21;
pub(super) const COLUMNS_829X: u8 = 20;

/// The brightest each takes (section 8): the 8291 50, the 829x 10, the light bar
/// 100. Candela always sends these and scales the colours instead.
pub(super) const FULL_8291: u8 = 0x32;
pub(super) const FULL_829X: u8 = 0x0A;
pub(super) const FULL_BAR: u8 = 0x64;

/// The first data byte of each control message.
pub(super) const MODE: u8 = 0x08;
pub(super) const CHOOSE_ROW: u8 = 0x16;
pub(super) const FIRMWARE: u8 = 0x80;
pub(super) const BAR_COLOUR: u8 = 0x14;
/// The 8291's per-key ("user") mode (4.1).
pub(super) const PER_KEY: u8 = 0x33;
/// The 8291's "on" (4.1, byte 1).
pub(super) const ON: u8 = 0x02;
/// The light bar's target in its show message (4.5).
pub(super) const BAR: u8 = 0x22;

/// The 829x's commands (4.4).
pub(super) const KEY_COLOUR: u8 = 0x01;
pub(super) const KEY_BRIGHTNESS: u8 = 0x09;
/// Byte 3 of the 829x's brightness message, as TX sends it (section 6).
pub(super) const KEY_BRIGHTNESS_X: u8 = 0x02;

fn control(data: [u8; 8]) -> [u8; CONTROL_LEN] {
    let mut out = [0; CONTROL_LEN];
    out[1..].copy_from_slice(&data);
    out
}

/// The 8291's mode message: on, per-key mode, speed 0, `bright`, colour 0,
/// direction 0, save 00 (4.1).
pub(super) fn per_key_mode(bright: u8) -> [u8; CONTROL_LEN] {
    control([MODE, ON, PER_KEY, 0, bright, 0, 0, 0])
}

/// The 8291's "choose a row" (4.2): the next row report goes to `row`.
pub(super) fn choose_row(row: u8) -> [u8; CONTROL_LEN] {
    control([CHOOSE_ROW, 0, row, 0, 0, 0, 0, 0])
}

/// The 8291's firmware read (section 6), followed by a feature get.
pub(super) fn firmware_read() -> [u8; CONTROL_LEN] {
    control([FIRMWARE, 0, 0, 0, 0, 0, 0, 0])
}

/// One row of the 8291 (4.3): after `00` (no report id) and the row's own `00`, the
/// blue of columns 0–20, then their green, then their red.
pub(super) fn row(colours: &[Rgb; COLUMNS_8291 as usize]) -> [u8; ROW_LEN] {
    let n = usize::from(COLUMNS_8291);
    let mut out = [0; ROW_LEN];
    for (col, c) in colours.iter().enumerate() {
        out[2 + col] = c.b;
        out[2 + n + col] = c.g;
        out[2 + 2 * n + col] = c.r;
    }
    out
}

/// The 829x's LED id of a key (4.4): the row in the top three bits, the column in
/// the low five.
pub(super) const fn key_id(row: u8, col: u8) -> u8 {
    row << 5 | col
}

/// One key of the 829x (4.4).
pub(super) fn key_colour(id: u8, c: Rgb) -> [u8; KEY_LEN] {
    [KEY_REPORT, KEY_COLOUR, id, c.r, c.g, c.b]
}

/// The 829x's brightness (4.4, section 6).
pub(super) fn key_brightness(bright: u8) -> [u8; KEY_LEN] {
    [KEY_REPORT, KEY_BRIGHTNESS, bright, KEY_BRIGHTNESS_X, 0, 0]
}

/// The light bar's colour, slot 1 (4.5).
pub(super) fn bar_colour(c: Rgb) -> [u8; CONTROL_LEN] {
    control([BAR_COLOUR, 0, 1, c.r, c.g, c.b, 0, 0])
}

/// The light bar's show message: steady, slot 1, speed 1, `bright` (4.5).
pub(super) fn bar_show(bright: u8) -> [u8; CONTROL_LEN] {
    control([MODE, BAR, 0x01, 0x01, bright, 0x01, 0, 0])
}

/// The 8291's firmware version from the feature get after [`firmware_read`]:
/// data bytes 1–4 (section 6), after hidapi's report-id byte. `None` when the
/// answer is too short.
pub(super) fn firmware_version(reply: &[u8]) -> Option<String> {
    let v = reply.get(2..6)?;
    Some(format!("{}.{}.{}.{}", v[0], v[1], v[2], v[3]))
}
