//! The KP7's three messages (sections 4 and 6), and the allow-list: nothing but
//! these leaves the driver.

use candela_core::Rgb;

/// The switch's report id (a feature report).
pub(super) const SWITCH_ID: u8 = 0x0E;
/// The colour pages' report id (an output report).
pub(super) const COLOUR_ID: u8 = 0xEF;
/// A colour page with its report id.
pub(super) const PAGE_LEN: usize = 64;
/// Lights the keypad has, in slot order.
pub(super) const SLOTS: usize = 33;

/// Colour bytes a page holds.
const ROOM: usize = PAGE_LEN - 2;
/// Colour bytes of the second page that are used; the rest is 00.
const REST: usize = SLOTS * 3 - ROOM;

/// Takes live control. Byte 1 is 00 here, not the ROCCAT boards' 05.
pub(super) const SWITCH: [u8; 5] = [SWITCH_ID, 0x00, 0x01, 0x00, 0x00];

/// One frame: both pages, always sent together.
pub(super) fn pages(slots: &[Rgb; SLOTS]) -> [[u8; PAGE_LEN]; 2] {
    let mut out = [[0u8; PAGE_LEN]; 2];
    for (n, page) in out.iter_mut().enumerate() {
        page[0] = COLOUR_ID;
        page[1] = n as u8;
    }
    // Slot 20 lies across the two pages.
    for (i, byte) in slots.iter().flat_map(|c| [c.r, c.g, c.b]).enumerate() {
        out[i / ROOM][2 + i % ROOM] = byte;
    }
    out
}

/// A report on its way out.
#[derive(Clone, Copy, Debug)]
pub(super) enum Out<'a> {
    Feature(&'a [u8]),
    Output(&'a [u8]),
}

/// The allow-list, asked right before the only write: the switch in its exact
/// bytes and the two colour pages. Everything else is refused, the macro and
/// profile report 11 of section 11 with it.
pub(super) fn allowed(out: Out<'_>) -> Result<(), String> {
    match out {
        Out::Feature(r) if r == SWITCH => Ok(()),
        Out::Output(r) if r.len() == PAGE_LEN && r[0] == COLOUR_ID && r[1] == 0 => Ok(()),
        Out::Output(r)
            if r.len() == PAGE_LEN
                && r[0] == COLOUR_ID
                && r[1] == 1
                && r[2 + REST..].iter().all(|&b| b == 0) =>
        {
            Ok(())
        }
        Out::Feature(r) | Out::Output(r) => Err(format!(
            "not one of the KP7's messages: {:02X?} ({} bytes)",
            &r[..r.len().min(6)],
            r.len()
        )),
    }
}
