//! The bases' screens over the drivers' `MockIo`: the golden packets 2 to 6 of
//! section 13, the allow-list against section 11, and what the driver sends when.

use super::port::{Report, allowed};
use super::reports::{HAND_BACK, HEAD, Half, OUTPUT_LEN, draw, draw_len};
use super::*;
use crate::transport::mock::MockBus;
use candela_drivers::hid_util::{HidIo, MockIo};
use candela_drivers::steelseries::{Side, Turns};
use serde_json::json;
use std::collections::VecDeque;

/// Bytes as section 13 gives them: `at` offsets with their values, zeros elsewhere.
fn golden(len: usize, head: &[u8], set: &[(usize, u8)]) -> Vec<u8> {
    let mut out = vec![0u8; len];
    out[..head.len()].copy_from_slice(head);
    for &(at, v) in set {
        out[at] = v;
    }
    out
}

const LEFT: [u8; 6] = [0x06, 0x93, 0x00, 0x00, 0x40, 0x40];
const RIGHT: [u8; 6] = [0x06, 0x93, 0x40, 0x00, 0x40, 0x40];
const WIRED_LEFT: [u8; 6] = [0x06, 0x93, 0x00, 0x0C, 0x40, 0x38];
const WIRED_RIGHT: [u8; 6] = [0x06, 0x93, 0x40, 0x0C, 0x40, 0x38];

fn dark_wireless() -> [Vec<u8>; 2] {
    [golden(1024, &LEFT, &[]), golden(1024, &RIGHT, &[])]
}

fn hand_back() -> Vec<u8> {
    golden(64, &[0x06, 0x95], &[])
}

/// The mock with failures to come: each write takes the next one, if any.
#[derive(Clone, Default)]
struct Base {
    io: MockIo,
    fails: Arc<Mutex<VecDeque<Option<DeviceError>>>>,
    tries: Arc<Mutex<usize>>,
}

impl Base {
    fn next(&self) -> DeviceResult<()> {
        *lock(&self.tries) += 1;
        match lock(&self.fails).pop_front().flatten() {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }
}

impl HidIo for Base {
    fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
        self.next()?;
        self.io.write(data)
    }

    fn read_timeout(&mut self, _: &mut [u8], _: i32) -> DeviceResult<usize> {
        panic!("the screen driver never reads: the replies are the headset driver's");
    }

    fn send_feature_report(&mut self, data: &[u8]) -> DeviceResult<()> {
        self.next()?;
        self.io.send_feature_report(data)
    }

    fn get_feature_report(&mut self, _: &mut [u8]) -> DeviceResult<usize> {
        panic!("the screen driver never reads");
    }
}

struct Rig {
    base: Base,
    bus: MockBus,
    turns: Arc<Turns>,
    away: Arc<AtomicBool>,
}

impl Rig {
    fn new() -> Rig {
        Rig {
            base: Base::default(),
            bus: MockBus::new(),
            turns: Turns::new(Duration::ZERO),
            away: Arc::default(),
        }
    }

    fn screen(&self, panel: &'static Panel) -> BaseScreen {
        let clock = self.bus.clock();
        let port = Port::new(
            Box::new(self.base.clone()),
            panel,
            panel.expected_len,
            Arc::clone(&self.turns),
            Arc::clone(&clock),
        );
        let info = LcdInfo {
            id: format!("{DRIVER}:1038:12e0:1"),
            name: "base".into(),
            vendor: VENDOR.into(),
            driver: DRIVER.into(),
            location: "mock".into(),
            serial: None,
            firmware: None,
            width: panel.width,
            height: panel.height,
            shape: LcdShape::Rectangle,
        };
        BaseScreen::on(info, panel, port, clock, Arc::clone(&self.away))
    }

    /// A wireless base's screen, started.
    fn started(&self) -> BaseScreen {
        let mut s = self.screen(&WIRELESS);
        s.start().unwrap();
        s
    }

    fn pass(&self, d: Duration) {
        self.bus.clock().sleep(d);
    }

    fn fail(&self, errors: impl IntoIterator<Item = DeviceError>) {
        lock(&self.base.fails).extend(errors.into_iter().map(Some));
    }

    fn tries(&self) -> usize {
        std::mem::take(&mut *lock(&self.base.tries))
    }

    /// The draws and hand-backs since the last look.
    fn sent(&self) -> (Vec<Vec<u8>>, Vec<Vec<u8>>) {
        let out = (self.base.io.features(), self.base.io.writes());
        self.base.io.clear();
        out
    }

    fn drawn(&self) -> Vec<Vec<u8>> {
        let (draws, others) = self.sent();
        assert!(others.is_empty());
        draws
    }
}

/// A black picture of the panel's size with white pixels.
fn picture(panel: &Panel, white: &[(u32, u32)]) -> Frame {
    let mut px = vec![0u8; (panel.width * panel.height * 4) as usize];
    for p in px.chunks_exact_mut(4) {
        p[3] = 255;
    }
    for &(x, y) in white {
        let at = ((y * panel.width + x) * 4) as usize;
        px[at..at + 3].fill(255);
    }
    Frame::from_rgba(panel.width, panel.height, px).unwrap()
}

fn io_error() -> DeviceError {
    DeviceError::Io("device busy".into())
}

// ---- Section 13 ----

#[test]
fn golden_2_the_hand_back() {
    let rig = Rig::new();
    let mut s = rig.started();
    s.set_mode(&LcdMode::Device).unwrap();
    assert_eq!(rig.sent(), (vec![], vec![hand_back()]));
    // It has its screen: nothing more, neither now nor at the stop.
    s.set_mode(&LcdMode::Device).unwrap();
    s.keepalive().unwrap();
    s.stop().unwrap();
    assert_eq!(rig.sent(), (vec![], vec![]));
}

#[test]
fn golden_3_an_all_dark_frame() {
    let rig = Rig::new();
    let mut s = rig.started();
    s.set_mode(&LcdMode::Off).unwrap();
    assert_eq!(rig.drawn(), dark_wireless());
}

#[test]
fn golden_4_three_pixels() {
    let rig = Rig::new();
    let mut s = rig.started();
    s.show_frame(&picture(&WIRELESS, &[(0, 0), (70, 10), (127, 63)]))
        .unwrap();
    assert_eq!(
        rig.drawn(),
        [
            golden(1024, &LEFT, &[(6, 0x01)]),
            golden(1024, &RIGHT, &[(55, 0x04), (517, 0x80)]),
        ]
    );
}

#[test]
fn golden_5_the_top_row() {
    let rig = Rig::new();
    let mut s = rig.started();
    let row: Vec<_> = (0..128).map(|x| (x, 0)).collect();
    s.show_frame(&picture(&WIRELESS, &row)).unwrap();
    let set: Vec<_> = (6..=510).step_by(8).map(|at| (at, 0x01)).collect();
    assert_eq!(set.len(), 64);
    assert_eq!(
        rig.drawn(),
        [golden(1024, &LEFT, &set), golden(1024, &RIGHT, &set)]
    );
}

#[test]
fn golden_6_the_wired_dacs_area() {
    let rig = Rig::new();
    let mut s = rig.screen(&WIRED);
    s.start().unwrap();
    s.show_frame(&picture(&WIRED, &[(0, 0), (127, 51)]))
        .unwrap();
    assert_eq!(
        rig.drawn(),
        [
            golden(521, &WIRED_LEFT, &[(6, 0x01)]),
            golden(521, &WIRED_RIGHT, &[(453, 0x08)]),
        ]
    );
}

#[test]
fn a_draw_is_as_long_as_the_descriptor_says() {
    let bits = Bits::dark(&WIRED);
    let long = draw(&WIRED, &bits, Half::Left, 600);
    assert_eq!(long, golden(600, &WIRED_LEFT, &[]));
    assert!(allowed(&WIRED, 600, &Report::Feature(long.clone())).is_ok());
    assert!(allowed(&WIRED, 521, &Report::Feature(long)).is_err());
}

// ---- Which device it is ----

/// A report descriptor with report 06: `output` and `feature` bytes after the id.
fn descriptor(output: u16, feature: u16) -> Vec<u8> {
    let [ol, oh] = output.to_le_bytes();
    let [fl, fh] = feature.to_le_bytes();
    let mut d = vec![
        0x06, 0xC0, 0xFF, // Usage page FFC0
        0x09, 0x01, // Usage 01
        0xA1, 0x01, // Collection
        0x85, 0x06, // Report id 06
        0x15, 0x00, 0x26, 0xFF, 0x00, 0x75, 0x08, // Bytes
        0x09, 0x01, 0x95, 0x3F, 0x81, 0x02, // 63 in
    ];
    if output > 0 {
        d.extend([0x09, 0x01, 0x96, ol, oh, 0x91, 0x02]);
    }
    if feature > 0 {
        d.extend([0x09, 0x01, 0x96, fl, fh, 0xB1, 0x02]);
    }
    d.push(0xC0);
    d
}

#[test]
fn the_draws_length_comes_from_the_descriptor() {
    assert_eq!(draw_len(&WIRELESS, &descriptor(63, 1023)), Ok(1024));
    assert_eq!(draw_len(&WIRED, &descriptor(63, 520)), Ok(521));
    // Another length that holds half a picture is taken as declared (section 7).
    assert_eq!(draw_len(&WIRED, &descriptor(63, 1023)), Ok(1024));
    // Too short, missing, or another output report: not this screen.
    for d in [
        descriptor(63, 400),
        descriptor(63, 0),
        descriptor(31, 1023),
        descriptor(0, 1023),
    ] {
        assert!(draw_len(&WIRELESS, &d).is_err());
    }
    assert!(draw_len(&WIRELESS, &[]).is_err());
}

#[test]
fn only_the_bases_of_section_2_and_their_screen_collection_open() {
    let ids: Vec<u16> = SUPPORTED.iter().map(|e| e.pid).collect();
    assert_eq!(ids, [0x12E0, 0x12E5, 0x225D, 0x12CB, 0x12FA, 0x12CD]);
    for e in SUPPORTED {
        assert!(e.vid == 0x1038 && e.hid_interface == Some(4) && e.experimental && !e.usb_bulk);
        assert!(panel_of(e.pid).is_some());
        // The headset driver has the same interface open: both must take turns.
        assert!(
            candela_drivers::steelseries::SUPPORTED
                .iter()
                .any(|s| s.pid == Some(e.pid) && s.interface == Some(4)),
            "{:04x}",
            e.pid
        );
    }
    // Look-alikes, GameHubs, bootloaders and the older bases.
    for pid in [
        0x1A05, 0x2244, 0x2270, 0x2272, 0x2290, 0x1294, 0x1282, 0x12E1, 0x12E7, 0x225F, 0x12CC,
        0x12FB, 0x12CF, 0x1291, 0x1281, 0x1290, 0x1280,
    ] {
        assert!(panel_of(pid).is_none() && !ids.contains(&pid), "{pid:04x}");
    }
    assert!(is_screen(4, 0xFFC0, 0x0001));
    for (interface, page, usage) in [
        (4, 0xFF00, 0x0001),
        (3, 0xFFC0, 0x0001),
        (-1, 0xFFC0, 0x0001),
        (4, 0xFFC0, 0x0002),
        (4, 0, 0),
    ] {
        assert!(!is_screen(interface, page, usage));
    }
}

// ---- Section 11 ----

#[test]
fn nothing_but_draws_and_the_hand_back_can_go_out() {
    for panel in [&WIRELESS, &WIRED] {
        let len = panel.expected_len;
        // Every command byte, also with an argument: as an output report only the
        // hand-back, as a feature report nothing without a draw's head.
        for id in 0..=255u8 {
            for command in 0..=255u8 {
                for arg in [0u8, 1, 4, 10, 0xAA, 0xAC] {
                    let head = [id, command, arg];
                    let out = golden(OUTPUT_LEN, &head, &[]);
                    let is_hand_back = out == HAND_BACK;
                    assert_eq!(is_hand_back, head == [0x06, 0x95, 0]);
                    assert_eq!(
                        allowed(panel, len, &Report::Output(out)).is_ok(),
                        is_hand_back
                    );
                    assert!(
                        allowed(panel, len, &Report::Feature(golden(len, &head, &[]))).is_err()
                    );
                }
            }
        }
        // The hand-back in another length, or a draw as an output report.
        assert!(allowed(panel, len, &Report::Output(vec![0x06, 0x95])).is_err());
        let good = draw(panel, &Bits::dark(panel), Half::Right, len);
        assert!(allowed(panel, len, &Report::Feature(good.clone())).is_ok());
        assert!(allowed(panel, len, &Report::Output(good.clone())).is_err());
        assert!(allowed(panel, len, &Report::Feature(vec![])).is_err());
        // Any other place or size, and anything after the pixels.
        for at in 0..HEAD {
            let mut bad = good.clone();
            bad[at] ^= 0x08;
            assert!(
                allowed(panel, len, &Report::Feature(bad)).is_err(),
                "byte {at}"
            );
        }
        let mut bad = good.clone();
        bad[len - 1] = 1;
        assert!(allowed(panel, len, &Report::Feature(bad)).is_err());
    }
    // The four rows under the wired DAC's picture stay dark.
    let mut bad = draw(&WIRED, &Bits::dark(&WIRED), Half::Left, 521);
    bad[HEAD + 6] = 0x10;
    assert!(allowed(&WIRED, 521, &Report::Feature(bad.clone())).is_err());
    bad[HEAD + 6] = 0x08;
    assert!(allowed(&WIRED, 521, &Report::Feature(bad)).is_ok());
}

#[test]
fn the_port_refuses_before_it_writes() {
    let rig = Rig::new();
    let s = rig.screen(&WIRELESS);
    for m in [
        [0x06, 0x09, 0],
        [0x06, 0x83, 1],
        [0x06, 0x85, 4],
        [0x06, 0x89, 1],
        [0x06, 0x80, 0],
    ] {
        let sent = lock(&s.port).send(&Report::Output(golden(64, &m, &[])));
        assert!(matches!(sent, Err(DeviceError::Protocol(_))));
    }
    assert_eq!(rig.tries(), 0);
    assert!(!s.capabilities().brightness);
}

// ---- What goes out when ----

#[test]
fn the_first_message_waits_until_the_base_has_started() {
    let rig = Rig::new();
    let mut s = rig.screen(&WIRELESS);
    rig.pass(Duration::from_secs(2));
    s.start().unwrap();
    assert_eq!(rig.bus.elapsed(), Duration::from_secs(5));
    assert_eq!(
        rig.sent(),
        (vec![], vec![]),
        "the start itself sends nothing"
    );
    // Started again (after a sleep) there is nothing to wait for.
    s.start().unwrap();
    assert_eq!(rig.bus.elapsed(), Duration::from_secs(5));
}

#[test]
fn a_still_picture_goes_out_once_a_second() {
    let rig = Rig::new();
    let mut s = rig.started();
    let f = picture(&WIRELESS, &[(5, 5)]);
    s.show_frame(&f).unwrap();
    assert_eq!(rig.drawn().len(), 2);
    // The same picture again, at any pace: nothing.
    for _ in 0..4 {
        rig.pass(Duration::from_millis(100));
        s.show_frame(&f).unwrap();
    }
    assert!(rig.drawn().is_empty());
    // Keepalives every half second, for ten seconds.
    for _ in 0..20 {
        rig.pass(Duration::from_millis(500));
        s.keepalive().unwrap();
    }
    assert_eq!(rig.drawn().len(), 2 * 10);
}

#[test]
fn a_new_picture_goes_out_at_once_and_other_sizes_are_scaled() {
    let rig = Rig::new();
    let mut s = rig.started();
    s.show_frame(&picture(&WIRELESS, &[(5, 5)])).unwrap();
    s.show_frame(&picture(&WIRELESS, &[(6, 5)])).unwrap();
    assert_eq!(rig.drawn().len(), 4);
    s.show_frame(&Frame::solid(640, 320, [255, 255, 255]))
        .unwrap();
    let all = rig.drawn();
    assert!(
        all.iter()
            .all(|d| d[HEAD..HEAD + 512].iter().all(|&b| b == 0xFF))
    );
}

#[test]
fn the_panel_has_no_greys() {
    let lit = |v: u8| !Bits::of(&Frame::solid(128, 64, [v, v, v])).is_dark();
    assert!(!lit(0) && !lit(71) && lit(72) && lit(255));
}

#[test]
fn stopping_hands_the_screen_back() {
    let rig = Rig::new();
    let mut s = rig.started();
    s.show_frame(&picture(&WIRELESS, &[(5, 5)])).unwrap();
    rig.sent();
    s.stop().unwrap();
    s.stop().unwrap();
    s.keepalive().unwrap();
    assert_eq!(rig.sent(), (vec![], vec![hand_back()]));
    assert!(s.show_frame(&picture(&WIRELESS, &[])).is_err());
    // A screen that never started is left alone.
    rig.screen(&WIRELESS).stop().unwrap();
    assert_eq!(rig.sent(), (vec![], vec![]));
}

#[test]
fn before_a_sleep_the_screen_goes_back_and_after_it_all_goes_out_again() {
    let rig = Rig::new();
    let mut s = rig.started();
    let f = picture(&WIRELESS, &[(5, 5)]);
    s.show_frame(&f).unwrap();
    let before = rig.drawn();
    lock(&s.port).sleep().unwrap();
    assert_eq!(rig.sent(), (vec![], vec![hand_back()]));
    // The worker still runs for a moment: nothing it does lights the panel again.
    rig.pass(Duration::from_secs(1));
    s.show_frame(&picture(&WIRELESS, &[(9, 9)])).unwrap();
    s.keepalive().unwrap();
    assert_eq!(rig.sent(), (vec![], vec![]));
    // The service starts it afresh.
    s.start().unwrap();
    s.set_mode(&LcdMode::Live).unwrap();
    s.show_frame(&f).unwrap();
    assert_eq!(rig.drawn(), before);
    // One that shows its own screen is not told twice.
    s.set_mode(&LcdMode::Device).unwrap();
    rig.sent();
    lock(&s.port).sleep().unwrap();
    assert_eq!(rig.sent(), (vec![], vec![]));
}

// ---- Burn-in ----

#[test]
fn the_picture_moves_by_a_pixel_a_minute() {
    let rig = Rig::new();
    let mut s = rig.started();
    s.show_frame(&picture(&WIRELESS, &[(5, 5)])).unwrap();
    // Column 5, row 5.
    assert_eq!(rig.drawn()[0], golden(1024, &LEFT, &[(6 + 5 * 8, 1 << 5)]));
    rig.pass(SHIFT_EVERY);
    s.keepalive().unwrap();
    assert_eq!(rig.drawn()[0], golden(1024, &LEFT, &[(6 + 6 * 8, 1 << 5)]));
    // After nine minutes it is where it was, and it never moved further than one.
    assert!(SHIFTS.iter().all(|(x, y)| x.abs() <= 1 && y.abs() <= 1));
    rig.pass(SHIFT_EVERY * 8);
    s.keepalive().unwrap();
    assert_eq!(rig.drawn()[0], golden(1024, &LEFT, &[(6 + 5 * 8, 1 << 5)]));
    // What leaves the panel is cut off, never wrapped round.
    let mut corner = Bits::dark(&WIRELESS);
    corner.light(127, 0);
    assert!(corner.moved(1, 0).is_dark() && corner.moved(0, -1).is_dark());
}

#[test]
fn the_panel_goes_dark_when_nobody_looks_or_nothing_changes() {
    let rig = Rig::new();
    let mut s = rig.started();
    let f = picture(&WIRELESS, &[(64, 30)]);
    s.show_frame(&f).unwrap();
    rig.sent();
    // Locked: dark at the next keepalive, whatever picture comes; then back.
    rig.away.store(true, Ordering::SeqCst);
    s.keepalive().unwrap();
    assert_eq!(rig.drawn(), dark_wireless());
    s.show_frame(&picture(&WIRELESS, &[(64, 31)])).unwrap();
    assert!(rig.drawn().is_empty(), "dark already");
    rig.away.store(false, Ordering::SeqCst);
    s.show_frame(&f).unwrap();
    assert_ne!(rig.drawn(), dark_wireless());
    // The same picture for half an hour, then a new one.
    rig.pass(DARK_AFTER);
    s.show_frame(&f).unwrap();
    assert_eq!(rig.drawn(), dark_wireless());
    s.show_frame(&picture(&WIRELESS, &[(64, 31)])).unwrap();
    assert_ne!(rig.drawn(), dark_wireless());
    // Without the protection it stays, in its place.
    s.set_option(GUARD, &json!(false)).unwrap();
    assert_eq!(s.options()[0].value, json!(false));
    s.show_frame(&f).unwrap();
    let lit = rig.drawn();
    rig.pass(DARK_AFTER + SHIFT_EVERY);
    rig.away.store(true, Ordering::SeqCst);
    s.keepalive().unwrap();
    assert_eq!(rig.drawn(), lit);
    assert!(s.set_option("other", &json!(1)).is_err() && s.set_option(GUARD, &json!("x")).is_err());
}

// ---- Failures ----

#[test]
fn a_failed_half_is_tried_again_and_the_other_goes_out_all_the_same() {
    let rig = Rig::new();
    let mut s = rig.started();
    let f = picture(&WIRELESS, &[(5, 5)]);
    rig.fail([io_error(), io_error(), io_error()]);
    s.show_frame(&f).unwrap();
    assert_eq!((rig.tries(), rig.drawn().len()), (5, 2));
    // The left half fails for good: an error, but the right half is drawn.
    rig.fail((0..4).map(|_| io_error()));
    assert!(s.show_frame(&picture(&WIRELESS, &[(6, 5)])).is_err());
    assert_eq!(rig.tries(), 5);
    assert_eq!(rig.drawn(), [golden(1024, &RIGHT, &[])]);
    // A timeout isn't tried again: the base may have drawn it.
    rig.fail([DeviceError::Timeout]);
    assert!(matches!(s.show_frame(&f), Err(DeviceError::Timeout)));
    assert_eq!(rig.tries(), 2);
}

#[test]
fn after_three_failed_pictures_it_leaves_the_live_mode_and_sends_nothing() {
    let rig = Rig::new();
    let mut s = rig.started();
    let f = picture(&WIRELESS, &[(5, 5)]);
    rig.fail((0..6).map(|_| DeviceError::Timeout));
    for _ in 0..3 {
        assert_eq!(s.mode(), Some(LcdMode::Live));
        assert!(s.show_frame(&f).is_err());
    }
    assert_eq!(s.mode(), None);
    rig.tries();
    // The service's worker sees errors until it enters the mode again or gives up.
    assert!(s.keepalive().is_err() && s.show_frame(&f).is_err());
    assert_eq!(rig.tries(), 0);
    s.set_mode(&LcdMode::Live).unwrap();
    s.show_frame(&f).unwrap();
    assert_eq!(rig.drawn().len(), 2);
}

#[test]
fn an_unplugged_base_ends_at_once() {
    let rig = Rig::new();
    let mut s = rig.started();
    rig.fail([DeviceError::Disconnected]);
    assert!(matches!(
        s.show_frame(&picture(&WIRELESS, &[])),
        Err(DeviceError::Disconnected)
    ));
    assert_eq!(rig.tries(), 1);
}

// ---- Beside the headset's driver ----

#[test]
fn a_draw_waits_while_the_headset_driver_waits_for_a_reply() {
    let rig = Rig::new();
    let mut s = rig.started();
    let request = rig.turns.take(Side::Headset);
    let worker = std::thread::spawn(move || {
        s.show_frame(&picture(&WIRELESS, &[(5, 5)])).unwrap();
    });
    std::thread::sleep(Duration::from_millis(30));
    assert_eq!(rig.tries(), 0, "a request is in flight");
    drop(request);
    worker.join().unwrap();
    assert_eq!(rig.drawn().len(), 2);
    assert!(!rig.turns.taken());
}
