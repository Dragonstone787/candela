//! Tests of the VIA driver, with a scripted HID device ([`MockIo`]) only.
//!
//! The golden packets of section 13 are written as the description writes them
//! (`offset: bytes`, every other byte 00) and compared byte for byte with what the
//! driver writes.

use super::*;
use crate::hid_util::MockIo;
use crate::qmk_guard::{
    HELD, KEYS_REFUSED, LATE, LEFT_SHOWING, OPENS_LATER, QUIET, STOP_WAIT, WARNING, Wire, advance,
    manual,
};
use crate::{Interface, Matcher, keychron_qmk, lianli_uni_hub_slinf, rules};
use candela_core::keymap::{Change, NotWritten, Saved};
use effects::SHARKOON_COUNT;
use gate::{MAX_DIRECT_LEDS, RgbLimits, VialRgb};
use port::{DRAIN_MAX, REPORT_LEN, Reply};
use serde_json::json;
use std::time::Duration;

/// A request as hidapi writes it: report number 00, `bytes`, zeros up to 33.
fn req(bytes: &[u8]) -> Vec<u8> {
    let mut w = vec![0u8; REPORT_LEN + 1];
    w[1..1 + bytes.len()].copy_from_slice(bytes);
    w
}

/// A reply as hidapi returns it: `bytes`, zeros up to 32.
fn rep(bytes: &[u8]) -> Vec<u8> {
    let mut r = vec![0u8; REPORT_LEN];
    r[..bytes.len()].copy_from_slice(bytes);
    r
}

/// A golden packet as section 13 writes it: `len` bytes, each line's bytes from
/// its offset, every other byte 00.
fn packet(len: usize, lines: &[(usize, &str)]) -> Vec<u8> {
    let mut p = vec![0u8; len];
    for (offset, text) in lines {
        for (i, byte) in text.split_whitespace().enumerate() {
            p[offset + i] = u8::from_str_radix(byte, 16).unwrap();
        }
    }
    p
}

/// A golden request: one line from offset 0, 33 bytes.
fn golden_req(text: &str) -> Vec<u8> {
    packet(REPORT_LEN + 1, &[(0, text)])
}

/// What a test expects the driver to send, with the replies queued in order.
struct Script {
    mock: MockIo,
    expected: Vec<Vec<u8>>,
}

impl Script {
    fn new() -> Self {
        Self {
            mock: MockIo::new(),
            expected: Vec::new(),
        }
    }

    /// A request (payload, without the report number) and its reply.
    fn ask(&mut self, request: &[u8], reply: &[u8]) {
        self.expected.push(req(request));
        self.mock.push_reply(rep(reply));
    }

    /// A request whose reply is the request back (a set's echo).
    fn set(&mut self, request: &[u8]) {
        self.ask(request, request);
    }

    /// Every write so far matches the script, byte for byte.
    fn check(&self) {
        let writes = self.mock.writes();
        for (i, (got, want)) in writes.iter().zip(&self.expected).enumerate() {
            assert_eq!(hex(got), hex(want), "request {i}");
        }
        assert_eq!(
            writes.len(),
            self.expected.len(),
            "requests sent: {:?}",
            writes.iter().map(|w| hex(&w[1..6])).collect::<Vec<_>>()
        );
    }
}

fn meta(listed: bool, vial_marker: bool) -> Meta {
    Meta {
        id: "via:6332:3662:test".into(),
        vendor: "Sharkoon".into(),
        name: "SKILLER SGK50 S2".into(),
        location: "/dev/hidraw-test".into(),
        serial: vial_marker.then(|| recognition::VIAL_MARKER.to_string()),
        ids: (0x6332, 0x3662),
        vial_marker,
        listed,
        pauses: Pauses::default(),
        own: OwnLighting::default(),
    }
}

fn connect_mock(mock: &MockIo, listed: bool, vial_marker: bool) -> Result<Via<Wire>, String> {
    connect_wire(&Wire::over(mock), listed, vial_marker)
}

fn connect_wire(wire: &Wire, listed: bool, vial_marker: bool) -> Result<Via<Wire>, String> {
    connect(
        Port::new(wire.clone(), Gate::Version),
        meta(listed, vial_marker),
    )
}

/// A Vial board opened as the service opens it, with the records `own`.
fn connect_kept(mock: &MockIo, own: &OwnLighting) -> Result<Via<Wire>, String> {
    connect(Port::new(Wire::over(mock), Gate::Version), Meta { own: own.clone(), ..meta(false, true) })
}

const BLUE: Rgb = Rgb::new(0, 0, 255);
const RED: Rgb = Rgb::new(255, 0, 0);
const GREEN: Rgb = Rgb::new(0, 255, 0);

// --- Recognition -----------------------------------------------------------

fn seen(vid: u16, pid: u16, serial: Option<&str>) -> Seen<'_> {
    Seen {
        vid,
        pid,
        serial,
        bluetooth: false,
    }
}

#[test]
fn the_entries_are_one_for_any_maker_and_the_listed_sharkoon_boards() {
    let any = &SUPPORTED[0];
    assert!(any.any_vendor() && any.pid.is_none());
    assert_eq!((any.usage_page, any.usage), (Some(0xFF60), Some(0x61)));
    let ids: Vec<(u16, Option<u16>)> = SUPPORTED[1..].iter().map(|e| (e.vid, e.pid)).collect();
    assert_eq!(
        ids,
        [
            (0x6332, Some(0x3662)),
            (0x6332, Some(0x3663)),
            (0x6332, Some(0x1020))
        ]
    );
    for e in SUPPORTED {
        assert!(e.experimental && e.driver == DRIVER);
        assert_eq!((e.usage_page, e.usage), (Some(0xFF60), Some(0x61)));
    }
}

#[test]
fn the_bootloader_and_bluetooth_are_never_opened() {
    let listed = &SUPPORTED[1];
    for serial in ["vibl:d4f8159c", "xx vibl:d4f8159c yy"] {
        let b = recognition::before_sending(&seen(0x6332, 0x3662, Some(serial)), listed);
        assert!(matches!(b, Before::Refuse(_)), "{serial}: {b:?}");
    }
    let bluetooth = Seen {
        bluetooth: true,
        ..seen(0x6332, 0x3662, Some("vial:f64c2b3c"))
    };
    assert!(matches!(
        recognition::before_sending(&bluetooth, listed),
        Before::Refuse(_)
    ));
}

#[test]
fn only_marked_listed_or_chosen_boards_are_probed() {
    let any = &SUPPORTED[0];
    let sharkoon = &SUPPORTED[1];
    // The Vial marker, wherever the ids come from.
    let marked = seen(0x1234, 0x5678, Some("vial:f64c2b3c"));
    assert_eq!(
        recognition::before_sending(&marked, any),
        Before::Probe(Probe::VialMarker)
    );
    // A listed board.
    for e in &SUPPORTED[1..] {
        let s = seen(e.vid, e.pid.unwrap(), Some("0001"));
        assert_eq!(
            recognition::before_sending(&s, e),
            Before::Probe(Probe::Listed)
        );
    }
    // A board a device rule opens as a listed one: the user turned it on.
    let ruled = seen(0x1234, 0x5678, None);
    assert_eq!(
        recognition::before_sending(&ruled, sharkoon),
        Before::Probe(Probe::Chosen)
    );
    // Anything else on FF60/61: named, never probed.
    assert_eq!(recognition::before_sending(&ruled, any), Before::Unprobed);
    let note = unprobed("Some Keyboard", &ruled);
    assert!(
        note.contains("1234:5678") && note.contains("device rule"),
        "{note}"
    );
}

#[test]
fn a_keychron_board_and_claimed_ids_never_reach_this_driver() {
    let rule = |id: &str, usb: &str, like: [&str; 2]| {
        rules::DeviceRule::parse(
            &json!({
                "id": id, "name": "Ruled board",
                "usb": { "vid": usb.split(':').next().unwrap(), "pid": usb.split(':').nth(1).unwrap() },
                "like": { "vid": like[0], "pid": like[1] }
            })
            .to_string(),
        )
        .unwrap()
    };
    let rules_in = [
        // A keyboard the user turned on, like a listed Sharkoon board.
        rule("test.vial_like", "1234:5678", ["6332", "3662"]),
        // A device a rule gives to another driver (like an Aura controller: a rule
        // can't name the UNI HUB SL-INF it named before, whose driver runs fans).
        rule("test.hub", "0cf2:a1f0", ["0b05", "19af"]),
    ];
    let matcher = Matcher::new(&rules_in);
    let raw = |vid, pid| Interface::new(vid, pid, 1, 0xFF60, 0x61, "");

    // Keychron's raw interface is Keychron's.
    let m = matcher.find(&raw(0x3434, 0x0B10)).unwrap();
    assert_eq!(m.open_as.driver, keychron_qmk::DRIVER);
    // Ids another driver lists, and a rule's ids for another driver: never this
    // driver's entry for any maker.
    let hub = lianli_uni_hub_slinf::SUPPORTED[0];
    assert!(
        matcher
            .find(&raw(hub.vid, hub.pid.unwrap()))
            .is_none_or(|m| m.open_as.driver != DRIVER)
    );
    assert!(
        matcher
            .find(&raw(0x0CF2, 0xA1F0))
            .is_none_or(|m| m.open_as.driver != DRIVER)
    );
    // The rule like a Sharkoon board: this driver, as that board, through the rule.
    let m = matcher.find(&raw(0x1234, 0x5678)).unwrap();
    assert!(m.rule.is_some() && *m.open_as == SUPPORTED[1]);
    // A listed board: its own entry. Anything else: the entry for any maker.
    let m = matcher.find(&raw(0x6332, 0x3663)).unwrap();
    assert_eq!(*m.entry, SUPPORTED[2]);
    let m = matcher.find(&raw(0xFEED, 0x0001)).unwrap();
    assert_eq!(*m.entry, SUPPORTED[0]);
}

/// QMK's raw interface as section 3 describes it, with `input` and `output` byte
/// counts, an optional report id and an optional feature report.
fn raw_descriptor(input: u8, output: u8, report_id: Option<u8>, feature: bool) -> Vec<u8> {
    let mut d = vec![0x06, 0x60, 0xFF, 0x09, 0x61, 0xA1, 0x01];
    if let Some(id) = report_id {
        d.extend([0x85, id]);
    }
    d.extend([
        0x09, 0x62, 0x15, 0x00, 0x26, 0xFF, 0x00, 0x95, input, 0x75, 0x08, 0x81, 0x02,
    ]);
    d.extend([
        0x09, 0x63, 0x15, 0x00, 0x26, 0xFF, 0x00, 0x95, output, 0x75, 0x08, 0x91, 0x02,
    ]);
    if feature {
        d.extend([0x09, 0x64, 0x95, 0x01, 0x75, 0x08, 0xB1, 0x02]);
    }
    d.push(0xC0);
    d
}

#[test]
fn only_32_byte_reports_without_report_id_are_qmks_raw_interface() {
    assert_eq!(
        recognition::check_reports(&raw_descriptor(32, 32, None, false)),
        Ok(())
    );
    // With a second collection of its own (a consumer control with report id 2).
    let mut two = raw_descriptor(32, 32, None, false);
    two.extend([
        0x05, 0x0C, 0x09, 0x01, 0xA1, 0x01, 0x85, 0x02, 0x95, 0x01, 0x75, 0x10, 0x81, 0x00, 0xC0,
    ]);
    assert_eq!(recognition::check_reports(&two), Ok(()));
    for (what, desc) in [
        ("64-byte reports", raw_descriptor(64, 64, None, false)),
        ("a shorter output", raw_descriptor(32, 8, None, false)),
        ("a report id", raw_descriptor(32, 32, Some(1), false)),
        ("a feature report", raw_descriptor(32, 32, None, true)),
        ("another usage page", {
            let mut d = raw_descriptor(32, 32, None, false);
            d[1] = 0x61;
            d
        }),
        ("no descriptor", Vec::new()),
    ] {
        assert!(recognition::check_reports(&desc).is_err(), "{what}");
    }
}

#[test]
fn golden_13_1_the_version_read_and_what_its_reply_makes_of_the_board() {
    assert_eq!(req(&Request::version().bytes), packet(33, &[(0, "00 01")]));
    let qmk = packet(32, &[(0, "01 00 0D")]).try_into().unwrap();
    let vial: Reply = packet(32, &[(0, "01 00 09")]).try_into().unwrap();
    assert_eq!(
        recognition::judge_version(Some(&qmk), false),
        Ok((13, Layout::Channels))
    );
    assert_eq!(
        recognition::judge_version(Some(&vial), true),
        Ok((9, Layout::Vial))
    );
    // Protocol 9 without the marker, and versions this driver doesn't know.
    assert!(recognition::judge_version(Some(&vial), false).is_err());
    for version in [0u8, 7, 8, 0x0A, 0x0E, 0x20] {
        let r: Reply = rep(&[0x01, 0x00, version]).try_into().unwrap();
        assert!(
            recognition::judge_version(Some(&r), true).is_err(),
            "{version}"
        );
    }
    for v in [0x0B, 0x0C, 0x0D] {
        let r: Reply = rep(&[0x01, 0x00, v]).try_into().unwrap();
        assert_eq!(
            recognition::judge_version(Some(&r), false),
            Ok((u16::from(v), Layout::Channels))
        );
    }
    let high: Reply = rep(&[0x01, 0x01, 0x0D]).try_into().unwrap();
    assert!(recognition::judge_version(Some(&high), false).is_err());
    let unhandled: Reply = rep(&[0xFF]).try_into().unwrap();
    assert!(recognition::judge_version(Some(&unhandled), false).is_err());
    assert!(recognition::judge_version(None, true).is_err());
}

#[test]
fn no_reply_to_the_version_read_means_one_retry_then_nothing_more() {
    let mut s = Script::new();
    s.expected.push(golden_req("00 01"));
    s.expected.push(golden_req("00 01"));
    assert!(connect_mock(&s.mock, true, false).is_err());
    s.check();
}

#[test]
fn any_other_version_reply_means_nothing_more_is_sent() {
    for reply in [
        rep(&[0xFF]),
        rep(&[0x01, 0x00, 0x0E]),
        rep(&[0x01, 0x00, 0x09]),
        rep(&[0x01, 0x00, 0x0A]),
    ] {
        let mut s = Script::new();
        s.ask(&[0x01], &reply);
        // A reply to anything after would be taken: there must be no request.
        s.mock.push_reply(rep(&[0x08, 0x03, 0x01, 0xB9]));
        assert!(connect_mock(&s.mock, true, false).is_err());
        s.check();
    }
}

// --- Protocol 11 to 13: a Sharkoon board -----------------------------------

/// Opening a Sharkoon board at protocol 13 (13.1, 13.2): an RGB matrix only.
fn sharkoon_open(s: &mut Script) {
    s.ask(&[0x01], &[0x01, 0x00, 0x0D]);
    s.ask(&[0x08, 0x03, 0x01], &[0x08, 0x03, 0x01, 0xB9]);
    s.ask(&[0x08, 0x05, 0x01], &[0xFF, 0x05, 0x01]);
    s.ask(&[0x08, 0x02, 0x01], &[0xFF, 0x02, 0x01]);
    s.ask(&[0x08, 0x01, 0x01], &[0xFF, 0x01, 0x01]);
}

/// Start on it with the effect read at start: values, count, Candela's effect.
fn sharkoon_start(s: &mut Script, effect: u8) {
    s.ask(&[0x08, 0x03, 0x02], &[0x08, 0x03, 0x02, effect]);
    s.ask(&[0x08, 0x03, 0x01], &[0x08, 0x03, 0x01, 0xB9]);
    s.ask(&[0x08, 0x03, 0x03], &[0x08, 0x03, 0x03, 0x7F]);
    s.ask(&[0x08, 0x03, 0x04], &[0x08, 0x03, 0x04, 0x00, 0xFF]);
    if effect == 0 {
        // Off: Candela's effect switches it on before the count.
        s.set(&[0x07, 0x03, 0x02, 0x01]);
    }
    s.set(&[0x07, 0x03, 0x02, 0xFF]);
    s.ask(&[0x08, 0x03, 0x02], &[0x08, 0x03, 0x02, 0x2C]);
    s.set(&[0x07, 0x03, 0x02, 0x01]);
}

/// Stop: the start values of 13.3 back (13.6), with the read-back of 4.5.
fn sharkoon_stop(s: &mut Script, effect: u8) {
    s.set(&[0x07, 0x03, 0x04, 0x00, 0xFF]);
    s.set(&[0x07, 0x03, 0x03, 0x7F]);
    s.set(&[0x07, 0x03, 0x01, 0xB9]);
    s.ask(&[0x08, 0x03, 0x01], &[0x08, 0x03, 0x01, 0xB7]);
    s.set(&[0x07, 0x03, 0x01, 0xBA]);
    s.ask(&[0x08, 0x03, 0x01], &[0x08, 0x03, 0x01, 0xB7]);
    s.set(&[0x07, 0x03, 0x01, 0xBB]);
    s.ask(&[0x08, 0x03, 0x01], &[0x08, 0x03, 0x01, 0xB9]);
    s.set(&[0x07, 0x03, 0x02, effect]);
}

#[test]
fn golden_13_2_to_13_6_a_sharkoon_board_from_probe_to_stop() {
    let mut s = Script::new();
    sharkoon_open(&mut s);
    sharkoon_start(&mut s, 0x0D);
    // One colour, blue, as bright as the command allows (13.5).
    s.set(&[0x07, 0x03, 0x04, 0xAA, 0xFF]);
    s.set(&[0x07, 0x03, 0x01, 0xFF]);
    sharkoon_stop(&mut s, 0x0D);

    let mut dev = connect_mock(&s.mock, true, false).unwrap();
    assert_eq!(dev.zones().len(), 1);
    assert_eq!(dev.zones()[0].name, "RGB matrix");
    assert_eq!(dev.info().firmware.as_deref(), Some("VIA protocol 13"));
    dev.start().unwrap();
    dev.write_frame(&[BLUE]).unwrap();
    // Unchanged: nothing goes out.
    dev.write_frame(&[BLUE]).unwrap();
    dev.stop().unwrap();
    s.check();

    // The golden packets, as section 13 writes them, in the order sent.
    let w = s.mock.writes();
    let golden = [
        (0, "00 01"),
        (1, "00 08 03 01"),
        (2, "00 08 05 01"),
        (3, "00 08 02 01"),
        (4, "00 08 01 01"),
        (5, "00 08 03 02"),
        (7, "00 08 03 03"),
        (8, "00 08 03 04"),
        (9, "00 07 03 02 FF"),
        (10, "00 08 03 02"),
        (11, "00 07 03 02 01"),
        (12, "00 07 03 04 AA FF"),
        (13, "00 07 03 01 FF"),
        (14, "00 07 03 04 00 FF"),
        (15, "00 07 03 03 7F"),
        (20, "00 07 03 01 BB"),
        (22, "00 07 03 02 0D"),
    ];
    for (i, text) in golden {
        assert_eq!(hex(&w[i]), hex(&golden_req(text)), "request {i}");
    }
    // The replies of 13.2 to 13.5 as the device sends them.
    assert_eq!(
        rep(&[0x08, 0x03, 0x01, 0xB9]),
        packet(32, &[(0, "08 03 01 B9")])
    );
    assert_eq!(rep(&[0xFF, 0x02, 0x01]), packet(32, &[(0, "FF 02 01")]));
    assert_eq!(
        rep(&[0x08, 0x03, 0x02, 0x2C]),
        packet(32, &[(0, "08 03 02 2C")])
    );
    assert_eq!(
        rep(&[0x07, 0x03, 0x04, 0xAA, 0xFF]),
        packet(32, &[(0, "07 03 04 AA FF")])
    );
}

#[test]
fn a_system_that_was_off_is_switched_on_before_the_count_and_off_again_at_stop() {
    let mut s = Script::new();
    sharkoon_open(&mut s);
    sharkoon_start(&mut s, 0x00);
    sharkoon_stop(&mut s, 0x00);
    let mut dev = connect_mock(&s.mock, true, false).unwrap();
    dev.start().unwrap();
    dev.stop().unwrap();
    s.check();
}

#[test]
fn after_a_crash_candelas_lighting_is_not_taken_for_the_boards_own() {
    // The first session (board effect 13) is killed; the board still shows effect 1.
    let mut s = Script::new();
    sharkoon_open(&mut s);
    sharkoon_start(&mut s, 0x0D);
    let mut first = connect_mock(&s.mock, true, false).unwrap();
    first.start().unwrap();
    let own = first.kept.own.clone();
    drop(first);
    // Effect 1 is Candela's: effect 13 comes back at stop. Any other is the board's.
    for (shown, back) in [(0x01, 0x0D), (0x08, 0x08)] {
        let mut s = Script::new();
        sharkoon_open(&mut s);
        sharkoon_start(&mut s, shown);
        sharkoon_stop(&mut s, back);
        let mut dev = connect_mock(&s.mock, true, false).unwrap();
        // What the first session kept, for each of the two, in a new run. (Changed in the
        // second round of review: the records go with what Candela set, and with the
        // board they were read from, so the copy is the whole of them.)
        let kept: channels::Start = own.kept("via:6332:3662:test/rgb_matrix").unwrap();
        assert_eq!(kept.effect, 0x0D);
        dev.kept.own = own.restarted();
        dev.start().unwrap();
        dev.stop().unwrap();
        s.check();
        assert_eq!(dev.kept.own.kept::<channels::Start>("via:6332:3662:test/rgb_matrix"), None);
    }
}

#[test]
fn a_keychron_board_its_own_driver_hands_over_is_probed() {
    let entry = &crate::keychron_qmk::SUPPORTED[0];
    assert_eq!(
        recognition::before_sending(&seen(0x3434, 0x0110, None), entry),
        Before::Probe(Probe::Chosen)
    );
}

#[test]
fn the_effects_are_counted_once_and_named_only_on_a_listed_board_with_44() {
    for listed in [true, false] {
        let mut s = Script::new();
        sharkoon_open(&mut s);
        sharkoon_start(&mut s, 0x0D);
        sharkoon_stop(&mut s, 0x0D);
        // The second start reads the start values again but doesn't count.
        s.ask(&[0x08, 0x03, 0x02], &[0x08, 0x03, 0x02, 0x0D]);
        s.ask(&[0x08, 0x03, 0x01], &[0x08, 0x03, 0x01, 0xB9]);
        s.ask(&[0x08, 0x03, 0x03], &[0x08, 0x03, 0x03, 0x7F]);
        s.ask(&[0x08, 0x03, 0x04], &[0x08, 0x03, 0x04, 0x00, 0xFF]);
        s.set(&[0x07, 0x03, 0x02, 0x01]);
        let mut dev = connect_mock(&s.mock, listed, false).unwrap();
        dev.start().unwrap();
        let options = dev.options();
        let effect = options
            .iter()
            .find(|o| o.key == "rgb_matrix_effect")
            .unwrap();
        let candela_core::OptionKind::Choice { options: labels } = &effect.kind else {
            panic!("not a choice");
        };
        assert_eq!(
            labels.len(),
            usize::from(SHARKOON_COUNT),
            "Candela's colours and 2 to 44"
        );
        assert_eq!(labels[0], effects::CANDELA);
        if listed {
            assert_eq!(labels[4], "Breathing", "effect 5 (9.2)");
            assert_eq!(labels[43], "Splashes in one colour from several keys");
        } else {
            assert_eq!(labels[4], "Effect 5");
        }
        dev.stop().unwrap();
        dev.start().unwrap();
        s.check();
    }
}

#[test]
fn a_chosen_board_effect_and_speed_go_out_with_the_next_frame() {
    let mut s = Script::new();
    sharkoon_open(&mut s);
    // Restored before start: effect 5, speed 200.
    s.ask(&[0x08, 0x03, 0x02], &[0x08, 0x03, 0x02, 0x0D]);
    s.ask(&[0x08, 0x03, 0x01], &[0x08, 0x03, 0x01, 0xB9]);
    s.ask(&[0x08, 0x03, 0x03], &[0x08, 0x03, 0x03, 0x7F]);
    s.ask(&[0x08, 0x03, 0x04], &[0x08, 0x03, 0x04, 0x00, 0xFF]);
    s.set(&[0x07, 0x03, 0x02, 0xFF]);
    s.ask(&[0x08, 0x03, 0x02], &[0x08, 0x03, 0x02, 0x2C]);
    s.set(&[0x07, 0x03, 0x02, 0x05]);
    s.set(&[0x07, 0x03, 0x03, 0xC8]);
    // A frame: colour and brightness.
    s.set(&[0x07, 0x03, 0x04, 0x00, 0xFF]);
    s.set(&[0x07, 0x03, 0x01, 0xFF]);
    // Back to Candela's colours while running: effect 1 with the next frame.
    s.set(&[0x07, 0x03, 0x02, 0x01]);
    s.set(&[0x07, 0x03, 0x03, 0xC8]);
    let mut dev = connect_mock(&s.mock, true, false).unwrap();
    dev.set_option("rgb_matrix_effect", &json!("Breathing"))
        .unwrap();
    dev.set_option("rgb_matrix_speed", &json!(200)).unwrap();
    assert!(dev.set_option("rgb_matrix_effect", &json!(5)).is_err());
    assert!(dev.set_option("audio_effect", &json!("Effect 2")).is_err());
    dev.start().unwrap();
    dev.write_frame(&[RED]).unwrap();
    dev.set_option("rgb_matrix_effect", &json!(effects::CANDELA))
        .unwrap();
    dev.write_frame(&[RED]).unwrap();
    s.check();
}

#[test]
fn black_keeps_the_colour_and_sets_brightness_0() {
    let mut s = Script::new();
    sharkoon_open(&mut s);
    sharkoon_start(&mut s, 0x0D);
    s.set(&[0x07, 0x03, 0x04, 0xAA, 0xFF]);
    s.set(&[0x07, 0x03, 0x01, 0xFF]);
    s.set(&[0x07, 0x03, 0x01, 0x00]);
    // Blue again: only the brightness changed.
    s.set(&[0x07, 0x03, 0x01, 0xFF]);
    // Forgotten: both again.
    s.set(&[0x07, 0x03, 0x04, 0xAA, 0xFF]);
    s.set(&[0x07, 0x03, 0x01, 0xFF]);
    let mut dev = connect_mock(&s.mock, true, false).unwrap();
    dev.start().unwrap();
    dev.write_frame(&[BLUE]).unwrap();
    dev.write_frame(&[Rgb::BLACK]).unwrap();
    dev.write_frame(&[BLUE]).unwrap();
    dev.forget_shown();
    dev.write_frame(&[BLUE]).unwrap();
    s.check();
}

#[test]
fn every_system_found_is_a_zone_and_the_backlight_takes_brightness_only() {
    let mut s = Script::new();
    s.ask(&[0x01], &[0x01, 0x00, 0x0B]);
    s.ask(&[0x08, 0x03, 0x01], &[0xFF, 0x03, 0x01]);
    s.ask(&[0x08, 0x05, 0x01], &[0x08, 0x05, 0x01, 0x40]);
    s.ask(&[0x08, 0x02, 0x01], &[0x08, 0x02, 0x01, 0x80]);
    s.ask(&[0x08, 0x01, 0x01], &[0x08, 0x01, 0x01, 0x55]);
    // Start: LED matrix (no colour), RGB light, backlight (and its breathing).
    s.ask(&[0x08, 0x05, 0x02], &[0x08, 0x05, 0x02, 0x03]);
    s.ask(&[0x08, 0x05, 0x01], &[0x08, 0x05, 0x01, 0x40]);
    s.ask(&[0x08, 0x05, 0x03], &[0x08, 0x05, 0x03, 0x10]);
    s.set(&[0x07, 0x05, 0x02, 0xFF]);
    s.ask(&[0x08, 0x05, 0x02], &[0x08, 0x05, 0x02, 0x08]);
    s.set(&[0x07, 0x05, 0x02, 0x01]);
    s.ask(&[0x08, 0x02, 0x02], &[0x08, 0x02, 0x02, 0x02]);
    s.ask(&[0x08, 0x02, 0x01], &[0x08, 0x02, 0x01, 0x80]);
    s.ask(&[0x08, 0x02, 0x03], &[0x08, 0x02, 0x03, 0x20]);
    s.ask(&[0x08, 0x02, 0x04], &[0x08, 0x02, 0x04, 0x10, 0x20]);
    s.set(&[0x07, 0x02, 0x02, 0xFF]);
    s.ask(&[0x08, 0x02, 0x02], &[0x08, 0x02, 0x02, 0x0A]);
    s.set(&[0x07, 0x02, 0x02, 0x01]);
    s.ask(&[0x08, 0x01, 0x01], &[0x08, 0x01, 0x01, 0x55]);
    s.ask(&[0x08, 0x01, 0x02], &[0x08, 0x01, 0x02, 0x01]);
    // A frame: brightness for the LED matrix, colour and brightness for the light,
    // brightness for the backlight.
    s.set(&[0x07, 0x05, 0x01, 0xFF]);
    s.set(&[0x07, 0x02, 0x04, 0x00, 0xFF]);
    s.set(&[0x07, 0x02, 0x01, 0xFF]);
    s.set(&[0x07, 0x01, 0x01, 0x80]);
    let mut dev = connect_mock(&s.mock, false, false).unwrap();
    let names: Vec<&str> = dev.zones().iter().map(|z| z.name.as_str()).collect();
    assert_eq!(names, ["LED matrix", "RGB light", "Backlight"]);
    assert!(matches!(
        dev.capabilities().output,
        OutputMode::ZoneColors { .. }
    ));
    assert_eq!(dev.info().firmware.as_deref(), Some("VIA protocol 11"));
    dev.start().unwrap();
    assert!(dev.capabilities().notes.iter().any(|n| n == BREATHING_NOTE));
    dev.write_frame(&[GREEN, RED, Rgb::new(128, 0, 0)]).unwrap();
    s.check();
    // Options: effect and speed for the two systems with effects, none for the backlight.
    let keys: Vec<String> = dev.options().into_iter().map(|o| o.key).collect();
    assert_eq!(
        keys,
        [
            "led_matrix_effect",
            "led_matrix_speed",
            "rgb_light_effect",
            "rgb_light_speed"
        ]
    );
}

#[test]
fn a_board_without_lighting_that_answers_is_left() {
    let mut s = Script::new();
    s.ask(&[0x01], &[0x01, 0x00, 0x0C]);
    for channel in [0x03, 0x05, 0x02, 0x01] {
        s.ask(&[0x08, channel, 0x01], &[0xFF, channel, 0x01]);
    }
    assert!(connect_mock(&s.mock, true, false).is_err());
    s.check();
}

// --- Protocol 9: Vial without VialRGB --------------------------------------

/// Opening a Vial board without VialRGB, with an RGB system and no backlight
/// (13.7, 13.8).
fn vial_open(s: &mut Script) {
    s.ask(&[0x01], &[0x01, 0x00, 0x09]);
    s.ask(
        &[0xFE, 0x00],
        &[
            0x06, 0, 0, 0, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x00,
        ],
    );
    s.ask(&[0x08, 0x81, 0x5A, 0xA5], &[0x08, 0x81, 0x01, 0xA5]);
    s.ask(&[0x08, 0x0A, 0x5A, 0xA5], &[0x08, 0x0A, 0x5A, 0xA5]);
    s.ask(&[0x08, 0x0A, 0xA5, 0x5A], &[0x08, 0x0A, 0xA5, 0x5A]);
}

/// Start values: effect 1, brightness 80, colour (0, 255); `on` from the
/// colour-write test.
fn vial_start_values(s: &mut Script, on: bool) {
    s.ask(&[0x08, 0x81], &[0x08, 0x81, 0x01]);
    s.ask(&[0x08, 0x80], &[0x08, 0x80, 0x50]);
    s.ask(&[0x08, 0x83], &[0x08, 0x83, 0x00, 0xFF]);
    s.set(&[0x07, 0x83, 0x01, 0xFF]);
    let back = if on { 0x01 } else { 0x00 };
    s.ask(&[0x08, 0x83], &[0x08, 0x83, back, 0xFF]);
    s.set(&[0x07, 0x83, 0x00, 0xFF]);
}

#[test]
fn golden_13_7_and_13_8_a_vial_board_without_vialrgb() {
    let mut s = Script::new();
    vial_open(&mut s);
    vial_start_values(&mut s, true);
    s.set(&[0x07, 0x81, 0xFF]);
    s.ask(&[0x08, 0x81], &[0x08, 0x81, 0x2C]);
    s.set(&[0x07, 0x81, 0x01]);
    // A full-brightness frame: at most the brightness the board had (80).
    s.set(&[0x07, 0x83, 0x00, 0xFF]);
    s.set(&[0x07, 0x80, 0x50]);
    // Half as bright: half of 80.
    s.set(&[0x07, 0x80, 0x28]);
    // Stop: colour, brightness, the effect twice.
    s.set(&[0x07, 0x83, 0x00, 0xFF]);
    s.set(&[0x07, 0x80, 0x50]);
    s.set(&[0x07, 0x81, 0x01]);
    s.set(&[0x07, 0x81, 0x01]);
    let mut dev = connect_mock(&s.mock, false, true).unwrap();
    assert_eq!(dev.zones().len(), 1);
    assert_eq!(
        dev.info().firmware.as_deref(),
        Some("Vial protocol 6 (VIA protocol 9)")
    );
    // No speed option on protocol 9 (section 14, question 14).
    let keys: Vec<String> = dev.options().into_iter().map(|o| o.key).collect();
    assert_eq!(keys, ["rgb_effect"]);
    dev.start().unwrap();
    dev.write_frame(&[RED]).unwrap();
    dev.write_frame(&[Rgb::new(128, 0, 0)]).unwrap();
    dev.stop().unwrap();
    s.check();

    let w = s.mock.writes();
    assert_eq!(hex(&w[1]), hex(&golden_req("00 FE 00")));
    assert_eq!(hex(&w[2]), hex(&golden_req("00 08 81 5A A5")));
    assert_eq!(hex(&w[6]), hex(&golden_req("00 08 80")));
    assert_eq!(hex(&w[13]), hex(&golden_req("00 07 81 01")));
    // The constructed replies of 13.7 and 13.8, and what they say.
    let sent = Request::vial_read().bytes;
    let read: Reply = packet(
        32,
        &[(0, "06 00 00 00 11 22 33 44 55 66 77 88 01 00 00 00")],
    )
    .try_into()
    .unwrap();
    assert!(Request::vial_read().answered_by(&read));
    let parsed = vial::parse_vial_read(&read, &sent).unwrap();
    assert_eq!(parsed.protocol, 6);
    assert_eq!(
        parsed.board,
        [0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88]
    );
    assert!(parsed.vialrgb);
    assert_eq!(
        vial::parse_vial_read(&sent, &sent),
        None,
        "an unchanged reply"
    );
    let handled: Reply = packet(32, &[(0, "08 81 01 A5")]).try_into().unwrap();
    let unhandled: Reply = packet(32, &[(0, "08 81 5A A5")]).try_into().unwrap();
    let probe = Request::short(0x08, 0x81, &vial::FIRST_PATTERN);
    assert!(probe.answered_by(&handled) && probe.answered_by(&unhandled));
    let brightness: Reply = packet(32, &[(0, "08 80 50")]).try_into().unwrap();
    assert!(vial::get(vial::BRIGHTNESS).answered_by(&brightness));
    assert!(!probe.answered_by(&brightness));
}

#[test]
fn a_vial_board_that_was_off_gets_its_effect_twice_and_goes_off_again() {
    let mut s = Script::new();
    vial_open(&mut s);
    vial_start_values(&mut s, false);
    s.set(&[0x07, 0x81, 0x01]);
    s.set(&[0x07, 0x81, 0x01]);
    s.set(&[0x07, 0x81, 0xFF]);
    s.ask(&[0x08, 0x81], &[0x08, 0x81, 0x2C]);
    s.set(&[0x07, 0x81, 0x01]);
    s.set(&[0x07, 0x83, 0x00, 0xFF]);
    s.set(&[0x07, 0x80, 0x50]);
    s.set(&[0x07, 0x81, 0x00]);
    let mut dev = connect_mock(&s.mock, false, true).unwrap();
    dev.start().unwrap();
    dev.stop().unwrap();
    s.check();
}

#[test]
fn a_vial_board_at_brightness_0_stays_dark_and_says_why() {
    let mut s = Script::new();
    vial_open(&mut s);
    s.ask(&[0x08, 0x81], &[0x08, 0x81, 0x01]);
    s.ask(&[0x08, 0x80], &[0x08, 0x80, 0x00]);
    s.ask(&[0x08, 0x83], &[0x08, 0x83, 0x00, 0xFF]);
    s.set(&[0x07, 0x83, 0x01, 0xFF]);
    s.ask(&[0x08, 0x83], &[0x08, 0x83, 0x01, 0xFF]);
    s.set(&[0x07, 0x83, 0x00, 0xFF]);
    s.set(&[0x07, 0x81, 0xFF]);
    s.ask(&[0x08, 0x81], &[0x08, 0x81, 0x2C]);
    s.set(&[0x07, 0x81, 0x01]);
    // Full brightness is 0 raw: never above what the board had.
    s.set(&[0x07, 0x83, 0x00, 0xFF]);
    s.set(&[0x07, 0x80, 0x00]);
    s.set(&[0x07, 0x83, 0x00, 0xFF]);
    s.set(&[0x07, 0x80, 0x00]);
    s.set(&[0x07, 0x81, 0x01]);
    s.set(&[0x07, 0x81, 0x01]);
    let mut dev = connect_mock(&s.mock, false, true).unwrap();
    dev.start().unwrap();
    assert_eq!(dev.warning().as_deref(), Some(VIAL_DARK), "at the head of the page");
    assert!(!dev.capabilities().notes.iter().any(|n| n.contains("brightness was 0")));
    dev.write_frame(&[RED]).unwrap();
    dev.stop().unwrap();
    s.check();
}

#[test]
fn a_vial_board_with_only_a_backlight_is_left_alone() {
    let mut s = Script::new();
    s.ask(&[0x01], &[0x01, 0x00, 0x09]);
    s.ask(&[0xFE, 0x00], &[0x06]);
    // 81 comes back with the pattern twice: not handled. 0A is handled.
    s.ask(&[0x08, 0x81, 0x5A, 0xA5], &[0x08, 0x81, 0x5A, 0xA5]);
    s.ask(&[0x08, 0x81, 0xA5, 0x5A], &[0x08, 0x81, 0xA5, 0x5A]);
    s.ask(&[0x08, 0x0A, 0x5A, 0xA5], &[0x08, 0x0A, 0x00, 0xA5]);
    assert!(connect_mock(&s.mock, false, true).is_err());
    s.check();
}

#[test]
fn a_value_that_matches_the_first_pattern_is_settled_by_the_second() {
    let mut s = Script::new();
    s.ask(&[0x01], &[0x01, 0x00, 0x09]);
    s.ask(&[0xFE, 0x00], &[0x06]);
    // Effect 0x5A: the first reply looks unhandled, the second shows the value.
    s.ask(&[0x08, 0x81, 0x5A, 0xA5], &[0x08, 0x81, 0x5A, 0xA5]);
    s.ask(&[0x08, 0x81, 0xA5, 0x5A], &[0x08, 0x81, 0x5A, 0x5A]);
    s.ask(&[0x08, 0x0A, 0x5A, 0xA5], &[0xFF, 0x0A, 0x5A, 0xA5]);
    let dev = connect_mock(&s.mock, false, true).unwrap();
    assert_eq!(dev.zones()[0].name, "RGB lighting");
    s.check();
}

// --- VialRGB ---------------------------------------------------------------

/// The S2's LED positions: LED 0 from 13.9, the others made up.
fn led_reply(i: u8) -> Vec<u8> {
    if i == 0 {
        return packet(7, &[(0, "08 44 4B 40 04 05 06")]);
    }
    vec![
        0x08,
        0x44,
        i.wrapping_mul(2),
        10 + i / 20 * 10,
        0x04,
        i / 20,
        i % 20,
    ]
}

/// Opening the Sharkoon S2 in its Vial build (13.8, 13.9): VialRGB version 1,
/// ceiling 110, effects 1 to 44, 104 LEDs.
fn vialrgb_open(s: &mut Script) {
    s.ask(&[0x01], &[0x01, 0x00, 0x09]);
    s.ask(
        &[0xFE, 0x00],
        &packet(
            16,
            &[(0, "06 00 00 00 11 22 33 44 55 66 77 88 01 00 00 00")],
        ),
    );
    s.ask(&[0x08, 0x40], &packet(5, &[(0, "08 40 01 00 6E")]));
    s.ask(
        &[0x08, 0x42, 0x00, 0x00],
        &packet(
            32,
            &[
                (0, "08 42 01 00 02 00 03 00 04 00 05 00 06 00 07 00"),
                (16, "08 00 09 00 0A 00 0B 00 0C 00 0D 00 0E 00 0F 00"),
            ],
        ),
    );
    s.ask(
        &[0x08, 0x42, 0x0F, 0x00],
        &packet(
            32,
            &[
                (0, "08 42 10 00 11 00 12 00 13 00 14 00 15 00 16 00"),
                (16, "17 00 18 00 19 00 1A 00 1B 00 1C 00 1D 00 1E 00"),
            ],
        ),
    );
    s.ask(
        &[0x08, 0x42, 0x1E, 0x00],
        &packet(
            32,
            &[
                (0, "08 42 1F 00 20 00 21 00 22 00 23 00 24 00 25 00"),
                (16, "26 00 27 00 28 00 29 00 2A 00 2B 00 2C 00 FF FF"),
            ],
        ),
    );
    s.ask(&[0x08, 0x43], &packet(4, &[(0, "08 43 68 00")]));
    for i in 0..104u8 {
        s.ask(&[0x08, 0x44, i], &led_reply(i));
    }
}

/// Golden requests of 13.9, in the order the open above sends them.
const GOLDEN_13_9: [(usize, &str); 8] = [
    (1, "00 FE 00"),
    (2, "00 08 40"),
    (3, "00 08 42 00 00"),
    (4, "00 08 42 0F 00"),
    (5, "00 08 42 1E 00"),
    (6, "00 08 43"),
    (7, "00 08 44 00 00"),
    (0, "00 01"),
];

/// The colours of LEDs `first..first + count` in one `07 42`.
fn direct(first: u8, colours: &[[u8; 3]]) -> Vec<u8> {
    let mut p = vec![0x07, 0x42, first, 0x00, colours.len() as u8];
    for c in colours {
        p.extend_from_slice(c);
    }
    p
}

#[test]
fn golden_13_9_and_13_10_vialrgb_reads_a_direct_frame_and_the_hand_back() {
    let mut s = Script::new();
    vialrgb_open(&mut s);
    // Start (13.9, 13.10): effect 14, speed 127, colour 0/255, brightness 80.
    s.ask(&[0x08, 0x41], &packet(8, &[(0, "08 41 0E 00 7F 00 FF 50")]));
    s.set(&[0x07, 0x41, 0x01, 0x00, 0x7F, 0x00, 0xFF, 0x50]);
    // A frame: LEDs 0 to 8 red, 99 to 103 blue, the rest black. Twelve requests.
    let red = [0x00, 0xFF, 0x6E];
    let blue = [0xAA, 0xFF, 0x6E];
    s.set(&direct(0, &[red; 9]));
    for first in (9..99).step_by(9) {
        s.set(&direct(first as u8, &[[0, 0, 0]; 9]));
    }
    s.set(&direct(99, &[blue; 5]));
    // The same frame again: nothing. LED 50 green: one request.
    s.set(&direct(50, &[[0x55, 0xFF, 0x6E]]));
    // Hand back the start values (13.10).
    s.set(&[0x07, 0x41, 0x0E, 0x00, 0x7F, 0x00, 0xFF, 0x50]);

    let mut dev = connect_mock(&s.mock, true, true).unwrap();
    // One per-key zone, placed from the positions (9.3).
    let zone = &dev.zones()[0];
    assert_eq!((zone.name.as_str(), zone.led_count), ("Keys", 104));
    let ZoneLayout::Points { points } = &zone.layout else {
        panic!("not points");
    };
    assert_eq!(points[0], [75.0 / 224.0, 1.0]);
    assert_eq!(zone.led_names[0], "Key row 5, column 6");
    assert!(matches!(dev.capabilities().output, OutputMode::Live { max_fps } if max_fps <= 30.0));

    dev.start().unwrap();
    let mut frame = vec![Rgb::BLACK; 104];
    frame[..9].fill(RED);
    frame[99..].fill(BLUE);
    dev.write_frame(&frame).unwrap();
    dev.write_frame(&frame).unwrap();
    frame[50] = GREEN;
    dev.write_frame(&frame).unwrap();
    dev.stop().unwrap();
    s.check();

    let w = s.mock.writes();
    for (i, text) in GOLDEN_13_9 {
        assert_eq!(hex(&w[i]), hex(&golden_req(text)), "request {i}");
    }
    // Seven requests before the 104 position reads.
    let start = 7 + 104;
    assert_eq!(hex(&w[start]), hex(&golden_req("00 08 41")));
    assert_eq!(
        hex(&w[start + 1]),
        hex(&golden_req("00 07 41 01 00 7F 00 FF 50"))
    );
    let first_leds = packet(
        33,
        &[
            (0, "00 07 42 00 00 09 00 FF 6E 00 FF 6E 00 FF 6E 00"),
            (16, "FF 6E 00 FF 6E 00 FF 6E 00 FF 6E 00 FF 6E 00 FF"),
            (32, "6E"),
        ],
    );
    assert_eq!(hex(&w[start + 2]), hex(&first_leds));
    let last_leds = packet(
        33,
        &[
            (0, "00 07 42 63 00 05 AA FF 6E AA FF 6E AA FF 6E AA"),
            (16, "FF 6E AA FF 6E"),
        ],
    );
    assert_eq!(hex(&w[start + 13]), hex(&last_leds));
    assert_eq!(
        hex(w.last().unwrap()),
        hex(&golden_req("00 07 41 0E 00 7F 00 FF 50"))
    );
    // At most nine LEDs in any request (section 8).
    assert!(
        w.iter()
            .filter(|p| p[1..3] == [0x07, 0x42])
            .all(|p| usize::from(p[5]) <= MAX_DIRECT_LEDS)
    );
}

#[test]
fn golden_13_10_a_board_that_was_off_is_handed_back_in_two_requests() {
    let mut s = Script::new();
    vialrgb_open(&mut s);
    s.ask(&[0x08, 0x41], &packet(8, &[(0, "08 41 00 00 7F 00 FF 50")]));
    s.set(&[0x07, 0x41, 0x01, 0x00, 0x7F, 0x00, 0xFF, 0x50]);
    s.set(&[0x07, 0x41, 0x02, 0x00, 0x7F, 0x00, 0xFF, 0x50]);
    s.set(&[0x07, 0x41, 0x00, 0x00, 0x7F, 0x00, 0xFF, 0x50]);
    let mut dev = connect_mock(&s.mock, true, true).unwrap();
    dev.start().unwrap();
    dev.stop().unwrap();
    s.check();
    let w = s.mock.writes();
    let n = w.len();
    assert_eq!(
        hex(&w[n - 2]),
        hex(&golden_req("00 07 41 02 00 7F 00 FF 50"))
    );
    assert_eq!(
        hex(&w[n - 1]),
        hex(&golden_req("00 07 41 00 00 7F 00 FF 50"))
    );
}

#[test]
fn a_board_on_the_direct_effect_at_start_gets_one_colour_back_and_a_note() {
    let mut s = Script::new();
    vialrgb_open(&mut s);
    s.ask(
        &[0x08, 0x41],
        &[0x08, 0x41, 0x01, 0x00, 0x7F, 0x20, 0xFF, 0x50],
    );
    s.set(&[0x07, 0x41, 0x01, 0x00, 0x7F, 0x20, 0xFF, 0x50]);
    s.set(&[0x07, 0x41, 0x02, 0x00, 0x7F, 0x20, 0xFF, 0x50]);
    let mut dev = connect_mock(&s.mock, true, true).unwrap();
    dev.start().unwrap();
    assert!(
        dev.capabilities()
            .notes
            .iter()
            .any(|n| n.contains("direct effect") && n.contains("one colour"))
    );
    dev.stop().unwrap();
    s.check();
}

#[test]
fn a_vialrgb_board_without_the_direct_effect_is_one_zone_on_one_colour() {
    let mut s = Script::new();
    s.ask(&[0x01], &[0x01, 0x00, 0x09]);
    s.ask(
        &[0xFE, 0x00],
        &rep(&[0x06, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8, 0x01]),
    );
    s.ask(&[0x08, 0x40], &[0x08, 0x40, 0x01, 0x00, 0x80]);
    s.ask(
        &[0x08, 0x42, 0x00, 0x00],
        &[0x08, 0x42, 0x02, 0x00, 0x03, 0x00, 0x06, 0x00, 0xFF, 0xFF],
    );
    // Start: one colour (2) with the start speed, colour and brightness.
    s.ask(
        &[0x08, 0x41],
        &[0x08, 0x41, 0x06, 0x00, 0x40, 0x10, 0x20, 0x30],
    );
    s.set(&[0x07, 0x41, 0x02, 0x00, 0x40, 0x10, 0x20, 0x30]);
    // Red at full: brightness to the ceiling, 0x80.
    s.set(&[0x07, 0x41, 0x02, 0x00, 0x40, 0x00, 0xFF, 0x80]);
    // The user's breathing (6) and speed 200, with the next frame.
    s.set(&[0x07, 0x41, 0x06, 0x00, 0xC8, 0x00, 0xFF, 0x80]);
    s.set(&[0x07, 0x41, 0x06, 0x00, 0x40, 0x10, 0x20, 0x30]);
    let mut dev = connect_mock(&s.mock, false, true).unwrap();
    assert_eq!(dev.zones()[0].name, "RGB matrix");
    assert_eq!(dev.zones()[0].led_count, 1);
    assert!(matches!(
        dev.capabilities().output,
        OutputMode::ZoneColors { .. }
    ));
    let effect = dev
        .options()
        .into_iter()
        .find(|o| o.key == "rgb_matrix_effect")
        .unwrap();
    let candela_core::OptionKind::Choice { options } = effect.kind else {
        panic!("not a choice");
    };
    assert_eq!(
        options,
        [
            effects::CANDELA,
            "Letters and modifiers in two colours",
            "Breathing"
        ]
    );
    dev.start().unwrap();
    dev.write_frame(&[RED]).unwrap();
    dev.set_option("rgb_matrix_effect", &json!("Breathing"))
        .unwrap();
    dev.set_option("rgb_matrix_speed", &json!(200)).unwrap();
    dev.write_frame(&[RED]).unwrap();
    dev.stop().unwrap();
    s.check();
}

#[test]
fn a_vialrgb_version_other_than_1_is_not_used() {
    let mut s = Script::new();
    s.ask(&[0x01], &[0x01, 0x00, 0x09]);
    s.ask(
        &[0xFE, 0x00],
        &rep(&[0x06, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8, 0x01]),
    );
    s.ask(&[0x08, 0x40], &[0x08, 0x40, 0x02, 0x00, 0x6E]);
    assert!(connect_mock(&s.mock, false, true).is_err());
    s.check();
}

#[test]
fn brightness_is_scaled_to_the_ceiling() {
    assert_eq!(vialrgb::scale(255, 110), 110);
    assert_eq!(vialrgb::scale(128, 110), 55);
    assert_eq!(vialrgb::scale(0, 110), 0);
    assert_eq!(vialrgb::scale(255, 255), 255);
    assert_eq!(vial::brightness(255, 80), 80);
    assert_eq!(vial::brightness(0, 80), 0);
}

#[test]
fn a_frame_sends_runs_of_at_most_nine_changed_leds() {
    let runs =
        |pattern: &str| vialrgb::runs(&pattern.chars().map(|c| c == 'x').collect::<Vec<_>>());
    assert_eq!(runs(""), []);
    assert_eq!(runs("...."), []);
    assert_eq!(runs("xx..x"), [(0, 2), (4, 1)]);
    assert_eq!(runs(&"x".repeat(20)), [(0, 9), (9, 9), (18, 2)]);
    assert_eq!(runs(&"x".repeat(104)).len(), 12);
    assert_eq!(runs(&"x".repeat(104)).last(), Some(&(99, 5)));
}

// --- The gate --------------------------------------------------------------

/// Every state of the gate, the most permissive of each kind.
fn gates() -> Vec<(&'static str, Gate)> {
    vec![
        ("closed", Gate::Closed),
        ("version", Gate::Version),
        (
            "channels",
            Gate::Channels {
                found: vec![0x01, 0x02, 0x03, 0x05],
            },
        ),
        ("vial", Gate::vial()),
        (
            "vialrgb",
            Gate::Vial {
                rgb: VialRgb::Known(RgbLimits {
                    ceiling: 0xFF,
                    effects: Some((1..=44).collect()),
                    leds: Some(1024),
                }),
            },
        ),
    ]
}

fn allowed(gate: &Gate, payload: &[u8]) -> bool {
    gate.check(&req(payload)).is_ok()
}

#[test]
fn section_11_requests_are_refused_in_every_state() {
    let mut forbidden: Vec<Vec<u8>> = Vec::new();
    // Saves: `09 cc` (protocol 11+), `09` (protocol 9), and `09 00`.
    for cc in 0..=255u8 {
        forbidden.push(vec![0x09, cc]);
    }
    forbidden.push(vec![0x09]);
    for value in [0x00, 0x01, 0xFF] {
        // Backlight breathing on and off.
        forbidden.push(vec![0x07, 0x01, 0x02, value]);
        forbidden.push(vec![0x07, 0x0A, value]);
        // "Identify".
        forbidden.push(vec![0x03, 0x05, value]);
        // Board-specific settings, audio.
        forbidden.push(vec![0x07, 0x00, 0x01, value]);
        forbidden.push(vec![0x07, 0x04, 0x01, value]);
        forbidden.push(vec![0x07, 0x04, 0x02, value]);
    }
    forbidden.extend([
        vec![0x03, 0x02, 0x00, 0x00, 0x00, 0x01],
        vec![0x05, 0x00, 0x00, 0x00, 0x00, 0x04],
        vec![0x06],
        vec![0x0A],
        vec![0x0B],
        vec![0x0F, 0x00, 0x00, 0x04, 0x01, 0x02, 0x03, 0x04],
        vec![0x10],
        vec![0x13, 0x00, 0x00, 0x04, 0x00, 0x00, 0x00, 0x04],
        vec![0x15, 0x00, 0x00, 0x00, 0x00, 0x04],
        vec![0xFE, 0x04, 0x00, 0x00, 0x00],
        vec![0xFE, 0x06],
        vec![0xFE, 0x07],
        vec![0xFE, 0x08],
        vec![0xFE, 0x0B, 0x01, 0x00, 0x01],
        vec![0xFE, 0x0C],
        vec![0xFE, 0x0D, 0x00, 0x00],
        vec![0x16],
    ]);
    for (name, gate) in gates() {
        for payload in &forbidden {
            assert!(!allowed(&gate, payload), "{name} let {} out", hex(payload));
        }
    }
    // The old lighting numbers, `07 01` to `07 17` (07 09 included), on protocol 9.
    // (On protocol 11 to 13 the same bytes are channel sets.)
    for (name, gate) in gates().into_iter().filter(|(name, _)| *name != "channels") {
        for number in 0x01..=0x17u8 {
            for value in 0..=255u8 {
                let payload = [0x07, number, value];
                assert!(
                    !allowed(&gate, &payload),
                    "{name} let {} out",
                    hex(&payload)
                );
            }
        }
    }
}

#[test]
fn reads_that_arent_needed_are_refused_in_every_state() {
    let reads: [&[u8]; 18] = [
        &[0x02, 0x01],
        &[0x02, 0x02],
        &[0x02, 0x04],
        &[0x02, 0x06],
        &[0x02, 0x03, 0x00, 0x00],
        &[0x04, 0x00, 0x00, 0x00],
        &[0x0C],
        &[0x0D],
        &[0x0E, 0x00, 0x00, 0x1C],
        &[0x11],
        &[0x12, 0x00, 0x00, 0x1C],
        &[0x14, 0x00, 0x00, 0x00],
        &[0xFE, 0x01],
        &[0xFE, 0x02, 0x00, 0x00, 0x00, 0x00],
        &[0xFE, 0x03, 0x00, 0x00],
        &[0xFE, 0x05],
        &[0xFE, 0x09],
        &[0xFE, 0x0A, 0x00, 0x00],
    ];
    for (name, gate) in gates() {
        for payload in reads {
            assert!(!allowed(&gate, payload), "{name} let {} out", hex(payload));
        }
    }
}

/// Section 6's allow-list written out once more, for requests whose bytes past
/// the third are 00: what each gate of [`gates`] should let out.
fn on_the_list(name: &str, b0: u8, b1: u8, b2: u8) -> bool {
    let channel_get = |c: u8, v: u8| match c {
        0x01 => (0x01..=0x02).contains(&v),
        0x02 | 0x03 => (0x01..=0x04).contains(&v),
        0x05 => (0x01..=0x03).contains(&v),
        _ => false,
    };
    let channel_set = |c: u8, v: u8| match c {
        0x01 => v == 0x01,
        0x02 | 0x03 => (0x01..=0x04).contains(&v),
        0x05 => (0x01..=0x03).contains(&v),
        _ => false,
    };
    let vial = || match (b0, b1) {
        (0xFE, 0x00) => b2 == 0,
        (0x08, 0x09 | 0x0A | 0x80..=0x83) => b2 == 0,
        (0x07, 0x80..=0x83) => true,
        _ => false,
    };
    match name {
        "version" => (b0, b1, b2) == (0x01, 0, 0),
        "channels" => match b0 {
            0x08 => channel_get(b1, b2),
            0x07 => channel_set(b1, b2),
            _ => false,
        },
        "vial" => vial(),
        "vialrgb" => {
            vial()
                || match (b0, b1) {
                    (0x08, 0x40 | 0x41 | 0x43) => b2 == 0,
                    (0x08, 0x42 | 0x44) => true,
                    // Effect ids 0 to 44, brightness 0.
                    (0x07, 0x41) => b2 <= 44,
                    _ => false,
                }
        }
        _ => false,
    }
}

#[test]
fn brute_force_nothing_but_the_allow_list_gets_out() {
    for (name, gate) in gates() {
        for b0 in 0..=255u8 {
            for b1 in 0..=255u8 {
                let thirds = if matches!(b0, 0x07 | 0x08) {
                    0..=255u8
                } else {
                    0..=0
                };
                for b2 in thirds {
                    assert_eq!(
                        allowed(&gate, &[b0, b1, b2]),
                        on_the_list(name, b0, b1, b2),
                        "{name}: {b0:02X} {b1:02X} {b2:02X}"
                    );
                }
            }
        }
        // Whatever follows, no other first byte gets out.
        for b0 in (0..=255u8).filter(|b| !matches!(b, 0x01 | 0x07 | 0x08 | 0xFE)) {
            for tail in [[0xFFu8; 31], std::array::from_fn(|i| i as u8)] {
                let mut payload = vec![b0];
                payload.extend(tail);
                assert!(!allowed(&gate, &payload), "{name}: {}", hex(&payload));
            }
        }
    }
}

#[test]
fn a_request_is_a_00_report_number_and_32_bytes_with_nothing_past_its_values() {
    let gate = Gate::Channels { found: vec![0x03] };
    assert!(gate.check(&req(&[0x08, 0x03, 0x01])).is_ok());
    assert!(gate.check(&req(&[0x08, 0x03, 0x01])[..32]).is_err());
    let mut long = req(&[0x08, 0x03, 0x01]);
    long.push(0);
    assert!(gate.check(&long).is_err());
    let mut numbered = req(&[0x08, 0x03, 0x01]);
    numbered[0] = 0x01;
    assert!(gate.check(&numbered).is_err());
    // A get carries no value; a set its one or two value bytes only.
    assert!(!allowed(&gate, &[0x08, 0x03, 0x01, 0x01]));
    assert!(!allowed(&gate, &[0x08, 0x03, 0x01, 0x00, 0x00, 0x00, 0x01]));
    assert!(allowed(&gate, &[0x07, 0x03, 0x04, 0xAA, 0xFF]));
    assert!(!allowed(&gate, &[0x07, 0x03, 0x04, 0xAA, 0xFF, 0x01]));
    assert!(!allowed(&gate, &[0x07, 0x03, 0x01, 0xFF, 0x01]));
    // Only to channels the probes found.
    assert!(!allowed(&gate, &[0x07, 0x05, 0x01, 0x10]));
    assert!(allowed(&gate, &[0x08, 0x05, 0x01]));
    // The version read only before recognition, and nothing when closed.
    assert!(!allowed(&gate, &[0x01]));
    assert!(allowed(&Gate::Version, &[0x01]));
    assert!(!allowed(&Gate::Version, &[0x01, 0x00, 0x01]));
    assert!(!allowed(&Gate::Closed, &[0x01]));
    // Protocol 9 gets: zeros or the two patterns.
    let vial = Gate::vial();
    for pattern in [[0x00, 0x00], vial::FIRST_PATTERN, vial::SECOND_PATTERN] {
        assert!(allowed(&vial, &[0x08, 0x81, pattern[0], pattern[1]]));
    }
    assert!(!allowed(&vial, &[0x08, 0x81, 0x5A, 0x5A]));
    assert!(allowed(&vial, &[0x07, 0x83, 0x10, 0x20]));
    assert!(!allowed(&vial, &[0x07, 0x82, 0x10, 0x20]));
    assert!(!allowed(&vial, &[0xFE, 0x00, 0x01]));
}

#[test]
fn vialrgb_requests_wait_for_what_they_need() {
    let mut gate = Gate::vial();
    assert!(!allowed(&gate, &[0x08, 0x40]), "not flagged");
    gate.vialrgb_flagged();
    assert!(allowed(&gate, &[0x08, 0x40]));
    assert!(
        !allowed(&gate, &[0x08, 0x41]),
        "before the version is known"
    );
    let mut unknown = gate.clone();
    unknown.vialrgb_info(2, 110);
    assert!(!allowed(&unknown, &[0x08, 0x40]) && !allowed(&unknown, &[0x08, 0x42, 0, 0]));
    gate.vialrgb_info(1, 110);
    assert!(allowed(&gate, &[0x08, 0x41]) && allowed(&gate, &[0x08, 0x42, 0x0F, 0x00]));
    assert!(
        !allowed(&gate, &[0x07, 0x41, 0x02, 0x00]),
        "before the effect list"
    );
    assert!(
        !allowed(&gate, &[0x08, 0x43]),
        "before the direct effect is known"
    );
    // Without the direct effect: no LED reads, no direct colours.
    let mut plain = gate.clone();
    plain.vialrgb_effects(&[2, 3]);
    assert!(allowed(
        &plain,
        &[0x07, 0x41, 0x02, 0x00, 0x7F, 0x00, 0xFF, 0x6E]
    ));
    assert!(allowed(
        &plain,
        &[0x07, 0x41, 0x00, 0x00, 0x7F, 0x00, 0xFF, 0x6E]
    ));
    assert!(
        !allowed(&plain, &[0x07, 0x41, 0x04, 0x00]),
        "an id the board doesn't list"
    );
    assert!(
        !allowed(&plain, &[0x07, 0x41, 0x02, 0x00, 0x7F, 0x00, 0xFF, 0x6F]),
        "above the ceiling"
    );
    assert!(!allowed(&plain, &[0x08, 0x43]) && !allowed(&plain, &[0x08, 0x44, 0x00]));
    assert!(!allowed(
        &plain,
        &[0x07, 0x42, 0x00, 0x00, 0x01, 0x00, 0xFF, 0x6E]
    ));
    // With it: the LED count, then positions and colours within it.
    gate.vialrgb_effects(&(1..=44).collect::<Vec<_>>());
    assert!(allowed(&gate, &[0x08, 0x43]));
    assert!(!allowed(&gate, &[0x08, 0x44, 0x00]), "before the LED count");
    gate.vialrgb_leds(104);
    assert!(allowed(&gate, &[0x08, 0x44, 103]) && !allowed(&gate, &[0x08, 0x44, 104]));
    assert!(
        !allowed(&gate, &[0x08, 0x44, 0x00, 0x01]),
        "only byte 2 is the index"
    );
    let nine: Vec<u8> = [vec![0x07, 0x42, 95, 0x00, 9], [0x00, 0xFF, 0x6E].repeat(9)].concat();
    assert!(allowed(&gate, &nine));
    let ten: Vec<u8> = [
        vec![0x07, 0x42, 0x00, 0x00, 10],
        [0x00, 0xFF, 0x6E].repeat(9),
    ]
    .concat();
    assert!(!allowed(&gate, &ten), "ten LEDs");
    assert!(!allowed(&gate, &[0x07, 0x42, 0x00, 0x00, 0x00]), "no LED");
    let past: Vec<u8> = [vec![0x07, 0x42, 96, 0x00, 9], [0x00, 0xFF, 0x6E].repeat(9)].concat();
    assert!(!allowed(&gate, &past), "past the last LED");
    assert!(
        !allowed(&gate, &[0x07, 0x42, 0x00, 0x00, 0x01, 0x00, 0xFF, 0x6F]),
        "above the ceiling"
    );
    assert!(!allowed(
        &gate,
        &[0x07, 0x42, 0x00, 0x00, 0x01, 0x00, 0xFF, 0x6E, 0x01]
    ));
    // Sub-commands that aren't sets.
    for sub in [0x40, 0x43, 0x44] {
        assert!(!allowed(&gate, &[0x07, sub]), "07 {sub:02X}");
    }
}

#[test]
fn a_refused_request_never_reaches_the_device() {
    let mock = MockIo::new();
    let mut port = Port::new(mock.clone(), Gate::Closed);
    assert!(matches!(
        port.ask(&Request::version()),
        Err(DeviceError::Protocol(_))
    ));
    let mut port = Port::new(mock.clone(), Gate::channels());
    assert!(
        port.ask(&channels::set(System::RgbMatrix, Value::Effect, &[1]))
            .is_err()
    );
    assert!(mock.writes().is_empty());
}

// --- Replies ---------------------------------------------------------------

#[test]
fn replies_are_matched_by_their_first_bytes() {
    let mock = MockIo::new();
    let mut port = Port::new(Wire::over(&mock), Gate::Channels { found: vec![0x03] });
    let clock = manual(&mut port.watch().clock);
    // Another program's reply, an echo, a version reply and a short report come
    // first: all skipped.
    mock.push_reply(rep(&[0x08, 0x02, 0x01, 0x10]));
    mock.push_reply(rep(&[0x07, 0x03, 0x01, 0x10]));
    mock.push_reply(rep(&[0x01, 0x00, 0x0D]));
    mock.push_reply(vec![0x08, 0x03, 0x01]);
    mock.push_reply(rep(&[0x08, 0x03, 0x01, 0xB9]));
    let reply = port
        .ask(&channels::get(System::RgbMatrix, Value::Brightness))
        .unwrap();
    assert_eq!(reply[3], 0xB9);
    // Candela asked for none of the first three: another program's, so Candela sends
    // nothing for a while (section 14, question 18).
    assert!(port.quiet());
    advance(&clock, QUIET);
    // FF with the rest of the request is the reply too.
    mock.push_reply(rep(&[0xFF, 0x05, 0x01]));
    let reply = port
        .ask(&channels::get(System::LedMatrix, Value::Brightness))
        .unwrap();
    assert_eq!(reply[0], 0xFF);
    assert!(!port.quiet());
    // Nothing that matches: a timeout.
    mock.push_reply(rep(&[0x08, 0x05, 0x01]));
    assert!(matches!(
        port.ask(&channels::get(System::RgbMatrix, Value::Speed)),
        Err(DeviceError::Timeout)
    ));
    // Protocol 9 and VialRGB keep byte 1.
    let get = Request::short(0x08, 0x81, &[]);
    assert!(get.answered_by(&rep(&[0x08, 0x81, 0x01]).try_into().unwrap()));
    assert!(!get.answered_by(&rep(&[0x08, 0x80, 0x01]).try_into().unwrap()));
    assert!(get.answered_by(&rep(&[0xFF, 0x81]).try_into().unwrap()));
    // The Vial read: bytes 13 on as sent, byte 12 a flag.
    let read = Request::vial_read();
    assert!(
        !read.answered_by(
            &rep(&[6, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8, 2])
                .try_into()
                .unwrap()
        )
    );
    let mut noisy = [0u8; REPORT_LEN];
    noisy[20] = 1;
    assert!(!read.answered_by(&noisy));
}

#[test]
fn reports_queued_before_the_first_request_are_dropped() {
    let mock = MockIo::new();
    for _ in 0..3 {
        mock.push_reply(rep(&[0x16, 0x01]));
    }
    // (Changed in the second round of review: the drop is the start of readying the
    // handle, which then listens for a moment, and drops none of what comes then.)
    let mut port = Port::new(mock.clone(), Gate::Version);
    assert_eq!(port.ready().ok(), Some(3));
    for _ in 0..(DRAIN_MAX + 10) {
        mock.push_reply(rep(&[0x16, 0x01]));
    }
    // The ten past the most dropped are read while it listens: reports the board sent by
    // itself, which count as nobody's.
    assert_eq!(port.ready().ok(), Some(DRAIN_MAX));
    assert!(!port.quiet());
    assert!(mock.writes().is_empty());
}

// --- Another program on the same board (section 14, question 18) ----------

/// A block of the key map, as another program's reply: 14 keys from the first.
fn keymap_block() -> Vec<u8> {
    let mut r = rep(&[0x12, 0x00, 0x00, 0x1C]);
    for (i, key) in [0x29, 0x3A, 0x3B, 0x3C, 0x3D, 0x3E, 0x3F, 0x40, 0x41, 0x42, 0x43, 0x44, 0x45, 0x4C]
        .into_iter()
        .enumerate()
    {
        r[5 + 2 * i] = key;
    }
    r
}

#[test]
fn only_reports_that_answer_none_of_candelas_requests_count_as_another_programs() {
    // (Until 2026-12-24 a report with the command of any request Candela had sent in the
    // last seconds was taken as Candela's own reply, late, so another program's reads of
    // the same values hid behind Candela's. Now each request takes one reply, while it
    // waits for it or, having waited in vain, for a few seconds after.)
    let mut port = Port::new(Wire::default(), Gate::Version);
    let clock = manual(&mut port.watch().clock);
    port.for_keys().write(&req(&[0x08, 0x03, 0x01])).unwrap();
    let watch = port.watch();
    // FF says only that a request isn't handled, whoever sent it; the board sends 16 and
    // Keychron's A7 by itself; short reports and zeros answer nothing.
    for none in [
        rep(&[0xFF, 0x12, 0x00, 0x00]),
        rep(&[0x16, 0x01]),
        rep(&[0xA7, 0x11]),
        vec![0x04, 0x00, 0x01],
        rep(&[]),
    ] {
        assert!(!watch.heard(&none), "{}", hex(&none));
    }
    // Candela's reply, once.
    assert!(!watch.heard(&rep(&[0x08, 0x03, 0x01, 0xB9])));
    assert!(!watch.quiet() && watch.clock.0.is_some());
    // The same again is a board that answers twice, for a second.
    let again = rep(&[0x08, 0x03, 0x01, 0xB9]);
    assert!(!watch.heard(&again));
    advance(&clock, Duration::from_secs(1));
    watch.heard_nothing();
    // What Candela didn't ask: another program's, the same read later too. It holds
    // everything for 10 s.
    let key = rep(&[0x04, 0x00, 0x01, 0x02, 0x00, 0x29]);
    for other in [
        again,
        rep(&[0x08, 0x02, 0x01, 0x10]),
        keymap_block(),
        key,
        rep(&[0xFE, 0x05, 0x01]),
    ] {
        assert!(watch.heard(&other), "{}", hex(&other));
    }
    assert!(watch.quiet());
    advance(&clock, QUIET - Duration::from_millis(1));
    assert!(watch.quiet());
    advance(&clock, Duration::from_millis(1));
    assert!(!watch.quiet());
    // The Vial read's reply writes over byte 0 (06 there is the Vial protocol), so it is
    // known by its shape, once.
    port.for_keys().write(&req(&[0xFE, 0x00])).unwrap();
    let watch = port.watch();
    let vial_read = rep(&[0x06, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8, 0x01]);
    assert!(!watch.heard(&vial_read));
    assert!(watch.heard(&vial_read));
    // A request that got no reply may still get it, late, until a read a few seconds
    // after finds nothing. (Changed in the second round of review: before, the clock
    // alone ended its wait.)
    advance(&clock, QUIET);
    port.for_keys().write(&req(&[0x08, 0x03, 0x02])).unwrap();
    advance(&clock, LATE);
    let watch = port.watch();
    watch.heard_nothing();
    assert!(!watch.quiet());
    assert!(watch.heard(&rep(&[0x08, 0x03, 0x02, 0x01])));
}

#[test]
fn another_programs_reply_during_frames_stops_everything_for_10_s() {
    let mut s = Script::new();
    sharkoon_open(&mut s);
    sharkoon_start(&mut s, 0x0D);
    // The frame's colour goes out, and before its echo another program's reply comes:
    // the brightness after it is held back.
    s.expected.push(req(&[0x07, 0x03, 0x04, 0xAA, 0xFF]));
    s.mock.push_reply(keymap_block());
    s.mock.push_reply(rep(&[0x07, 0x03, 0x04, 0xAA, 0xFF]));
    let wire = Wire::over(&s.mock);
    let mut dev = connect_wire(&wire, true, false).unwrap();
    let clock = manual(&mut dev.port.watch().clock);
    dev.start().unwrap();
    assert_eq!(dev.warning(), None);
    dev.write_frame(&[BLUE]).unwrap();
    s.check();
    assert_eq!(dev.warning().as_deref(), Some(WARNING));
    // Frames meanwhile send nothing, and aren't errors.
    advance(&clock, Duration::from_millis(9_900));
    dev.write_frame(&[RED]).unwrap();
    // Another report, there before the next frame: 10 s from it.
    wire.already(rep(&[0x04, 0x00, 0x01, 0x02, 0x00, 0x29]));
    dev.write_frame(&[RED]).unwrap();
    advance(&clock, Duration::from_millis(9_900));
    dev.write_frame(&[GREEN]).unwrap();
    s.check();
    assert!(dev.warning().is_some());
    // Then the frame of now, once and whole: the effect too, as another program may have
    // changed it.
    advance(&clock, Duration::from_millis(100));
    let [h, sat, v] = rgb_to_hsv(GREEN);
    s.set(&[0x07, 0x03, 0x02, 0x01]);
    s.set(&[0x07, 0x03, 0x04, h, sat]);
    s.set(&[0x07, 0x03, 0x01, v]);
    dev.write_frame(&[GREEN]).unwrap();
    dev.write_frame(&[GREEN]).unwrap();
    s.check();
    assert_eq!(dev.warning(), None);
}

#[test]
fn candelas_own_late_reply_doesnt_count_and_a_set_it_never_sent_does() {
    let mut s = Script::new();
    sharkoon_open(&mut s);
    sharkoon_start(&mut s, 0x0D);
    // The colour's echo doesn't come in time: an error, as before.
    s.expected.push(req(&[0x07, 0x03, 0x04, 0xAA, 0xFF]));
    let wire = Wire::over(&s.mock);
    let mut dev = connect_wire(&wire, true, false).unwrap();
    let clock = manual(&mut dev.port.watch().clock);
    dev.start().unwrap();
    assert!(matches!(dev.write_frame(&[BLUE]), Err(DeviceError::Timeout)));
    // It comes before the next frame: the request that waited for it takes it, and
    // nothing stops.
    advance(&clock, Duration::from_secs(1));
    wire.already(rep(&[0x07, 0x03, 0x04, 0xAA, 0xFF]));
    let [h, sat, v] = rgb_to_hsv(RED);
    s.set(&[0x07, 0x03, 0x04, h, sat]);
    s.set(&[0x07, 0x03, 0x01, v]);
    dev.write_frame(&[RED]).unwrap();
    s.check();
    assert_eq!(dev.warning(), None);
    // (Until 2026-12-24 another set's echo, there while that frame waited, was taken as
    // Candela's too, as Candela sends sets. A set Candela never sent is another
    // program's: nothing goes out.)
    wire.already(rep(&[0x07, 0x02, 0x01, 0x10]));
    dev.write_frame(&[GREEN]).unwrap();
    s.check();
    assert_eq!(dev.warning().as_deref(), Some(WARNING));
}

/// A Sharkoon board started and showing blue, the start values those of 13.3 (effect 13).
fn sharkoon_showing_blue(s: &mut Script) -> (Wire, Via<Wire>, std::sync::Arc<std::sync::Mutex<std::time::Instant>>) {
    sharkoon_open(s);
    sharkoon_start(s, 0x0D);
    s.set(&[0x07, 0x03, 0x04, 0xAA, 0xFF]);
    s.set(&[0x07, 0x03, 0x01, 0xFF]);
    let wire = Wire::over(&s.mock);
    let mut dev = connect_wire(&wire, true, false).unwrap();
    let clock = manual(&mut dev.port.watch().clock);
    dev.start().unwrap();
    dev.write_frame(&[BLUE]).unwrap();
    (wire, dev, clock)
}

fn left_showing(dev: &Via<Wire>) -> bool {
    dev.capabilities().notes.iter().any(|n| n == LEFT_SHOWING)
}

#[test]
fn a_stop_in_the_pause_waits_for_the_rest_of_it_then_puts_back() {
    let mut s = Script::new();
    let (wire, mut dev, clock) = sharkoon_showing_blue(&mut s);
    // Another program's reply, 8 s before Candela stops: the stop waits the 2 s left,
    // sending nothing meanwhile, then puts the start values back (13.6).
    wire.already(keymap_block());
    dev.port.listen();
    advance(&clock, Duration::from_secs(8));
    let asked = dev.port.now();
    sharkoon_stop(&mut s, 0x0D);
    dev.stop().unwrap();
    s.check();
    assert_eq!(dev.port.now() - asked, Duration::from_secs(2));
    assert!(!left_showing(&dev));
    assert_eq!(dev.kept.own.kept::<channels::Start>("via:6332:3662:test/rgb_matrix"), None);
}

#[test]
fn a_stop_while_another_program_goes_on_sends_nothing_and_leaves_the_put_back_owed() {
    let mut s = Script::new();
    let (wire, mut dev, clock) = sharkoon_showing_blue(&mut s);
    // Another program's reply is waiting when Candela stops: the stop waits 3 s, then
    // gives up, sending nothing. That is no error; the device says what it shows.
    wire.already(keymap_block());
    let asked = dev.port.now();
    dev.stop().unwrap();
    s.check();
    assert_eq!(dev.port.now() - asked, STOP_WAIT);
    assert!(left_showing(&dev));
    // The start values stay, on disk too, with what Candela set. (Changed in the second
    // round of review: before, only the effect was kept with them.)
    let kept: channels::Start = dev.kept.own.kept("via:6332:3662:test/rgb_matrix").unwrap();
    assert_eq!(kept.effect, 0x0D);
    let shows: Shows = dev.kept.own.kept("via:6332:3662:test/rgb_matrix/set").unwrap();
    let frame = Look { effect: None, colour: Some([0xAA, 0xFF]), brightness: Some(0xFF), speed: None };
    assert_eq!(
        shows,
        Shows { effect: Some(1), was: None, frame: Some(frame), board: "VIA protocol 13".into() }
    );
    // A start meanwhile sends nothing either.
    dev.start().unwrap();
    dev.write_frame(&[BLUE]).unwrap();
    s.check();
    // After the pause the first frame takes the lighting: the values read now are
    // Candela's, the start values kept are the board's from before.
    advance(&clock, QUIET);
    s.ask(&[0x08, 0x03, 0x02], &[0x08, 0x03, 0x02, 0x01]);
    s.ask(&[0x08, 0x03, 0x01], &[0x08, 0x03, 0x01, 0xFF]);
    s.ask(&[0x08, 0x03, 0x03], &[0x08, 0x03, 0x03, 0x7F]);
    s.ask(&[0x08, 0x03, 0x04], &[0x08, 0x03, 0x04, 0xAA, 0xFF]);
    s.set(&[0x07, 0x03, 0x02, 0x01]);
    s.set(&[0x07, 0x03, 0x04, 0xAA, 0xFF]);
    s.set(&[0x07, 0x03, 0x01, 0xFF]);
    dev.write_frame(&[BLUE]).unwrap();
    s.check();
    assert!(!left_showing(&dev));
    // And the stop puts those back (13.6).
    sharkoon_stop(&mut s, 0x0D);
    dev.stop().unwrap();
    s.check();
    assert_eq!(dev.kept.own.kept::<channels::Start>("via:6332:3662:test/rgb_matrix"), None);
}

/// A Sharkoon board opened again, reading `effect`, `brightness` and `colour` at settle.
fn sharkoon_settle(s: &mut Script, effect: u8, brightness: u8, colour: [u8; 2]) {
    sharkoon_open(s);
    s.ask(&[0x08, 0x03, 0x02], &[0x08, 0x03, 0x02, effect]);
    s.ask(&[0x08, 0x03, 0x01], &[0x08, 0x03, 0x01, brightness]);
    s.ask(&[0x08, 0x03, 0x03], &[0x08, 0x03, 0x03, 0x7F]);
    s.ask(&[0x08, 0x03, 0x04], &[0x08, 0x03, 0x04, colour[0], colour[1]]);
}

#[test]
fn what_a_stop_left_owed_is_put_back_at_the_next_opening_only_if_it_still_shows() {
    // (Changed in the second round of review: before, Candela's effect alone was enough
    // for a put-back, and what the user set on it meanwhile was written over.)
    let key = "via:6332:3662:test/rgb_matrix";
    let mut s = Script::new();
    let (wire, mut dev, _clock) = sharkoon_showing_blue(&mut s);
    wire.already(keymap_block());
    dev.stop().unwrap();
    s.check();
    let own = dev.kept.own.clone();
    let start: channels::Start = own.kept(key).unwrap();
    drop(dev);
    let settled = |s: &Script| {
        let records = own.restarted();
        let mut next = connect_mock(&s.mock, true, false).unwrap();
        next.kept.own = records.clone();
        next.settle();
        s.check();
        assert_eq!(records.kept::<channels::Start>(key), None);
        assert_eq!(records.kept::<Shows>(&format!("{key}/set")), None);
    };
    // Still on Candela's effect, colour and brightness (read back a few steps lower, as
    // the board keeps it, 4.5: FF written to a ceiling of 110 is kept as 109, which reads
    // FC): the start values go back. (Changed in the third round of review: FD, which no
    // write gives on this board.)
    let mut s = Script::new();
    sharkoon_settle(&mut s, 0x01, 0xFC, [0xAA, 0xFF]);
    sharkoon_stop(&mut s, 0x0D);
    settled(&s);
    // Showing its own already: nothing to write.
    let mut s = Script::new();
    sharkoon_settle(&mut s, 0x0D, 0xB9, [0x00, 0xFF]);
    settled(&s);
    // On another effect, or on Candela's with a colour the user set meanwhile: someone
    // else's lighting, left alone.
    for (effect, colour) in [(0x08, [0xAA, 0xFF]), (0x01, [0x55, 0xFF])] {
        let mut s = Script::new();
        sharkoon_settle(&mut s, effect, 0xFF, colour);
        settled(&s);
    }
    // Busy (another program's reply waiting), it settles nothing and keeps them.
    let records = own.restarted();
    let mut s = Script::new();
    sharkoon_open(&mut s);
    let wire = Wire::over(&s.mock);
    let mut next = connect_wire(&wire, true, false).unwrap();
    next.kept.own = records.clone();
    wire.already(keymap_block());
    next.port.listen();
    next.settle();
    s.check();
    assert_eq!(records.kept::<channels::Start>(key), Some(start));
}

#[test]
fn a_put_back_at_the_opening_cut_short_is_finished_later_and_never_taken_for_its_own() {
    let key = "via:6332:3662:test/rgb_matrix";
    let mut s = Script::new();
    let (wire, mut dev, _clock) = sharkoon_showing_blue(&mut s);
    wire.already(keymap_block());
    dev.stop().unwrap();
    let own = dev.kept.own.restarted();
    let start: channels::Start = own.kept(key).unwrap();
    drop(dev);
    // Opened again on Candela's lighting: the put-back's colour goes out, another program's
    // reply comes before its echo, and the rest is held back. The board shows its own
    // colour on Candela's effect and brightness.
    let mut s = Script::new();
    sharkoon_settle(&mut s, 0x01, 0xFC, [0xAA, 0xFF]);
    s.expected.push(req(&[0x07, 0x03, 0x04, 0x00, 0xFF]));
    s.mock.push_reply(keymap_block());
    s.mock.push_reply(rep(&[0x07, 0x03, 0x04, 0x00, 0xFF]));
    let mut dev = connect_mock(&s.mock, true, false).unwrap();
    dev.kept.own = own.clone();
    dev.settle();
    s.check();
    // The record says so from now on: the colour that went out over Candela's brightness,
    // the start values as they were.
    let shows: Shows = own.kept(&format!("{key}/set")).unwrap();
    let frame = Look { effect: None, colour: Some([0x00, 0xFF]), brightness: Some(0xFF), speed: None };
    assert_eq!((shows.effect, shows.frame), (Some(1), Some(frame)));
    assert_eq!(own.kept::<channels::Start>(key), Some(start));
    // The next opening, quiet, finishes the put-back.
    let mut next_script = Script::new();
    sharkoon_settle(&mut next_script, 0x01, 0xFC, [0x00, 0xFF]);
    sharkoon_stop(&mut next_script, 0x0D);
    let records = own.restarted();
    let mut next = connect_mock(&next_script.mock, true, false).unwrap();
    next.kept.own = records.clone();
    next.settle();
    next_script.check();
    assert_eq!(records.kept::<channels::Start>(key), None);
    // Or Candela goes on after the pause: its start keeps the start values from before, not
    // the mix, and its stop puts those back.
    let clock = dev.port.watch().clock.0.clone().unwrap();
    advance(&clock, QUIET);
    s.ask(&[0x08, 0x03, 0x02], &[0x08, 0x03, 0x02, 0x01]);
    s.ask(&[0x08, 0x03, 0x01], &[0x08, 0x03, 0x01, 0xFC]);
    s.ask(&[0x08, 0x03, 0x03], &[0x08, 0x03, 0x03, 0x7F]);
    s.ask(&[0x08, 0x03, 0x04], &[0x08, 0x03, 0x04, 0x00, 0xFF]);
    s.set(&[0x07, 0x03, 0x02, 0xFF]);
    s.ask(&[0x08, 0x03, 0x02], &[0x08, 0x03, 0x02, 0x2C]);
    s.set(&[0x07, 0x03, 0x02, 0x01]);
    dev.start().unwrap();
    s.check();
    assert_eq!(own.kept::<channels::Start>(key), Some(start));
    sharkoon_stop(&mut s, 0x0D);
    dev.stop().unwrap();
    s.check();
    assert_eq!(own.kept::<channels::Start>(key), None);
}

#[test]
fn a_speed_the_user_changed_since_is_theirs_though_candela_never_set_one() {
    let key = "via:6332:3662:test/rgb_matrix";
    let mut s = Script::new();
    let (wire, mut dev, _clock) = sharkoon_showing_blue(&mut s);
    wire.already(keymap_block());
    dev.stop().unwrap();
    let own = dev.kept.own.restarted();
    drop(dev);
    // On Candela's effect, colour and brightness, at another speed than the one read at the
    // start (7F): the user's lighting, left alone.
    let mut s = Script::new();
    sharkoon_open(&mut s);
    s.ask(&[0x08, 0x03, 0x02], &[0x08, 0x03, 0x02, 0x01]);
    s.ask(&[0x08, 0x03, 0x01], &[0x08, 0x03, 0x01, 0xFC]);
    s.ask(&[0x08, 0x03, 0x03], &[0x08, 0x03, 0x03, 0x20]);
    s.ask(&[0x08, 0x03, 0x04], &[0x08, 0x03, 0x04, 0xAA, 0xFF]);
    let mut next = connect_mock(&s.mock, true, false).unwrap();
    next.kept.own = own.clone();
    next.settle();
    s.check();
    assert_eq!(own.kept::<channels::Start>(key), None);
}

#[test]
fn a_backlight_left_owed_is_judged_by_the_steps_it_keeps() {
    // Section 4.5: the backlight keeps written × 3 / 255 steps and reads step × 255 / 3.
    let left = |written: u8| Shows {
        effect: None,
        was: None,
        frame: Some(Look { effect: None, colour: None, brightness: Some(written), speed: None }),
        board: "VIA protocol 12".into(),
    };
    let level = |brightness: u8| channels::Start { effect: 0, brightness, speed: 0, colour: [0, 0] };
    let verdict = channel_verdict(channels::System::Backlight);
    // Its own: as read at the start.
    assert_eq!(verdict(&level(0xAA), &level(0xAA), &left(0x80)), Verdict::Own);
    // Candela's: 80 written reads back as step 1, 55, far below; FF as FF.
    assert_eq!(verdict(&level(0x55), &level(0xAA), &left(0x80)), Verdict::Candelas);
    assert_eq!(verdict(&level(0xFF), &level(0xAA), &left(0xFF)), Verdict::Candelas);
    // Neither: it can't be told. (Before, a read more than 4 below what Candela wrote was
    // judged changed, which every backlight left owed was.)
    assert_eq!(verdict(&level(0x00), &level(0xAA), &left(0x80)), Verdict::Unknown);
    assert_eq!(verdict(&level(0x55), &level(0xAA), &Shows { frame: None, ..left(0) }), Verdict::Unknown);
}

/// A Vial board whose Vial read gets `read`, its colour test cut short at the start: the
/// records as the next run finds them.
fn vial_test_cut_short(read: &[u8]) -> OwnLighting {
    let mut s = Script::new();
    s.ask(&[0x01], &[0x01, 0x00, 0x09]);
    s.ask(&[0xFE, 0x00], read);
    s.ask(&[0x08, 0x81, 0x5A, 0xA5], &[0x08, 0x81, 0x01, 0xA5]);
    s.ask(&[0x08, 0x0A, 0x5A, 0xA5], &[0x08, 0x0A, 0x5A, 0xA5]);
    s.ask(&[0x08, 0x0A, 0xA5, 0x5A], &[0x08, 0x0A, 0xA5, 0x5A]);
    s.ask(&[0x08, 0x81], &[0x08, 0x81, 0x01]);
    s.ask(&[0x08, 0x80], &[0x08, 0x80, 0x50]);
    s.ask(&[0x08, 0x83], &[0x08, 0x83, 0x00, 0xFF]);
    s.expected.push(req(&[0x07, 0x83, 0x01, 0xFF]));
    s.mock.push_reply(keymap_block());
    s.mock.push_reply(rep(&[0x07, 0x83, 0x01, 0xFF]));
    let mut dev = connect_mock(&s.mock, false, true).unwrap();
    dev.start().unwrap();
    s.check();
    dev.kept.own.restarted()
}

/// The opening of [`vial_test_cut_short`]'s board after the Vial read, and its settle
/// finding the test's hue: the colour from before goes back.
fn vial_settle_tested(s: &mut Script) {
    s.ask(&[0x08, 0x81, 0x5A, 0xA5], &[0x08, 0x81, 0x01, 0xA5]);
    s.ask(&[0x08, 0x0A, 0x5A, 0xA5], &[0x08, 0x0A, 0x5A, 0xA5]);
    s.ask(&[0x08, 0x0A, 0xA5, 0x5A], &[0x08, 0x0A, 0xA5, 0x5A]);
    s.ask(&[0x08, 0x81], &[0x08, 0x81, 0x01]);
    s.ask(&[0x08, 0x80], &[0x08, 0x80, 0x50]);
    s.ask(&[0x08, 0x83], &[0x08, 0x83, 0x01, 0xFF]);
    s.set(&[0x07, 0x83, 0x00, 0xFF]);
}

#[test]
fn a_vial_read_that_says_nothing_is_asked_again_when_a_record_is_tied_to_it() {
    let probe = "via:6332:3662:test/rgb/probe";
    let vial_read = [0x06, 0, 0, 0, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x00];
    let own = vial_test_cut_short(&vial_read);
    let tested: Tested = own.kept(probe).unwrap();
    assert!(tested.board.starts_with("Vial protocol 6, board id"), "{}", tested.board);
    // Once the request back (Vial answers only some requests during an unlock), then the
    // read: the record is used.
    let records = own.restarted();
    let mut s = Script::new();
    s.ask(&[0x01], &[0x01, 0x00, 0x09]);
    s.set(&[0xFE, 0x00]);
    s.ask(&[0xFE, 0x00], &vial_read);
    vial_settle_tested(&mut s);
    let mut next = connect_kept(&s.mock, &records).unwrap();
    next.settle();
    s.check();
    assert_eq!(records.kept::<Tested>(probe), None);
    // No answer three times: the opening fails with nothing more sent, the record stays.
    let records = own.restarted();
    let mut s = Script::new();
    s.ask(&[0x01], &[0x01, 0x00, 0x09]);
    for _ in 0..3 {
        s.expected.push(req(&[0xFE, 0x00]));
    }
    assert_eq!(connect_kept(&s.mock, &records).err().as_deref(), Some(NO_IDENTITY));
    s.check();
    assert_eq!(records.kept::<Tested>(probe), Some(tested));
    // Without a record, a read that says nothing is asked once, as before.
    let mut s = Script::new();
    s.ask(&[0x01], &[0x01, 0x00, 0x09]);
    s.set(&[0xFE, 0x00]);
    s.ask(&[0x08, 0x81, 0x5A, 0xA5], &[0x08, 0x81, 0x01, 0xA5]);
    s.ask(&[0x08, 0x0A, 0x5A, 0xA5], &[0x08, 0x0A, 0x5A, 0xA5]);
    s.ask(&[0x08, 0x0A, 0xA5, 0x5A], &[0x08, 0x0A, 0xA5, 0x5A]);
    let dev = connect_kept(&s.mock, &OwnLighting::default()).unwrap();
    s.check();
    assert_eq!(dev.kept.board, NO_VIAL_READ);
    // FF at the record's writing and at the opening: that is the board's answer, and the
    // record matches.
    let own = vial_test_cut_short(&[0xFF, 0x00]);
    assert_eq!(own.kept::<Tested>(probe).unwrap().board, NO_VIAL_READ);
    let mut s = Script::new();
    s.ask(&[0x01], &[0x01, 0x00, 0x09]);
    s.ask(&[0xFE, 0x00], &[0xFF, 0x00]);
    vial_settle_tested(&mut s);
    let mut next = connect_kept(&s.mock, &own).unwrap();
    next.settle();
    s.check();
    assert_eq!(own.kept::<Tested>(probe), None);
}

#[test]
fn a_try_after_an_opening_given_up_listens_2_s_and_the_mark_goes_once_one_opens() {
    use std::time::Instant;
    let pauses = Pauses::default();
    let at = || Meta { pauses: pauses.clone(), ..meta(true, false) };
    let port = |wire: &Wire, from: Instant| {
        let mut port = Port::new(wire.clone(), Gate::Version);
        *manual(&mut port.watch().clock).lock().unwrap() = from;
        port
    };
    let t0 = Instant::now();
    // Given up: another program's report while the first opening listens.
    let s = Script::new();
    let wire = Wire::over(&s.mock);
    wire.later(keymap_block());
    assert_eq!(connect(port(&wire, t0), at()).err().as_deref(), Some(OPENS_LATER));
    // The service's try 15 s later, the pause over: that program's next report comes 1 s
    // into the listening, and it is given up too, with nothing sent.
    let wire = Wire::over(&s.mock);
    wire.after(21, keymap_block());
    assert_eq!(connect(port(&wire, t0 + Duration::from_secs(15)), at()).err().as_deref(), Some(OPENS_LATER));
    s.check();
    // The next try hears nothing in its 2 s and goes through; the mark goes with it, and
    // the opening after listens 300 ms.
    let from = t0 + Duration::from_secs(30);
    let mut s = Script::new();
    sharkoon_open(&mut s);
    let dev = connect(port(&Wire::over(&s.mock), from), at()).unwrap();
    s.check();
    assert_eq!(dev.port.now() - from, qmk_guard::LISTEN_AGAIN);
    assert!(!pauses.marked("/dev/hidraw-test"));
    drop(dev);
    let from = t0 + Duration::from_secs(45);
    let mut s = Script::new();
    sharkoon_open(&mut s);
    let dev = connect(port(&Wire::over(&s.mock), from), at()).unwrap();
    assert_eq!(dev.port.now() - from, qmk_guard::LISTEN);
}

#[test]
fn a_record_of_another_board_or_firmware_is_dropped_and_nothing_written() {
    let key = "via:6332:3662:test/rgb_matrix";
    let mut s = Script::new();
    let (wire, mut dev, _clock) = sharkoon_showing_blue(&mut s);
    wire.already(keymap_block());
    dev.stop().unwrap();
    let own = dev.kept.own.restarted();
    drop(dev);
    // The same id, but protocol 12 now: the record is another firmware's.
    let mut s = Script::new();
    s.ask(&[0x01], &[0x01, 0x00, 0x0C]);
    s.ask(&[0x08, 0x03, 0x01], &[0x08, 0x03, 0x01, 0xB9]);
    s.ask(&[0x08, 0x05, 0x01], &[0xFF, 0x05, 0x01]);
    s.ask(&[0x08, 0x02, 0x01], &[0xFF, 0x02, 0x01]);
    s.ask(&[0x08, 0x01, 0x01], &[0xFF, 0x01, 0x01]);
    let mut next = connect_mock(&s.mock, true, false).unwrap();
    next.kept.own = own.clone();
    next.settle();
    s.check();
    assert_eq!(own.kept::<channels::Start>(key), None);
    assert_eq!(own.kept::<Shows>(&format!("{key}/set")), None);
}

#[test]
fn a_handle_opened_again_while_candela_runs_goes_on_with_the_record_of_this_run() {
    let key = "via:6332:3662:test/rgb_matrix";
    let mut s = Script::new();
    let (_wire, dev, _clock) = sharkoon_showing_blue(&mut s);
    s.check();
    // The handle is lost without a stop; the board shows Candela's blue on effect 1.
    let own = dev.kept.own.clone();
    drop(dev);
    // Opened again: settle sends nothing, and the start takes the record's own values,
    // not what the board shows; the stop puts those back.
    let mut s = Script::new();
    sharkoon_open(&mut s);
    let mut next = connect_mock(&s.mock, true, false).unwrap();
    next.kept.own = own.clone();
    next.settle();
    s.check();
    s.ask(&[0x08, 0x03, 0x02], &[0x08, 0x03, 0x02, 0x01]);
    s.ask(&[0x08, 0x03, 0x01], &[0x08, 0x03, 0x01, 0xFF]);
    s.ask(&[0x08, 0x03, 0x03], &[0x08, 0x03, 0x03, 0x7F]);
    s.ask(&[0x08, 0x03, 0x04], &[0x08, 0x03, 0x04, 0xAA, 0xFF]);
    s.set(&[0x07, 0x03, 0x02, 0xFF]);
    s.ask(&[0x08, 0x03, 0x02], &[0x08, 0x03, 0x02, 0x2C]);
    s.set(&[0x07, 0x03, 0x02, 0x01]);
    next.start().unwrap();
    s.check();
    let start: channels::Start = own.kept(key).unwrap();
    assert_eq!((start.effect, start.brightness, start.colour), (0x0D, 0xB9, [0x00, 0xFF]));
    sharkoon_stop(&mut s, 0x0D);
    next.stop().unwrap();
    s.check();
}

#[test]
fn vialrgb_a_put_back_owed_goes_back_only_while_the_board_shows_candelas_mode() {
    let key = "via:6332:3662:test/vialrgb";
    // Started on effect 14 (13.9), with the direct effect; stopped while another program
    // talks to the board.
    let mut s = Script::new();
    vialrgb_open(&mut s);
    s.ask(&[0x08, 0x41], &packet(8, &[(0, "08 41 0E 00 7F 00 FF 50")]));
    s.set(&[0x07, 0x41, 0x01, 0x00, 0x7F, 0x00, 0xFF, 0x50]);
    let wire = Wire::over(&s.mock);
    let mut dev = connect_wire(&wire, true, true).unwrap();
    dev.start().unwrap();
    wire.already(keymap_block());
    dev.stop().unwrap();
    s.check();
    let own = dev.kept.own.clone();
    drop(dev);
    let settle = |mode: &str, back: bool| {
        let records = own.restarted();
        let mut s = Script::new();
        vialrgb_open(&mut s);
        s.ask(&[0x08, 0x41], &packet(8, &[(0, mode)]));
        if back {
            s.set(&[0x07, 0x41, 0x0E, 0x00, 0x7F, 0x00, 0xFF, 0x50]);
        }
        let mut next = connect_mock(&s.mock, true, true).unwrap();
        next.kept.own = records.clone();
        next.settle();
        s.check();
        assert_eq!(records.kept::<Mode>(key), None);
    };
    // Still on Candela's mode: effect 14 goes back.
    settle("08 41 01 00 7F 00 FF 50", true);
    // Its own already; another effect; Candela's effect in another colour: nothing.
    settle("08 41 0E 00 7F 00 FF 50", false);
    settle("08 41 05 00 7F 00 FF 50", false);
    settle("08 41 01 00 7F 55 FF 50", false);
}

#[test]
fn a_vial_colour_test_a_session_before_cut_short_goes_back_only_if_its_hue_shows() {
    let probe = "via:6332:3662:test/rgb/probe";
    // The test's hue one step away goes out, another program's reply comes before its
    // echo, and Candela ends there.
    let mut s = Script::new();
    vial_open(&mut s);
    s.ask(&[0x08, 0x81], &[0x08, 0x81, 0x01]);
    s.ask(&[0x08, 0x80], &[0x08, 0x80, 0x50]);
    s.ask(&[0x08, 0x83], &[0x08, 0x83, 0x00, 0xFF]);
    s.expected.push(req(&[0x07, 0x83, 0x01, 0xFF]));
    s.mock.push_reply(keymap_block());
    s.mock.push_reply(rep(&[0x07, 0x83, 0x01, 0xFF]));
    let mut dev = connect_mock(&s.mock, false, true).unwrap();
    dev.start().unwrap();
    s.check();
    let own = dev.kept.own.restarted();
    drop(dev);
    // The test's hue still there: the colour from before goes back. The colour from
    // before, or another: nothing.
    for (colour, back) in [([0x01, 0xFF], true), ([0x00, 0xFF], false), ([0x55, 0xFF], false)] {
        let records = own.restarted();
        let mut s = Script::new();
        vial_open(&mut s);
        s.ask(&[0x08, 0x81], &[0x08, 0x81, 0x01]);
        s.ask(&[0x08, 0x80], &[0x08, 0x80, 0x50]);
        s.ask(&[0x08, 0x83], &[0x08, 0x83, colour[0], colour[1]]);
        if back {
            s.set(&[0x07, 0x83, 0x00, 0xFF]);
        }
        let mut next = connect_mock(&s.mock, false, true).unwrap();
        next.kept.own = records.clone();
        next.settle();
        s.check();
        assert_eq!(records.kept::<Tested>(probe), None);
    }
}

#[test]
fn an_opening_a_pause_cut_into_is_given_up_whatever_it_found() {
    let mut s = Script::new();
    s.ask(&[0x01], &[0x01, 0x00, 0x0D]);
    s.ask(&[0x08, 0x03, 0x01], &[0x08, 0x03, 0x01, 0xB9]);
    s.ask(&[0x08, 0x05, 0x01], &[0xFF, 0x05, 0x01]);
    s.ask(&[0x08, 0x02, 0x01], &[0xFF, 0x02, 0x01]);
    // Another program's report comes before the last probe's answer, which is taken all
    // the same: what the probes found may be that program's doing.
    s.expected.push(req(&[0x08, 0x01, 0x01]));
    s.mock.push_reply(keymap_block());
    s.mock.push_reply(rep(&[0xFF, 0x01, 0x01]));
    assert_eq!(connect_mock(&s.mock, true, false).err().as_deref(), Some(OPENS_LATER));
    s.check();
}

#[test]
fn an_opening_during_a_pause_or_with_another_programs_report_while_it_listens_sends_nothing() {
    let pauses = Pauses::default();
    let port = |wire: &Wire| Port::new(wire.clone(), Gate::Version);
    let at = || Meta { pauses: pauses.clone(), ..meta(true, false) };
    // The handle hears another program, then is lost.
    let mut s = Script::new();
    sharkoon_open(&mut s);
    let wire = Wire::over(&s.mock);
    let mut dev = connect(port(&wire), at()).unwrap();
    wire.already(keymap_block());
    dev.port.listen();
    assert!(dev.port.quiet());
    let now = dev.port.now();
    drop(dev);
    // Opened again in the pause: given up, with nothing sent.
    let s = Script::new();
    let wire = Wire::over(&s.mock);
    wire.already(rep(&[0x01, 0x00, 0x0D]));
    let mut next = port(&wire);
    let clock = manual(&mut next.watch().clock);
    *clock.lock().unwrap() = now;
    assert_eq!(connect(next, at()).err().as_deref(), Some(OPENS_LATER));
    s.check();
    // After it, what was queued is dropped, and the opening goes on.
    let mut s = Script::new();
    sharkoon_open(&mut s);
    let wire = Wire::over(&s.mock);
    wire.already(rep(&[0x01, 0x00, 0x0D]));
    let mut next = port(&wire);
    let clock = manual(&mut next.watch().clock);
    *clock.lock().unwrap() = now + QUIET;
    assert!(connect(next, at()).is_ok());
    s.check();
    // Another program's report while it listens, after what was queued: given up. It comes
    // after the fourth look, 150 ms in, and nothing at all goes out. (Changed in the third
    // round of review: it came at the first look, and the first request's read-ahead would
    // have found it as well, without the listening.)
    let s = Script::new();
    let wire = Wire::over(&s.mock);
    wire.already(keymap_block());
    wire.after(5, keymap_block());
    assert_eq!(connect_wire(&wire, true, false).err().as_deref(), Some(OPENS_LATER));
    s.check();
}

#[test]
fn a_start_cut_short_while_counting_leaves_the_effect_to_be_put_back() {
    // The count's set goes out, and another program's reply comes before its echo.
    let mut s = Script::new();
    sharkoon_open(&mut s);
    s.ask(&[0x08, 0x03, 0x02], &[0x08, 0x03, 0x02, 0x0D]);
    s.ask(&[0x08, 0x03, 0x01], &[0x08, 0x03, 0x01, 0xB9]);
    s.ask(&[0x08, 0x03, 0x03], &[0x08, 0x03, 0x03, 0x7F]);
    s.ask(&[0x08, 0x03, 0x04], &[0x08, 0x03, 0x04, 0x00, 0xFF]);
    s.expected.push(req(&[0x07, 0x03, 0x02, 0xFF]));
    s.mock.push_reply(keymap_block());
    s.mock.push_reply(rep(&[0x07, 0x03, 0x02, 0xFF]));
    let mut dev = connect_mock(&s.mock, true, false).unwrap();
    dev.start().unwrap();
    s.check();
    // The board is on its last effect now, whose number the count didn't read, or on its
    // own still: both are kept.
    let own = dev.kept.own.restarted();
    let shows: Shows = own.kept("via:6332:3662:test/rgb_matrix/set").unwrap();
    assert_eq!((shows.effect, shows.was), (None, Some(0x0D)));
    drop(dev);
    // Opened again on effect 44: whether that is the count's can't be told, so nothing is
    // written, and the record goes. (Changed in the second round of review: before, any
    // effect counted as Candela's then, and the start values went back.)
    let mut s = Script::new();
    sharkoon_settle(&mut s, 0x2C, 0xB9, [0x00, 0xFF]);
    let mut next = connect_mock(&s.mock, true, false).unwrap();
    next.kept.own = own.clone();
    next.settle();
    s.check();
    assert_eq!(own.kept::<channels::Start>("via:6332:3662:test/rgb_matrix"), None);
}

#[test]
fn a_vial_start_cut_short_after_its_colour_test_keeps_the_colour_from_before() {
    let mut s = Script::new();
    vial_open(&mut s);
    s.ask(&[0x08, 0x81], &[0x08, 0x81, 0x01]);
    s.ask(&[0x08, 0x80], &[0x08, 0x80, 0x50]);
    s.ask(&[0x08, 0x83], &[0x08, 0x83, 0x00, 0xFF]);
    // The test's hue one step away goes out; another program's reply comes before its
    // echo, and the read after is held back: the hue stays one step away.
    s.expected.push(req(&[0x07, 0x83, 0x01, 0xFF]));
    s.mock.push_reply(keymap_block());
    s.mock.push_reply(rep(&[0x07, 0x83, 0x01, 0xFF]));
    let wire = Wire::over(&s.mock);
    let mut dev = connect_wire(&wire, false, true).unwrap();
    let clock = manual(&mut dev.port.watch().clock);
    dev.start().unwrap();
    s.check();
    let probe = "via:6332:3662:test/rgb/probe";
    assert_eq!(dev.kept.own.kept::<Tested>(probe).map(|t| t.colour), Some([0x00, 0xFF]));
    // After the pause the start goes on with the values read before the test, not with
    // the hue it left: the test again, then the count and Candela's effect.
    advance(&clock, QUIET);
    s.set(&[0x07, 0x83, 0x01, 0xFF]);
    s.ask(&[0x08, 0x83], &[0x08, 0x83, 0x01, 0xFF]);
    s.set(&[0x07, 0x83, 0x00, 0xFF]);
    s.set(&[0x07, 0x81, 0xFF]);
    s.ask(&[0x08, 0x81], &[0x08, 0x81, 0x2C]);
    s.set(&[0x07, 0x81, 0x01]);
    s.set(&[0x07, 0x83, 0x00, 0xFF]);
    s.set(&[0x07, 0x80, 0x50]);
    dev.write_frame(&[RED]).unwrap();
    s.check();
    assert_eq!(dev.kept.own.kept::<Tested>(probe), None);
    let start: vial::Start = dev.kept.own.kept("via:6332:3662:test/rgb").unwrap();
    assert_eq!((start.effect, start.brightness, start.colour, start.on), (0x01, 0x50, [0x00, 0xFF], true));
    // Stop: colour, brightness, the effect twice.
    s.set(&[0x07, 0x83, 0x00, 0xFF]);
    s.set(&[0x07, 0x80, 0x50]);
    s.set(&[0x07, 0x81, 0x01]);
    s.set(&[0x07, 0x81, 0x01]);
    dev.stop().unwrap();
    s.check();
}

#[test]
fn a_vial_colour_test_cut_short_is_put_back_by_the_stop() {
    let mut s = Script::new();
    vial_open(&mut s);
    s.ask(&[0x08, 0x81], &[0x08, 0x81, 0x01]);
    s.ask(&[0x08, 0x80], &[0x08, 0x80, 0x50]);
    s.ask(&[0x08, 0x83], &[0x08, 0x83, 0x00, 0xFF]);
    s.expected.push(req(&[0x07, 0x83, 0x01, 0xFF]));
    s.mock.push_reply(keymap_block());
    s.mock.push_reply(rep(&[0x07, 0x83, 0x01, 0xFF]));
    let wire = Wire::over(&s.mock);
    let mut dev = connect_wire(&wire, false, true).unwrap();
    let clock = manual(&mut dev.port.watch().clock);
    dev.start().unwrap();
    // Stopped once the pause is nearly over: the colour read before the test goes back.
    advance(&clock, Duration::from_secs(9));
    s.set(&[0x07, 0x83, 0x00, 0xFF]);
    dev.stop().unwrap();
    s.check();
    assert_eq!(dev.kept.own.kept::<Tested>("via:6332:3662:test/rgb/probe"), None);
    assert!(!left_showing(&dev));
}

#[test]
fn a_put_back_cut_short_keeps_its_start_values_for_the_next_stop() {
    let mut s = Script::new();
    sharkoon_open(&mut s);
    sharkoon_start(&mut s, 0x0D);
    // The colour goes back, and another program's reply comes before its echo.
    s.expected.push(req(&[0x07, 0x03, 0x04, 0x00, 0xFF]));
    s.mock.push_reply(keymap_block());
    s.mock.push_reply(rep(&[0x07, 0x03, 0x04, 0x00, 0xFF]));
    let wire = Wire::over(&s.mock);
    let mut dev = connect_wire(&wire, true, false).unwrap();
    let clock = manual(&mut dev.port.watch().clock);
    dev.start().unwrap();
    // The rest waits 3 s, then stays owed.
    dev.stop().unwrap();
    s.check();
    assert!(left_showing(&dev));
    advance(&clock, QUIET);
    // Started again and stopped: the start values of the first start go back.
    s.ask(&[0x08, 0x03, 0x02], &[0x08, 0x03, 0x02, 0x01]);
    s.ask(&[0x08, 0x03, 0x01], &[0x08, 0x03, 0x01, 0xB9]);
    s.ask(&[0x08, 0x03, 0x03], &[0x08, 0x03, 0x03, 0x7F]);
    s.ask(&[0x08, 0x03, 0x04], &[0x08, 0x03, 0x04, 0x00, 0xFF]);
    s.set(&[0x07, 0x03, 0x02, 0x01]);
    sharkoon_stop(&mut s, 0x0D);
    dev.start().unwrap();
    dev.stop().unwrap();
    s.check();
    assert!(!left_showing(&dev));
}

#[test]
fn a_direct_frame_cut_short_goes_out_whole_after_the_pause() {
    let mut s = Script::new();
    vialrgb_open(&mut s);
    s.ask(&[0x08, 0x41], &packet(8, &[(0, "08 41 0E 00 7F 00 FF 50")]));
    s.set(&[0x07, 0x41, 0x01, 0x00, 0x7F, 0x00, 0xFF, 0x50]);
    // The first nine LEDs go out; another program's reply comes before their echo.
    let red = [0x00, 0xFF, 0x6E];
    s.expected.push(req(&direct(0, &[red; 9])));
    s.mock.push_reply(keymap_block());
    s.mock.push_reply(rep(&direct(0, &[red; 9])));
    let wire = Wire::over(&s.mock);
    let mut dev = connect_wire(&wire, true, true).unwrap();
    let clock = manual(&mut dev.port.watch().clock);
    dev.start().unwrap();
    let frame = vec![RED; 104];
    dev.write_frame(&frame).unwrap();
    s.check();
    // After the pause: the direct effect again, then every LED.
    advance(&clock, QUIET);
    s.set(&[0x07, 0x41, 0x01, 0x00, 0x7F, 0x00, 0xFF, 0x50]);
    for first in (0..99).step_by(9) {
        s.set(&direct(first as u8, &[red; 9]));
    }
    s.set(&direct(99, &[red; 5]));
    dev.write_frame(&frame).unwrap();
    s.check();
}

#[test]
fn an_opening_while_another_program_talks_is_given_up_and_tried_later() {
    // Another program's reply comes before the answer to the version read: nothing more
    // goes out, and the opening is given up for now, without the device's error.
    let mut s = Script::new();
    s.expected.push(req(&[0x01]));
    s.mock.push_reply(keymap_block());
    s.mock.push_reply(rep(&[0x01, 0x00, 0x0D]));
    let Err(why) = connect_mock(&s.mock, true, false) else {
        panic!("opened while another program talks to it");
    };
    assert_eq!(why, OPENS_LATER);
    s.check();
    // Opened again later, once it is quiet: a new handle, with a watch of its own.
    let mut s = Script::new();
    sharkoon_open(&mut s);
    assert!(connect_mock(&s.mock, true, false).is_ok());
    s.check();
}

#[test]
fn reports_a_keyboard_sends_by_itself_never_pause_candela() {
    let mut s = Script::new();
    sharkoon_open(&mut s);
    sharkoon_start(&mut s, 0x0D);
    // A layer change between a request and its reply (via-keymaps.md, section 5).
    s.expected.push(req(&[0x07, 0x03, 0x04, 0xAA, 0xFF]));
    s.mock.push_reply(rep(&[0xA3, 0x00, 0x01]));
    s.mock.push_reply(rep(&[0x07, 0x03, 0x04, 0xAA, 0xFF]));
    s.set(&[0x07, 0x03, 0x01, 0xFF]);
    let wire = Wire::over(&s.mock);
    let mut dev = connect_wire(&wire, true, false).unwrap();
    let _clock = manual(&mut dev.port.watch().clock);
    dev.start().unwrap();
    dev.write_frame(&[BLUE]).unwrap();
    // A reset, the report rate, 16 01 and a receiver's reports before the next frame.
    for r in [
        rep(&[0xA7, 0x11]),
        rep(&[0xA7, 0x0D, 0x00, 0x04, 0x7F]),
        rep(&[0x16, 0x01]),
        rep(&[0xB2, 0x01]),
        rep(&[0xBC, 0x00]),
    ] {
        wire.already(r);
    }
    // Only the colour goes out: the brightness is blue's (255) already.
    let [h, sat, _] = rgb_to_hsv(RED);
    s.set(&[0x07, 0x03, 0x04, h, sat]);
    dev.write_frame(&[RED]).unwrap();
    wire.already(rep(&[0xA3, 0x01, 0x01]));
    dev.keepalive().unwrap();
    s.check();
    assert_eq!(dev.warning(), None);
    assert!(!dev.port.quiet());
}

#[test]
fn nothing_is_sent_again_and_a_frame_owed_after_a_pause_goes_out_on_the_tick() {
    let mut s = Script::new();
    let (wire, mut dev, clock) = sharkoon_showing_blue(&mut s);
    assert_eq!(dev.resend(), Resend::NEVER);
    assert_eq!(dev.capabilities().keepalive_ms, Some(TICK_MS));
    // The ticks while the lighting stands still send nothing.
    dev.keepalive().unwrap();
    dev.keepalive().unwrap();
    s.check();
    // Another program's reply: the next frame is held back, and so are the ticks.
    wire.already(keymap_block());
    dev.write_frame(&[RED]).unwrap();
    dev.keepalive().unwrap();
    s.check();
    // The lighting then stands still: the first tick after the pause sends the last
    // frame, once and whole.
    advance(&clock, QUIET);
    let [h, sat, v] = rgb_to_hsv(RED);
    s.set(&[0x07, 0x03, 0x02, 0x01]);
    s.set(&[0x07, 0x03, 0x04, h, sat]);
    s.set(&[0x07, 0x03, 0x01, v]);
    dev.keepalive().unwrap();
    dev.keepalive().unwrap();
    s.check();
    assert_eq!(dev.warning(), None);
}

/// A Keychron Q6 HE 8K ([`crate::via_keymap`]'s keyboard of words) handed to this
/// driver: only its keys, no lighting system.
fn keys_only(fake: crate::via_keymap::tests::Fake) -> Via<crate::via_keymap::tests::Fake> {
    let ids = (0x3434, 0x1060);
    Via {
        info: DeviceInfo {
            id: "via:3434:1060:test".into(),
            name: "Q6 HE 8K".into(),
            vendor: "Keychron".into(),
            kind: DeviceKind::Keyboard,
            driver: DRIVER.into(),
            location: "/dev/hidraw-test".into(),
            serial: None,
            firmware: Some("VIA protocol 12".into()),
            product: None,
        },
        port: Port::new(fake, Gate::channels()).also_counting(crate::qmk_guard::KEYCHRONS_OWN),
        kept: Kept {
            own: OwnLighting::default(),
            id: "via:3434:1060:test".into(),
            name: "Q6 HE 8K".into(),
            board: "VIA protocol 12".into(),
        },
        lighting: Lighting::Channels(Vec::new()),
        zones: Vec::new(),
        keys: KeyStore::of(ids.0, ids.1),
        listed: false,
        vial_marker: false,
        notes: Vec::new(),
        start_notes: Vec::new(),
        started: false,
        start_owed: false,
        frame_owed: false,
        last: Vec::new(),
        left_showing: false,
    }
}

/// The Q6 HE 8K's copy of its keys, and the change of section 13.3's kind on layer 2.
fn q6_copy_and_change() -> (Saved, Change) {
    use crate::via_keymap::tests::Fake;
    let keys = Fake::q6_he_8k().0.lock().unwrap().map.clone();
    let saved = Saved { vid: 0x3434, pid: 0x1060, protocol: 12, at: 0, map: keys };
    let at = candela_core::keymap::Spot::Key { layer: 2, cell: "2.6".parse().unwrap() };
    (saved, Change { at, was: 0x1C, to: 0x1D })
}

#[test]
fn the_keys_are_held_off_while_another_program_talks_and_read_after() {
    use crate::via_keymap::tests::Fake;
    // The version read gets no reply, and while it is asked again another program's reply
    // comes, and Candela's doesn't: that read says why. (Changed in the third round of
    // review: before, Candela's reply came after the other one, and the next request was
    // held back, which said so without the read's own check.)
    let fake = Fake::q6_he_8k().with(|s| {
        s.lost = vec![0x01, 0x01];
        s.later = Some((2, keymap_block()));
    });
    let mut dev = keys_only(fake.clone());
    let clock = manual(&mut dev.port.watch().clock);
    let e = dev.keeps_keys().unwrap().read_keys().unwrap_err();
    assert!(e.to_string().contains(HELD), "{e}");
    assert_eq!(fake.sent(), [vec![0x01], vec![0x01]], "nothing after it");
    // Meanwhile the keys are held off: the routes refuse, and nothing goes out.
    let mut kb = dev.keeps_keys().unwrap();
    assert_eq!(kb.held_off().as_deref(), Some(KEYS_REFUSED));
    assert!(kb.read_keys().is_err());
    let (saved, change) = q6_copy_and_change();
    assert!(matches!(kb.write_key(&change, &saved), Err(NotWritten::Refused(_))));
    drop(kb);
    assert!(fake.sent().is_empty());
    assert!(dev.warning().is_some());
    // 10 s later they are read again.
    advance(&clock, QUIET);
    let mut kb = dev.keeps_keys().unwrap();
    assert_eq!(kb.held_off(), None);
    assert_eq!(kb.read_keys().unwrap().map.layers, 4);
    kb.write_key(&change, &saved).unwrap();
    drop(kb);
    assert_eq!(fake.sent().first(), Some(&vec![0x01]));
    assert_eq!(dev.warning(), None);
}

#[test]
fn a_key_written_just_before_the_pause_is_written_and_its_read_back_owed() {
    use crate::via_keymap::tests::Fake;
    let fake = Fake::q6_he_8k();
    let mut dev = keys_only(fake.clone());
    let _clock = manual(&mut dev.port.watch().clock);
    let (saved, change) = q6_copy_and_change();
    dev.keeps_keys().unwrap().read_keys().unwrap();
    fake.sent();
    // Another program's reply comes before the write's echo: the write went out, the
    // read-back is held back.
    fake.0.lock().unwrap().unasked.push((0x05, keymap_block()));
    let mut kb = dev.keeps_keys().unwrap();
    assert!(matches!(kb.write_key(&change, &saved), Err(NotWritten::Unchecked)));
    assert_eq!(kb.held_off().as_deref(), Some(KEYS_REFUSED));
    drop(kb);
    assert_eq!(fake.sent(), [vec![0x04, 0x02, 0x02, 0x06], vec![0x05, 0x02, 0x02, 0x06, 0x00, 0x1D]]);
    assert_eq!(fake.0.lock().unwrap().map.get(change.at), Some(0x1D));
}

// --- Names -----------------------------------------------------------------

#[test]
fn effect_labels_read_back_as_their_effects() {
    for names in [Names::Numbered, Names::Sharkoon, Names::VialRgb] {
        for n in 2..=50u16 {
            assert_eq!(
                names.parse(&names.label(n)),
                Some(Choice::Board(n)),
                "{names:?} {n}"
            );
        }
        assert_eq!(names.parse(effects::CANDELA), Some(Choice::Candela));
        assert_eq!(names.parse("Effect 7"), Some(Choice::Board(7)));
        assert_eq!(names.parse("Sparkles"), None);
    }
    // The same effect has different numbers in the two lists (9.2, 9.3).
    assert_eq!(Names::Sharkoon.label(5), "Breathing");
    assert_eq!(Names::VialRgb.label(6), "Breathing");
    assert_eq!(Names::VialRgb.label(43), Names::Sharkoon.label(28));
    assert_eq!(Names::VialRgb.label(44), Names::Sharkoon.label(30));
    assert_eq!(Names::Numbered.label(5), "Effect 5");
}
