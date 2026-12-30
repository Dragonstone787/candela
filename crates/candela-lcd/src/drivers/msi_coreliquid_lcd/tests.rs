//! Tests from the golden packets of the description's section 13.

use super::*;
use crate::transport::mock::MockBus;
use std::sync::atomic::{AtomicU32, Ordering};

/// A message: its bytes, then zeros.
fn packet(hex: &str) -> Vec<u8> {
    let byte = |t| u8::from_str_radix(t, 16).unwrap();
    let mut m: Vec<u8> = hex.split_whitespace().map(byte).collect();
    m.resize(wire::LEN, 0);
    m
}

const STATE_QUESTION: &str = "01 6B 5A 14 00 04 00 00 00";
const PAGE_QUESTION: &str = "01 6B 5A 52 00 01 00 00 00 00";
/// The CPU's temperature, the pump and the radiator's fans in design 3.
const CAPTURED: &str = "01 6B 5A 50 00 13 00 00 00 00 05 0F 00 03 00 00 03 03";
/// The liquid's temperature in design 1.
const LIQUID: &str = "01 6B 5A 50 00 13 00 00 00 00 05 0F 00 00 00 00 00 00 00 00 01";
/// The CPU's temperature and load and the GPU's, in design 1: what Candela starts with.
const AT_FIRST: &str =
    "01 6B 5A 50 00 13 00 00 00 00 05 0F 00 01 00 01 00 00 00 00 00 00 00 00 00 01 01";
const ZEROS: &str = "01 6B 5A 30 00 20 00 00 00";

fn page_of(show: &str) -> Page {
    packet(show)[10..28].try_into().unwrap()
}

/// What a screen is and does.
struct Screen {
    id: String,
    firmware: u32,
    state: u32,
    /// Its page of values, and whether that shows.
    page: Page,
    on: bool,
    /// It doesn't switch to a page it is told to show.
    deaf: bool,
    /// It does, but its page shows values of its own.
    own: bool,
    /// Telling it to fails.
    no_page: bool,
    /// Answers come with the report's id.
    with_id: bool,
    /// What it answers next, before anything new.
    left_over: Option<Vec<u8>>,
    answer: Vec<u8>,
    /// Writes that fail from now on.
    failing: u32,
    out: Vec<Vec<u8>>,
    opened: u32,
}

impl Screen {
    fn answer(&mut self, operation: u8, data: &[u8]) {
        let mut a = vec![0x6B, 0x5A, operation, 0, data.len() as u8, 0, 0, 0];
        a.extend(data);
        if self.with_id {
            a.insert(0, 0x01);
        }
        a.resize(wire::LEN, 0);
        self.answer = a;
    }
}

#[derive(Clone)]
struct Rig(Arc<Mutex<Screen>>, MockBus);

impl Rig {
    /// A screen that shows something else than its values.
    fn new() -> Self {
        static RIGS: AtomicU32 = AtomicU32::new(0);
        let screen = Screen {
            id: format!("{DRIVER}:{}", RIGS.fetch_add(1, Ordering::Relaxed)),
            firmware: 10,
            state: 0,
            page: [0; 18],
            on: false,
            deaf: false,
            own: false,
            no_page: false,
            with_id: false,
            left_over: None,
            answer: Vec::new(),
            failing: 0,
            out: Vec::new(),
            opened: 0,
        };
        Self(Arc::new(Mutex::new(screen)), MockBus::new())
    }

    /// One whose page of values is on.
    fn showing(show: &str) -> Self {
        let rig = Self::new();
        (rig.now().page, rig.now().on) = (page_of(show), true);
        rig
    }

    fn now(&self) -> MutexGuard<'_, Screen> {
        self.0.lock().unwrap()
    }

    fn driver(&self) -> NumbersScreen {
        let screen = self.clone();
        let opener = Box::new(move || {
            screen.now().opened += 1;
            Ok(Link {
                io: Box::new(screen.clone()),
                answer_len: wire::LEN,
            })
        });
        let info = LcdInfo {
            id: self.now().id.clone(),
            name: "Test".into(),
            vendor: "MSI".into(),
            driver: DRIVER.into(),
            location: "test".into(),
            serial: None,
            firmware: None,
            width: 240,
            height: 320,
            shape: LcdShape::Rectangle,
        };
        NumbersScreen::new(info, opener, 10, self.1.clock())
    }

    /// Everything sent since the last look.
    fn sent(&self) -> Vec<Vec<u8>> {
        std::mem::take(&mut self.now().out)
    }

    /// The service's rounds for a second: the slots, then three keepalives.
    fn second(&self, d: &mut NumbersScreen, slots: &[HwSlot]) -> Vec<Vec<u8>> {
        d.set_hw_monitor_slots(slots).unwrap();
        for _ in 0..3 {
            d.keepalive().unwrap();
            self.wait(334);
        }
        self.sent()
    }

    fn wait(&self, ms: u64) {
        self.1.clock().sleep(Duration::from_millis(ms));
    }
}

impl HidIo for Rig {
    fn write(&mut self, _: &[u8]) -> DeviceResult<usize> {
        panic!("everything goes over the control pipe");
    }
    fn read_timeout(&mut self, _: &mut [u8], _: i32) -> DeviceResult<usize> {
        panic!("answers are asked for");
    }
    fn send_feature_report(&mut self, _: &[u8]) -> DeviceResult<()> {
        panic!("no feature reports");
    }
    fn get_feature_report(&mut self, _: &mut [u8]) -> DeviceResult<usize> {
        panic!("no feature reports");
    }
    fn send_output_report(&mut self, m: &[u8]) -> DeviceResult<()> {
        let mut s = self.now();
        s.out.push(m.to_vec());
        if s.failing > 0 {
            s.failing -= 1;
            return Err(DeviceError::Timeout);
        }
        if s.no_page && m[3] == 0x50 {
            return Err(DeviceError::Timeout);
        }
        let (firmware, state, page) = (s.firmware, s.state, s.page);
        match m[3] {
            0x14 => {
                let numbers = [firmware, 100, 0, state, 1].map(u32::to_le_bytes);
                s.answer(0x15, numbers.as_flattened());
            }
            0x52 => {
                let on = u8::from(s.on);
                s.answer(0x53, &[&[on], &page[..]].concat());
            }
            0x50 if s.own => s.on = true,
            0x50 if !s.deaf => (s.page, s.on) = (m[10..28].try_into().unwrap(), true),
            _ => {}
        }
        Ok(())
    }
    fn get_input_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
        assert_eq!(buf[0], 0x01);
        let mut s = self.now();
        let a = s.left_over.take().unwrap_or_else(|| s.answer.clone());
        buf[..a.len()].copy_from_slice(&a);
        Ok(a.len())
    }
}

/// The slots with these values, in the order of [`ROLES`].
fn slots(values: [&str; 8]) -> Vec<HwSlot> {
    let filled = ROLES.iter().zip(values);
    filled.map(|(r, v)| HwSlot::new(r.label, v)).collect()
}

/// The first values with readings.
fn at_first() -> Vec<HwSlot> {
    slots(["45 °C", "12 %", "50 °C", "99 %", "", "", "", ""])
}

/// CPU temperature, liquid, pump, radiator fans.
fn cooler() -> Vec<HwSlot> {
    slots(["45 °C", "", "", "", "", "1744 RPM", "900 RPM", ""])
}

fn mode(theme: u8) -> LcdMode {
    LcdMode::HardwareMonitor {
        layout: LAYOUT.into(),
        theme,
    }
}

/// A started screen that shows `slots`, as the service brings it up.
fn running(rig: &Rig, slots: &[HwSlot], theme: u8) -> NumbersScreen {
    let mut d = rig.driver();
    d.start().unwrap();
    d.set_hw_monitor_slots(slots).unwrap();
    d.set_mode(&mode(theme)).unwrap();
    d
}

/// A values message with these numbers at these places.
fn values(numbers: &[(usize, u16)]) -> Vec<u8> {
    let mut m = packet(ZEROS);
    for &(place, v) in numbers {
        m[9 + 2 * place..][..2].copy_from_slice(&v.to_le_bytes());
    }
    m
}

#[test]
fn messages_match_the_golden_packets() {
    assert_eq!(wire::state_question().to_vec(), packet(STATE_QUESTION));
    assert_eq!(wire::page_question().to_vec(), packet(PAGE_QUESTION));
    let captured = wire::show(&wire::page(&[1, 4, 5], 3));
    assert_eq!(captured.to_vec(), packet(CAPTURED));
    let liquid = wire::show(&wire::page(&[8], 1));
    assert_eq!(liquid.to_vec(), packet(LIQUID));
    let mut v = [0; PLACES];
    (v[4], v[8]) = (1744, 34);
    let m = wire::values(&v);
    let mut want = packet(ZEROS);
    (want[17], want[18], want[25]) = (0xD0, 0x06, 0x22);
    assert_eq!(m.to_vec(), want);
}

#[test]
fn answers_are_read_with_and_without_the_reports_id() {
    let a = packet("6B 5A 15 00 10 00 00 00 09 00 00 00 64 00 00 00 00 00 00 00 00 00 00 00");
    let with_id = [&[0x01], &a[..63]].concat();
    for a in [&a, &with_id] {
        let state = wire::state(wire::answer(a, wire::STATE).unwrap()).unwrap();
        assert_eq!((state.firmware, state.idle), (9, true));
        assert_eq!(wire::answer(a, wire::PAGE), None);
    }
    let busy = packet("6B 5A 15 00 14 00 00 00 09 00 00 00 64 00 00 00 00 00 00 00 02 00 00 00 01");
    let state = wire::answer(&busy, wire::STATE).and_then(wire::state);
    assert!(!state.unwrap().idle);
    // Too short, and cut off.
    let short = packet("6B 5A 15 00 0C 00 00 00 09 00 00 00 64");
    assert_eq!(
        wire::answer(&short, wire::STATE).and_then(wire::state),
        None
    );
    assert_eq!(wire::answer(&a[..20], wire::STATE), None);
    assert_eq!(wire::answer(&[], wire::STATE), None);

    let data = &packet("01 05 0F 00 03 00 00 03 00 00 00 03")[..19];
    assert_eq!(wire::shown(data), Some(Some(wire::page(&[1, 4, 8], 3))));
    assert_eq!(wire::shown(&[&[0], &data[1..]].concat()), Some(None));
    assert_eq!(wire::shown(&data[..18]), None);
}

#[test]
fn nothing_is_opened_before_the_start_and_the_start_only_asks() {
    let rig = Rig::new();
    let mut d = rig.driver();
    assert!(d.capabilities().hw_monitor.is_some());
    assert_eq!(rig.now().opened, 0);
    assert!(d.keepalive().is_ok() && d.stop().is_ok());
    assert!(rig.sent().is_empty());
    d.start().unwrap();
    assert_eq!(rig.now().opened, 1);
    assert_eq!(rig.sent(), [packet(STATE_QUESTION), packet(PAGE_QUESTION)]);
    assert_eq!(d.info().firmware.as_deref(), Some("10"));
    // Without a mode it keeps what it shows, also at the stop.
    d.set_hw_monitor_slots(&at_first()).unwrap();
    d.keepalive().unwrap();
    d.stop().unwrap();
    assert!(rig.sent().is_empty());
}

#[test]
fn the_page_goes_out_once_then_the_values() {
    let rig = Rig::new();
    let mut d = running(&rig, &at_first(), 1);
    let v = values(&[(1, 45), (13, 12), (14, 50), (3, 99)]);
    let asks = [packet(STATE_QUESTION), packet(PAGE_QUESTION)];
    let page = [packet(AT_FIRST), packet(PAGE_QUESTION), v.clone()];
    assert_eq!(rig.sent(), [&asks[..], &page].concat());
    assert_eq!(d.mode(), Some(mode(1)));
    rig.wait(334);
    assert_eq!(rig.second(&mut d, &at_first()), [&v[..]; 3]);
    d.stop().unwrap();
    assert_eq!(rig.sent(), [packet(ZEROS)]);
    assert!(rig.now().on, "the page stays");
    d.stop().unwrap();
    assert!(rig.sent().is_empty());
}

#[test]
fn a_page_that_is_there_is_not_sent() {
    let rig = Rig::showing(CAPTURED);
    rig.now().with_id = true;
    let mut d = running(&rig, &cooler(), 3);
    let v = values(&[(1, 45), (4, 1744), (5, 900)]);
    let want = [packet(STATE_QUESTION), packet(PAGE_QUESTION), v];
    assert_eq!(rig.sent(), want);
    // The user's first change goes out; the ones after it wait.
    let mut liquid = slots(["", "", "", "", "34 °C", "", "", ""]);
    d.set_hw_monitor_slots(&liquid).unwrap();
    let mut golden = packet(LIQUID);
    golden[20] = 3;
    assert_eq!(rig.sent(), [golden, packet(PAGE_QUESTION)]);
    d.set_mode(&mode(1)).unwrap();
    liquid[0].value = "45 °C".into();
    d.set_hw_monitor_slots(&liquid).unwrap();
    rig.wait(334);
    d.keepalive().unwrap();
    let v = values(&[(1, 45), (8, 34)]);
    let sent = rig.sent();
    assert!(sent.iter().all(|m| m[3] == 0x30), "{sent:02X?}");
    assert_eq!(sent.last(), Some(&v));
    // The next start: once more, also after a sleep, which has no stop.
    let show = wire::show(&wire::page(&[1, 8], 1)).to_vec();
    for _ in 0..2 {
        d.start().unwrap();
        d.set_hw_monitor_slots(&liquid).unwrap();
        d.set_mode(&mode(1)).unwrap();
    }
    let pages = rig.sent().into_iter().filter(|m| m[3] == 0x50);
    assert_eq!(pages.collect::<Vec<_>>(), [show]);
}

#[test]
fn at_most_five_values_show_and_empty_slots_do_not() {
    let rig = Rig::new();
    let all = [
        "1 °C", "2 %", "3 °C", "4 %", "5 °C", "6 RPM", "7 RPM", "8 RPM",
    ];
    running(&rig, &slots(all), 2);
    let show = wire::show(&wire::page(&[1, 13, 14, 3, 8], 2)).to_vec();
    assert_eq!(rig.sent()[2], show);
    // Nothing filled in: the screen keeps what it shows.
    let rig = Rig::new();
    let mut d = running(&rig, &slots([""; 8]), 1);
    assert_eq!(rig.sent().len(), 2);
    // Until there is something.
    assert_eq!(rig.second(&mut d, &at_first())[0], packet(AT_FIRST));
}

/// Values 13 and 14 need the firmware of section 0.1.
#[test]
fn an_older_firmware_gets_only_the_values_it_knows() {
    let rig = Rig::new();
    rig.now().firmware = 9;
    let d = running(&rig, &at_first(), 1);
    let sent = rig.sent();
    assert_eq!(sent[2], wire::show(&wire::page(&[1, 3], 1)).to_vec());
    assert_eq!(sent[4], values(&[(1, 45), (3, 99)]));
    assert_eq!(d.capabilities().notes.len(), 4);
    let first = |vid, pid| {
        let entry = SUPPORTED.iter().find(|e| (e.vid, e.pid) == (vid, pid));
        newer_firmware(entry.unwrap())
    };
    assert_eq!([first(0x0DB0, 0x75B6), first(0x0DB0, 0x9BA6)], [10, 10]);
    assert_eq!(first(0x1462, 0x9BA6), 7);
    assert_eq!([first(0x0DB0, 0x5259), first(0x0DB0, 0xC7B2)], [3, 3]);
}

#[test]
fn values_are_whole_numbers_in_their_own_unit() {
    let rig = Rig::new();
    let mut d = running(&rig, &cooler(), 1);
    let mut of = |values: [&str; 8]| {
        d.slots = slots(values);
        d.values()
    };
    let v = of([
        "113 °F",
        "45",
        "-3 °C",
        "-- %",
        "34.6 °C",
        "99999 RPM",
        "5 W",
        "",
    ]);
    let mut want = [0; PLACES];
    (want[1], want[13], want[8], want[4]) = (45, 45, 35, u16::MAX);
    assert_eq!(v, want);
    assert_eq!(of([""; 8]), [0; PLACES]);
}

#[test]
fn a_busy_screen_is_left_alone() {
    let rig = Rig::new();
    rig.now().state = 1;
    assert!(rig.driver().start().is_err());
    assert_eq!(rig.sent(), [packet(STATE_QUESTION)]);

    // It gets busy while it runs: it is only asked, until it is idle again.
    let rig = Rig::new();
    let mut d = running(&rig, &at_first(), 1);
    rig.sent();
    rig.now().state = 2;
    let mut errors = 0;
    for _ in 0..45 {
        rig.wait(334);
        errors += u32::from(d.keepalive().is_err());
    }
    let sent = rig.sent();
    let first = sent.iter().position(|m| *m == packet(STATE_QUESTION));
    let after = &sent[first.unwrap()..];
    assert!(after.iter().all(|m| *m == packet(STATE_QUESTION)));
    assert_eq!((after.len(), errors), (3, 3));
    d.stop().unwrap();
    assert!(rig.sent().is_empty(), "not even zeros");

    let mut d = {
        rig.now().state = 0;
        running(&rig, &at_first(), 1)
    };
    rig.now().state = 2;
    rig.wait(5000);
    d.keepalive().unwrap_err();
    rig.now().state = 0;
    rig.wait(5000);
    rig.sent();
    d.keepalive().unwrap();
    assert_eq!(rig.sent().last().unwrap()[3], 0x30);
}

/// Without an answer to the look nobody knows whether it is idle.
#[test]
fn a_look_without_an_answer_counts_as_busy() {
    let rig = Rig::new();
    let mut d = running(&rig, &at_first(), 1);
    rig.wait(5000);
    rig.now().failing = 1;
    d.keepalive().unwrap_err();
    rig.sent();
    rig.wait(334);
    d.keepalive().unwrap();
    assert!(rig.sent().is_empty());
}

#[test]
fn a_screen_that_does_not_switch_gets_no_second_page_and_no_values() {
    let rig = Rig::new();
    rig.now().deaf = true;
    let mut d = rig.driver();
    d.start().unwrap();
    d.set_hw_monitor_slots(&at_first()).unwrap();
    for _ in 0..3 {
        d.set_mode(&mode(1)).unwrap_err();
        d.keepalive().unwrap();
    }
    let sent: Vec<u8> = rig.sent().iter().map(|m| m[3]).collect();
    assert_eq!(sent, [0x14, 0x52, 0x50, 0x52, 0x52, 0x52]);
    // It took its time.
    (rig.now().on, rig.now().page) = (true, page_of(AT_FIRST));
    d.set_mode(&mode(1)).unwrap();
    assert_eq!(rig.sent().last().unwrap()[3], 0x30);
}

#[test]
fn a_page_that_failed_to_go_out_is_not_sent_again() {
    let rig = Rig::new();
    let mut d = rig.driver();
    d.start().unwrap();
    d.set_hw_monitor_slots(&at_first()).unwrap();
    rig.now().failing = 1;
    d.set_mode(&mode(1)).unwrap_err();
    d.set_mode(&mode(1)).unwrap_err();
    let pages = rig.sent().iter().filter(|m| m[3] == 0x50).count();
    assert_eq!(pages, 1);
}

/// Ten openings of a screen that is lost each time, as the service's: how many of them
/// failed at once, and the pages that went out.
fn openings(rig: &Rig) -> (usize, usize) {
    let failed = |_: &i32| {
        let mut d = rig.driver();
        d.set_hw_monitor_slots(&at_first()).unwrap();
        match d.start() {
            Ok(()) => {
                let _ = d.set_mode(&mode(1));
                false
            }
            Err(e) => {
                assert!(e.to_string().contains("off and on"), "{e}");
                true
            }
        }
    };
    let failed = (0..10).filter(failed).count();
    (failed, rig.sent().iter().filter(|m| m[3] == 0x50).count())
}

#[test]
fn a_screen_that_never_shows_its_page_gets_three_until_it_is_turned_off_and_on() {
    let rig = Rig::new();
    rig.now().deaf = true;
    let id = rig.now().id.clone();
    assert_eq!(openings(&rig), (7, 3));
    assert_eq!(openings(&rig), (10, 0));
    turned_off(&id);
    assert_eq!(openings(&rig), (7, 3));
    // It took its time: with its page on it runs, and may get another one later.
    (rig.now().on, rig.now().page) = (true, page_of(AT_FIRST));
    assert_eq!(openings(&rig), (0, 0));
    rig.now().on = false;
    assert_eq!(openings(&rig), (7, 3));
    // One that shows it each time gets it each time: MSI Center's comes in between.
    rig.now().deaf = false;
    turned_off(&id);
    for _ in 0..5 {
        rig.now().on = false;
        running(&rig, &at_first(), 1);
        assert_eq!(rig.sent()[2], packet(AT_FIRST));
    }
}

/// It may have arrived all the same.
#[test]
fn a_page_that_failed_to_go_out_counts_too() {
    let rig = Rig::new();
    rig.now().no_page = true;
    assert_eq!(openings(&rig), (7, 3));
}

/// It has a page of values all the same, and that one goes on.
#[test]
fn a_page_that_shows_other_values_than_told_counts_too_but_is_no_error() {
    let rig = Rig::new();
    rig.now().own = true;
    assert_eq!(openings(&rig), (0, 3));
    let mut d = running(&rig, &at_first(), 1);
    rig.wait(334);
    rig.sent();
    d.keepalive().unwrap();
    assert_eq!(rig.sent()[0][3], 0x30);
}

#[test]
fn an_answer_to_something_else_is_skipped() {
    let rig = Rig::new();
    let mut d = rig.driver();
    rig.now().left_over = Some(packet("6B 5A 53 00 13 00 00 00 01"));
    d.start().unwrap();
    // One that never fits ends in an error.
    rig.now().state = 0;
    let mut d = rig.driver();
    let broken = Rig::new();
    d.opener = Box::new(move || {
        Ok(Link {
            io: Box::new(Mute(broken.clone())),
            answer_len: wire::LEN,
        })
    });
    assert!(matches!(d.start(), Err(DeviceError::Timeout)));
}

/// Answers nothing that makes sense.
struct Mute(Rig);

impl HidIo for Mute {
    fn write(&mut self, m: &[u8]) -> DeviceResult<usize> {
        self.0.write(m)
    }
    fn read_timeout(&mut self, buf: &mut [u8], ms: i32) -> DeviceResult<usize> {
        self.0.read_timeout(buf, ms)
    }
    fn send_feature_report(&mut self, r: &[u8]) -> DeviceResult<()> {
        self.0.send_feature_report(r)
    }
    fn get_feature_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
        self.0.get_feature_report(buf)
    }
    fn send_output_report(&mut self, _: &[u8]) -> DeviceResult<()> {
        Ok(())
    }
    fn get_input_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
        Ok(buf.len())
    }
}

#[test]
fn only_the_page_of_values_is_a_mode() {
    let rig = Rig::new();
    let mut d = rig.driver();
    d.start().unwrap();
    rig.sent();
    let other = LcdMode::HardwareMonitor {
        layout: "triple".into(),
        theme: 1,
    };
    for m in [other, mode(0), mode(4), LcdMode::Live, LcdMode::Off] {
        assert!(d.set_mode(&m).is_err(), "{m:?}");
    }
    assert!(d.set_brightness(50).is_err());
    assert!(rig.sent().is_empty());
    let caps = d.capabilities();
    assert!(caps.live.is_none() && caps.flash_images.is_none());
    assert!(!caps.brightness && !caps.can_turn_off && !caps.has_device_mode);
    let hw = caps.hw_monitor.unwrap();
    assert_eq!(hw.themes, [1, 2, 3]);
    assert_eq!(hw.layouts[0].slots, 8);
}

#[test]
fn nothing_else_can_go_out() {
    let ok = |m: &[u8]| wire::allowed(m, true).is_ok();
    // No operation without data but the two questions, under any report id.
    for id in 0..=0xFF {
        for operation in 0..=0xFF {
            for len in [0, 1, 4] {
                let mut m = packet("01 6B 5A 00 00");
                (m[0], m[3], m[5]) = (id, operation, len);
                let asks = [(0x14, 4), (0x52, 1)].contains(&(operation, len));
                assert_eq!(ok(&m), id == 1 && asks, "{id:02X} {operation:02X} {len}");
            }
        }
    }
    for m in [
        // Section 11: restart, delete, store, pause, clock, turn, and the backlight.
        "01 6B 5A 1C 00 04 00 00 00",
        "01 6B 5A 2A 00 04 00 00 00",
        "01 6B 5A 28 00 04 00 00 00",
        "01 6B 5A 44 00 04 00 00 00",
        "01 6B 5A 36 00 04 00 00 00",
        "01 6B 5A 1A 00 04 00 00 00",
        "01 6B 5A 18 00 04 00 00 00 32",
        // An upload, and a question for another page.
        "02 6B 5A 50 00 13 00 00 00",
        "01 6B 5A 52 00 01 00 00 00 01",
        // Other pages, design 4, two designs, a sixteenth value, no value, six of them.
        "01 6B 5A 50 00 13 00 00 00 01 05 0F 00 03",
        "01 6B 5A 50 00 13 00 00 00 03 05 0F 00 03",
        "01 6B 5A 50 00 13 00 00 00 04 05 0F 00 03",
        "01 6B 5A 50 00 13 00 00 00 00 05 0F 00 04",
        "01 6B 5A 50 00 13 00 00 00 00 05 0F 00 01 02",
        "01 6B 5A 50 00 13 00 00 00 00 05 0F 00 01 00 00 00 00 00 00 00 00 00 00 00 00 00 01",
        "01 6B 5A 50 00 13 00 00 00 00 05 0F",
        "01 6B 5A 50 00 13 00 00 00 00 05 0F 01 01 01 01 01 01",
        // Something behind the page, another length, other bytes in front of the values.
        "01 6B 5A 50 00 13 00 00 00 00 05 0F 01 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 01",
        "01 6B 5A 50 00 14 00 00 00 00 05 0F 01",
        "01 6B 5A 50 00 13 00 00 00 00 04 0F 01",
        "01 6B 5A 30 00 22 00 00 00 01",
        "01 6B 5A 30 01 20 00 00 00 01",
    ] {
        assert!(!ok(&packet(m)), "{m}");
    }
    let mut m = wire::values(&[7; PLACES]);
    assert!(!ok(&m), "a value at the place nobody knows");
    m[9 + 30..].fill(0);
    assert!(ok(&m));
    m[63] = 1;
    assert!(!ok(&m));
    for good in [CAPTURED, LIQUID, AT_FIRST, ZEROS, STATE_QUESTION] {
        let good = packet(good);
        assert!(ok(&good));
        assert!(!ok(&good[..63]) && !ok(&[&good[..], &[0]].concat()));
    }
    assert!(!ok(&[]));
    // The two newer values only where the firmware knows them.
    assert!(wire::allowed(&packet(AT_FIRST), false).is_err());
    assert!(wire::allowed(&values(&[(13, 1)]), false).is_err());
    assert!(wire::allowed(&values(&[(12, 1)]), false).is_ok());
}

#[test]
fn only_the_four_coolers_screens_are_listed() {
    let ids: Vec<_> = SUPPORTED.iter().map(|e| (e.vid, e.pid)).collect();
    let want = [
        (0x0DB0, 0x9BA6),
        (0x1462, 0x9BA6),
        (0x0DB0, 0x75B6),
        (0x0DB0, 0x5259),
        (0x0DB0, 0xC7B2),
    ];
    assert_eq!(ids, want);
    assert!(SUPPORTED.iter().all(|e| e.experimental && !e.usb_bulk));
}

#[test]
fn an_interface_with_other_reports_is_left_alone() {
    // A vendor collection with report `id`, `out` bytes out and `inp` in after it.
    let desc = |id: u8, out: u8, inp: u8| {
        let mut d = vec![0x06, 0x00, 0xFF, 0x09, 0x01, 0xA1, 0x01, 0x85, id];
        d.extend([0x15, 0x00, 0x26, 0xFF, 0x00, 0x75, 0x08]);
        d.extend([0x95, inp, 0x09, 0x02, 0x81, 0x02]);
        d.extend([0x95, out, 0x09, 0x03, 0x91, 0x02, 0xC0]);
        d
    };
    assert_eq!(check_reports(&desc(1, 63, 63)), Ok(64));
    assert_eq!(check_reports(&desc(1, 63, 27)), Ok(28));
    assert!(check_reports(&desc(1, 63, 26)).is_err());
    assert!(check_reports(&desc(1, 64, 63)).is_err());
    assert!(check_reports(&desc(2, 63, 63)).is_err());
    assert!(check_reports(&[]).is_err());
}
