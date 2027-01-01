//! The keyboards of section 2.12 against the description, on `MockIo` only: the
//! golden packets of 13.4 byte for byte, the start of 7.12, sessions (4.9), the
//! allow-list behind the long head and the key maps.

use super::gate::Gate;
use super::keys::Region;
use super::models::{Link, MODELS};
use super::newer::{Framing, NewerDevice};
use super::tests::{advance, meta, model, test_clock};
use super::*;
use crate::hid_util::MockIo;
use candela_core::{Device, Rgb};

const RED: Rgb = Rgb::new(0xFF, 0x00, 0x00);

/// A keyboard that answers as 4.4 or 4.9 says, or not at all.
#[derive(Clone)]
struct Keys {
    io: MockIo,
    state: Arc<Mutex<State>>,
}

#[derive(Default)]
struct State {
    long: bool,
    /// Its session; with `strict` every other number gets transport result 0F.
    session: u8,
    strict: bool,
    /// What property 41 says.
    layout: u8,
    mute: bool,
    /// The transport result of every message, where not 00.
    result: u8,
    waiting: std::collections::VecDeque<Vec<u8>>,
}

impl HidIo for Keys {
    fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
        let n = self.io.write(data)?;
        let mut s = self.state.lock().unwrap();
        if s.mute {
            return Ok(n);
        }
        let m = &data[1..];
        // The command and its arguments; a message with the other head is nothing
        // to this keyboard.
        let (command, args) = match (s.long, m[0]) {
            (true, 0x00) => (m[3], &m[4..]),
            (false, 0x08) => (m[1], &m[2..]),
            _ => return Ok(n),
        };
        let mut value = [0u8; 5];
        match (command, args[0], args[1]) {
            (0x02, 0x05, 0x01) => value[..2].copy_from_slice(&[1, 5]),
            (0x02, 0x13, 0x00) => value[..3].copy_from_slice(&[1, 2, 3]),
            (0x02, 0x41, 0x00) => value[0] = s.layout,
            (0x1B, 0x01, _) => value[4] = s.session,
            _ => {}
        }
        let mut reply = vec![0u8; m.len()];
        if s.long {
            let over = s.strict && command != 0x1B && m[2] != s.session;
            reply[1] = if over { 0x0F } else { s.result };
            reply[2] = m[2];
            reply[3] = command;
            reply[5..10].copy_from_slice(&value);
        } else {
            reply[..2].copy_from_slice(&[0x08, command]);
            reply[3..8].copy_from_slice(&value);
        }
        s.waiting.push_back(reply);
        Ok(n)
    }

    fn read_timeout(&mut self, buf: &mut [u8], _: i32) -> DeviceResult<usize> {
        let reply = self.state.lock().unwrap().waiting.pop_front();
        let reply = reply.ok_or(DeviceError::Timeout)?;
        buf[..reply.len()].copy_from_slice(&reply);
        Ok(reply.len())
    }

    fn send_feature_report(&mut self, _: &[u8]) -> DeviceResult<()> {
        panic!("no feature reports go to these keyboards")
    }

    fn get_feature_report(&mut self, _: &mut [u8]) -> DeviceResult<usize> {
        panic!("no feature reports go to these keyboards")
    }
}

type Built = (NewerDevice<Keys>, Keys, Arc<Mutex<Instant>>);

fn try_board(pid: u16, len: usize, state: State) -> (Keys, Result<Built, String>) {
    let keys = Keys {
        io: MockIo::new(),
        state: Arc::new(Mutex::new(state)),
    };
    let m = model(pid);
    let (clock, t) = test_clock();
    let built = NewerDevice::connect(
        keys.clone(),
        Framing { report_id: 0, len },
        m,
        m.lights,
        meta(),
        Timing::ZERO,
        clock,
    )
    .map(|(d, _)| (d, keys.clone(), t));
    (keys, built)
}

fn board(pid: u16, len: usize, state: State) -> Built {
    try_board(pid, len, state).1.unwrap()
}

fn short() -> State {
    State {
        layout: 1,
        ..State::default()
    }
}

fn long() -> State {
    State {
        long: true,
        ..short()
    }
}

/// A keyboard with the long head that insists on session 05.
fn on_session_5() -> State {
    State {
        session: 5,
        strict: true,
        ..long()
    }
}

#[test]
fn a_boards_keys_are_heard_with_the_head_it_answers_to() {
    let told = super::extra_tests::told;
    let event = |head: &[u8], at: usize, value: u8| {
        let mut r = vec![0u8; 64];
        r[..head.len()].copy_from_slice(head);
        r[at] = value;
        r
    };
    let (mut vanguard, ..) = board(0x2B0D, 64, long());
    assert!(vanguard.hears_keys().is_none());
    vanguard.hear_keys(Some(c"events"));
    let g1 = event(&[0x00, 0x00, 0x05, 0x02], 20, 0x08);
    assert_eq!(told(vanguard.extra().unwrap(), &[g1]), "+G1 -G1");
    let (mut makr, ..) = board(0x2B04, 64, short());
    makr.hear_keys(Some(c"events"));
    let press = event(&[0x00, 0x02], 19, 0x08);
    assert_eq!(told(makr.extra().unwrap(), &[press]), "+DialPress -DialPress");
    // The CLIPPER has no keys of its own to tell of, only an Fn layer that is off.
    let (mut clipper, ..) = board(0x2B31, 64, long());
    clipper.hear_keys(Some(c"events"));
    assert!(clipper.hears_keys().is_none());
    let notes = |dev: &NewerDevice<Keys>| dev.capabilities().notes.join(" ");
    assert!(notes(&vanguard).contains(NOTE_FN_KEYS) && notes(&vanguard).contains(NOTE_EXTRA_KEYS));
    assert!(notes(&clipper).contains(NOTE_FN_KEYS) && !notes(&clipper).contains(NOTE_EXTRA_KEYS));
}

/// `head` as hidapi takes it in a message of `len` bytes.
fn msg(len: usize, head: &[u8]) -> Vec<u8> {
    let mut m = vec![0u8; 1 + len];
    m[1..1 + head.len()].copy_from_slice(head);
    m
}

fn msgs(len: usize, heads: &[&[u8]]) -> Vec<Vec<u8>> {
    heads.iter().map(|h| msg(len, h)).collect()
}

/// What `f` sent.
fn sent(keys: &Keys, f: impl FnOnce()) -> Vec<Vec<u8>> {
    keys.io.clear();
    f();
    keys.io.writes()
}

fn esc_red(dev: &dyn Device) -> Vec<Rgb> {
    let names = &dev.zones()[0].led_names;
    names
        .iter()
        .map(|n| if n == "Esc" { RED } else { Rgb::BLACK })
        .collect()
}

const VERSION: &[u8] = &[0x00, 0x01, 0x00, 0x02, 0x05, 0x01];
/// G36.
const START: &[u8] = &[0x00, 0x01, 0x00, 0x1B, 0x01, 0x11, 0x22, 0x33, 0x44, 0x00];

#[test]
fn g30_to_g33_and_g37_a_vanguard_96() {
    let (mut dev, keys, t) = board(0x2B0D, 1024, long());
    // 7.12 steps 1 and 2, reads only: version, G31, layout.
    let reads = msgs(
        1024,
        &[
            VERSION,
            &[0x00, 0x01, 0x00, 0x02, 0x13, 0x00],
            &[0x00, 0x01, 0x00, 0x02, 0x41, 0x00],
        ],
    );
    assert_eq!(keys.io.writes(), reads);
    assert_eq!(dev.info().firmware.as_deref(), Some("1.2.3"));
    assert_eq!(dev.info().name, "Vanguard 96");
    assert_eq!(dev.capabilities().keepalive_ms, Some(20_000));
    let output = candela_core::Capabilities::live(BOARD_FPS).output;
    assert_eq!(dev.capabilities().output, output);
    // G30, G32.
    let start = msgs(
        1024,
        &[
            &[0x00, 0x01, 0x00, 0x01, 0x03, 0x00, 0x02],
            &[0x00, 0x01, 0x00, 0x0D, 0x01, 0x22, 0x00],
        ],
    );
    assert_eq!(sent(&keys, || dev.start().unwrap()), start);
    // G33.
    let frame = esc_red(&dev);
    let head = [0x00, 0x01, 0x00, 0x06, 0x01, 0x9D, 0x01, 0, 0, 0x12, 0x00];
    let mut packet = msg(1024, &head);
    packet[1 + 134] = 0xFF;
    let written = sent(&keys, || dev.write_frame(&frame).unwrap());
    assert_eq!(written, vec![packet.clone()]);
    // A still picture costs nothing until the keepalive.
    assert!(sent(&keys, || dev.write_frame(&frame).unwrap()).is_empty());
    advance(&t, Duration::from_secs(20));
    let ping = msgs(1024, &[&[0x00, 0x01, 0x00, 0x12]]);
    assert_eq!(sent(&keys, || dev.keepalive().unwrap()), ping);
    // After sleep the whole picture goes out again.
    dev.forget_shown();
    let written = sent(&keys, || dev.write_frame(&frame).unwrap());
    assert_eq!(written, vec![packet]);
    // G37, without a session.
    let stop = msgs(
        1024,
        &[
            &[0x00, 0x01, 0x00, 0x05, 0x01, 0x01],
            &[0x00, 0x01, 0x00, 0x01, 0x03, 0x00, 0x01],
        ],
    );
    assert_eq!(sent(&keys, || dev.stop().unwrap()), stop);
    // Nothing to read on a keyboard with a cable.
    assert!(sent(&keys, || dev.refresh().unwrap()).is_empty());
}

#[test]
fn g34_a_makr_75_has_the_short_head() {
    let (mut dev, keys, _) = board(0x2B04, 512, short());
    let reads = msgs(512, &[&[0x08, 0x02, 0x13, 0x00], &[0x08, 0x02, 0x41, 0x00]]);
    assert_eq!(keys.io.writes(), reads);
    let start = msgs(
        512,
        &[
            &[0x08, 0x01, 0x03, 0x00, 0x02],
            &[0x08, 0x0D, 0x01, 0x22, 0x00],
        ],
    );
    assert_eq!(sent(&keys, || dev.start().unwrap()), start);
    let head = [0x08, 0x06, 0x01, 0xB8, 0x01, 0x00, 0x00, 0x12, 0x00];
    let mut packet = msg(512, &head);
    packet[1 + 132] = 0xFF;
    let frame = esc_red(&dev);
    let written = sent(&keys, || dev.write_frame(&frame).unwrap());
    assert_eq!(written, vec![packet]);
    let stop = msgs(
        512,
        &[&[0x08, 0x05, 0x01, 0x01], &[0x08, 0x01, 0x03, 0x00, 0x01]],
    );
    assert_eq!(sent(&keys, || dev.stop().unwrap()), stop);
}

#[test]
fn g35_to_g37_a_galleon_on_its_session() {
    let (mut dev, keys, _) = board(0x2B0C, 128, on_session_5());
    // The version read with session 00 is refused, so a session is started (G36)
    // and the read repeated; the session is ended once everything is read.
    let end: &[u8] = &[0x00, 0x01, 0x05, 0x1B, 0x02, 0, 0, 0, 0, 0x05];
    let reads = msgs(
        128,
        &[
            VERSION,
            START,
            &[0x00, 0x01, 0x05, 0x02, 0x05, 0x01],
            &[0x00, 0x01, 0x05, 0x02, 0x13, 0x00],
            &[0x00, 0x01, 0x05, 0x02, 0x41, 0x00],
            end,
        ],
    );
    assert_eq!(keys.io.writes(), reads);
    let start = msgs(
        128,
        &[
            START,
            &[0x00, 0x01, 0x05, 0x01, 0x03, 0x00, 0x02],
            &[0x00, 0x01, 0x05, 0x0D, 0x01, 0x22, 0x00],
        ],
    );
    assert_eq!(sent(&keys, || dev.start().unwrap()), start);
    // G35: four packets; every LED at 01 02 03 shows where the data goes.
    let colors = vec![Rgb::new(1, 2, 3); dev.total_leds()];
    let written = sent(&keys, || dev.write_frame(&colors).unwrap());
    assert_eq!(written.len(), 4);
    let head = [0x00, 0x01, 0x05, 0x06, 0x01, 0xB8, 0x01, 0, 0, 0x12, 0x00];
    assert_eq!(written[0][1..12], head);
    let mut data = written[0][12..].to_vec();
    assert_eq!(data.len(), 117);
    for p in &written[1..] {
        assert_eq!(p[1..6], [0x00, 0x01, 0x05, 0x07, 0x01]);
        data.extend(&p[6..]);
    }
    // 123, 123 and 75 bytes; the rest is padding.
    assert_eq!(data.len() - 438, 123 - 75);
    assert!(data[438..].iter().all(|&b| b == 0));
    assert_eq!(data[3 * 41..3 * 42], [1, 2, 3]);
    assert_eq!(data[3 * 109..3 * 110], [0, 0, 0]);
    // G37 with its session.
    let stop = msgs(
        128,
        &[
            &[0x00, 0x01, 0x05, 0x05, 0x01, 0x01],
            &[0x00, 0x01, 0x05, 0x01, 0x03, 0x00, 0x01],
            end,
        ],
    );
    assert_eq!(sent(&keys, || dev.stop().unwrap()), stop);
}

#[test]
fn a_session_that_ends_is_started_again() {
    let (mut dev, keys, _) = board(0x2B0C, 128, on_session_5());
    dev.start().unwrap();
    let mut frame = esc_red(&dev);
    dev.write_frame(&frame).unwrap();
    // The keyboard forgot it: the frame is refused, and the lighting taken again
    // on a new session with the whole picture.
    keys.state.lock().unwrap().session = 6;
    frame[0] = RED;
    let written = sent(&keys, || dev.write_frame(&frame).unwrap());
    let heads: Vec<(u8, u8)> = written.iter().map(|m| (m[3], m[4])).collect();
    assert_eq!(
        heads,
        [
            (5, 0x06),
            (5, 0x01),
            (0, 0x1B),
            (6, 0x01),
            (6, 0x0D),
            (6, 0x06),
            (6, 0x07),
            (6, 0x07),
            (6, 0x07),
        ]
    );
    assert!(dev.warning().is_none());
}

#[test]
fn the_clipper_is_asked_which_head_it_has() {
    // The long head, with a session.
    let state = State {
        session: 1,
        ..long()
    };
    let (_, keys, _) = board(0x2B31, 64, state);
    let written = keys.io.writes();
    assert_eq!(written[..2], msgs(64, &[VERSION, START]));
    // The short one: the read stays without an answer, then its firmware.
    let (mut dev, keys, _) = board(0x2B31, 64, short());
    let reads = msgs(
        64,
        &[
            VERSION,
            &[0x08, 0x02, 0x13, 0x00],
            &[0x08, 0x02, 0x41, 0x00],
        ],
    );
    assert_eq!(keys.io.writes(), reads);
    let started = sent(&keys, || dev.start().unwrap());
    assert_eq!(started[0], msg(64, &[0x08, 0x01, 0x03, 0x00, 0x02]));
}

#[test]
fn a_board_that_does_not_prove_its_head_is_left_alone() {
    for (pid, len, head) in [
        // Silent.
        (0x2B0D, 1024, None),
        (0x2B04, 512, None),
        (0x2B31, 64, None),
        // The other head than the description gives it.
        (0x2B0D, 1024, Some(false)),
        (0x2B0C, 128, Some(false)),
        (0x2B04, 512, Some(true)),
    ] {
        let state = State {
            long: head == Some(true),
            mute: head.is_none(),
            ..short()
        };
        let (keys, built) = try_board(pid, len, state);
        let e = built.err().expect("left alone");
        assert!(e.contains("left alone") && !e.contains("section"), "{e}");
        // Reads only (7.12 step 1).
        for m in keys.io.writes() {
            let command = if m[1] == 0x08 { m[2] } else { m[4] };
            assert_eq!(command, 0x02, "{pid:04x}: {:02X?}", &m[..8]);
        }
    }
}

#[test]
fn a_board_that_goes_silent_is_opened_again() {
    let (mut dev, keys, t) = board(0x2B0D, 1024, long());
    dev.start().unwrap();
    let mut frame = esc_red(&dev);
    dev.write_frame(&frame).unwrap();
    keys.state.lock().unwrap().mute = true;
    // One missed answer is no reason yet; the frame goes out again with the next.
    frame[0] = RED;
    dev.write_frame(&frame).unwrap();
    assert_eq!(sent(&keys, || dev.write_frame(&frame).unwrap()).len(), 1);
    advance(&t, Duration::from_secs(10));
    let end = dev.write_frame(&frame);
    assert!(matches!(end, Err(DeviceError::Disconnected)));
}

#[test]
fn a_busy_board_gets_the_frame_again() {
    let (mut dev, keys, _) = board(0x2B0D, 1024, long());
    dev.start().unwrap();
    let frame = esc_red(&dev);
    keys.state.lock().unwrap().result = 0x01;
    dev.write_frame(&frame).unwrap();
    keys.state.lock().unwrap().result = 0x00;
    assert_eq!(sent(&keys, || dev.write_frame(&frame).unwrap()).len(), 1);
    assert!(sent(&keys, || dev.write_frame(&frame).unwrap()).is_empty());
}

#[test]
fn the_key_maps_follow_2_12() {
    let map = |pid, region| Lamps::of(model(pid).lights, region, "Keys").unwrap();
    let at = |lamps: &Lamps, name: &str| {
        let k = lamps.zone.led_names.iter().position(|n| n == name);
        k.map(|k| lamps.index[k])
    };
    let v96 = map(0x2B0D, Region::Ansi);
    assert_eq!(v96.index.len(), 46 + 20 + 1 + 21 + 7 + 1 + 7);
    assert_eq!(at(&v96, "Print Screen"), Some(70));
    assert_eq!(at(&v96, "Del"), Some(76));
    assert_eq!(at(&v96, "Home"), None);
    assert_eq!(at(&v96, "Game mode"), Some(130));
    assert_eq!(at(&v96, "G5"), Some(135));
    assert_eq!(at(&v96, "Stream Deck"), Some(136));
    assert_eq!(at(&v96, "Mute"), None);
    let iso = map(0x2B0D, Region::Iso);
    assert_eq!((at(&iso, "\\"), at(&iso, "#")), (None, Some(50)));
    assert_eq!(at(&iso, "\\ (ISO)"), Some(100));
    let jis = map(0x2B0D, Region::Jis);
    assert_eq!(at(&jis, "Henkan"), Some(118));
    assert_eq!(at(&jis, "Stream Deck"), None);
    assert_eq!(at(&map(0x2B0D, Region::Abnt), "/ (ABNT)"), Some(115));
    let m75 = map(0x2B1A, Region::Ansi);
    assert_eq!(at(&m75, "Win lock"), Some(0));
    assert_eq!(at(&m75, "Dial 1"), Some(140));
    assert_eq!(at(&m75, "Dial 6"), Some(145));
    assert!(!m75.index.contains(&139) && !m75.index.contains(&109));
    let g100 = map(0x2B0C, Region::Ansi);
    assert_eq!(at(&g100, "Copilot"), Some(129));
    assert_eq!(at(&g100, "Top light 1"), Some(139));
    assert_eq!(at(&g100, "Right Ctrl"), None);
    let c60 = map(0x2B31, Region::Ansi);
    assert_eq!(at(&c60, "`"), None);
    assert_eq!(at(&c60, "F1"), None);
    assert_eq!(at(&c60, "Menu"), Some(101));
}

#[test]
fn boards_are_found_by_their_collection() {
    // 2.12: FF42 usage 01, on whatever interface; usage 02 is never opened.
    let m = model(0x2B0D);
    assert!(matches!(
        choose(m, &[(1, 6), (PAGE_NEWER, 0x0002), (PAGE_NEWER, 0x0001)]),
        Ok(Choice::Newer { at: 2, .. })
    ));
    assert!(choose(m, &[(PAGE_NEWER, 0x0002)]).is_err());
    assert!(choose(m, &[(PAGE_OLDER, 0x0001)]).is_err());
    let boards = MODELS
        .iter()
        .filter(|m| matches!(m.link, Link::Board { .. }));
    assert_eq!(boards.count(), 8);
}

// ---- Section 11, behind either head ----

fn lit(long: bool, session: u8) -> Gate {
    let mut g = gate::Newer::board(128, long);
    g.session = session;
    g.lit[0] = Some(137);
    Gate::Newer(g)
}

#[test]
fn the_long_head_lets_out_only_its_own_forms() {
    let allowed: &[(u8, &[u8])] = &[
        (0, VERSION),
        (0, &[0x00, 0x01, 0x00, 0x02, 0x13, 0x00]),
        (5, &[0x00, 0x01, 0x05, 0x01, 0x03, 0x00, 0x02]),
        (5, &[0x00, 0x01, 0x05, 0x01, 0x03, 0x00, 0x01]),
        (5, &[0x00, 0x01, 0x05, 0x0D, 0x01, 0x22, 0x00]),
        (5, &[0x00, 0x01, 0x05, 0x05, 0x01, 0x01]),
        (5, &[0x00, 0x01, 0x05, 0x12]),
        (5, &[0x00, 0x01, 0x05, 0x1B, 0x02, 0, 0, 0, 0, 0x05]),
    ];
    for &(session, m) in allowed {
        let m = msg(128, m);
        assert!(lit(true, session).check(&m).is_ok(), "{:02X?}", &m[..12]);
        // Never to a keyboard with the short head.
        assert!(lit(false, session).check(&m).is_err());
        // Every byte but the command and what it names first, one at a time.
        for at in [1, 2, 3].into_iter().chain(6..129) {
            for flip in [0x01, 0x04, 0x40] {
                let mut other = m.clone();
                other[at] ^= flip;
                assert!(
                    lit(true, session).check(&other).is_err(),
                    "{session}: {:02X?}",
                    &other[..14]
                );
            }
        }
    }
    // A session's start takes any four bytes, and only while there is none.
    let start = msg(128, &[0, 0x01, 0, 0x1B, 0x01, 0xDE, 0xAD, 0xBE, 0xEF, 0]);
    assert!(lit(true, 0).check(&start).is_ok());
    assert!(lit(true, 5).check(&start).is_err());
}

#[test]
fn section_11_is_refused_behind_both_heads() {
    // Command and arguments, as either head carries them.
    let forbidden: &[&[u8]] = &[
        &[0x01, 0x02, 0x00, 0xE8, 0x03],
        &[0x01, 0x44, 0x00, 0x03],
        &[0x01, 0x03, 0x00, 0x04],
        &[0x01, 0x03, 0x00, 0x00],
        &[0x01, 0x05, 0x01, 0x01],
        &[0x01, 0x01, 0x00, 0x01],
        &[0x05, 0x01, 0x00],
        &[0x08, 0x01],
        &[0x09, 0x01],
        &[0x0D, 0x00, 0x22, 0x00],
        &[0x0D, 0x01, 0x01, 0x00],
        &[0x0D, 0x01, 0x10, 0x00],
        &[0x0D, 0x01, 0x24, 0x00],
        &[0x0D, 0x01, 0x2E, 0x00],
        &[0x0D, 0x01, 0x61, 0x6D],
        &[0x0D, 0x01, 0x05, 0x00],
        &[0x1B, 0x00],
        &[0x1B, 0x03],
    ];
    let commands: Vec<Vec<u8>> = [
        0x00, 0x03, 0x04, 0x0A, 0x0B, 0x0C, 0x0E, 0x0F, 0x10, 0x11, 0x13, 0x14, 0x15, 0x16, 0x17,
        0x18, 0x19, 0x1A, 0x1C, 0x1D,
    ]
    .iter()
    .flat_map(|&c| [vec![c], vec![c, 0x01], vec![c, 0x01, 0x22, 0x00]])
    .collect();
    for m in forbidden.iter().map(|m| m.to_vec()).chain(commands) {
        for (long, session, head) in [
            (false, 0, &[0x08][..]),
            (true, 0, &[0x00, 0x01, 0x00]),
            (true, 5, &[0x00, 0x01, 0x05]),
        ] {
            let whole = msg(128, &[head, &m].concat());
            assert!(lit(long, session).check(&whole).is_err(), "{m:02X?}");
        }
    }
    // Nor does any other newer device get a session or the version read.
    let mut slots = [None; 8];
    slots[0] = Some(123);
    for m in [&[0x08, 0x1B, 0x01][..], &[0x08, 0x02, 0x05, 0x01]] {
        let mut g = Gate::Newer(gate::Newer::new(0x00, 128, 0x08, slots));
        assert!(g.check(&msg(128, m)).is_err());
    }
}

#[test]
fn frames_go_only_to_the_open_handle() {
    let head = [0x00, 0x01, 0x00, 0x06, 0x01, 0x9D, 0x01, 0, 0, 0x12, 0x00];
    let first = msg(128, &head);
    let more = msg(128, &[0x00, 0x01, 0x00, 0x07, 0x01]);
    let open = msg(128, &[0x00, 0x01, 0x00, 0x0D, 0x01, 0x22, 0x00]);
    assert!(lit(true, 0).check(&first).is_err());
    let mut g = lit(true, 0);
    g.check(&open).unwrap();
    for at in 1..12 {
        let mut other = first.clone();
        other[at] ^= 0x04;
        assert!(g.clone().check(&other).is_err(), "byte {at}");
    }
    // 413 bytes: 119 in the first packet, then 123, 123 and 48.
    g.check(&first).unwrap();
    g.check(&more).unwrap();
    g.check(&more).unwrap();
    let mut last = more.clone();
    last[1 + 5 + 48] = 0x01;
    assert!(g.clone().check(&last).is_err());
    g.check(&more).unwrap();
    assert!(g.check(&more).is_err());
}
