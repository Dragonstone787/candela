//! Against the golden packets of section 13, the forbidden list of section 11, and
//! the readings against a stand-in that speaks the protocol ([`super::stand_in`]).

use super::stand_in::{Bench, Hub, Line, says};
use super::wire::{allowed, check_value, inner, packet, session_data};
use super::*;
use crate::hid_util::MockIo;
use crate::read_only::testing::{Answering, test_info, value};

/// A golden packet: its first bytes, zeros to 61 and the check value, 00 in front.
fn golden(hex: &str, check: &str) -> Vec<u8> {
    let bytes = |t: &str| -> Vec<u8> {
        t.split_whitespace()
            .map(|b| u8::from_str_radix(b, 16).unwrap())
            .collect()
    };
    let mut out = vec![0];
    out.extend(bytes(hex));
    out.resize(63, 0);
    out.extend(bytes(check));
    out
}

/// The rows of section 13 that set something on node 2, and the two that go with
/// them, in the order of their request numbers.
const SETS: [(&str, &str); 11] = [
    ("0E 00 05 00 08 05 03 02 00 03 00 02 30 03 01", "FC 5D"),
    ("0F 00 05 00 09 05 03 02 00 03 00 03 31 04 03 01", "B8 A9"),
    ("0F 00 05 00 0A 05 03 02 00 03 00 04 31 04 01 3C", "95 97"),
    ("0F 00 05 00 0B 05 03 02 00 03 00 05 31 04 03 00", "1E C9"),
    ("0F 00 05 00 0C 05 03 02 00 03 00 06 32 05 01 02", "6B 26"),
    (
        "18 00 05 00 0D 05 03 02 00 03 00 07 32 08 01 02 02 00 00 0F 00 FF 00 00 00",
        "56 E7",
    ),
    (
        "1C 00 05 00 0E 05 03 02 00 03 00 08 32 08 01 03 03 00 00 FF 00 00 03 01 00 00 FF 00 00",
        "23 EC",
    ),
    ("0F 00 05 00 0F 05 03 02 00 03 00 09 32 05 01 01", "24 ED"),
    ("06 00 05 00 10 01 02", "FC 9D"),
    ("0F 00 05 00 11 05 03 02 00 03 00 0A 31 04 02 32", "22 98"),
    ("0E 00 05 00 12 05 03 02 00 03 00 0B 31 03 03", "D7 59"),
];

#[test]
fn packets_match_the_golden_ones() {
    assert_eq!(check_value(b"123456789"), 0x4B37);
    let node = |n, d: &[u8]| packet(5, n, wire::TO_NODE, d).to_vec();
    for (got, want) in [
        (
            packet(0, 1, wire::OPEN, &session_data(12345, 2)).to_vec(),
            golden("0B 00 00 00 01 01 01 39 30 00 00 02", "91 00"),
        ),
        (
            packet(5, 2, wire::KEEP, &[]).to_vec(),
            golden("06 00 05 00 02 01 03", "33 42"),
        ),
        (
            packet(5, 4, wire::DEVICE, &[]).to_vec(),
            golden("06 00 05 00 04 03 01", "B0 9B"),
        ),
        (
            packet(5, 5, wire::HUB, &[]).to_vec(),
            golden("06 00 05 00 05 05 01", "32 41"),
        ),
        (
            packet(5, 6, wire::NODE, &[2]).to_vec(),
            golden("07 00 05 00 06 05 02 02", "6E 47"),
        ),
        (
            node(7, &inner(2, 0, 1, wire::OPEN, &session_data(23456, 2))),
            golden(
                "12 00 05 00 07 05 03 02 00 00 00 01 01 01 A0 5B 00 00 02",
                "82 F2",
            ),
        ),
        (
            packet(5, 9, wire::READ, &[2]).to_vec(),
            golden("07 00 05 00 09 30 03 02", "44 93"),
        ),
    ] {
        assert_eq!(got, want);
    }
}

/// The rows of section 13 that set something are built as the description has them, and
/// none goes out. Until the third check the driver sent them; now it sets nothing
/// (question 23), so of the eleven only the reading and the closing pass the gate.
#[test]
fn the_golden_packets_that_set_something_are_refused() {
    for (row, (hex, check)) in SETS.into_iter().enumerate() {
        let g = golden(hex, check);
        let data = &g[8..8 + usize::from(g[1]) - 6];
        assert_eq!(packet(g[3], g[5], [g[6], g[7]], data).to_vec(), g, "{hex}");
        assert_eq!(allowed(&g, true).is_ok(), [0, 8].contains(&row), "{hex}");
        // The power supply isn't a hub: nothing goes to a node there.
        assert_eq!(allowed(&g, false).is_ok(), row == 8, "{hex}");
    }
    let clock = golden("0A 00 05 00 0A 21 05 00 D2 49 6B", "72 36");
    assert!(allowed(&clock, true).is_err());
}

/// Every command there is, with every value, to the device and to a node behind it:
/// only sessions, the keepalive and questions. No control (feature 31) and no LED
/// channel (feature 32) of any accessory, as Candela sets nothing on a be quiet!
/// device (question 23); nothing of the hub to the power supply.
#[test]
fn nothing_that_sets_something_can_go_out() {
    let questions = [
        wire::OPEN,
        wire::CLOSE,
        wire::KEEP,
        wire::DEVICE,
        wire::DESCRIBE,
        wire::READ,
    ];
    for feature in 0..=255u8 {
        for command in 0..=255u8 {
            let c = [feature, command];
            let asks = questions.contains(&c);
            let of_hub = [wire::HUB, wire::NODE].contains(&c);
            for data in [&[] as &[u8], &[1], &[1, 1]] {
                for hub in [true, false] {
                    let own = allowed(&packet(5, 1, c, data), hub).is_ok();
                    assert!(!own || asks || c == wire::ACTIVE || hub && of_hub, "{c:02X?}");
                    let within = packet(5, 1, wire::TO_NODE, &inner(2, 5, 1, c, data));
                    let within = allowed(&within, hub).is_ok();
                    assert!(!within || hub && asks, "{c:02X?} {data:?}");
                    if matches!(feature, 0x31 | 0x32) {
                        assert!(!own && !within, "{c:02X?} {data:?}");
                    }
                }
            }
        }
    }
    // Every `31 04` and `32 05`, whatever control or channel and value, and live colours.
    for index in 0..=255u8 {
        for v in 0..=255u8 {
            for c in [[0x31, 0x04], [0x32, 0x05]] {
                let p = packet(5, 1, wire::TO_NODE, &inner(2, 3, 1, c, &[index, v]));
                assert!(allowed(&p, true).is_err(), "{c:02X?} {index} {v}");
                assert!(allowed(&packet(5, 1, c, &[index, v]), true).is_err());
            }
        }
        let one = [index, 2, 3, 0, 0, 255, 0, 0, 0];
        let p = packet(5, 1, wire::TO_NODE, &inner(2, 3, 1, [0x32, 0x08], &one));
        assert!(allowed(&p, true).is_err(), "{index}");
    }
    // Section 11: to the power supply only a packet that is complete and well formed.
    // Damaged, another length, not a request, more than its length says, data that
    // doesn't belong to its command, a web page's session.
    for hub in [false, true] {
        let allowed = |r: &[u8]| allowed(r, hub);
        let good = packet(5, 1, wire::KEEP, &[]);
        assert!(allowed(&good).is_ok());
        assert!(allowed(&packet(5, 1, wire::READ, &[3])).is_ok());
        assert!(allowed(&good[..64]).is_err());
        assert!(allowed(&good[1..]).is_err());
        assert!(allowed(&[&good[..], &[0]].concat()).is_err());
        let mut p = good;
        p[63] ^= 1;
        assert!(allowed(&p).is_err());
        let mut p = good;
        p[40] = 1;
        assert!(allowed(&p).is_err());
        let crc = check_value(&p[1..63]).to_le_bytes();
        p[63..].copy_from_slice(&crc);
        assert!(allowed(&p).is_err());
        let mut p = good;
        p[4] = 1;
        let crc = check_value(&p[1..63]).to_le_bytes();
        p[63..].copy_from_slice(&crc);
        assert!(allowed(&p).is_err());
        assert!(allowed(&packet(5, 0, wire::KEEP, &[])).is_err());
        assert!(allowed(&packet(5, 1, wire::KEEP, &[0])).is_err());
        assert!(allowed(&packet(5, 1, wire::DEVICE, &[1])).is_err());
        assert!(allowed(&packet(5, 1, wire::READ, &[])).is_err());
        assert!(allowed(&packet(5, 1, wire::DESCRIBE, &[3, 0])).is_err());
        assert!(allowed(&packet(5, 1, wire::ACTIVE, &[1])).is_err());
        assert!(allowed(&packet(5, 1, wire::OPEN, &session_data(1, 1))).is_err());
        assert!(allowed(&packet(0, 1, wire::OPEN, &session_data(1, 2))).is_err());
        assert!(allowed(&packet(0, 1, wire::OPEN, &session_data(1, 1))).is_ok());
        assert_eq!(allowed(&packet(5, 1, wire::HUB, &[])).is_ok(), hub);
        assert_eq!(allowed(&packet(5, 1, wire::NODE, &[2])).is_ok(), hub);
        let read = packet(5, 1, wire::TO_NODE, &inner(2, 3, 1, wire::READ, &[1]));
        assert_eq!(allowed(&read).is_ok(), hub);
        // Battery questions went to the mice, which aren't opened any more.
        assert!(allowed(&packet(5, 1, [0x09, 0x01], &[])).is_err());
    }
}

#[test]
fn numbers_are_read_as_the_sensor_says() {
    let v = |number, exponent: i8, d: &[u8]| {
        Format::parse(&[2, number, exponent as u8])
            .unwrap()
            .value(d)
    };
    assert_eq!(v(3, -1, &[0x40, 0x01]), Some(32.0));
    assert_eq!(v(1, 0, &[0xFF]), Some(-1.0));
    assert_eq!(v(4, -3, &[0x88, 0x13, 0, 0]), Some(5.0));
    assert_eq!(v(2, 2, &[3, 0]), Some(300.0));
    assert_eq!(v(8, 0, &[0x00, 0x3E]), Some(1.5));
    assert_eq!(v(8, 0, &[0x00, 0x7C]), None);
    assert_eq!(v(9, 0, &1.5f32.to_le_bytes()), Some(1.5));
    assert_eq!(v(10, 0, &2.5f64.to_le_bytes()), Some(2.5));
    assert_eq!(v(4, 0, &[1, 2]), None);
    assert_eq!(Format::parse(&[2, 11, 0]), None);
}

/// Section 8.1 had speeds and lights from the controller's firmware 0.0.39 on. Since
/// the third check nothing is set whatever the firmware (question 23): it is only shown.
#[test]
fn nothing_is_set_whatever_the_firmware() {
    let good = [0x39, 0, 0, 0];
    for (versions, lasts, firmware) in [
        (vec![good], 5, Some("0.0.39")),
        (vec![[0x40, 0, 0, 0]], 5, Some("0.0.40")),
        (vec![[0, 1, 0, 0]], 5, Some("0.1.0")),
        (vec![[0x38, 0, 0, 0]], 5, Some("0.0.38")),
        (vec![good, [0x38, 0, 0, 0]], 5, Some("0.0.39")),
        (vec![], 5, None),
        (vec![good], 60, Some("0.0.39")),
    ] {
        let mut hub = Hub::new(0x10, &[(1, 0x8003)]);
        (hub.versions, hub.lasts) = (versions, lasts);
        let bench = Bench::new(hub);
        let mut d = bench.open();
        assert_eq!(d.notes(), ["Untested.", NOTE_READ]);
        assert_eq!(d.info.firmware.as_deref(), firmware);
        // Not even what the floors once let through goes out, whoever asks for it.
        bench.asked();
        for (c, data) in [([0x31, 0x04], [1, 60]), ([0x31, 0x04], [3, 1]), ([0x32, 0x05], [0, 2])] {
            let said = d.ask(Some(1), c, &data);
            assert!(matches!(said, Err(DeviceError::Protocol(_))), "{c:02X?}");
        }
        assert!(bench.asked().is_empty());
    }
}

#[test]
fn a_controller_that_is_only_read_shows_what_hangs_on_it() {
    let bench = Bench::new(Hub::new(0x10, &[(1, 0x8003), (2, 0x9C08), (3, 0x9C09)]));
    let mut d = bench.open();
    let s = d.sensors();
    assert_eq!(value(&s, "motherboard_duty"), Some(40.0));
    assert_eq!(value(&s, "node1_coolant"), Some(30.0));
    assert_eq!(value(&s, "node1_pump"), Some(1001.0));
    assert_eq!(value(&s, "node1_power"), Some(5.0));
    let labels: Vec<&str> = s.iter().map(|s| s.label.as_str()).collect();
    assert!(labels.contains(&"Light Loop pump"));
    // The Light Wings are only named (question 23).
    assert!(s.iter().all(|s| !s.id.contains("node2_") && !s.id.contains("node3_")));
    let named = |model| format!("The Light Wings (model {model}) isn't read: no public driver knows this model.");
    assert_eq!(d.notes(), ["Untested.".into(), NOTE_READ.into(), named("9C08"), named("9C09")]);
    // A round only reads values, node by node.
    bench.asked();
    d.read().unwrap();
    let a = bench.asked();
    assert_eq!(a.len(), 5);
    assert!(a.iter().all(|x| x.1 == wire::READ), "{a:02X?}");
    // The keepalives: the controller's every 2 seconds, a node's at half its time.
    bench.pass(Duration::from_secs(2));
    d.read().unwrap();
    let keeps = || -> Vec<u8> {
        let a = bench.asked();
        a.iter()
            .filter(|x| x.1 == wire::KEEP)
            .map(|x| x.0)
            .collect()
    };
    assert_eq!(keeps(), [0]);
    bench.pass(Duration::from_secs(2));
    d.read().unwrap();
    assert_eq!(keeps(), [0, 1]);
    // Letting go closes the node's session, then the controller's.
    d.stop().unwrap();
    let closed = [1, 0].map(|n| (n, wire::CLOSE));
    assert_eq!(bench.asked(), closed);
}

/// Question 23: a Light Loop other than the white 360 (`8003`), the Dark Rock Pro 6
/// and the Light Wings are named from their device information. Their session is
/// closed right after it, which ends what that read needed; no sensor is asked for,
/// no control, no LED channel, and nothing more goes to them in later rounds, until
/// the hub says that an accessory came or went.
#[test]
fn an_accessory_other_than_the_white_light_loop_is_only_named() {
    for model in [0x8000, 0x8001, 0x8002, 0x8800, 0x9C00, 0x9C07, 0x9C08, 0x9C0B] {
        let bench = Bench::new(Hub::new(0x10, &[(1, model), (2, 0x8003)]));
        let mut d = bench.open();
        let to_it = || -> Vec<Command> {
            let a = bench.asked();
            a.iter().filter(|x| x.0 == 1).map(|x| x.1).collect()
        };
        assert_eq!(to_it(), [wire::OPEN, wire::DEVICE, wire::CLOSE], "{model:04X}");
        let s = d.sensors();
        assert!(s.iter().all(|s| !s.id.contains("node1_")), "{model:04X}");
        assert_eq!(value(&s, "node2_coolant"), Some(30.0));
        let note = format!("(model {model:04X}) isn't read: no public driver knows this model.");
        assert!(d.notes().iter().any(|n| n.ends_with(&note)), "{model:04X}");
        for _ in 0..125 {
            bench.pass(Duration::from_secs(1));
            d.read().unwrap();
            assert!(to_it().is_empty(), "{model:04X}");
        }
        // News of the hub about a node's state doesn't change that.
        d.io.mock.push_reply(says(0, 0, [0x05, 0x04], &[]));
        d.read().unwrap();
        assert!(to_it().is_empty(), "{model:04X}");
        // One came or went: all are met afresh, and this one is named again.
        d.io.mock.push_reply(says(0, 0, [0x05, 0x02], &[2]));
        d.read().unwrap();
        assert_eq!(to_it(), [wire::OPEN, wire::DEVICE, wire::CLOSE], "{model:04X}");
        d.stop().unwrap();
        assert!(to_it().is_empty(), "{model:04X}");
    }
}

/// No be quiet! device gets a message of the controls (feature 31) or of the LED
/// channels (feature 32), and none a feature report, whatever hangs on it and however
/// long it runs (question 23).
#[test]
fn no_be_quiet_device_gets_a_control_or_an_led_message() {
    let all = [
        (1, 0x8000),
        (2, 0x8001),
        (3, 0x8002),
        (4, 0x8003),
        (5, 0x8800),
        (6, 0x9C00),
        (7, 0x9C0B),
        (8, 0xB400),
    ];
    for (own, nodes) in [(0x10, &all[..]), (0x23, &[][..]), (0x24, &[][..])] {
        let bench = Bench::new(Hub::new(own, nodes));
        let mut d = bench.open();
        for _ in 0..90 {
            bench.pass(Duration::from_secs(1));
            d.read().unwrap();
        }
        bench.hub().restart();
        for _ in 0..3 {
            d.read().unwrap();
        }
        d.stop().unwrap();
        let heard = bench.heard();
        assert!(heard.iter().all(|(_, c, _)| !matches!(c[0], 0x31 | 0x32)), "{own:04X}");
        let writes = d.io.mock.writes();
        assert!(!writes.is_empty() && d.io.mock.features().is_empty());
        // The power supply gets complete packets of the questions alone.
        for w in &writes {
            assert!(allowed(w, own == 0x10).is_ok(), "{w:02X?}");
        }
        if own != 0x10 {
            let theirs = [wire::OPEN, wire::CLOSE, wire::KEEP, wire::ACTIVE, wire::DEVICE, wire::DESCRIBE, wire::READ];
            assert!(heard.iter().all(|(n, c, _)| *n == 0 && theirs.contains(c)), "{own:04X}");
        }
    }
}

#[test]
fn an_unknown_accessory_is_left_alone_and_met_again_every_minute() {
    let bench = Bench::new(Hub::new(0x10, &[(1, 0xB400), (2, 0x8800)]));
    let mut d = bench.open();
    let met = || -> Vec<Command> {
        let a = bench.asked();
        a.iter().filter(|x| x.0 == 1).map(|x| x.1).collect()
    };
    let known = [wire::OPEN, wire::DEVICE, wire::CLOSE];
    assert_eq!(met(), known);
    assert!(d.sensors().iter().all(|s| !s.id.contains("node1_")));
    for s in 1..=125 {
        bench.pass(Duration::from_secs(1));
        d.read().unwrap();
        let again: &[Command] = if s % 60 == 0 { &known } else { &[] };
        assert_eq!(met(), again, "{s}");
    }
    // At once when the hub has news.
    d.io.mock.push_reply(says(0, 0, [0x05, 0x04], &[]));
    d.read().unwrap();
    assert_eq!(met(), known);
}

#[test]
fn a_node_of_another_protocol_is_left_alone() {
    let mut hub = Hub::new(0x10, &[(1, 0x8003), (2, 0x8003)]);
    hub.node(1).protocol = 2;
    let bench = Bench::new(hub);
    let mut d = bench.open();
    d.read().unwrap();
    let asked = bench.asked();
    assert!(asked.contains(&(0, wire::NODE)));
    assert!(asked.iter().all(|x| x.0 != 1));
    assert!(value(&d.sensors(), "node2_pump").is_some());
    // It was only for the moment.
    bench.hub().node(1).protocol = 1;
    for _ in 0..ODD_AGAIN.as_secs() {
        bench.pass(Duration::from_secs(1));
        d.read().unwrap();
    }
    assert!(value(&d.sensors(), "node1_pump").is_some());
}

/// Another program's answers reach every handle.
#[test]
fn a_session_opened_for_somebody_else_is_not_candelas() {
    let io = Answering {
        mock: MockIo::new(),
        // A connection number Candela never draws.
        rule: |r: &[u8]| vec![says(0, r[5], [r[6], r[7]], &[1, 2, 3, 4, 5, 1, 5])],
    };
    assert!(Io::open(io, Clock::default(), Model::Controller, test_info(DRIVER)).is_err());
}

#[test]
fn a_node_that_comes_or_goes_is_noticed() {
    let bench = Bench::new(Hub::new(0x10, &[(1, 0x8003)]));
    let mut d = bench.open();
    bench.hub().nodes.clear();
    bench.hub().plug(2, 0x8003);
    d.io.mock.push_reply(says(0, 0, [0x05, 0x02], &[2]));
    d.read().unwrap();
    let s = d.sensors();
    assert_eq!(value(&s, "node1_pump"), None);
    assert_eq!(value(&s, "node2_pump"), Some(1001.0));
}

#[test]
fn a_silent_node_does_not_end_the_others_and_rests() {
    let bench = Bench::new(Hub::new(0x10, &[(1, 0x8003), (2, 0x8003)]));
    bench.hub().node(1).silent = true;
    let mut d = bench.open();
    assert_eq!(value(&d.sensors(), "node2_coolant"), Some(30.0));
    bench.asked();
    d.read().unwrap();
    assert!(bench.asked().iter().all(|x| x.0 != 1));
    bench.hub().node(1).silent = false;
    for _ in 0..16 {
        bench.pass(Duration::from_secs(2));
        d.read().unwrap();
    }
    // They are numbered by their nodes, not by when they were met.
    let coolants = d
        .sensors()
        .into_iter()
        .filter(|s| s.id.ends_with("coolant"));
    let coolants: Vec<_> = coolants.map(|s| (s.id, s.label)).collect();
    assert!(coolants[0].0.ends_with("node1_coolant") && coolants[0].1.contains("Loop 1"));
    assert!(coolants[1].0.ends_with("node2_coolant") && coolants[1].1.contains("Loop 2"));
}

#[test]
fn another_program_gets_a_device_that_is_read_at_once() {
    let bench = Bench::new(Hub::new(0x23, &[]));
    let mut d = bench.open();
    bench.asked();
    d.io.mock.push_reply(says(0, 0, wire::ASKED, &[]));
    d.read().unwrap();
    assert_eq!(bench.asked(), [(0, wire::CLOSE)]);
    assert!(d.warning().is_some());
    let other = bench.hub().another();
    d.read().unwrap();
    assert!(bench.asked().is_empty());
    // Read once in a while, without a session that would move up behind the other.
    bench.pass(STEP_BACK);
    d.read().unwrap();
    let a = bench.asked();
    assert_eq!((a[0].1, a.last().unwrap().1), (wire::OPEN, wire::CLOSE));
    assert!(!d.sensors().is_empty() && d.warning().is_some());
    assert_eq!(bench.hub().open_sessions(), 1);
    bench.hub().end(other);
    bench.pass(STEP_BACK);
    d.read().unwrap();
    assert!(d.warning().is_none() && d.session.is_some());
}

#[test]
fn a_controller_that_is_only_read_does_not_hold_another_programs_speeds() {
    // The other program ends while this one opens its session, or while it finds out
    // what it has: this session moves up, and it would hold the other's speeds until it
    // ends as well.
    for upon in [wire::OPEN, wire::DEVICE] {
        let mut hub = Hub::new(0x10, &[(1, 0x8003)]);
        hub.shared = true;
        let other = hub.another();
        hub.node(1).hosted = true;
        let bench = Bench::new(hub);
        let mut d = bench.open();
        assert!(d.warning().is_some() && bench.hub().node(1).hosted);
        let ends = Box::new(move |h: &mut Hub| h.end(other));
        bench.hub().upon.push((upon, ends));
        bench.pass(STEP_BACK);
        d.read().unwrap();
        assert!(bench.hub().upon.is_empty() && bench.hub().active() != Some(other));
        assert!(!bench.hub().node(1).hosted, "{upon:02X?}");
        d.read().unwrap();
        assert!(d.warning().is_none() && value(&d.sensors(), "node1_coolant").is_some());
    }
}

/// Until the third check a controller whose firmware couldn't be read at first was
/// opened afresh once it could, to be driven. Nothing is set now, so it stays as it is.
#[test]
fn a_controller_is_never_opened_afresh_to_be_driven() {
    let mut hub = Hub::new(0x10, &[(1, 0x8003)]);
    hub.versions.clear();
    let bench = Bench::new(hub);
    let mut d = bench.open();
    assert!(d.read().is_ok() && d.info.firmware.is_none());
    // Its firmware can be read now, and its session ends.
    bench.hub().versions = vec![[0x39, 0, 0, 0]];
    bench.hub().restart();
    for _ in 0..2 {
        assert!(d.read().is_ok());
    }
    assert!(d.session.is_some() && d.info.firmware.as_deref() == Some("0.0.39"));
    assert_eq!(d.notes(), ["Untested.", NOTE_READ]);
}

/// Until the third check a firmware that couldn't be read was asked for every minute,
/// as speeds hung on it. It is asked for when a session is opened, for the device
/// page, and no more.
#[test]
fn the_firmware_is_asked_for_with_each_session_alone() {
    let mut hub = Hub::new(0x10, &[(1, 0x8003)]);
    hub.versions.clear();
    let bench = Bench::new(hub);
    let mut d = bench.open();
    let asked = |d: &mut Io<Line>, seconds: u64| {
        bench.asked();
        for _ in 0..seconds {
            bench.pass(Duration::from_secs(1));
            d.read().unwrap();
        }
        let asked = bench.asked().into_iter();
        asked.filter(|x| *x == (0, wire::DEVICE)).count()
    };
    assert_eq!(asked(&mut d, 5 * 60), 0);
    bench.hub().versions = vec![[0x39, 0, 0, 0]];
    assert_eq!(asked(&mut d, 5 * 60), 0);
    assert!(d.info.firmware.is_none());
    bench.hub().restart();
    assert_eq!(asked(&mut d, 2), 1);
    assert_eq!(d.info.firmware.as_deref(), Some("0.0.39"));
}

#[test]
fn a_session_that_ended_is_opened_again() {
    let bench = Bench::new(Hub::new(0x23, &[]));
    let mut d = bench.open();
    bench.hub().restart();
    d.read().unwrap();
    assert!(d.session.is_none() && d.sensors().is_empty());
    d.read().unwrap();
    assert!(!d.sensors().is_empty());
    // One that is over by the clock isn't asked about.
    bench.asked();
    bench.pass(Duration::from_secs(6));
    d.read().unwrap();
    assert_eq!(bench.asked()[0], (0, wire::OPEN));
    // One that another program has says so.
    bench.hub().status = 9;
    d.read().unwrap();
    assert!(d.warning().is_some());
}

/// The mice were read for their battery until the third check: no public driver
/// knows them, so they are named when found and not opened any more (question 23),
/// as the IO Controller Pro and the power supply's `0025` and `0026`.
#[test]
fn the_power_supply_is_read_and_the_ids_nobody_knows_are_not_opened() {
    for own in [0x23, 0x24] {
        let mut hub = Hub::new(own, &[]);
        hub.odd = 13;
        let d = Bench::new(hub).open();
        let s = d.sensors();
        assert_eq!(value(&s, "input_power"), Some(5.0));
        assert_eq!(value(&s, "input_voltage"), Some(12.0));
        assert_eq!(value(&s, "3v3_current"), Some(1.5));
        // It calls its sensor 13 a fan, so it isn't shown as a current.
        assert_eq!(value(&s, "12v2_current"), None);
        assert_eq!(d.notes(), ["Untested."]);
    }
    for pid in [0x0012, 0x0025, 0x0026, 0x0003, 0x0005, 0x0007] {
        assert_eq!(not_driven(pid), Some("no public driver knows this id"), "{pid:04x}");
        assert!(model(pid).is_none(), "{pid:04x}");
        assert!(SUPPORTED.iter().any(|d| d.pid == Some(pid)), "{pid:04x}");
    }
    for pid in [0x0010, 0x0023, 0x0024] {
        assert!(not_driven(pid).is_none() && model(pid).is_some(), "{pid:04x}");
    }
}

#[test]
fn screens_keyboards_and_loaders_are_not_in_the_table() {
    for pid in [
        0x000A, 0x0004, 0x0006, 0x0008, 0x0011, 0x0013, 0x0017, 0x0028, 0x0016, 0x0027, 0x0001,
        0x0009, 0x0002, 0x0018, 0x0029,
    ] {
        assert!(model(pid).is_none(), "{pid:04x}");
        assert!(!SUPPORTED.iter().any(|d| d.pid == Some(pid)));
    }
    // Each id of the table is opened, or named and not opened.
    let pids = SUPPORTED.iter().map(|d| d.pid.unwrap());
    assert!(pids.into_iter().all(|p| model(p).is_some() != not_driven(p).is_some()));
}

#[test]
fn a_collection_with_other_reports_is_left_alone() {
    let desc = |n: u8, out: bool| {
        let mut d = vec![
            0x06, 0x00, 0xFF, 0x09, 0x01, 0xA1, 0x01, 0x15, 0x00, 0x26, 0xFF, 0x00, 0x75, 0x08,
            0x95, n, 0x09, 0x01, 0x81, 0x02,
        ];
        if out {
            d.extend([0x09, 0x01, 0x91, 0x02]);
        }
        d.push(0xC0);
        d
    };
    assert!(check_descriptor(&desc(64, true)).is_ok());
    assert!(check_descriptor(&desc(64, false)).is_err());
    assert!(check_descriptor(&desc(32, true)).is_err());
}
