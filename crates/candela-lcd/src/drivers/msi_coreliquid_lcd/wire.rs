//! The messages of the Coreliquid coolers' screens (sections 0.1 and 4.4 of
//! `docs/protocols/msi-coreliquid.md`), and the only ones that may go out
//! ([`allowed`]).

use std::ops::RangeInclusive;

/// The report of every message and answer, and a message's length with it.
pub(super) const ID: u8 = 0x01;
pub(super) const LEN: usize = 64;
pub(super) type Message = [u8; LEN];

/// What follows the id, both ways.
const MARK: [u8; 2] = [0x6B, 0x5A];
/// How far a message's data starts from its beginning.
const DATA: usize = 9;

/// The operations. An answer carries the next higher number.
pub(super) const STATE: u8 = 0x14;
pub(super) const PAGE: u8 = 0x52;
const SHOW: u8 = 0x50;
const VALUES: u8 = 0x30;

/// The places for values, of which the screen knows 15.
pub(super) const PLACES: usize = 16;
const KNOWN: usize = 15;
/// The places from here on need a newer firmware: the CPU's load and the GPU's
/// temperature.
pub(super) const NEWER: usize = 13;
/// The most values the page shows.
pub(super) const SHOWN_MAX: usize = 5;
/// The page's designs. A fourth one needs an uploaded picture.
pub(super) const DESIGNS: RangeInclusive<u8> = 1..=3;

/// The page of values as the screen keeps it: two bytes that say so, then the design
/// of each value that shows.
pub(super) type Page = [u8; 2 + PLACES];

/// What the page of values is called in a message, and how each of them starts.
const MONITOR: u8 = 0;
const HEAD: [u8; 2] = [0x05, KNOWN as u8];

fn message(operation: u8, data: &[u8]) -> Message {
    let mut m = [0; LEN];
    m[..4].copy_from_slice(&[ID, MARK[0], MARK[1], operation]);
    m[5] = data.len() as u8;
    m[DATA..DATA + data.len()].copy_from_slice(data);
    m
}

pub(super) fn state_question() -> Message {
    message(STATE, &[0; 4])
}

/// Asks for the page of values: whether it shows, and what is on it.
pub(super) fn page_question() -> Message {
    message(PAGE, &[MONITOR])
}

/// The page with the values at `places` in one design.
pub(super) fn page(places: &[usize], design: u8) -> Page {
    let mut p = [0; 2 + PLACES];
    p[..2].copy_from_slice(&HEAD);
    for &place in places {
        p[2 + place] = design;
    }
    p
}

/// Puts the page of values on the screen, which may keep it for good.
pub(super) fn show(page: &Page) -> Message {
    let mut data = [MONITOR; 3 + PLACES];
    data[1..].copy_from_slice(page);
    message(SHOW, &data)
}

pub(super) fn values(values: &[u16; PLACES]) -> Message {
    let mut data = [0; 2 * PLACES];
    for (at, v) in data.chunks_exact_mut(2).zip(values) {
        at.copy_from_slice(&v.to_le_bytes());
    }
    message(VALUES, &data)
}

/// The data of an answer to `operation`. It may come without the report's id.
pub(super) fn answer(r: &[u8], operation: u8) -> Option<&[u8]> {
    let r = r.strip_prefix(&[ID]).unwrap_or(r);
    let r = r.strip_prefix(&[MARK[0], MARK[1], operation + 1, 0])?;
    let (len, data) = r.split_first_chunk()?;
    data.get(..u32::from_le_bytes(*len) as usize)
}

/// What a screen says about itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct State {
    pub firmware: u32,
    /// Otherwise nothing may be written to it.
    pub idle: bool,
}

/// From the answer to [`state_question`]: the firmware, the backlight, the picture's
/// turn and the state. A fifth number may follow.
pub(super) fn state(data: &[u8]) -> Option<State> {
    let number = |n: usize| {
        let four = data.get(4 * n..4 * n + 4)?;
        Some(u32::from_le_bytes(four.try_into().ok()?))
    };
    Some(State {
        firmware: number(0)?,
        idle: number(3)? == 0,
    })
}

/// From the answer to [`page_question`]: the page of values, if it shows now.
pub(super) fn shown(data: &[u8]) -> Option<Option<Page>> {
    let (&on, page) = data.split_first()?;
    let page = page.get(..2 + PLACES)?.try_into().ok()?;
    Some((on == 1).then_some(page))
}

/// The allow-list: the two questions, the page of values in a form that needs no
/// upload, and values. `newer`: the screen's firmware knows the places from
/// [`NEWER`] on.
pub(super) fn allowed(m: &[u8], newer: bool) -> Result<(), String> {
    let known =
        m == state_question() || m == page_question() || is_page(m, newer) || is_values(m, newer);
    known.then_some(()).ok_or_else(|| {
        let head = &m[..m.len().min(DATA)];
        format!("not on the allow-list (no question, page of values or values): {head:02X?}…")
    })
}

/// How many places a screen has values for.
fn places(newer: bool) -> usize {
    if newer { KNOWN } else { NEWER }
}

/// One to five values the screen knows, all in one design.
fn is_page(m: &[u8], newer: bool) -> bool {
    let Some(designs) = m.get(DATA + 3..DATA + 3 + PLACES) else {
        return false;
    };
    let on: Vec<usize> = (0..PLACES).filter(|&p| designs[p] != 0).collect();
    let Some(&first) = on.first() else {
        return false;
    };
    on.len() <= SHOWN_MAX
        && on.iter().all(|&p| p < places(newer))
        && DESIGNS.contains(&designs[first])
        && m == show(&page(&on, designs[first]))
}

fn is_values(m: &[u8], newer: bool) -> bool {
    let end = DATA + 2 * places(newer);
    m.len() == LEN && m[..DATA] == values(&[0; PLACES])[..DATA] && m[end..].iter().all(|&b| b == 0)
}
