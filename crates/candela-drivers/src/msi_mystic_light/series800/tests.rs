//! Tests from the golden packets (section 13), the board table (2.1), the ways to
//! tell boards apart (2.3, 7.1) and the forbidden list (section 11) of
//! `docs/protocols/msi-mystic-light-2.md`, against [`MockIo`] only.

use super::boards::{DRIVEN, ROWS, Spot};
use super::*;
use crate::Interface;
use crate::hid_util::MockIo;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

const FAST: Limits = Limits {
    reply: Duration::ZERO,
    colours: Duration::ZERO,
    stall: Duration::from_secs(60),
};

const DMI: &str = "PRO X870E-P WIFI (MS-7E70)";

fn rgb(r: u8, g: u8, b: u8) -> Rgb {
    Rgb::new(r, g, b)
}

fn board(model: u16, name: &str) -> Board {
    boards::find(model, name).unwrap()
}

fn x870e_p() -> Board {
    board(0x7E70, "PRO X870E-P WIFI")
}

/// A record as section 13 shows it: effect, twelve colour bytes, +13, +14, +15.
fn record(effect: u8, colour: [u8; 3], rest: [u8; 3]) -> [u8; 16] {
    let mut r = [0u8; 16];
    r[0] = effect;
    r[1..4].copy_from_slice(&colour);
    r[13..].copy_from_slice(&rest);
    r
}

/// 13 G1.
fn g1() -> Vec<u8> {
    let mut b = vec![0u8; 290];
    b[0] = 0x50;
    for from in [1, 17, 33, 49] {
        b[from..from + 16].copy_from_slice(&record(0x01, [0; 3], [0x03, 0x94, 0x1E]));
    }
    b[145..161].copy_from_slice(&record(0x01, [0; 3], [0x03, 0x94, 0x00]));
    b[273..289].copy_from_slice(&record(0x00, [0; 3], [0x00, 0xB5, 0x00]));
    b
}

/// 13 G2.
fn g2() -> Vec<u8> {
    let mut b = vec![0x50];
    b.extend(record(0x09, [0; 3], [0x00, 0x14, 0x30]));
    b.extend(record(0x09, [0; 3], [0x00, 0x14, 0x18]));
    b.extend(record(0x00, [0; 3], [0x00, 0x14, 0x1E]));
    b.extend(record(0x09, [0; 3], [0x00, 0x14, 0x08]));
    for _ in 4..=8 {
        b.extend(record(0x00, [0; 3], [0x00, 0x14, 0x1E]));
    }
    b.extend(record(0x02, [0x20, 0x40, 0xFF], [0x00, 0x34, 0x1E]));
    for _ in 10..=17 {
        b.extend(record(0x00, [0; 3], [0x00, 0x14, 0x1E]));
    }
    b.push(0x00);
    assert_eq!(b.len(), 290);
    b
}

/// 13 G3, G4 and the black frame: seven bytes, colours, zeros.
fn frame_bytes(head: [u8; 7], colours: &[u8]) -> Vec<u8> {
    let mut b = head.to_vec();
    b.extend(colours);
    b.resize(727, 0);
    b
}

/// 13 G8.
fn g8() -> Vec<u8> {
    let mut b = vec![0u8; 64];
    b[..2].copy_from_slice(&[0x01, 0xBA]);
    b
}

/// 13 G9.
fn g9(id: u8) -> Vec<u8> {
    let mut b = vec![0xFF; 302];
    b[0] = id;
    for slot in 0..6 {
        let from = 1 + 20 * slot;
        b[from + 4..from + 20].copy_from_slice(&[
            0x01, 0xFF, 0, 0, 0, 0xFF, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0xFF, 0x03, 0x14, 0x1E,
        ]);
    }
    b
}

fn switch(on: u8) -> Vec<u8> {
    let mut b = vec![0u8; 64];
    b[..2].copy_from_slice(&[0x01, 0x5A]);
    b[6] = on;
    b
}

/// What the controller gives back of a report Candela sent: the length byte of
/// records 4 to 17 reads 00.
fn read_back(sent: &[u8]) -> Vec<u8> {
    let mut b = sent.to_vec();
    for r in 4..18 {
        b[reports::at(r) + 15] = 0x00;
    }
    b
}

/// A board for the tests: it holds the settings it was sent, answers the
/// lighting-switch query, and can be made to fail.
#[derive(Clone)]
struct Controller {
    mock: MockIo,
    settings: Arc<Mutex<Vec<u8>>>,
    /// Its answer to the lighting-switch query.
    switch: Arc<Mutex<Option<Vec<u8>>>>,
    /// Its Gen2 settings, for 0x90 to 0x93; none: those reads fail.
    gen2: Arc<Mutex<Vec<Vec<u8>>>>,
    /// Every feature report read.
    reads: Arc<Mutex<Vec<(u8, usize)>>>,
    failing: Arc<AtomicBool>,
}

impl Controller {
    fn new(settings: Vec<u8>) -> Self {
        Self {
            mock: MockIo::new(),
            settings: Arc::new(Mutex::new(settings)),
            switch: Arc::new(Mutex::new(Some(switch(1)))),
            gen2: Arc::default(),
            reads: Arc::default(),
            failing: Arc::default(),
        }
    }

    fn fail(&self, on: bool) {
        self.failing.store(on, Ordering::SeqCst);
    }

    fn check(&self) -> DeviceResult<()> {
        if self.failing.load(Ordering::SeqCst) {
            Err(DeviceError::Timeout)
        } else {
            Ok(())
        }
    }

    fn features(&self) -> Vec<Vec<u8>> {
        self.mock.features()
    }
}

impl HidIo for Controller {
    fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
        self.check()?;
        if let Some(a) = self.switch.lock().unwrap().clone() {
            self.mock.push_reply(a);
        }
        self.mock.write(data)
    }
    fn read_timeout(&mut self, buf: &mut [u8], timeout_ms: i32) -> DeviceResult<usize> {
        self.mock.read_timeout(buf, timeout_ms)
    }
    fn send_feature_report(&mut self, data: &[u8]) -> DeviceResult<()> {
        self.check()?;
        if data[0] == 0x50 {
            *self.settings.lock().unwrap() = read_back(data);
        }
        self.mock.send_feature_report(data)
    }
    fn feature_report_len(&mut self) -> Option<usize> {
        self.mock.feature_report_len()
    }
    fn get_feature_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
        self.check()?;
        let id = buf[0];
        self.reads.lock().unwrap().push((id, buf.len()));
        let reply = match id {
            0x50 => self.settings.lock().unwrap().clone(),
            0x90..=0x93 => self
                .gen2
                .lock()
                .unwrap()
                .get(usize::from(id - 0x90))
                .cloned()
                .ok_or(DeviceError::Timeout)?,
            _ => panic!("read of report {id:02X}"),
        };
        let n = reply.len().min(buf.len());
        buf[..n].copy_from_slice(&reply[..n]);
        Ok(n)
    }
}

fn meta(id: &str) -> Meta {
    Meta {
        id: id.into(),
        name: "MSI test board".into(),
        location: "/dev/hidraw-test".into(),
        serial: None,
    }
}

/// An id of its own for every test: what a run keeps is kept by id.
fn new_id() -> String {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    format!("msi:800:{}", NEXT.fetch_add(1, Ordering::Relaxed))
}

fn opened(id: &str, b: Board, c: &Controller) -> Series800<Controller> {
    connect(c.clone(), b, meta(id), false, FAST).unwrap()
}

fn sizes(dev: &mut dyn Device, counts: &[(&str, usize)]) {
    for (name, n) in counts {
        let zone = dev.zones().iter().position(|z| z.name == *name).unwrap();
        dev.set_zone_size(zone, *n).unwrap();
    }
}

/// The board of 13 G2, started, with the log empty.
fn g2_board(id: &str) -> (Series800<Controller>, Controller) {
    let c = Controller::new(g1());
    let mut dev = opened(id, x870e_p(), &c);
    sizes(
        &mut dev,
        &[("JARGB_V2_1", 48), ("JARGB_V2_2", 24), ("JAF", 8)],
    );
    dev.start().unwrap();
    c.mock.clear();
    (dev, c)
}

/// A new run of Candela: what it kept in memory is gone, `kept` is the disk.
fn new_run(id: &str) {
    remember(id, |r| *r = Default::default());
}

// --- Golden packets ----------------------------------------------------------

#[test]
fn g2_g3_and_g4_are_what_goes_out() {
    let id = new_id();
    let c = Controller::new(g1());
    let mut dev = opened(&id, x870e_p(), &c);
    assert!(c.mock.sequence().is_empty(), "opening only reads");
    sizes(
        &mut dev,
        &[("JARGB_V2_1", 48), ("JARGB_V2_2", 24), ("JAF", 8)],
    );
    dev.start().unwrap();
    let sent = c.mock.sequence();
    assert_eq!(sent[0], (false, g8()), "the lighting-switch query");
    let mut dark = g2();
    dark[146..149].fill(0);
    let black = |head| (true, frame_bytes(head, &[]));
    assert_eq!(
        sent[1..],
        [
            (true, dark),
            black([0x51, 0x09, 0x04, 0x00, 0, 0, 0x30]),
            black([0x51, 0x09, 0x04, 0x01, 0, 0, 0x18]),
            black([0x51, 0x09, 0x08, 0x00, 0, 0, 0x08]),
        ]
    );
    c.mock.clear();

    // JAF white, JRGB1 20 40 FF: the settings, then every header's LEDs again.
    let mut frame = vec![Rgb::BLACK; 48 + 24];
    frame.extend([Rgb::WHITE; 8]);
    frame.push(rgb(0x20, 0x40, 0xFF));
    dev.write_frame(&frame).unwrap();
    let sent = c.features();
    assert_eq!(sent.len(), 4);
    assert_eq!(sent[0], g2());
    assert_eq!(
        sent[3],
        frame_bytes([0x51, 0x09, 0x08, 0x00, 0, 0, 0x08], &[0xFF; 24]),
        "13 G4"
    );
    // The same again: nothing. One header changed: one report.
    c.mock.clear();
    dev.write_frame(&frame).unwrap();
    assert!(c.features().is_empty());
    frame[0] = rgb(1, 2, 3);
    dev.write_frame(&frame).unwrap();
    assert_eq!(c.features().len(), 1);
    assert_eq!(
        c.features()[0][..10],
        [0x51, 0x09, 0x04, 0, 0, 0, 0x30, 1, 2, 3]
    );

    // 13 G3.
    c.mock.clear();
    sizes(
        &mut dev,
        &[("JARGB_V2_1", 3), ("JARGB_V2_2", 0), ("JAF", 0)],
    );
    let three = [rgb(255, 0, 0), rgb(0, 255, 0), rgb(0, 0, 255), Rgb::BLACK];
    dev.write_frame(&three).unwrap();
    assert_eq!(
        c.features().len(),
        2,
        "new counts: settings, then the frame"
    );
    assert_eq!(
        c.features()[1],
        frame_bytes(
            [0x51, 0x09, 0x04, 0x00, 0, 0, 0x03],
            &[0xFF, 0, 0, 0, 0xFF, 0, 0, 0, 0xFF]
        )
    );
}

#[test]
fn g5_hands_the_boards_lighting_back() {
    let (mut dev, c) = g2_board(&new_id());
    dev.stop().unwrap();
    assert_eq!(c.features(), [g1()]);
    c.mock.clear();
    dev.stop().unwrap();
    assert!(c.features().is_empty(), "once");

    // A store byte of 01 in the answer is never sent back.
    let mut stored = g1();
    stored[289] = 0x01;
    let c = Controller::new(stored);
    let mut dev = opened(&new_id(), x870e_p(), &c);
    dev.start().unwrap();
    dev.stop().unwrap();
    assert_eq!(c.features().last(), Some(&g1()));
}

#[test]
fn every_board_writes_only_its_own_areas() {
    for row in ROWS {
        for name in row.names.iter().filter(|n| DRIVEN.contains(n)) {
            let b = board(row.model, name);
            let c = Controller::new(g1());
            let mut dev = opened(&new_id(), b.clone(), &c);
            for h in b.headers {
                sizes(&mut dev, &[(h.name(), 5)]);
            }
            dev.start().unwrap();
            dev.write_frame(&vec![rgb(7, 8, 9); dev.total_leds()])
                .unwrap();
            let mut sent = c.features();
            let settings = sent.iter().rposition(|f| f[0] == 0x50).unwrap();
            assert!(sent.len() >= settings + 1 + b.headers.len(), "{name}");
            sent.drain(..settings);
            for r in 0..18 {
                let at = 1 + 16 * r;
                let want = if b.headers.iter().any(|h| h.record() == r) {
                    record(0x09, [0; 3], [0, 0x14, 5])
                } else if b.spots.iter().any(|s| s.record == r) {
                    record(0x02, [7, 8, 9], [0, 0x34, 0x1E])
                } else {
                    record(0x00, [0; 3], [0, 0x14, 0x1E])
                };
                assert_eq!(sent[0][at..at + 16], want, "{name}, record {r}");
            }
            assert_eq!(sent[0][289], 0x00);
        }
    }
}

#[test]
fn g8_and_its_answer_tell_whether_the_lighting_is_on() {
    assert_eq!(reports::SWITCH_QUERY.to_vec(), g8());
    assert_eq!(reports::switch_answer(&switch(0)), Some(false));
    assert_eq!(reports::switch_answer(&switch(1)), Some(true));
    assert_eq!(reports::switch_answer(&switch(7)), None);
    assert_eq!(reports::switch_answer(&[0x01, 0x5A]), None);
    for (answer, warned) in [
        (Some(switch(0)), true),
        (Some(switch(1)), false),
        (None, false),
    ] {
        let c = Controller::new(g1());
        *c.switch.lock().unwrap() = answer;
        // An older answer still waiting is dropped.
        c.mock.push_reply(switch(u8::from(warned)));
        let mut dev = opened(&new_id(), x870e_p(), &c);
        assert_eq!(dev.warning(), None);
        dev.start().unwrap();
        assert_eq!(dev.warning().is_some(), warned);
        assert_eq!(c.mock.writes(), [g8()], "asked once, never switched");
    }
}

#[test]
fn g9_says_nothing_and_a_strip_id_does() {
    let same: Vec<Vec<u8>> = (0x90..0x94).map(g9).collect();
    let mut fan = same.clone();
    fan[2][1..5].copy_from_slice(&[0, 0, 0, 0x21]);
    for (gen2, warns) in [(Vec::new(), false), (same, false), (fan, true)] {
        let c = Controller::new(g1());
        *c.gen2.lock().unwrap() = gen2;
        let dev = opened(&new_id(), x870e_p(), &c);
        assert!(c.mock.sequence().is_empty(), "only read");
        let caps = dev.capabilities();
        assert_eq!(caps.notes.len(), 1, "{:?}", caps.notes);
        // At the head of the page, not under About.
        assert_eq!(
            dev.warning().as_deref(),
            warns.then_some("JARGB_V2_3 has Gen2 devices and may not follow Candela.")
        );
    }
}

#[test]
fn reads_have_the_length_each_system_wants() {
    for (windows, want) in [
        (false, [(0x50, 290), (0x90, 302)]),
        (true, [(0x50, 761), (0x90, 761)]),
    ] {
        let mut answer = g1();
        if windows {
            answer.resize(761, 0);
        }
        let c = Controller::new(answer);
        c.mock.set_feature_len(Some(761));
        connect(c.clone(), x870e_p(), meta(&new_id()), windows, FAST).unwrap();
        assert_eq!(
            *c.reads.lock().unwrap(),
            want,
            "a Gen2 read that fails is the last"
        );
    }
}

// --- Which board it is ---------------------------------------------------------

fn found<'a>(serial: Option<&'a str>, id: &'a str) -> Found<'a> {
    Found {
        vid: SHARED.0,
        pid: SHARED.1,
        usage_page: 0xFF00,
        serial,
        id,
    }
}

#[test]
fn a_board_is_driven_only_when_the_serial_the_bios_and_the_table_agree() {
    let id = new_id();
    let e = &super::super::SERIES_800;
    let b = identify(&found(Some("7E70AB120204"), &id), e, Some(DMI)).unwrap();
    assert_eq!(b, x870e_p());
    assert_eq!(b.name, "PRO X870E-P WIFI");
    for (serial, dmi) in [
        // No serial number, or no model number in it.
        (None, Some(DMI)),
        (Some("7E7"), Some(DMI)),
        (Some("XY700000"), Some(DMI)),
        // The BIOS disagrees, or says nothing.
        (Some("7E70AB120204"), Some("PRO X870-P WIFI (MS-7E47)")),
        (Some("7E70AB120204"), Some("PRO X870E-P WIFI")),
        (Some("7E70AB120204"), Some("To be filled by O.E.M.")),
        (Some("7E70AB120204"), None),
        // Section 2.2, and a board of the older protocol.
        (
            Some("7C91AB120204"),
            Some("MAG B550 TOMAHAWK WIFI (MS-7C91)"),
        ),
        (
            Some("7E33AB120204"),
            Some("MPG Z890I EDGE TI WIFI (MS-7E33)"),
        ),
        (
            Some("7E92AB120204"),
            Some("MAG B850M MORTAR MAX WIFI (MS-7E92)"),
        ),
        (
            Some("7E12AB120204"),
            Some("MAG X670E TOMAHAWK WIFI (MS-7E12)"),
        ),
        // Third check: a known model with a name no row has, and a name only the
        // list nobody tried on a board has (open questions 22 and 24).
        (Some("7E70AB120204"), Some("PRO X870E-Q WIFI (MS-7E70)")),
        (Some("7E48AB120204"), Some("MEG X870E GODLIKE X EDITION (MS-7E48)")),
        (Some("7E17AB120204"), Some("MPG Z890 CARBON WIFI (MS-7E17)")),
    ] {
        let e = identify(&found(serial, &id), e, dmi).unwrap_err();
        assert!(e.contains("sends it nothing"), "{serial:?} {dmi:?}: {e}");
    }
    // Other ids, a device rule's entry, the other collection.
    let ok = found(Some("7E70AB120204"), &id);
    for f in [
        Found {
            vid: 0x1462,
            pid: 0x7E70,
            ..ok
        },
        Found {
            vid: 0x1462,
            pid: 0x921B,
            ..found(Some("7E70AB"), &id)
        },
        Found {
            usage_page: 0x0001,
            ..found(Some("7E70AB"), &id)
        },
    ] {
        assert!(identify(&f, e, Some(DMI)).is_err());
    }
    let rule = SupportedDevice {
        pid: Some(0x0077),
        ..*e
    };
    assert!(identify(&found(Some("7E70AB"), &id), &rule, Some(DMI)).is_err());
}

/// The report descriptor of an MS-7E70 as section 3 lists its reports.
fn descriptor(features: &[(u8, u16)]) -> Vec<u8> {
    let mut d = vec![
        0x06, 0x00, 0xFF, 0x09, 0x01, 0xA1, 0x01, 0x15, 0x00, 0x26, 0xFF, 0x00, 0x75, 0x08,
    ];
    for &(id, len) in features {
        let [lo, hi] = (len - 1).to_le_bytes();
        d.extend([0x85, id, 0x96, lo, hi, 0x09, 0x01, 0xB1, 0x02]);
    }
    for id in [0x01, 0xFA] {
        d.extend([
            0x85, id, 0x95, 0x3F, 0x09, 0x01, 0x81, 0x02, 0x09, 0x01, 0x91, 0x02,
        ]);
    }
    d.push(0xC0);
    d
}

#[test]
fn the_descriptor_decides_the_protocol() {
    let mut all = vec![(0x50, 290), (0x51, 727), (0xF0, 64)];
    all.extend((0x90..0x94).map(|id| (id, 302)));
    all.extend((0xB0..0xB4).map(|id| (id, 761)));
    for windows in [false, true] {
        assert_eq!(check_reports(&descriptor(&all), windows), Ok(()));
        // The older protocol, alone or beside this one.
        assert!(check_reports(&descriptor(&[(0x52, 185), (0x53, 725)]), windows).is_err());
        for older in [(0x52, 185), (0x53, 725)] {
            let mut both = all.clone();
            both.push(older);
            assert!(check_reports(&descriptor(&both), windows).is_err());
        }
        // Other lengths.
        for (i, len) in [(0, 289), (0, 291), (1, 761), (1, 725)] {
            let mut other = all.clone();
            other[i].1 = len;
            assert!(check_reports(&descriptor(&other), windows).is_err());
        }
        assert!(check_reports(&[], windows).is_err());
    }
    // Windows: also the longest feature report.
    assert!(check_reports(&descriptor(&all[..3]), true).is_err());
}

#[test]
fn a_wrong_answer_ends_it_for_this_run() {
    let mut other_id = g1();
    other_id[0] = 0x52;
    for answer in [other_id, g1()[..289].to_vec(), vec![0x52; 185], Vec::new()] {
        let id = new_id();
        let c = Controller::new(answer);
        let e = connect(c.clone(), x870e_p(), meta(&id), false, FAST)
            .err()
            .unwrap();
        assert!(c.mock.sequence().is_empty(), "{e}");
        let again = identify(
            &found(Some("7E70AB120204"), &id),
            &super::super::SERIES_800,
            Some(DMI),
        );
        assert_eq!(again.unwrap_err(), e);
    }
    // A read that fails may be tried again.
    let id = new_id();
    let c = Controller::new(g1());
    c.fail(true);
    assert!(connect(c.clone(), x870e_p(), meta(&id), false, FAST).is_err());
    c.fail(false);
    assert!(connect(c, x870e_p(), meta(&id), false, FAST).is_ok());
}

#[test]
fn the_two_collections_of_the_id_match_their_own_entries() {
    let matcher = crate::Matcher::new(&[]);
    let find = |number, page, usage| {
        let i = Interface::new(SHARED.0, SHARED.1, number, page, usage, "/dev/hidraw0");
        matcher.find(&i).map(|m| m.entry)
    };
    let new = Some(&super::super::SERIES_800);
    assert_eq!(find(0, 0xFF00, 0x0001), new);
    assert_eq!(find(2, 0xFF00, 0x0001), new);
    let older = find(0, 0x0001, 0x0000).unwrap();
    assert_eq!(older, &super::super::SUPPORTED[0]);
    assert_ne!(Some(older), new);
    assert!(find(0, 0x0059, 0x0001).is_none(), "a LampArray collection");
}

#[test]
fn rows_of_one_model_differ_only_in_the_boards_lights() {
    assert_eq!(ROWS.len(), 43);
    let mut names = std::collections::HashSet::new();
    for r in ROWS {
        assert!(
            super::super::boards::find(r.model).is_none(),
            "{:04X}",
            r.model
        );
        for n in r.names {
            assert!(names.insert(*n), "{n} twice");
        }
        for other in ROWS.iter().filter(|o| o.model == r.model) {
            assert_eq!((r.headers, r.jrgb), (other.headers, other.jrgb));
        }
        assert!(
            r.jrgb
                .iter()
                .chain(r.lights)
                .all(|s| (4..=10).contains(&s.record))
        );
    }
    let lights = |m, n| {
        let b = board(m, n);
        b.spots
            .iter()
            .map(|s: &Spot| (s.record, s.name))
            .collect::<Vec<_>>()
    };
    assert_eq!(lights(0x7E59, "MAG X870E TOMAHAWK WIFI"), [(9, "JRGB1")]);
    // Changed in the third check: the steady I/O cover is kept only on the MPG
    // B850 EDGE TI WIFI (open question 23).
    assert_eq!(lights(0x7E59, "mpg x870e edge ti wifi"), [(9, "JRGB1")]);
    assert_eq!(
        lights(0x7E62, "MPG B850 EDGE TI WIFI"),
        [(9, "JRGB1"), (4, "I/O cover")]
    );
    assert_eq!(lights(0x7E85, "MEG X870E ACE MAX"), [(9, "JRGB1")]);
    assert_eq!(lights(0x7E49, "MPG X870E CARBON WIFI"), [(9, "JRGB1")]);
    assert_eq!(lights(0x7E20, "MEG Z890 UNIFY-X"), [(9, "JRGB1")]);
    assert_eq!(lights(0x7E48, "MEG X870E GODLIKE"), []);
    let lit: Vec<(u16, usize)> = ROWS
        .iter()
        .flat_map(|r| r.lights.iter().map(move |s| (r.model, s.record)))
        .collect();
    assert_eq!(lit, [(0x7E62, 4)], "the only light on a board");
    // Changed in the third check: an unknown name of a known model was driven
    // with what the model's boards share; now it gets nothing (open question 24).
    for (m, n) in [
        (0x7E59, "SOMETHING NEW"),
        (0x7E49, ""),
        (0x7E48, "MEG X870E GODLIKE MAX"),
    ] {
        let e = boards::find(m, n).unwrap_err();
        assert!(e.contains("isn't in Candela's list"), "{n}: {e}");
    }
    assert!(boards::find(0x7E33, "MPG Z890I EDGE TI WIFI").is_err());
}

/// Open questions 22 and 24: a board is driven only when its whole name is in the
/// board table of OpenRGB or of its fork; the nine model numbers only another list
/// has, the GODLIKE's X EDITION and every name that list alone adds get nothing.
#[test]
fn only_names_a_driver_tried_on_real_boards_lists_are_driven() {
    let names = |f: &dyn Fn(&str) -> bool| {
        ROWS.iter()
            .flat_map(|r| r.names.iter().copied())
            .filter(|n| f(n))
            .count()
    };
    assert_eq!(names(&|_| true), 76);
    assert_eq!(DRIVEN.len(), 45);
    assert_eq!(names(&|n| DRIVEN.contains(&n)), 45, "every driven name is in a row");
    for model in [0x7E17, 0x7E19, 0x7E22, 0x7E39, 0x7E42, 0x7E54, 0x7E58, 0x7E77, 0x7E88] {
        let row = ROWS.iter().find(|r| r.model == model).unwrap();
        for n in row.names {
            assert!(!DRIVEN.contains(n), "{n}");
            let e = boards::find(model, n).unwrap_err();
            assert!(e.contains("no open driver"), "{n}: {e}");
        }
    }
    let undriven: Vec<&str> = ROWS
        .iter()
        .filter(|r| r.names.iter().any(|n| DRIVEN.contains(n)))
        .flat_map(|r| r.names.iter().copied())
        .filter(|n| !DRIVEN.contains(n))
        .collect();
    assert_eq!(
        undriven,
        [
            "MAG Z890 TOMAHAWK WIFI II",
            "PRO Z890-A WIFI",
            "PRO Z890-P",
            "B860 GAMING PLUS WIFI",
            "PRO B860-VC WIFI",
            "MEG X870E GODLIKE X EDITION",
            "MPG X870E CARBON MAX WIFI",
            "MAG B850 GAMING PLUS MAX WIFI",
            "PRO B850-VC WIFI",
            "PRO B850-V EVO WIFI",
            "B840 GAMING PLUS WIFI",
            "PRO B840-VC WIFI",
            "MAG B850 TOMAHAWK MAX WIFI II",
            "MAG X870E GAMING PLUS MAX WIFI",
            "PRO B850M-P",
            "PRO B850M-VC EVO WIFI6E",
            "PRO B840M-B",
            "PRO B850M-G",
        ]
    );
    // Nothing at all goes to such a board: it isn't even opened.
    let id = new_id();
    let e = &super::super::SERIES_800;
    for (serial, dmi) in [
        ("7E48AB", "MEG X870E GODLIKE X EDITION (MS-7E48)"),
        ("7E39AB", "MAG B860 TOMAHAWK WIFI (MS-7E39)"),
        ("7E56AB", "PRO B850-VC WIFI (MS-7E56)"),
        ("7E70AB", "PRO X870E-Q WIFI (MS-7E70)"),
    ] {
        assert!(identify(&found(Some(serial), &id), e, Some(dmi)).is_err(), "{dmi}");
    }
    // The two names only OpenRGB's fork adds are driven.
    for (m, n) in [(0x7E48, "MEG X870E GODLIKE"), (0x7E56, "PRO B850-VC EVO WIFI6E")] {
        assert!(boards::find(m, n).is_ok(), "{n}");
    }
}

/// Open question 22: the MEG X870E GODLIKE keeps its two headers; its four logos
/// get no colour, and their records stay off whatever the frame says.
#[test]
fn the_godlike_gets_no_logo_colours() {
    let b = board(0x7E48, "MEG X870E GODLIKE");
    let c = Controller::new(g1());
    let mut dev = opened(&new_id(), b.clone(), &c);
    let names: Vec<&str> = dev.zones().iter().map(|z| z.name.as_str()).collect();
    assert_eq!(names, ["JARGB_V2_1", "JAF"]);
    sizes(&mut dev, &[("JARGB_V2_1", 4), ("JAF", 2)]);
    dev.start().unwrap();
    dev.write_frame(&[Rgb::WHITE; 6]).unwrap();
    let settings: Vec<Vec<u8>> = c.features().into_iter().filter(|f| f[0] == 0x50).collect();
    assert!(!settings.is_empty());
    for f in &settings {
        for r in 4..=8 {
            let at = reports::at(r);
            assert_eq!(f[at..at + 16], record(0x00, [0; 3], [0, 0x14, 0x1E]), "record {r}");
        }
    }
    // A steady logo colour in a record is refused.
    let mut g = Gate::new(b.clone());
    g.answered();
    let mut logo = reports::settings(&b, &[4, 0, 0, 2], &[]).to_vec();
    assert!(g.check(&Out::Feature(&logo)).is_ok());
    let at = reports::at(4);
    logo[at..at + 16].copy_from_slice(&record(0x02, [0xFF; 3], [0, 0x34, 0x1E]));
    assert!(g.check(&Out::Feature(&logo)).is_err());
}

/// Open question 23: the one-colour board lights nobody confirms are neither shown
/// nor sent; only the MPG B850 EDGE TI WIFI keeps its steady I/O cover.
#[test]
fn removed_board_lights_are_neither_shown_nor_sent() {
    for (model, name) in [
        (0x7E20, "MEG Z890 UNIFY-X"),
        (0x7E49, "MPG X870E CARBON WIFI"),
        (0x7E59, "MPG X870E EDGE TI WIFI"),
        (0x7E85, "MEG X870E ACE MAX"),
    ] {
        let b = board(model, name);
        let c = Controller::new(g1());
        let mut dev = opened(&new_id(), b.clone(), &c);
        assert!(
            dev.zones().iter().all(|z| !["I/O cover", "M.2 cover"].contains(&z.name.as_str())),
            "{name}"
        );
        sizes(&mut dev, &[("JARGB_V2_1", 2)]);
        dev.start().unwrap();
        dev.write_frame(&vec![Rgb::WHITE; dev.total_leds()]).unwrap();
        for f in c.features().iter().filter(|f| f[0] == 0x50) {
            for r in [4, 6] {
                let at = reports::at(r);
                assert_eq!(f[at..at + 16], record(0x00, [0; 3], [0, 0x14, 0x1E]), "{name} {r}");
            }
        }
        // A steady I/O cover or M.2 light is refused on these boards.
        let mut g = Gate::new(b.clone());
        g.answered();
        for r in [4, 6] {
            let mut lit = reports::settings(&b, &[2, 0, 0, 0], &[Rgb::WHITE]).to_vec();
            let at = reports::at(r);
            lit[at..at + 16].copy_from_slice(&record(0x02, [0xFF; 3], [0, 0x34, 0x1E]));
            assert!(g.check(&Out::Feature(&lit)).is_err(), "{name} {r}");
        }
    }
    let b = board(0x7E62, "MPG B850 EDGE TI WIFI");
    let c = Controller::new(g1());
    let mut dev = opened(&new_id(), b, &c);
    assert!(dev.zones().iter().any(|z| z.name == "I/O cover"));
    dev.start().unwrap();
    dev.write_frame(&[rgb(1, 2, 3), rgb(4, 5, 6)]).unwrap();
    let f = c.features().into_iter().rfind(|f| f[0] == 0x50).unwrap();
    assert_eq!(f[reports::at(4)..reports::at(5)], record(0x02, [4, 5, 6], [0, 0x34, 0x1E]));
}

// --- Section 11 ----------------------------------------------------------------

fn open_gate() -> Gate {
    let mut g = Gate::new(x870e_p());
    g.answered();
    g.own(Some(g1().try_into().unwrap()));
    g
}

#[test]
fn nothing_goes_out_before_the_board_answered() {
    let mut g = Gate::new(x870e_p());
    assert!(g.check(&Out::Feature(&g2())).is_err());
    assert!(g.check(&Out::Command(&g8())).is_err());
    let mut g = open_gate();
    assert!(g.check(&Out::Feature(&g2())).is_ok());
    assert!(g.check(&Out::Command(&g8())).is_ok());
}

#[test]
fn section_11_only_the_switch_query_uses_the_command_channel() {
    let mut g = open_gate();
    for id in 0..=255u8 {
        for cmd in 0..=255u8 {
            let mut b = g8();
            (b[0], b[1]) = (id, cmd);
            assert_eq!(
                g.check(&Out::Command(&b)).is_ok(),
                (id, cmd) == (0x01, 0xBA)
            );
        }
    }
    // The query in any other form: setting the switch is one byte away.
    for at in 2..64 {
        let mut b = g8();
        b[at] = 0x01;
        assert!(g.check(&Out::Command(&b)).is_err());
    }
    assert!(g.check(&Out::Command(&g8()[..63])).is_err());
    assert!(g.check(&Out::Command(&[])).is_err());
}

#[test]
fn section_11_no_settings_are_stored_or_of_another_form() {
    let mut g = open_gate();
    for good in [g1(), g2()] {
        assert!(g.check(&Out::Feature(&good)).is_ok());
        for store in 1..=255u8 {
            let mut b = good.clone();
            b[289] = store;
            assert!(
                g.check(&Out::Feature(&b)).is_err(),
                "store byte {store:02X}"
            );
        }
        for len in [185, 289, 291, 761] {
            let mut b = good.clone();
            b.resize(len, 0);
            assert!(g.check(&Out::Feature(&b)).is_err());
        }
    }
    // Every other byte: only a colour of JRGB1 and a header's count may differ.
    for at in 1..289 {
        for flip in [0x01, 0x80, 0xFF] {
            let mut b = g2();
            b[at] ^= flip;
            let allowed = match at {
                146..=148 => true,
                16 | 32 | 64 => (1..=240).contains(&b[at]),
                _ => false,
            };
            assert_eq!(
                g.check(&Out::Feature(&b)).is_ok(),
                allowed,
                "byte {at}: {:02X}",
                b[at]
            );
        }
    }
    // An own lighting with a store byte isn't taken.
    let mut stored: [u8; 290] = g1().try_into().unwrap();
    stored[289] = 1;
    g.own(Some(stored));
    assert!(g.check(&Out::Feature(&stored)).is_err());
    assert!(g.check(&Out::Feature(&g1())).is_err());
}

#[test]
fn section_11_no_other_feature_report_goes_out() {
    let mut g = open_gate();
    assert!(g.check(&Out::Feature(&g2())).is_ok());
    for id in (0..=255u8).filter(|id| ![0x50, 0x51].contains(id)) {
        for len in [64, 185, 290, 302, 725, 727, 761] {
            let mut b = vec![0u8; len];
            b[0] = id;
            assert!(g.check(&Out::Feature(&b)).is_err());
        }
    }
    // The probe some programs send.
    for len in [727, 761] {
        let mut b = vec![0u8; len];
        b[0] = 0x51;
        assert!(g.check(&Out::Feature(&b)).is_err());
    }
    for id in 0..=255u8 {
        assert_eq!(
            g.check_read(id).is_ok(),
            [0x50, 0x90, 0x91, 0x92, 0x93].contains(&id)
        );
    }
}

#[test]
fn section_11_frames_only_for_the_headers_and_counts_the_settings_gave() {
    let mut g = open_gate();
    let a1 = |n: u8| frame_bytes([0x51, 0x09, 0x04, 0x00, 0, 0, n], &[]);
    assert!(g.check(&Out::Feature(&a1(48))).is_err(), "no settings yet");
    assert!(g.check(&Out::Feature(&g2())).is_ok());
    for n in 0..=255u8 {
        assert_eq!(g.check(&Out::Feature(&a1(n))).is_ok(), n == 48);
    }
    for group in 0..=255u8 {
        for index in 0..=255u8 {
            // A3 has no LEDs in 13 G2.
            let count = match (group, index) {
                (4, 0) => 48,
                (4, 1) => 24,
                (8, 0) => 8,
                _ => 0,
            };
            for n in [8u8, 24, 48] {
                let b = frame_bytes([0x51, 0x09, group, index, 0, 0, n], &[]);
                assert_eq!(g.check(&Out::Feature(&b)).is_ok(), n == count);
            }
        }
    }
    // Another effect, bytes 4 and 5, a byte after the last LED.
    for at in [1, 4, 5, 7 + 3 * 48, 726] {
        let mut b = a1(48);
        b[at] = 0x55;
        assert!(g.check(&Out::Feature(&b)).is_err(), "byte {at}");
    }
    // After the hand-back nothing until the next settings.
    assert!(g.check(&Out::Feature(&g1())).is_ok());
    assert!(g.check(&Out::Feature(&a1(48))).is_err());
}

/// Section 11, added in the third check: the per-LED effect in a board-light
/// record (records 4 to 8), whatever else the report holds.
#[test]
fn section_11_no_per_led_effect_in_a_board_light_record() {
    for (model, name) in [(0x7E62, "MPG B850 EDGE TI WIFI"), (0x7E48, "MEG X870E GODLIKE")] {
        let b = board(model, name);
        let mut g = Gate::new(b.clone());
        g.answered();
        let good = reports::settings(&b, &[3, 0, 0, 0], &vec![Rgb::WHITE; b.spots.len()]);
        assert!(g.check(&Out::Feature(&good)).is_ok());
        for r in 4..=8 {
            for count in [0x00, 0x0A, 0x1E, 0x25] {
                let mut b = good.to_vec();
                b[reports::at(r)] = 0x09;
                b[reports::at(r) + 15] = count;
                assert!(g.check(&Out::Feature(&b)).is_err(), "{name} record {r}");
            }
        }
    }
}

/// Section 11 and open question 27: on Windows nothing goes to a board whose
/// collection is too short for the per-LED report, and a report the HID layer
/// would cut is refused.
#[test]
fn on_windows_nothing_goes_out_cut() {
    for (longest, ok) in [(None, false), (Some(290), false), (Some(726), false), (Some(727), true), (Some(761), true)] {
        let mut answer = g1();
        answer.resize(761, 0);
        let c = Controller::new(answer);
        c.mock.set_feature_len(longest);
        let result = connect(c.clone(), x870e_p(), meta(&new_id()), true, FAST);
        assert_eq!(result.is_ok(), ok, "{longest:?}");
        if !ok {
            assert!(result.err().unwrap().contains("sends it nothing"));
            assert!(c.reads.lock().unwrap().is_empty(), "not even read");
            assert!(c.mock.sequence().is_empty());
        }
    }
    let mut g = open_gate();
    g.collection(Some(290));
    assert!(g.check(&Out::Feature(&g2())).is_ok());
    assert!(g.check(&Out::Feature(&frame_bytes([0x51, 0x09, 0x04, 0x00, 0, 0, 0x30], &[]))).is_err());
    g.collection(Some(289));
    assert!(g.check(&Out::Feature(&g2())).is_err());
    assert!(g.check(&Out::Feature(&g1())).is_err(), "the hand-back too");
}

// --- What the lighting goes back to ----------------------------------------------

#[test]
fn after_a_crash_the_kept_lighting_goes_back() {
    let id = new_id();
    let disk = OwnLighting::default();
    let c = Controller::new(g1());
    let mut dev = opened(&id, x870e_p(), &c);
    dev.kept = disk.clone();
    sizes(&mut dev, &[("JARGB_V2_1", 10)]);
    dev.start().unwrap();
    drop(dev);
    new_run(&id);

    // The board still shows Candela's settings.
    let mut dev = opened(&id, x870e_p(), &c);
    dev.kept = disk.clone();
    dev.start().unwrap();
    assert_eq!(
        dev.held(),
        Some(Held::Own(Box::new(g1().try_into().unwrap())))
    );
    dev.stop().unwrap();
    assert_eq!(c.features().last(), Some(&g1()));
    assert_eq!(disk.kept::<OnDisk>(&id), None, "handed back");
}

#[test]
fn a_crash_and_a_power_cut_take_what_the_board_shows() {
    let id = new_id();
    let disk = OwnLighting::default();
    disk.keep(&id, &g1());
    let mut now = g1();
    now[1] = 0x04;
    let c = Controller::new(now.clone());
    let mut dev = opened(&id, x870e_p(), &c);
    dev.kept = disk;
    dev.start().unwrap();
    dev.stop().unwrap();
    assert_eq!(c.features().last(), Some(&now));
}

#[test]
fn another_programs_lighting_isnt_handed_back() {
    // OpenRGB's kind of settings, and Candela's without a record of what was before.
    let mut foreign = g1();
    foreign[273] = 0x09;
    for (read, on_disk) in [(foreign, true), (read_back(&g2()), false)] {
        let id = new_id();
        let c = Controller::new(read);
        let mut dev = opened(&id, x870e_p(), &c);
        if on_disk {
            dev.kept.keep(&id, &g1());
        }
        dev.start().unwrap();
        assert_eq!(dev.held(), Some(Held::Unknown));
        assert!(
            dev.capabilities()
                .notes
                .last()
                .unwrap()
                .contains("isn't known")
        );
        c.mock.clear();
        assert!(dev.show_sleep(&SleepShow::Effect(OWN_LIGHTING)).is_err());
        dev.stop().unwrap();
        assert!(c.mock.sequence().is_empty());
    }
}

#[test]
fn a_wake_sends_everything_again_and_keeps_the_first_lighting() {
    let id = new_id();
    let (dev, c) = g2_board(&id);
    // The board comes back as a new device, on its power-up lighting.
    drop(dev);
    let mut other = g1();
    other[1] = 0x04;
    *c.settings.lock().unwrap() = other;
    let mut dev = opened(&id, x870e_p(), &c);
    sizes(&mut dev, &[("JARGB_V2_1", 48)]);
    dev.start().unwrap();
    assert_eq!(c.features().len(), 2, "the settings and the header");
    c.mock.clear();
    dev.show_sleep(&SleepShow::Effect(OWN_LIGHTING)).unwrap();
    assert_eq!(c.features(), [g1()]);
}

// --- Errors and pace ---------------------------------------------------------------

#[test]
fn a_failed_write_reopens_once_and_then_gives_up() {
    let id = new_id();
    let (mut dev, c) = g2_board(&id);
    let frame = vec![rgb(1, 1, 1); dev.total_leds()];
    c.fail(true);
    assert!(matches!(
        dev.write_frame(&frame),
        Err(DeviceError::Disconnected)
    ));
    c.fail(false);
    // Nothing more on that handle.
    assert!(dev.write_frame(&frame).is_err());
    dev.stop().unwrap();
    assert!(c.mock.sequence().is_empty());

    let mut dev = opened(&id, x870e_p(), &c);
    dev.start().unwrap();
    // A write that worked ends the retry; the next failure starts over.
    assert!(!remember(&id, |r| r.failed_once));
    c.fail(true);
    assert!(
        dev.write_frame(&vec![rgb(1, 1, 1); dev.total_leds()])
            .is_err()
    );
    c.fail(false);
    let mut dev = opened(&id, x870e_p(), &c);
    c.mock.clear();
    c.fail(true);
    // The read fails first: no second failed write.
    assert!(dev.start().is_err());
    assert!(remember(&id, |r| r.refused.is_none()));
    c.fail(false);
    let mut dev = opened(&id, x870e_p(), &c);
    c.fail(true);
    assert!(
        dev.write_frame(&vec![rgb(1, 1, 1); dev.total_leds()])
            .is_err()
    );
    assert!(remember(&id, |r| r.refused.is_some()));
}

#[test]
fn colours_of_the_one_colour_areas_go_out_ten_times_a_second_at_most() {
    let c = Controller::new(g1());
    let limits = Limits {
        colours: Duration::from_secs(3600),
        ..FAST
    };
    let mut dev = connect(c.clone(), x870e_p(), meta(&new_id()), false, limits).unwrap();
    sizes(&mut dev, &[("JARGB_V2_1", 2)]);
    dev.start().unwrap();
    c.mock.clear();
    let ids = |c: &Controller| c.features().iter().map(|f| f[0]).collect::<Vec<_>>();
    dev.write_frame(&[rgb(1, 0, 0), rgb(1, 0, 0), rgb(9, 9, 9)])
        .unwrap();
    assert_eq!(ids(&c), [0x51], "the header now, JRGB1 later");
    // The resend after the lighting stands still brings it.
    assert!(dev.resend().first.is_some() && dev.resend().every.is_none());
    dev.limits.colours = Duration::ZERO;
    dev.forget_shown();
    c.mock.clear();
    dev.write_frame(&[rgb(1, 0, 0), rgb(1, 0, 0), rgb(9, 9, 9)])
        .unwrap();
    assert_eq!(ids(&c), [0x50, 0x51]);
    assert_eq!(c.features()[0][146..149], [9, 9, 9]);
    // A new LED count never waits.
    dev.limits.colours = Duration::from_secs(3600);
    sizes(&mut dev, &[("JARGB_V2_1", 3)]);
    c.mock.clear();
    dev.write_frame(&[rgb(1, 0, 0); 4]).unwrap();
    assert_eq!(ids(&c), [0x50, 0x51]);
}

#[test]
fn stalls_are_told_until_there_are_fewer_leds() {
    let c = Controller::new(g1());
    let mut dev = opened(&new_id(), x870e_p(), &c);
    sizes(&mut dev, &[("JARGB_V2_1", 200)]);
    dev.start().unwrap();
    assert_eq!(dev.warning(), None);
    dev.limits.stall = Duration::ZERO;
    for n in 0..3 {
        assert_eq!(dev.warning(), None);
        let mut f = vec![rgb(n + 1, 0, 0); 200];
        f.push(Rgb::BLACK);
        dev.write_frame(&f).unwrap();
    }
    assert!(dev.warning().unwrap().contains("200"));
    sizes(&mut dev, &[("JARGB_V2_1", 60)]);
    assert_eq!(dev.warning(), None);
}

#[test]
fn a_header_takes_240_leds() {
    let c = Controller::new(g1());
    let mut dev = opened(&new_id(), x870e_p(), &c);
    assert!(dev.set_zone_size(0, 241).is_err());
    assert!(dev.set_zone_size(4, 2).is_err(), "JRGB1 is one colour");
    sizes(&mut dev, &[("JARGB_V2_1", 240)]);
    dev.start().unwrap();
    dev.write_frame(&vec![Rgb::WHITE; 241]).unwrap();
    let f = c.features().last().unwrap().clone();
    assert_eq!(
        f,
        frame_bytes([0x51, 0x09, 0x04, 0, 0, 0, 0xF0], &[0xFF; 720])
    );
    assert!(dev.write_frame(&[Rgb::WHITE; 240]).is_err());
}
