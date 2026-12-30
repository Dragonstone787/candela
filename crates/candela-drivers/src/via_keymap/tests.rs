//! Against a keyboard made of the description's words ([`Fake`]) and its golden packets
//! (section 13; all constructed, none captured).

use super::gate::{Gate, Known};
use super::*;
use candela_core::keymap::demo::q6_he_8k_map;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

const ANSI: (u16, u16) = (0x3434, 0x1060);

/// A keyboard that answers as the description says.
pub(crate) struct State {
    pub protocol: u16,
    pub map: Map,
    /// The firmware has a list of what its knobs do.
    pub knob_list: bool,
    /// Which layer is lowest now.
    pub base: u8,
    /// It answers writes and carries none out.
    pub stubborn: bool,
    /// The next writes' echoes get lost.
    pub lose_echo: bool,
    /// Reports it sends before the reply to a request with this first byte, once.
    pub unasked: Vec<(u8, Vec<u8>)>,
    /// Requests with this first byte whose reply never comes, once each.
    pub lost: Vec<u8>,
    /// A report it sends with the request so many from now (1: the next), before the reply.
    pub later: Option<(usize, Vec<u8>)>,
    pub sent: Vec<Vec<u8>>,
    replies: VecDeque<Vec<u8>>,
}

#[derive(Clone)]
pub(crate) struct Fake(pub Arc<Mutex<State>>);

impl Fake {
    /// The Q6 HE 8K as delivered.
    pub fn q6_he_8k() -> Self {
        let map = q6_he_8k_map(&Board::of(ANSI.0, ANSI.1).unwrap());
        Self(Arc::new(Mutex::new(State {
            protocol: 12,
            map,
            knob_list: true,
            base: 2,
            stubborn: false,
            lose_echo: false,
            unasked: Vec::new(),
            lost: Vec::new(),
            later: None,
            sent: Vec::new(),
            replies: VecDeque::new(),
        })))
    }

    pub fn with(self, change: impl FnOnce(&mut State)) -> Self {
        change(&mut self.0.lock().unwrap());
        self
    }

    /// What was sent since the last look, without the report number and trailing zeros.
    pub fn sent(&self) -> Vec<Vec<u8>> {
        let sent = std::mem::take(&mut self.0.lock().unwrap().sent);
        sent.into_iter().map(|w| w[1..=w.iter().rposition(|b| *b != 0).unwrap_or(1).max(1)].to_vec()).collect()
    }
}

impl State {
    fn answer(&mut self, request: &[u8]) -> Option<Vec<u8>> {
        let mut r = request.to_vec();
        let cell = |r: &[u8]| Spot::Key { layer: r[1], cell: Cell { row: r[2], col: r[3] } };
        let knob = |r: &[u8]| Spot::Knob { layer: r[1], knob: r[2], turn: if r[3] == 0 { Turn::Left } else { Turn::Right } };
        let put = |r: &mut [u8], n: Option<u16>| r[4..6].copy_from_slice(&n.unwrap_or(0).to_be_bytes());
        match r[0] {
            0x01 => r[1..3].copy_from_slice(&self.protocol.to_be_bytes()),
            0x11 => r[1] = self.map.layers,
            0x0C => r[1] = 16,
            0x04 => put(&mut r, self.map.get(cell(request))),
            0x14 if self.knob_list => put(&mut r, self.map.get(knob(request))),
            0x05 | 0x15 => {
                let at = if r[0] == 0x05 { cell(request) } else { knob(request) };
                if !self.stubborn {
                    self.map.set(at, u16::from_be_bytes([r[4], r[5]]));
                }
                if std::mem::take(&mut self.lose_echo) {
                    return None;
                }
            }
            0x12 => {
                let (offset, len) = (usize::from(u16::from_be_bytes([r[1], r[2]])), usize::from(r[3]));
                assert!(len <= 28, "past the firmware's buffer");
                let bytes: Vec<u8> = self.map.keys.iter().flat_map(|n| n.to_be_bytes()).collect();
                (0..len).for_each(|i| r[4 + i] = bytes.get(offset + i).copied().unwrap_or(0));
            }
            // As the Q6 HE 8K answers (docs/research/asus-keychron.md).
            0xA0 => r[1..4].copy_from_slice(&[0x02, 0x00, 0x02]),
            0xA2 => r[1..4].copy_from_slice(&[0x00, 0x01, 0x02]),
            0xA3 => r[1..3].copy_from_slice(&[self.base, 0]),
            _ => r[0] = 0xFF,
        }
        Some(r)
    }
}

impl HidIo for Fake {
    fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
        let mut s = self.0.lock().unwrap();
        s.sent.push(data.to_vec());
        if let Some(i) = s.unasked.iter().position(|(first, _)| *first == data[1]) {
            let mut report = s.unasked.remove(i).1;
            report.resize(REPORT_LEN, 0);
            s.replies.push_back(report);
        }
        if let Some((n, report)) = s.later.take() {
            if n > 1 {
                s.later = Some((n - 1, report));
            } else {
                let mut report = report;
                report.resize(REPORT_LEN, 0);
                s.replies.push_back(report);
            }
        }
        if let Some(i) = s.lost.iter().position(|first| *first == data[1]) {
            s.lost.remove(i);
            return Ok(data.len());
        }
        if let Some(reply) = s.answer(&data[1..]) {
            s.replies.push_back(reply);
        }
        Ok(data.len())
    }

    fn read_timeout(&mut self, buf: &mut [u8], _timeout_ms: i32) -> DeviceResult<usize> {
        let reply = self.0.lock().unwrap().replies.pop_front().ok_or(DeviceError::Timeout)?;
        buf[..reply.len()].copy_from_slice(&reply);
        Ok(reply.len())
    }

    fn send_feature_report(&mut self, _: &[u8]) -> DeviceResult<()> {
        panic!("no feature reports");
    }

    fn get_feature_report(&mut self, _: &mut [u8]) -> DeviceResult<usize> {
        panic!("no feature reports");
    }
}

fn key(layer: u8, cell: &str) -> Spot {
    Spot::Key { layer, cell: cell.parse().unwrap() }
}

fn knob(layer: u8, turn: Turn) -> Spot {
    Spot::Knob { layer, knob: 0, turn }
}

fn copy_of(keys: &Keys) -> Saved {
    Saved { vid: ANSI.0, pid: ANSI.1, protocol: keys.protocol, at: 0, map: keys.map.clone() }
}

/// 32 bytes: `start`, then 00.
fn report(start: &[u8]) -> Report {
    let mut r = [0; REPORT_LEN];
    r[..start.len()].copy_from_slice(start);
    r
}

#[test]
fn requests_and_replies_are_the_descriptions_golden_packets() {
    // Section 13: each request, and a reply that belongs to it.
    for (request, bytes, reply) in [
        (Request::layer_count(), &[0x11][..], &[0x11, 0x04][..]),
        (
            Request::block(0, 28),
            &[0x12, 0x00, 0x00, 0x1C],
            &[
                0x12, 0x00, 0x00, 0x1C, 0x00, 0x29, 0x00, 0xBE, 0x00, 0xBD, 0x7E, 0x04, 0x7E, 0x05, 0x78, 0x28, //
                0x78, 0x27, 0x00, 0xAC, 0x00, 0xAE, 0x00, 0xAB, 0x00, 0xA8, 0x00, 0xAA, 0x00, 0xA9, 0x00, 0xA8,
            ],
        ),
        (
            Request::block(532, 28),
            &[0x12, 0x02, 0x14, 0x1C],
            &[
                0x12, 0x02, 0x14, 0x1C, 0x00, 0x3B, 0x00, 0x3C, 0x00, 0x3D, 0x00, 0x3E, 0x00, 0x3F, 0x00, 0x40, //
                0x00, 0x41, 0x00, 0x42, 0x00, 0x43, 0x00, 0x44, 0x00, 0x45, 0x00, 0xA8, 0x00, 0x46, 0x7E, 0x09,
            ],
        ),
        (
            Request::block(1036, 20),
            &[0x12, 0x04, 0x0C, 0x14],
            &[0x12, 0x04, 0x0C, 0x14, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1],
        ),
        (Request::read(key(2, "3.1")), &[0x04, 0x02, 0x03, 0x01], &[0x04, 0x02, 0x03, 0x01, 0x00, 0x04]),
        (Request::read(key(2, "3.0")), &[0x04, 0x02, 0x03, 0x00], &[0x04, 0x02, 0x03, 0x00, 0x00, 0x39]),
        (Request::write(key(2, "3.0"), 0x29), &[0x05, 0x02, 0x03, 0x00, 0x00, 0x29], &[0x05, 0x02, 0x03, 0x00, 0x00, 0x29]),
        (Request::read(knob(0, Turn::Right)), &[0x14, 0x00, 0x00, 0x01], &[0x14, 0x00, 0x00, 0x01, 0x00, 0xA9]),
        (Request::read(knob(0, Turn::Left)), &[0x14, 0x00, 0x00, 0x00], &[0x14, 0x00, 0x00, 0x00, 0x00, 0xAA]),
        (Request::write(knob(1, Turn::Right), 0x7821), &[0x15, 0x01, 0x00, 0x01, 0x78, 0x21], &[0x15, 0x01, 0x00, 0x01, 0x78, 0x21]),
        (Request::macro_count(), &[0x0C], &[0x0C, 0x10]),
        (Request::keychron_layer(), &[0xA3, 0x00, 0xFF], &[0xA3, 0x02, 0x00]),
        (Request::keychron_layer(), &[0xA3, 0x00, 0xFF], &[0xA3, 0x02, 0x03]),
        (Request::keychron_layer(), &[0xA3, 0x00, 0xFF], &[0xA3, 0x02, 0xFF]),
    ] {
        assert_eq!(request.bytes, report(bytes));
        assert!(request.answered_by(&report(reply)), "{bytes:02X?}");
        assert!(!request.unhandled_in(&report(reply)));
    }
    // A board without a list of its knobs.
    assert!(Request::read(knob(0, Turn::Right)).unhandled_in(&report(&[0xFF, 0x00, 0x00, 0x01])));
}

#[test]
fn a_reply_to_something_else_is_none() {
    let read = Request::read(key(2, "3.0"));
    for other in [
        &[0x04, 0x02, 0x03, 0x01, 0x00, 0x04][..],
        &[0x04, 0x01, 0x03, 0x00, 0x00, 0x39],
        &[0x05, 0x02, 0x03, 0x00, 0x00, 0x29],
        &[0x04, 0x02, 0x03, 0x00, 0x00, 0x39, 0x01],
        &[0xA3, 0x02, 0x03],
        &[0xA8, 0x0A, 0x00],
    ] {
        assert!(!read.answered_by(&report(other)), "{other:02X?}");
    }
    // The echo of a write is the whole request.
    assert!(!Request::write(key(2, "3.0"), 0x29).answered_by(&report(&[0x05, 0x02, 0x03, 0x00, 0x00, 0x39])));
}

#[test]
fn a_whole_keyboard_is_read_and_nothing_is_changed() {
    let mut io = Fake::q6_he_8k();
    let mut store = KeyStore::of(ANSI.0, ANSI.1).unwrap();
    let keys = store.on(&mut io).read_keys().unwrap();
    let there = io.0.lock().unwrap().map.clone();
    assert_eq!((keys.protocol, keys.macros, keys.base), (12, 16, Some(2)));
    assert_eq!(keys.map, there);
    let sent = io.sent();
    let blocks: Vec<&Vec<u8>> = sent.iter().filter(|r| r[0] == 0x12).collect();
    assert_eq!(blocks.len(), 38);
    assert_eq!((&blocks[0][..], &blocks[19][..], &blocks[37][..]), (&[0x12, 0, 0, 0x1C][..], &[0x12, 2, 0x14, 0x1C][..], &[0x12, 4, 0x0C, 0x14][..]));
    assert!(sent.iter().all(|r| [0x01, 0x11, 0x0C, 0x12, 0x04, 0x14, 0xA0, 0xA2, 0xA3].contains(&r[0])));
    // Other reports in between belong to the lighting, or say that the layer changed.
    let io = &mut io.with(|s| s.unasked = vec![(0x12, vec![0xA8, 0x0A, 0x00]), (0x04, vec![0xA3, 0x02, 0x03]), (0x14, vec![0x07, 0x03, 0x01, 0x80])]);
    assert_eq!(store.on(io).read_keys().unwrap().map, there);
}

#[test]
fn a_key_is_changed_once_and_read_again() {
    let mut io = Fake::q6_he_8k();
    let mut store = KeyStore::of(ANSI.0, ANSI.1).unwrap();
    let keys = store.on(&mut io).read_keys().unwrap();
    let saved = copy_of(&keys);
    io.sent();
    // Section 13.3: Caps Lock to Esc on the Windows layer.
    let caps = Change { at: key(2, "3.0"), was: 0x39, to: 0x29 };
    store.on(&mut io).write_key(&caps, &saved).unwrap();
    assert_eq!(io.sent(), [vec![0x04, 0x02, 0x03], vec![0x05, 0x02, 0x03, 0x00, 0x00, 0x29], vec![0x04, 0x02, 0x03]]);
    // It has it already: nothing to write.
    store.on(&mut io).write_key(&caps, &saved).unwrap();
    assert_eq!(io.sent(), [vec![0x04, 0x02, 0x03]]);
    // The knob, the same way.
    store.on(&mut io).write_key(&Change { at: knob(1, Turn::Right), was: 0x7827, to: 0x7821 }, &saved).unwrap();
    assert_eq!(io.sent()[1], [0x15, 0x01, 0x00, 0x01, 0x78, 0x21]);
    let now = io.0.lock().unwrap().map.clone();
    assert_eq!(now.differences(&saved.map, &store.board), [knob(1, Turn::Right), key(2, "3.0")]);
}

#[test]
fn another_programs_change_is_left_alone() {
    let mut io = Fake::q6_he_8k();
    let mut store = KeyStore::of(ANSI.0, ANSI.1).unwrap();
    let saved = copy_of(&store.on(&mut io).read_keys().unwrap());
    io.0.lock().unwrap().map.set(key(2, "3.0"), 0x2A);
    io.sent();
    let r = store.on(&mut io).write_key(&Change { at: key(2, "3.0"), was: 0x39, to: 0x29 }, &saved);
    assert!(matches!(r, Err(NotWritten::Changed(0x2A))), "{r:?}");
    assert_eq!(io.sent(), [vec![0x04, 0x02, 0x03]], "nothing written");
}

#[test]
fn a_write_counts_only_when_the_keyboard_has_it() {
    let mut store = KeyStore::of(ANSI.0, ANSI.1).unwrap();
    let mut io = Fake::q6_he_8k();
    let saved = copy_of(&store.on(&mut io).read_keys().unwrap());
    let caps = Change { at: key(2, "3.0"), was: 0x39, to: 0x29 };
    let writes = |io: &Fake| io.sent().iter().filter(|r| r[0] == 0x05).count();
    // It echoes and does nothing.
    let mut stubborn = Fake::q6_he_8k().with(|s| s.stubborn = true);
    let r = store.on(&mut stubborn).write_key(&caps, &saved);
    assert!(matches!(r, Err(NotWritten::NotTaken(0x39))), "{r:?}");
    assert_eq!(writes(&stubborn), 1);
    // The echo is lost: the write was carried out all the same, and isn't sent again.
    let mut silent = Fake::q6_he_8k().with(|s| s.lose_echo = true);
    store.on(&mut silent).write_key(&caps, &saved).unwrap();
    assert_eq!(writes(&silent), 1);
}

#[test]
fn nothing_the_rules_forbid_is_sent() {
    let mut store = KeyStore::of(ANSI.0, ANSI.1).unwrap();
    let mut io = Fake::q6_he_8k();
    let saved = copy_of(&store.on(&mut io).read_keys().unwrap());
    io.sent();
    let caps = Change { at: key(2, "3.0"), was: 0x39, to: 0x29 };
    let other_board = Saved { pid: 0x1061, ..saved.clone() };
    for (change, saved) in [
        (Change { to: 0x7C00, ..caps }, &saved),
        (Change { to: 0x7C03, ..caps }, &saved),
        (Change { to: 0x7E20, ..caps }, &saved),
        (Change { at: key(4, "0.0"), ..caps }, &saved),
        (Change { at: key(2, "9.0"), ..caps }, &saved),
        (Change { at: key(2, "5.3"), ..caps }, &saved),
        (caps, &other_board),
    ] {
        let r = store.on(&mut io).write_key(&change, saved);
        assert!(matches!(r, Err(NotWritten::Refused(_))), "{change:?}: {r:?}");
    }
    assert!(io.sent().is_empty());
}

#[test]
fn a_reset_in_between_has_everything_read_again() {
    let reset = || (0x12, vec![0xA7, 0x11]);
    let mut store = KeyStore::of(ANSI.0, ANSI.1).unwrap();
    let mut io = Fake::q6_he_8k().with(|s| s.unasked = vec![reset()]);
    store.on(&mut io).read_keys().unwrap();
    assert_eq!(io.sent().iter().filter(|r| r[0] == 0x12).count(), 2 * 38);
}

#[test]
fn a_keyboard_that_isnt_what_the_table_says_is_left_alone() {
    let mut store = KeyStore::of(ANSI.0, ANSI.1).unwrap();
    // Another size of the matrix.
    let mut io = Fake::q6_he_8k().with(|s| {
        let mut wide = Map::empty(4, 6, 23, 1);
        for layer in 0..4 {
            for (row, col) in (0..6).flat_map(|r| (0..22).map(move |c| (r, c))) {
                let at = Spot::Key { layer, cell: Cell { row, col } };
                wide.set(at, s.map.get(at).unwrap());
            }
        }
        s.map = wide;
    });
    let e = store.on(&mut io).read_keys().unwrap_err().to_string();
    assert!(e.contains("isn't where Candela's table has it"), "{e}");
    // Another protocol, or none.
    for (protocol, says) in [(9, "VIA protocol 9"), (10, "VIA protocol 10"), (14, "VIA protocol 14")] {
        let mut io = Fake::q6_he_8k().with(|s| s.protocol = protocol);
        let e = store.on(&mut io).read_keys().unwrap_err().to_string();
        assert!(e.contains(says), "{e}");
        assert_eq!(io.sent().len(), 1, "nothing after the version");
    }
    let mut io = Fake::q6_he_8k().with(|s| s.map.layers = 0);
    assert!(store.on(&mut io).read_keys().is_err());
}

#[test]
fn with_other_layers_than_the_table_has_nobody_knows_what_they_are_for() {
    let mut store = KeyStore::of(ANSI.0, ANSI.1).unwrap();
    let mut io = Fake::q6_he_8k().with(|s| {
        s.map.layers = 5;
        s.map.keys.extend([1; 6 * 22]);
        s.map.knobs.push(vec![[0; 2]]);
    });
    let mut kb = store.on(&mut io);
    let keys = kb.read_keys().unwrap();
    assert_eq!((keys.map.layers, kb.board().roles.len()), (5, 0));
}

#[test]
fn a_board_without_a_list_of_its_knobs_has_none() {
    let mut store = KeyStore::of(ANSI.0, ANSI.1).unwrap();
    let mut io = Fake::q6_he_8k().with(|s| s.knob_list = false);
    let keys = store.on(&mut io).read_keys().unwrap();
    assert_eq!(keys.map.knobs, vec![Vec::<[u16; 2]>::new(); 4]);
    let turned = Change { at: knob(0, Turn::Left), was: 0xAA, to: 0xA9 };
    assert!(matches!(store.on(&mut io).write_key(&turned, &copy_of(&keys)), Err(NotWritten::Refused(_))));
}

#[test]
fn only_keyboards_of_the_table_have_keys_to_change() {
    assert!(KeyStore::of(0x3434, 0x1061).is_some());
    assert!(KeyStore::of(0x362D, 0x0250).is_some() || Board::of(0x362D, 0x0250).is_none());
    assert!(KeyStore::of(0x3434, 0xD030).is_none(), "a receiver");
    assert!(KeyStore::of(0x6332, 0x3662).is_none());
}

/// Every request that must stay in (sections 11 and 13.8), and all the gate knows nothing of.
#[test]
fn the_gate_lets_out_only_what_the_description_allows() {
    let board = Board::of(ANSI.0, ANSI.1).unwrap();
    let known = Some(Known { protocol: 12, layers: 4 });
    let gate = Gate { vendor: ANSI.0, board: &board, known, write: None };
    let check = |gate: &Gate<'_>, start: &[u8]| {
        let mut out = vec![0];
        out.extend(report(start));
        gate.check(&out)
    };
    for allowed in [
        &[0x01][..],
        &[0x11],
        &[0x0C],
        &[0x12, 0x00, 0x00, 0x1C],
        &[0x12, 0x04, 0x0C, 0x14],
        &[0x04, 0x03, 0x05, 0x12],
        &[0x14, 0x03, 0x00, 0x01],
        &[0xA0],
        &[0xA2],
        &[0xA3, 0x00, 0xFF],
    ] {
        assert_eq!(check(&gate, allowed), Ok(()), "{allowed:02X?}");
    }
    for forbidden in [
        &[0x06][..],
        &[0x12, 0x00, 0x00, 0x1D],
        &[0x12, 0x04, 0x0C, 0x1C],
        &[0x12, 0x00, 0x00, 0x00],
        &[0x13, 0x00, 0x00, 0x02],
        &[0x05, 0x02, 0x03, 0x00, 0x7C, 0x00],
        &[0x05, 0x02, 0x03, 0x00, 0x7C, 0x03],
        &[0x05, 0x02, 0x03, 0x00, 0x00, 0x29],
        &[0x05, 0x04, 0x00, 0x00, 0x00, 0x04],
        &[0x15, 0x00, 0x00, 0x01, 0x00, 0xA9],
        &[0x04, 0x04, 0x00, 0x00],
        &[0x04, 0x00, 0x05, 0x03],
        &[0x14, 0x00, 0x01, 0x00],
        &[0x14, 0x00, 0x00, 0x02],
        &[0x0A],
        &[0x0B],
        &[0x0D],
        &[0x0E, 0x00, 0x00, 0x1C],
        &[0x0F, 0x00, 0x00, 0x02],
        &[0x10],
        &[0x02, 0x03, 0x00],
        &[0x02, 0x02],
        &[0x03, 0x02],
        &[0xA7, 0x11],
        &[0xA7, 0x14],
        &[0xA7, 0x15],
        &[0xA8, 0x02],
        &[0xA9],
        &[0xAA],
        &[0xAB],
        &[0xFE, 0x06],
        &[0xA3, 0x01],
        &[0x01, 0x01],
        &[0x04, 0x02, 0x03, 0x00, 0x00, 0x39],
    ] {
        assert!(check(&gate, forbidden).is_err(), "{forbidden:02X?}");
    }
    // No other first byte at all (04 and 14 with nothing after them read the first key and
    // the first knob), and nothing of another length or report.
    let known_first = [0x01, 0x04, 0x0C, 0x11, 0x14, 0xA0, 0xA2];
    for first in (0..=0xFF).filter(|b| !known_first.contains(b)) {
        assert!(check(&gate, &[first]).is_err(), "{first:02X}");
    }
    assert!(gate.check(&[0; 32]).is_err() && gate.check(&[1; 33]).is_err());

    // A write only while it is the one asked for.
    let caps = Gate { write: Some((key(2, "3.0"), 0x29)), ..gate };
    assert_eq!(check(&caps, &[0x05, 0x02, 0x03, 0x00, 0x00, 0x29]), Ok(()));
    for other in [&[0x05, 0x02, 0x03, 0x00, 0x00, 0x2A][..], &[0x05, 0x02, 0x03, 0x01, 0x00, 0x29], &[0x05, 0x02, 0x03, 0x00, 0x00, 0x29, 0x01]] {
        assert!(check(&caps, other).is_err(), "{other:02X?}");
    }
    // Before the keyboard said what it is, only what asks for that.
    let new = Gate { known: None, write: None, ..caps };
    assert_eq!(check(&new, &[0x01]), Ok(()));
    assert!([&[0x12, 0, 0, 2][..], &[0x04], &[0x14], &[0x0C]].iter().all(|r| check(&new, r).is_err()));
    // Keychron's own requests only to its keyboards.
    let stranger = Gate { vendor: 0x6332, ..new };
    assert!([&[0xA0][..], &[0xA2], &[0xA3, 0, 0xFF]].iter().all(|r| check(&stranger, r).is_err()));
}

#[test]
fn the_layer_in_use_is_asked_only_where_the_firmware_can_say_it() {
    use crate::hid_util::MockIo;
    let board = Board::of(ANSI.0, ANSI.1).unwrap();
    let ask = |replies: &[&[u8]]| {
        let mut io = MockIo::new();
        replies.iter().for_each(|r| io.push_reply(report(r).to_vec()));
        let layer = layer_in_use(&mut Link::new(&mut io, ANSI, &board)).unwrap();
        (layer, io.writes().len())
    };
    // Section 10: where the features stand depends on the version and on byte 3 of A0.
    assert_eq!(ask(&[&[0xA0, 2, 0, 2], &[0xA2, 0, 1, 2], &[0xA3, 2, 0]]), (Some(2), 3));
    assert_eq!(ask(&[&[0xA0, 2, 0, 1], &[0xA2, 1, 0, 0], &[0xA3, 0, 0xFF]]), (Some(0), 3));
    assert_eq!(ask(&[&[0xA0, 4, 0, 0], &[0xA2, 0, 0, 0, 0, 0, 1], &[0xA3, 1, 0]]), (Some(1), 3));
    assert_eq!(ask(&[&[0xA0, 2, 0, 2], &[0xA2, 1, 0, 0]]), (None, 2), "not set where it stands");
    assert_eq!(ask(&[&[0xA0, 2, 0, 9], &[0xA2, 1, 1, 1]]), (None, 2));
    assert_eq!(ask(&[&[0xFF]]), (None, 1), "older firmware");
    // No answer is no reason to fail.
    assert_eq!(ask(&[]).0, None);
}
