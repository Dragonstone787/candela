//! Tests of the HyperX Cloud headsets driver against scripted headsets (no real
//! device is opened). The packets are the golden packets of section 13 of
//! docs/protocols/hyperx-headsets.md (G1 to G22), byte for byte.

use super::protocol::*;
use super::*;
use crate::hid_util::{HidIo, MockIo};
use candela_core::device::Battery;
use candela_core::{Device, DeviceResult, Rgb};
use serde_json::json;
use std::collections::VecDeque;

/// No pauses and no waits.
const ZERO: Timing = Timing {
    reply: Duration::ZERO,
    gap: Duration::ZERO,
    first_fetch: Duration::ZERO,
    fetch_every: Duration::ZERO,
    retry: Duration::ZERO,
    read_wait: Duration::ZERO,
    poll_every: Duration::ZERO,
};

/// Bytes written as hex, e.g. `"52 01"`.
fn h(s: &str) -> Vec<u8> {
    s.split_whitespace().map(|b| u8::from_str_radix(b, 16).unwrap()).collect()
}

/// `head` (hex), then zeros up to `len` bytes.
fn full(head: &str, len: usize) -> Vec<u8> {
    let mut v = h(head);
    v.resize(len, 0);
    v
}

fn meta() -> Meta {
    Meta {
        id: "hyperx_cloud/test".into(),
        location: "test".into(),
        serial: None,
        settings: true,
    }
}

fn manual_clock() -> (Clock, Arc<Mutex<Instant>>) {
    let t = Arc::new(Mutex::new(Instant::now()));
    (Clock(Some(t.clone())), t)
}

fn later(t: &Arc<Mutex<Instant>>, d: Duration) {
    *t.lock().unwrap() += d;
}

fn option(d: &dyn Device, key: &str) -> Value {
    d.options()
        .into_iter()
        .find(|o| o.key == key)
        .unwrap_or_else(|| panic!("no option {key}"))
        .value
}

fn sensor(d: &mut dyn Device, suffix: &str) -> Option<f64> {
    d.sensor_readings()
        .into_iter()
        .find(|r| r.id == format!("hyperx_cloud/test/{suffix}"))
        .map(|r| r.value)
}

// ---------------------------------------------------------------------------
// Cloud Alpha 2 Wireless
// ---------------------------------------------------------------------------

/// G5's made-up audio block: not muted, sidetone on at 12, dial −2, preset 2.
const G5_BLOCK: Block = [0x00, 0x05, 0x00, 0x00, 0x01, 0x0C, 0x00, 0x00, 0x7E, 0x02, 0x0B, 0x02];

struct BaseState {
    linked: bool,
    battery: Vec<u8>,
    block: Block,
    refuse: bool,
    /// Other programs' traffic before every answer.
    noise: bool,
    /// The next link request gets no answer.
    miss_link: bool,
}

impl Default for BaseState {
    fn default() -> Self {
        Self {
            linked: true,
            // G3.
            battery: full("51 02 40 00 17 00 48 0F", 64),
            block: G5_BLOCK,
            refuse: false,
            noise: false,
            miss_link: false,
        }
    }
}

/// A Cloud Alpha 2 base: it answers as section 4.1 says, and checks every
/// packet against the allow-list with the block it holds.
#[derive(Clone)]
struct Base {
    io: MockIo,
    state: Arc<Mutex<BaseState>>,
}

fn ack(cmd: u8, sub: u8, ok: bool) -> Vec<u8> {
    let mut a = full(if ok { "FF 01" } else { "FF 02" }, 64);
    a[14] = cmd;
    a[15] = sub;
    if !ok {
        a[16] = 0x02;
    }
    a
}

impl HidIo for Base {
    fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
        let mut s = self.state.lock().unwrap();
        assert_eq!(alpha2_allowed(data, Some(&s.block)), Ok(()), "sent {data:02x?}");
        let n = self.io.write(data)?;
        if s.noise {
            // A reply to another program's request, and its acknowledgement.
            self.io.push_reply(full("21 04 01 02 03", 64));
            self.io.push_reply(ack(0x20, 0x04, true));
        }
        match (data[0], data[1]) {
            (0x52, 0x01) if std::mem::take(&mut s.miss_link) => {}
            (0x52, 0x01) => {
                self.io.push_reply(full(if s.linked { "53 01 01" } else { "53 01 00" }, 64))
            }
            (0x50, 0x02) => self.io.push_reply(s.battery.clone()),
            (0x60, 0x02) => {
                let mut r = full("61 02 3C 00", 64);
                r[4..16].copy_from_slice(&s.block);
                self.io.push_reply(r);
            }
            (0x60, 0x01) => {
                if !s.refuse {
                    s.block.copy_from_slice(&data[2..14]);
                }
                self.io.push_reply(ack(0x60, 0x01, !s.refuse));
            }
            (cmd, sub) => self.io.push_reply(ack(cmd, sub, true)),
        }
        Ok(n)
    }

    fn read_timeout(&mut self, buf: &mut [u8], timeout_ms: i32) -> DeviceResult<usize> {
        self.io.read_timeout(buf, timeout_ms)
    }

    fn send_feature_report(&mut self, _data: &[u8]) -> DeviceResult<()> {
        panic!("the base takes no feature reports")
    }

    fn get_feature_report(&mut self, _buf: &mut [u8]) -> DeviceResult<usize> {
        panic!("the base takes no feature reports")
    }
}

struct BaseRig {
    dev: alpha2::Alpha2<Base>,
    base: Base,
    time: Arc<Mutex<Instant>>,
}

impl BaseRig {
    fn new(state: BaseState) -> Self {
        Self::with(state, meta())
    }

    fn with(state: BaseState, meta: Meta) -> Self {
        let base = Base {
            io: MockIo::new(),
            state: Arc::new(Mutex::new(state)),
        };
        let (clock, time) = manual_clock();
        let dev = alpha2::Alpha2::connect(base.clone(), meta, ZERO, clock).unwrap();
        Self { dev, base, time }
    }

    /// What was sent since the last call.
    fn sent(&self) -> Vec<Vec<u8>> {
        let w = self.base.io.writes();
        self.base.io.clear();
        w
    }
}

fn a_req(head: &str) -> Vec<u8> {
    full(head, 64)
}

#[test]
fn alpha2_open_reads_link_battery_and_block() {
    // G1, G3, G5.
    let mut r = BaseRig::new(BaseState::default());
    assert_eq!(r.sent(), vec![a_req("52 01"), a_req("50 02"), a_req("60 02")]);
    assert_eq!(option(&r.dev, "sidetone"), json!(true));
    assert_eq!(option(&r.dev, "sidetone_level"), json!(12));
    assert_eq!(r.dev.battery(), Some(Battery { percent: 64, charging: false }));
    assert_eq!(sensor(&mut r.dev, "headset_connected"), Some(1.0));
    assert_eq!(sensor(&mut r.dev, "battery_temperature"), Some(23.0));
    assert_eq!(sensor(&mut r.dev, "battery_voltage"), Some(3.912));
    assert_eq!(sensor(&mut r.dev, "chat_dial"), Some(-2.0));
    assert_eq!(sensor(&mut r.dev, "eq_preset"), Some(2.0));
    // The microphone mute (block byte 0) is left out (question 2).
    assert_eq!(sensor(&mut r.dev, "mic_muted"), None);
}

#[test]
fn alpha2_charging_battery() {
    // G4.
    let r = BaseRig::new(BaseState {
        battery: full("51 02 57 01 1E 00 9B 10", 64),
        ..BaseState::default()
    });
    assert_eq!(r.dev.battery(), Some(Battery { percent: 87, charging: true }));
}

#[test]
fn alpha2_invalid_battery_is_unknown() {
    let r = BaseRig::new(BaseState {
        battery: full("51 02 65 00 17 00 48 0F", 64),
        ..BaseState::default()
    });
    assert_eq!(r.dev.battery(), None);
}

#[test]
fn alpha2_unlinked_headset_reads_nothing_more_and_refuses_writes() {
    // G2.
    let mut r = BaseRig::new(BaseState {
        linked: false,
        ..BaseState::default()
    });
    assert_eq!(r.sent(), vec![a_req("52 01")]);
    assert_eq!(option(&r.dev, "sidetone"), Value::Null);
    assert_eq!(option(&r.dev, "sidetone_level"), Value::Null);
    assert_eq!(r.dev.battery(), None);
    r.dev.start().unwrap();
    let e = r.dev.set_option("sidetone", &json!(false)).unwrap_err();
    assert!(e.to_string().contains("off or out of range"), "{e}");
    assert!(r.sent().is_empty(), "nothing is queued");
    // The ring still works.
    r.dev.write_frame(&[Rgb::new(1, 2, 3); 21]).unwrap();
    assert_eq!(r.sent().len(), 3);
}

#[test]
fn alpha2_asks_again_after_a_missed_link_answer() {
    let mut r = BaseRig::new(BaseState {
        miss_link: true,
        ..BaseState::default()
    });
    r.dev.start().unwrap();
    assert_eq!(r.sent(), vec![a_req("52 01")]);
    assert_eq!(r.dev.battery(), None);
    later(&r.time, Duration::from_secs(29));
    r.dev.keepalive().unwrap();
    assert!(r.sent().is_empty());
    later(&r.time, Duration::from_secs(1));
    r.dev.keepalive().unwrap();
    assert_eq!(r.sent(), vec![a_req("52 01"), a_req("50 02"), a_req("60 02")]);
    assert_eq!(option(&r.dev, "sidetone"), json!(true));
    // Answered: not asked again.
    later(&r.time, Duration::from_secs(31));
    r.dev.keepalive().unwrap();
    assert!(r.sent().is_empty());
}

#[test]
fn alpha2_sets_the_sidetone_level() {
    // G6: the block of G5 read just before; only byte 5 changes.
    let mut r = BaseRig::new(BaseState::default());
    r.dev.start().unwrap();
    r.sent();
    r.dev.set_option("sidetone_level", &json!(15)).unwrap();
    let g6 = a_req("60 01 00 05 00 00 01 0F 00 00 7E 02 0B 02");
    assert_eq!(r.sent(), vec![a_req("60 02"), g6, a_req("60 02")]);
    assert_eq!(option(&r.dev, "sidetone_level"), json!(15));
    assert_eq!(option(&r.dev, "sidetone"), json!(true));
}

#[test]
fn alpha2_turns_sidetone_off() {
    // G7: byte 4 becomes 00, the level stays.
    let mut r = BaseRig::new(BaseState::default());
    r.dev.start().unwrap();
    r.sent();
    r.dev.set_option("sidetone", &json!(false)).unwrap();
    let g7 = a_req("60 01 00 05 00 00 00 0C 00 00 7E 02 0B 02");
    assert_eq!(r.sent(), vec![a_req("60 02"), g7, a_req("60 02")]);
    assert_eq!(option(&r.dev, "sidetone"), json!(false));
}

#[test]
fn alpha2_finds_its_replies_among_other_programs_traffic() {
    let mut r = BaseRig::new(BaseState {
        noise: true,
        ..BaseState::default()
    });
    assert_eq!(option(&r.dev, "sidetone_level"), json!(12));
    assert_eq!(r.dev.battery(), Some(Battery { percent: 64, charging: false }));
    r.dev.start().unwrap();
    r.dev.set_option("sidetone_level", &json!(3)).unwrap();
    assert_eq!(option(&r.dev, "sidetone_level"), json!(3));
}

#[test]
fn alpha2_refused_write_keeps_the_old_value() {
    // G8.
    let mut r = BaseRig::new(BaseState {
        refuse: true,
        ..BaseState::default()
    });
    r.dev.start().unwrap();
    r.sent();
    let e = r.dev.set_option("sidetone", &json!(false)).unwrap_err();
    assert!(e.to_string().contains("refused"), "{e}");
    let g8 = a_req("60 01 00 05 00 00 00 0C 00 00 7E 02 0B 02");
    // One write, no retry of its own; then the block is read again.
    assert_eq!(r.sent(), vec![a_req("60 02"), g8, a_req("60 02")]);
    assert_eq!(option(&r.dev, "sidetone"), json!(true));
}

#[test]
fn alpha2_invalid_block_is_neither_shown_nor_written() {
    let mut block = G5_BLOCK;
    block[11] = 0x04;
    let mut r = BaseRig::new(BaseState {
        block,
        ..BaseState::default()
    });
    assert_eq!(option(&r.dev, "sidetone"), Value::Null);
    assert_eq!(sensor(&mut r.dev, "eq_preset"), None);
    r.dev.start().unwrap();
    r.sent();
    assert!(r.dev.set_option("sidetone", &json!(false)).is_err());
    assert!(r.sent().iter().all(|p| p[..2] != [0x60, 0x01]));
}

#[test]
fn alpha2_writes_only_after_the_user_changes_something() {
    let mut r = BaseRig::new(BaseState::default());
    r.dev.start().unwrap();
    r.dev.refresh().unwrap();
    r.dev.keepalive().unwrap();
    later(&r.time, Duration::from_secs(61));
    r.dev.keepalive().unwrap();
    assert!(r.sent().iter().all(|p| p[..2] != [0x60, 0x01]));
}

#[test]
fn alpha2_paused_refuses_changes() {
    let mut r = BaseRig::new(BaseState::default());
    r.sent();
    let e = r.dev.set_option("sidetone", &json!(false)).unwrap_err();
    assert!(e.to_string().contains("paused"), "{e}");
    assert!(r.sent().is_empty());
}

#[test]
fn alpha2_slider_writes_at_most_every_half_second_with_its_last_value() {
    let mut r = BaseRig::new(BaseState::default());
    r.dev.start().unwrap();
    r.dev.set_option("sidetone_level", &json!(13)).unwrap();
    r.sent();
    r.dev.set_option("sidetone_level", &json!(14)).unwrap();
    r.dev.set_option("sidetone_level", &json!(16)).unwrap();
    assert!(r.sent().is_empty(), "nothing within half a second");
    later(&r.time, Duration::from_millis(500));
    r.dev.keepalive().unwrap();
    let writes: Vec<_> = r.sent().into_iter().filter(|p| p[..2] == [0x60, 0x01]).collect();
    assert_eq!(writes, vec![a_req("60 01 00 05 00 00 01 10 00 00 7E 02 0B 02")]);
}

#[test]
fn alpha2_notifications() {
    // G9.
    let mut r = BaseRig::new(BaseState::default());
    r.dev.start().unwrap();
    r.sent();
    r.base.io.push_reply(full("FB 13 00 4A", 64));
    r.dev.keepalive().unwrap();
    assert_eq!(r.dev.battery(), Some(Battery { percent: 74, charging: false }));
    r.base.io.push_reply(full("FB 0A 00", 64));
    r.dev.keepalive().unwrap();
    assert_eq!(r.dev.battery(), None);
    assert_eq!(option(&r.dev, "sidetone"), Value::Null);
    assert_eq!(sensor(&mut r.dev, "headset_connected"), Some(0.0));
    r.sent();
    // Back: read again at once; nothing written.
    r.base.io.push_reply(full("FB 0A 01", 64));
    r.dev.keepalive().unwrap();
    assert_eq!(r.sent(), vec![a_req("52 01"), a_req("50 02"), a_req("60 02")]);
    assert_eq!(option(&r.dev, "sidetone"), json!(true));
}

#[test]
fn alpha2_reads_the_battery_every_minute() {
    let mut r = BaseRig::new(BaseState::default());
    r.dev.start().unwrap();
    r.sent();
    r.dev.keepalive().unwrap();
    assert!(r.sent().is_empty());
    later(&r.time, Duration::from_secs(60));
    r.dev.keepalive().unwrap();
    assert_eq!(r.sent(), vec![a_req("50 02")]);
}

#[test]
fn ring_frames() {
    // G10: LED 0 orange, LED 20 blue.
    let mut colors = vec![Rgb::new(0, 0, 0); 21];
    colors[0] = Rgb::new(0xC0, 0x40, 0x00);
    colors[20] = Rgb::new(0x00, 0x20, 0xC0);
    let g10 = [a_req("44 02 00 00 C0 40 00"), a_req("44 02 01 00 00 20 C0"), a_req("44 01 02 00")];
    assert_eq!(ring_frame(&colors), g10);
    // G11: all one colour.
    let mut page0 = a_req("44 02 00 00");
    for i in 0..20 {
        page0[4 + 3 * i..7 + 3 * i].copy_from_slice(&[0x00, 0x7F, 0x3F]);
    }
    let g11 = [page0, a_req("44 02 01 00 00 7F 3F"), a_req("44 01 02 00")];
    assert_eq!(ring_frame(&[Rgb::new(0x00, 0x7F, 0x3F); 21]), g11);
    // G12: off.
    let g12 = [a_req("44 02 00 00"), a_req("44 02 01 00"), a_req("44 01 02 00")];
    assert_eq!(ring_frame(&[Rgb::new(0, 0, 0); 21]), g12);

    let mut r = BaseRig::new(BaseState::default());
    r.sent();
    r.dev.write_frame(&colors).unwrap();
    assert!(r.sent().is_empty(), "nothing before start");
    r.dev.start().unwrap();
    r.dev.write_frame(&colors).unwrap();
    assert_eq!(r.sent(), g10.to_vec());
}

#[test]
fn ring_frame_is_held_and_left_at_stop() {
    let mut r = BaseRig::new(BaseState::default());
    r.dev.start().unwrap();
    r.dev.keepalive().unwrap();
    r.sent();
    assert_eq!(r.dev.zones()[0].led_count, 21);
    let frame = vec![Rgb::new(9, 8, 7); 21];
    r.dev.write_frame(&frame).unwrap();
    r.sent();
    later(&r.time, Duration::from_millis(400));
    r.dev.keepalive().unwrap();
    assert_eq!(r.sent(), ring_frame(&frame).to_vec());
    assert_eq!(r.dev.capabilities().keepalive_ms, Some(800));
    r.dev.stop().unwrap();
    later(&r.time, Duration::from_millis(400));
    r.dev.keepalive().unwrap();
    assert!(r.sent().is_empty(), "no hand-back command, nothing after stop");
}

#[test]
fn ring_positions_start_at_the_bottom_and_run_clockwise() {
    let r = BaseRig::new(BaseState::default());
    let candela_core::ZoneLayout::Points { points } = &r.dev.zones()[0].layout else {
        panic!("not points");
    };
    let near = |p: [f32; 2], q: [f32; 2]| (p[0] - q[0]).abs() < 0.15 && (p[1] - q[1]).abs() < 0.15;
    assert!(near(points[0], [0.5, 1.0]), "6 o'clock");
    assert!(near(points[5], [0.0, 0.5]), "9 o'clock");
    assert!(near(points[10], [0.5, 0.0]), "12 o'clock");
    assert!(near(points[15], [1.0, 0.5]), "3 o'clock");
}

// ---------------------------------------------------------------------------
// Cloud Alpha S
// ---------------------------------------------------------------------------

/// A Cloud Alpha S box: it holds one reply until it is fetched.
#[derive(Clone)]
struct ControlBox {
    io: MockIo,
    sidetone: Arc<Mutex<bool>>,
    /// The toggle does nothing (a box that misbehaves).
    stuck: bool,
    /// Writes refused before one goes through.
    refusals: Arc<Mutex<usize>>,
    waiting: Arc<Mutex<VecDeque<Vec<u8>>>>,
}

impl ControlBox {
    fn new(sidetone: bool) -> Self {
        Self {
            io: MockIo::new(),
            sidetone: Arc::new(Mutex::new(sidetone)),
            stuck: false,
            refusals: Arc::new(Mutex::new(0)),
            waiting: Arc::new(Mutex::new(VecDeque::new())),
        }
    }

    fn status(&self) -> Vec<u8> {
        // G13's reply with this sidetone state.
        let mut r = full("06 00 04 00 9B 80 00 68 4A 8E 0A 00 00 00 00 00 F9 00 00 00 00 00", 62);
        r[14] = u8::from(*self.sidetone.lock().unwrap());
        r
    }
}

impl HidIo for ControlBox {
    fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
        assert_eq!(alpha_s_allowed(data, true), Ok(()), "sent {data:02x?}");
        {
            let mut refusals = self.refusals.lock().unwrap();
            if *refusals > 0 {
                *refusals -= 1;
                let msg = "A device attached to the system is not functioning. (0x0000001F)";
                return Err(DeviceError::Io(msg.into()));
            }
        }
        let n = self.io.write(data)?;
        let reply = match data[10] {
            0x09 => self.status(),
            _ => {
                if !self.stuck {
                    let mut s = self.sidetone.lock().unwrap();
                    *s = !*s;
                }
                // G15's echo.
                full("06 00 01 00 9B 80 00 68 4A 8E 07", 62)
            }
        };
        self.waiting.lock().unwrap().push_back(reply);
        Ok(n)
    }

    fn read_timeout(&mut self, buf: &mut [u8], timeout_ms: i32) -> DeviceResult<usize> {
        self.io.read_timeout(buf, timeout_ms)
    }

    fn send_feature_report(&mut self, _data: &[u8]) -> DeviceResult<()> {
        panic!("the box takes no feature reports")
    }

    fn get_feature_report(&mut self, _buf: &mut [u8]) -> DeviceResult<usize> {
        panic!("the box takes no feature reports")
    }

    fn get_input_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
        assert_eq!(buf[0], 0x06);
        self.io.get_input_report(buf).ok();
        match self.waiting.lock().unwrap().pop_front() {
            Some(r) => {
                buf[..r.len()].copy_from_slice(&r);
                Ok(r.len())
            }
            None => Err(DeviceError::Timeout),
        }
    }
}

fn control_box(b: &ControlBox) -> alpha_s::AlphaS<ControlBox> {
    let (clock, _) = manual_clock();
    alpha_s::AlphaS::connect(b.clone(), meta(), ZERO, clock).unwrap()
}

#[test]
fn alpha_s_status_read() {
    // G13.
    let b = ControlBox::new(true);
    let mut d = control_box(&b);
    assert_eq!(b.io.writes(), vec![full("06 00 01 00 9B 00 00 68 4A 8E 09", 62)]);
    // The open fetches once first, then the reply.
    assert_eq!(b.io.input_requests(), 2);
    assert_eq!(option(&d, "sidetone"), json!(true));
    assert_eq!(sensor(&mut d, "mic_muted"), Some(0.0));
    assert_eq!(sensor(&mut d, "chat_mix"), Some(3.0));
    assert!(d.options().iter().all(|o| o.key != "sidetone_level"));
}

#[test]
fn alpha_s_status_with_surround_and_mute() {
    // G14.
    let s = alpha_s_status(&full("06 00 04 00 9B 80 00 68 4A 8E 0A 00 02 00 02", 62)).unwrap();
    assert!(s.surround && s.muted && !s.sidetone);
    assert_eq!(s.balance(), 0);
    // G13.
    let g13 = "06 00 04 00 9B 80 00 68 4A 8E 0A 00 00 00 01 00 F9 00 00 00 00 00";
    let s = alpha_s_status(&full(g13, 62)).unwrap();
    assert!(s.sidetone && !s.muted && !s.surround);
    assert_eq!(s.game_db, -7.0);
    assert_eq!(s.balance(), 3);
}

#[test]
fn alpha_s_turns_sidetone_on_only_when_it_is_off() {
    // G15.
    let b = ControlBox::new(false);
    let mut d = control_box(&b);
    d.start().unwrap();
    b.io.clear();
    d.set_option("sidetone", &json!(true)).unwrap();
    let status = full("06 00 01 00 9B 00 00 68 4A 8E 09", 62);
    let toggle = full("06 00 01 00 9B 00 00 68 4A 8E 07", 62);
    assert_eq!(b.io.writes(), vec![status.clone(), toggle, status.clone()]);
    assert_eq!(option(&d, "sidetone"), json!(true));
    // Already on: a status read and nothing else.
    b.io.clear();
    let (clock, time) = manual_clock();
    let mut d = alpha_s::AlphaS::connect(b.clone(), meta(), ZERO, clock).unwrap();
    d.start().unwrap();
    b.io.clear();
    later(&time, Duration::from_secs(1));
    d.set_option("sidetone", &json!(true)).unwrap();
    assert_eq!(b.io.writes(), vec![status]);
}

#[test]
fn alpha_s_never_toggles_twice() {
    let mut b = ControlBox::new(false);
    b.stuck = true;
    let mut d = control_box(&b);
    d.start().unwrap();
    b.io.clear();
    assert!(d.set_option("sidetone", &json!(true)).is_err());
    let toggles = b.io.writes().iter().filter(|p| p[10] == 0x07).count();
    assert_eq!(toggles, 1);
    assert_eq!(option(&d, "sidetone"), json!(false));
}

#[test]
fn alpha_s_refused_write_is_fetched_and_retried() {
    let b = ControlBox::new(true);
    let mut d = control_box(&b);
    let fetched = b.io.input_requests();
    *b.refusals.lock().unwrap() = 2;
    d.refresh().unwrap();
    assert_eq!(option(&d, "sidetone"), json!(true));
    // Two fetches to unblock it, then the reply's.
    assert_eq!(b.io.input_requests(), fetched + 3);
    // More refusals than retries: an error.
    *b.refusals.lock().unwrap() = 4;
    assert!(d.refresh().is_err());
}

#[test]
fn alpha_s_button_reports_read_the_status_again() {
    let b = ControlBox::new(true);
    let mut d = control_box(&b);
    d.start().unwrap();
    b.io.clear();
    d.keepalive().unwrap();
    assert!(b.io.writes().is_empty());
    *b.sidetone.lock().unwrap() = false;
    b.io.push_reply(full("0A 00 00 00 02 00 00 00 00 00 00 00", 62));
    d.keepalive().unwrap();
    assert_eq!(b.io.writes(), vec![full("06 00 01 00 9B 00 00 68 4A 8E 09", 62)]);
    assert_eq!(option(&d, "sidetone"), json!(false));
}

#[test]
fn balance_steps() {
    let cases = [
        (0.0, 0),
        (-1.0, 0),
        (-1.01, -1),
        (-3.0, -1),
        (-3.01, -2),
        (-6.0, -2),
        (-9.99, -3),
        (-10.0, -3),
        (-14.0, -4),
        (-20.0, -5),
        (-30.0, -6),
        (-40.0, -7),
        (-40.5, -8),
    ];
    for (db, step) in cases {
        assert_eq!(balance_step(db), step, "{db} dB");
    }
}

#[test]
fn alpha_s_reply_must_answer_the_request() {
    let req = alpha_s_request(ALPHA_S_STATUS);
    assert!(alpha_s_answers(&full("06 00 04 00 9B 80 00 68 4A 8E 0A", 62), &req));
    assert!(!alpha_s_answers(&full("06 00 04 00 9B 00 00 68 4A 8E 0A", 62), &req), "bit 7 not set");
    assert!(!alpha_s_answers(&full("06 00 04 00 41 80 00 68 4A 8E 0A", 62), &req), "other target");
    assert!(!alpha_s_answers(&full("06 00 04 00 9B 80 04 68 4A 8E 0A", 62), &req), "other channel");
    assert!(alpha_s_status(&full("06 00 04 00 9B 80", 21)).is_none(), "too short");
}

// ---------------------------------------------------------------------------
// Cloud III, wired
// ---------------------------------------------------------------------------

/// A wired Cloud III: it answers a read command with the value asked for.
#[derive(Clone)]
struct Wired {
    io: MockIo,
    sidetone: u8,
    level: u8,
}

impl HidIo for Wired {
    fn write(&mut self, _data: &[u8]) -> DeviceResult<usize> {
        panic!("the Cloud III takes feature reports")
    }

    fn read_timeout(&mut self, buf: &mut [u8], timeout_ms: i32) -> DeviceResult<usize> {
        self.io.read_timeout(buf, timeout_ms)
    }

    fn send_feature_report(&mut self, data: &[u8]) -> DeviceResult<()> {
        assert_eq!(cloud3_allowed(data, true), Ok(()), "sent {data:02x?}");
        self.io.send_feature_report(data)?;
        match data[1] {
            0x06 => self.io.push_feature_reply(full(&format!("20 06 {:02X}", self.sidetone), 62)),
            // G18's answer, with this level.
            0x05 => self.io.push_feature_reply(full(&format!("20 05 {:02X}", self.level), 62)),
            _ => {}
        }
        Ok(())
    }

    fn get_feature_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
        assert_eq!(buf[0], 0x20);
        self.io.get_feature_report(buf)
    }
}

fn wired(sidetone: u8, level: u8) -> (cloud3::Cloud3<Wired>, MockIo) {
    let w = Wired {
        io: MockIo::new(),
        sidetone,
        level,
    };
    let (clock, _) = manual_clock();
    (cloud3::Cloud3::connect(w.clone(), meta(), ZERO, clock).unwrap(), w.io)
}

#[test]
fn cloud3_reads_both_settings_at_open_and_writes_nothing() {
    // G18.
    let (d, io) = wired(1, 0xD0);
    assert_eq!(io.features(), vec![full("20 06 00", 62), full("20 05 00", 62)]);
    assert!(io.writes().is_empty());
    assert_eq!(option(&d, "sidetone"), json!(true));
    assert_eq!(option(&d, "sidetone_level"), json!(0xD0 - 0xC4));
    assert!(d.options().iter().all(|o| o.on_device));
}

#[test]
fn cloud3_level_out_of_range_is_not_shown() {
    let (d, _) = wired(0, 0x10);
    assert_eq!(option(&d, "sidetone"), json!(false));
    assert_eq!(option(&d, "sidetone_level"), Value::Null);
}

#[test]
fn cloud3_writes_what_the_user_changes() {
    let (mut d, io) = wired(0, 0xD0);
    d.start().unwrap();
    io.clear();
    // G16.
    d.set_option("sidetone", &json!(true)).unwrap();
    // G17: E5 is step 33.
    d.set_option("sidetone_level", &json!(0xE5 - 0xC4)).unwrap();
    assert_eq!(io.features(), vec![full("20 86 01", 62), full("20 85 E5", 62)]);
    assert_eq!(option(&d, "sidetone"), json!(true));
    assert_eq!(option(&d, "sidetone_level"), json!(33));
    // The level is clamped to the range: never outside C4 to FA.
    io.clear();
    let (clock, time) = manual_clock();
    let mut d = cloud3::Cloud3::connect(
        Wired {
            io: io.clone(),
            sidetone: 0,
            level: 0xD0,
        },
        meta(),
        ZERO,
        clock,
    )
    .unwrap();
    d.start().unwrap();
    io.clear();
    d.set_option("sidetone_level", &json!(500)).unwrap();
    later(&time, Duration::from_secs(1));
    d.set_option("sidetone_level", &json!(-3)).unwrap();
    assert_eq!(io.features(), vec![full("20 85 FA", 62), full("20 85 C4", 62)]);
}

#[test]
fn cloud3_paused_sends_nothing() {
    let (mut d, io) = wired(0, 0xD0);
    io.clear();
    assert!(d.set_option("sidetone", &json!(true)).is_err());
    d.keepalive().unwrap();
    assert!(io.features().is_empty());
}

// ---------------------------------------------------------------------------
// Dongles
// ---------------------------------------------------------------------------

/// A dongle: it hands back an answer already read first, then the fresh one.
#[derive(Clone)]
struct Dongle {
    io: MockIo,
    stinger: bool,
    /// The battery answer; `None`: the headset is off.
    battery: Arc<Mutex<Option<Vec<u8>>>>,
}

impl HidIo for Dongle {
    fn write(&mut self, _data: &[u8]) -> DeviceResult<usize> {
        panic!("the dongles take feature reports")
    }

    fn read_timeout(&mut self, buf: &mut [u8], timeout_ms: i32) -> DeviceResult<usize> {
        self.io.read_timeout(buf, timeout_ms)
    }

    fn send_feature_report(&mut self, data: &[u8]) -> DeviceResult<()> {
        assert_eq!(dongle_allowed(data, self.stinger), Ok(()), "sent {data:02x?}");
        self.io.send_feature_report(data)?;
        let battery = self.battery.lock().unwrap().clone();
        // G19: an answer already read first.
        self.io.push_feature_reply(full("FF 01 00", 64));
        match (data[5], battery) {
            (0x0C, Some(b)) => self.io.push_feature_reply(b),
            // G21.
            (0x00, Some(_)) => {
                self.io.push_feature_reply(full("FF 0A 05 FE 00 04 00 00 00 00 00 01", 64))
            }
            (0x00, None) => {
                self.io.push_feature_reply(full("FF 0A 05 FE 00 04 00 00 00 00 00 03", 64))
            }
            _ => {}
        }
        Ok(())
    }

    fn get_feature_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
        assert_eq!(buf[0], 0xFF);
        self.io.get_feature_report(buf)
    }
}

const G19: &str = "FF 12 05 FE 0C 04 00 00 00 05 03 FD 0F 40 01";
const G20: &str = "FF 12 05 FE 0C 04 00 00 00 03 05 76 0E";

struct DongleRig {
    dev: dongle::Dongle<Dongle>,
    fake: Dongle,
    time: Arc<Mutex<Instant>>,
}

impl DongleRig {
    fn new(stinger: bool, battery: Option<&str>) -> Self {
        let fake = Dongle {
            io: MockIo::new(),
            stinger,
            battery: Arc::new(Mutex::new(battery.map(|b| full(b, 64)))),
        };
        let (clock, time) = manual_clock();
        let dev = dongle::Dongle::connect(fake.clone(), stinger, meta(), ZERO, clock).unwrap();
        Self { dev, fake, time }
    }

    fn sent(&self) -> Vec<Vec<u8>> {
        let f = self.fake.io.features();
        self.fake.io.clear();
        f
    }
}

fn battery_request() -> Vec<u8> {
    full("FF 07 00 FD 04 0C F1 02 01 04 F0 0C", 64)
}

fn headset_on_request() -> Vec<u8> {
    full("FF 07 00 FD 04 00 00 02 82 03 05 29 0F 00 00 03 68 10 00 00", 64)
}

#[test]
fn stinger_open_asks_whether_the_headset_is_on_then_the_battery() {
    // G21, G19.
    let mut r = DongleRig::new(true, Some(G19));
    assert_eq!(r.sent(), vec![headset_on_request(), battery_request()]);
    assert_eq!(r.dev.battery(), Some(Battery { percent: 90, charging: true }));
    assert_eq!(sensor(&mut r.dev, "headset_connected"), Some(1.0));
    assert_eq!(sensor(&mut r.dev, "battery_voltage"), Some(4.093));
    assert!(r.dev.options().is_empty());
}

#[test]
fn core_open_reads_only_the_battery() {
    // G20.
    let mut r = DongleRig::new(false, Some(G20));
    assert_eq!(r.sent(), vec![battery_request()]);
    assert_eq!(r.dev.battery(), Some(Battery { percent: 20, charging: false }));
    assert_eq!(sensor(&mut r.dev, "headset_connected"), Some(1.0));
    assert!(r.dev.capabilities().notes.iter().any(|n| n.contains("approximate")));
}

#[test]
fn full_battery_shows_100() {
    let r = DongleRig::new(false, Some("FF 12 05 FE 0C 04 00 00 00 06 05 00 0E"));
    assert_eq!(r.dev.battery(), Some(Battery { percent: 100, charging: false }));
}

#[test]
fn stinger_with_headset_off_reads_no_battery() {
    let mut r = DongleRig::new(true, None);
    assert_eq!(r.sent(), vec![headset_on_request()]);
    assert_eq!(r.dev.battery(), None);
    assert_eq!(sensor(&mut r.dev, "headset_connected"), Some(0.0));
}

/// A dongle whose every poll takes a while, as on Windows, and never brings a
/// fresh answer.
struct SlowDongle(Arc<Mutex<u32>>);

impl HidIo for SlowDongle {
    fn write(&mut self, _data: &[u8]) -> DeviceResult<usize> {
        panic!("the dongles take feature reports")
    }

    fn read_timeout(&mut self, _buf: &mut [u8], _timeout_ms: i32) -> DeviceResult<usize> {
        Err(DeviceError::Timeout)
    }

    fn send_feature_report(&mut self, _data: &[u8]) -> DeviceResult<()> {
        Ok(())
    }

    fn get_feature_report(&mut self, _buf: &mut [u8]) -> DeviceResult<usize> {
        *self.0.lock().unwrap() += 1;
        std::thread::sleep(Duration::from_millis(5));
        Err(DeviceError::Timeout)
    }
}

#[test]
fn a_dongle_waits_for_an_answer_by_time_not_by_polls() {
    let polls = Arc::new(Mutex::new(0));
    // 200 polls at 100 µs: 20 ms.
    let timing = Timing {
        poll_every: Duration::from_micros(100),
        ..ZERO
    };
    let (clock, _) = manual_clock();
    dongle::Dongle::connect(SlowDongle(polls.clone()), false, meta(), timing, clock).unwrap();
    let polls = *polls.lock().unwrap();
    assert!((1..=5).contains(&polls), "{polls} polls");
}

#[test]
fn core_counts_the_headset_off_after_two_misses() {
    let mut r = DongleRig::new(false, Some(G20));
    r.dev.start().unwrap();
    r.sent();
    *r.fake.battery.lock().unwrap() = None;
    later(&r.time, Duration::from_secs(60));
    r.dev.keepalive().unwrap();
    assert_eq!(r.sent(), vec![battery_request()]);
    assert_eq!(sensor(&mut r.dev, "headset_connected"), Some(1.0), "one miss");
    later(&r.time, Duration::from_secs(1));
    r.dev.keepalive().unwrap();
    assert!(r.sent().is_empty(), "the retry waits 2 s");
    later(&r.time, Duration::from_secs(1));
    r.dev.keepalive().unwrap();
    assert_eq!(r.sent(), vec![battery_request()]);
    assert_eq!(sensor(&mut r.dev, "headset_connected"), Some(0.0));
    assert_eq!(r.dev.battery(), None);
}

#[test]
fn stinger_reports() {
    // G22.
    let mut r = DongleRig::new(true, Some(G19));
    r.dev.start().unwrap();
    r.sent();
    // Muted, then off within 700 ms: the mute is dropped.
    r.fake.io.push_reply(h("65 04"));
    r.dev.keepalive().unwrap();
    later(&r.time, Duration::from_millis(430));
    r.fake.io.push_reply(h("64 03"));
    r.dev.keepalive().unwrap();
    later(&r.time, Duration::from_millis(400));
    r.dev.keepalive().unwrap();
    assert_eq!(sensor(&mut r.dev, "mic_muted"), None);
    assert_eq!(sensor(&mut r.dev, "headset_connected"), Some(0.0));
    assert!(r.sent().is_empty());
    // On: the battery a second later; the bogus report after power-on is ignored.
    r.fake.io.push_reply(h("64 01"));
    r.fake.io.push_reply(h("01 7F 00 00 00"));
    r.dev.keepalive().unwrap();
    assert!(r.sent().is_empty());
    later(&r.time, Duration::from_secs(1));
    r.dev.keepalive().unwrap();
    assert_eq!(r.sent(), vec![battery_request()]);
    // Muted for 700 ms: muted. Unmuted: at once.
    r.fake.io.push_reply(h("65 04"));
    r.dev.keepalive().unwrap();
    assert_eq!(sensor(&mut r.dev, "mic_muted"), None);
    later(&r.time, Duration::from_millis(700));
    r.dev.keepalive().unwrap();
    assert_eq!(sensor(&mut r.dev, "mic_muted"), Some(1.0));
    r.fake.io.push_reply(h("65 00"));
    r.dev.keepalive().unwrap();
    assert_eq!(sensor(&mut r.dev, "mic_muted"), Some(0.0));
}

#[test]
fn dongle_answers_must_be_fresh() {
    let req = dongle_request(&DONGLE_BATTERY);
    assert!(dongle_fresh(&full(G19, 64), &req));
    assert!(!dongle_fresh(&full("FF 01 00", 64), &req), "already read");
    let other = full("FF 12 05 FE 00 04 00 00 00 05 03 FD 0F", 64);
    assert!(!dongle_fresh(&other, &req), "another request's");
    assert!(!dongle_fresh(&h(G20)[..12], &req), "too short");
    assert_eq!(dongle_headset_on(&full("FF 0A 05 FE 00 04 00 00 00 00 00 01", 64)), Some(true));
    assert_eq!(dongle_headset_on(&full("FF 0A 05 FE 00 04 00 00 00 00 00 03", 64)), Some(false));
}

#[test]
fn voltage_to_percent() {
    // G19 and G20.
    assert_eq!(percent_from_millivolts(4093, true), 90);
    assert_eq!(percent_from_millivolts(3702, false), 20);
    assert_eq!(percent_from_millivolts(3517, false), 0);
    assert_eq!(percent_from_millivolts(3000, false), 0);
    assert_eq!(percent_from_millivolts(4121, false), 100);
    assert_eq!(percent_from_millivolts(4500, true), 100);
    assert_eq!(percent_from_millivolts(3785, false), 50);
    assert_eq!(percent_from_millivolts(3400, true), 0);
}

#[test]
fn stinger_kernel_battery_sends_nothing() {
    let root = std::env::temp_dir().join(format!("candela-hyperx-cloud-{}", std::process::id()));
    let dir = root.join("hyperx_battery_0");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("capacity"), "55\n").unwrap();
    std::fs::write(dir.join("status"), "Charging\n").unwrap();
    let (clock, _) = manual_clock();
    let kernel = dongle::KernelBattery(root.clone());
    let mut d = dongle::Dongle::<MockIo>::with_kernel(kernel, meta(), clock);
    assert_eq!(d.battery(), Some(Battery { percent: 55, charging: true }));
    d.start().unwrap();
    d.keepalive().unwrap();
    d.refresh().unwrap();
    assert!(d.io.is_none());
    assert!(d.capabilities().notes.iter().any(|n| n.contains("hid-hyperx-stinger")));
    std::fs::remove_dir_all(&root).unwrap();
}

// ---------------------------------------------------------------------------
// The allow-list and the ids
// ---------------------------------------------------------------------------

#[test]
fn section_11_is_impossible_to_send() {
    let a = |head: &str| full(head, 64);
    let fresh = Some(&G5_BLOCK);
    // The EQ preset (byte 11), the mute (byte 0), the dial (byte 8), unknown bytes.
    for (i, v) in [(11, 0x01), (0, 0x01), (8, 0x80), (1, 0x00), (6, 0x01), (9, 0x00)] {
        let mut block = G5_BLOCK;
        block[i] = v;
        assert!(alpha2_allowed(&alpha2_block_write(&block), fresh).is_err(), "block byte {i}");
    }
    // A block not read just before, or invalid.
    assert!(alpha2_allowed(&alpha2_block_write(&G5_BLOCK), None).is_err());
    let mut bad = G5_BLOCK;
    bad[5] = 0x15;
    assert!(alpha2_allowed(&alpha2_block_write(&bad), fresh).is_err());
    bad = G5_BLOCK;
    bad[4] = 0x02;
    assert!(alpha2_allowed(&alpha2_block_write(&bad), fresh).is_err());
    let forbidden_a = [
        "66 02 01",
        "40 01 00 00 FF",
        "44 03 01 01 00 02",
        "44 04 00 00 FF 00 00",
        "42 02 02 00 06",
        "44 06 01 00 00",
        "20 04",
        "20 05",
        "22 07",
        "10 01",
        "10 02",
        "44 01 00 00",
        "44 02 02 00",
    ];
    for p in forbidden_a {
        assert!(alpha2_allowed(&a(p), fresh).is_err(), "{p}");
    }
    for cmd in (0x10..=0x15).chain(0xF0..=0xFF) {
        for sub in 0..=0xFF {
            assert!(alpha2_allowed(&full(&format!("{cmd:02X} {sub:02X}"), 64), fresh).is_err());
        }
    }
    // Ring page 1 with more than one LED, and read requests with a payload.
    assert!(alpha2_allowed(&a("44 02 01 00 01 02 03 04"), None).is_err());
    assert!(alpha2_allowed(&a("50 02 01"), None).is_err());
    assert!(alpha2_allowed(&h("52 01"), None).is_err(), "unpadded");

    // Alpha S: the 7.1 toggle, the equaliser, any other parameter, kind, target or module.
    for p in [
        "06 00 0D 00 9B 00 00 68 4A 8E 02",
        "06 00 0D 00 41 00 04 30 2B AE 00",
        "06 00 0D 00 41 00 05 30 2B AE 00",
        "06 00 01 00 9B 01 00 68 4A 8E 07",
        "06 00 01 00 9B 00 00 68 4A 8F 09",
    ] {
        assert!(alpha_s_allowed(&full(p, 62), true).is_err(), "{p}");
    }
    for param in 0..=0xFF_u8 {
        let ok = alpha_s_allowed(&alpha_s_request(param), true).is_ok();
        assert_eq!(ok, param == 0x09 || param == 0x07, "parameter {param:02x}");
    }

    // Cloud III: the save, levels outside C4 to FA, the colour read, other commands.
    for p in ["20 87 01", "20 87 02", "20 85 C3", "20 85 FB", "20 04 00", "20 86 02", "20 06 01"] {
        assert!(cloud3_allowed(&full(p, 62), true).is_err(), "{p}");
    }
    for cmd in 0..=0xFF_u8 {
        for v in 0..=0xFF_u8 {
            let ok = cloud3_allowed(&full(&format!("20 {cmd:02X} {v:02X}"), 62), true).is_ok();
            let want = match cmd {
                0x86 => v <= 1,
                0x85 => (0xC4..=0xFA).contains(&v),
                0x05 | 0x06 => v == 0,
                _ => false,
            };
            assert_eq!(ok, want, "20 {cmd:02x} {v:02x}");
        }
    }

    // Dongles: only the two requests, and the headset-on request only to the Stinger.
    assert!(dongle_allowed(&headset_on_request(), false).is_err());
    assert!(dongle_allowed(&headset_on_request(), true).is_ok());
    assert!(dongle_allowed(&battery_request(), false).is_ok());
    for i in 1..20 {
        let mut p = headset_on_request();
        p[i] ^= 0x01;
        assert!(dongle_allowed(&p, true).is_err(), "byte {i}");
    }
    let mut p = battery_request();
    p[20] = 1;
    assert!(dongle_allowed(&p, true).is_err());
}

#[test]
fn alpha2_allow_list_by_command() {
    // With an empty payload, only the three reads, the ring's pages and its show.
    for cmd in 0..=0xFF_u8 {
        for sub in 0..=0xFF_u8 {
            for tail in ["", " 00 00", " 01 00", " 02 00"] {
                let p = full(&format!("{cmd:02X} {sub:02X}{tail}"), 64);
                let ok = alpha2_allowed(&p, None).is_ok();
                let want = matches!(
                    (cmd, sub, tail),
                    (0x52, 0x01, "" | " 00 00")
                        | (0x50, 0x02, "" | " 00 00")
                        | (0x60, 0x02, "" | " 00 00")
                        | (0x44, 0x02, "" | " 00 00" | " 01 00")
                        | (0x44, 0x01, " 02 00")
                );
                assert_eq!(ok, want, "{p:02x?}");
            }
        }
    }
}

/// A device a rule opened as one of these headsets (its own ids aren't the entry's)
/// gets none of their settings: none offered, every set refused, and the allow-list
/// lets no setting out. What it reads and the Alpha 2's ring stay.
#[test]
fn a_device_a_rule_opens_gets_no_settings() {
    for e in SUPPORTED {
        let pid = e.pid.unwrap();
        assert!(own_ids(e.vid, pid, e), "{}", e.name);
        assert!(!own_ids(0x1234, 0x5678, e), "{}", e.name);
        assert!(!own_ids(e.vid, pid ^ 0x0001, e), "{}", e.name);
        assert!(!own_ids(e.vid ^ 0x0001, pid, e), "{}", e.name);
    }
    let ruled = || Meta {
        settings: false,
        ..meta()
    };
    let refused = |d: &mut dyn Device| {
        assert!(d.options().is_empty(), "{:?}", d.options());
        for (key, value) in [("sidetone", json!(true)), ("sidetone", json!(false)), ("sidetone_level", json!(5))] {
            assert!(d.set_option(key, &value).is_err(), "{key}");
        }
        assert!(d.capabilities().notes.iter().any(|n| n == NOTE_RULE));
    };

    // Alpha 2: the reads of its open, battery and readings, its ring; no block
    // written, even right after one was read.
    let mut r = BaseRig::with(BaseState::default(), ruled());
    assert_eq!(r.sent(), vec![a_req("52 01"), a_req("50 02"), a_req("60 02")]);
    r.dev.start().unwrap();
    refused(&mut r.dev);
    later(&r.time, Duration::from_secs(2));
    r.dev.keepalive().unwrap();
    assert!(r.sent().iter().all(|p| p[..2] != [0x60, 0x01]), "no block written");
    assert_eq!(r.dev.battery(), Some(Battery { percent: 64, charging: false }));
    assert_eq!(sensor(&mut r.dev, "chat_dial"), Some(-2.0));
    let colors = vec![Rgb::new(0xC0, 0x40, 0x00); 21];
    r.dev.write_frame(&colors).unwrap();
    assert_eq!(r.sent(), ring_frame(&colors).to_vec());
    let mut changed = G5_BLOCK;
    changed[BLOCK_LEVEL] = 15;
    r.dev.port.fresh = Some(G5_BLOCK);
    assert!(r.dev.port.send(&alpha2_block_write(&changed), false).is_err());
    assert!(r.sent().is_empty());
    // The headset's own ids: the same write goes out.
    let mut own = BaseRig::new(BaseState::default());
    own.sent();
    own.dev.port.fresh = Some(G5_BLOCK);
    own.dev.port.send(&alpha2_block_write(&changed), false).unwrap();
    assert_eq!(own.sent(), vec![alpha2_block_write(&changed)]);

    // Alpha S: its status, no toggle.
    let b = ControlBox::new(false);
    let (clock, _) = manual_clock();
    let mut d = alpha_s::AlphaS::connect(b.clone(), ruled(), ZERO, clock).unwrap();
    d.start().unwrap();
    refused(&mut d);
    d.keepalive().unwrap();
    assert!(b.io.writes().iter().all(|w| *w == alpha_s_request(ALPHA_S_STATUS)));
    assert_eq!(sensor(&mut d, "mic_muted"), Some(0.0));
    assert!(alpha_s_allowed(&alpha_s_request(ALPHA_S_TOGGLE_SIDETONE), false).is_err());
    assert!(alpha_s_allowed(&alpha_s_request(ALPHA_S_STATUS), false).is_ok());

    // Cloud III: no set goes out; the allow-list keeps its two reads only.
    let w = Wired {
        io: MockIo::new(),
        sidetone: 0,
        level: 0xD0,
    };
    let (clock, _) = manual_clock();
    let mut d = cloud3::Cloud3::connect(w.clone(), ruled(), ZERO, clock).unwrap();
    d.start().unwrap();
    refused(&mut d);
    d.keepalive().unwrap();
    assert_eq!(w.io.features(), vec![full("20 06 00", 62), full("20 05 00", 62)]);
    for cmd in 0..=0xFF_u8 {
        for v in 0..=0xFF_u8 {
            let p = full(&format!("20 {cmd:02X} {v:02X}"), 62);
            assert_eq!(cloud3_allowed(&p, false).is_ok(), matches!(cmd, 0x05 | 0x06) && v == 0, "20 {cmd:02x} {v:02x}");
        }
    }
}

#[test]
fn only_exact_ids_none_of_the_ports_and_none_named_only() {
    let ours: Vec<(u16, u16)> = SUPPORTED.iter().map(|e| (e.vid, e.pid.unwrap())).collect();
    assert!(SUPPORTED.iter().all(|e| e.pid.is_some() && e.experimental && e.driver == DRIVER));
    let others = crate::hyperx_headset::SUPPORTED.iter().chain(crate::hyperx::SUPPORTED);
    for e in others {
        let clash = ours.iter().any(|&(v, p)| v == e.vid && e.pid.is_none_or(|q| q == p));
        assert!(!clash, "{:04x}:{:?}", e.vid, e.pid);
    }
    // Section 2.2 and the crossed ids of section 2.1.
    let never = [
        (0x03F0, 0x0ABE),
        (0x03F0, 0x0BBE),
        (0x03F0, 0x0C91),
        (0x0951, 0x1740),
        (0x03F0, 0x0A8E),
        (0x03F0, 0x0FAE),
        (0x03F0, 0x03C0),
        (0x03F0, 0x06C1),
        (0x03F0, 0x0AC1),
        (0x03F0, 0x0BC1),
        (0x03F0, 0x0CC1),
        (0x03F0, 0x01C6),
        (0x03F0, 0x078A),
        (0x03F0, 0x039E),
        (0x0951, 0x1715),
        (0x0951, 0x1709),
        (0x03F0, 0x173F),
        (0x03F0, 0x1740),
        (0x03F0, 0x170B),
        (0x0951, 0x0A8E),
    ];
    for (v, p) in never {
        assert!(!ours.contains(&(v, p)), "{v:04x}:{p:04x}");
        assert_eq!(model_of(v, p), None, "{v:04x}:{p:04x}");
    }
    for &(v, p) in &ours {
        assert!(model_of(v, p).is_some());
    }
}

#[test]
fn interfaces_as_the_description_names_them() {
    let find = |pid: u16| SUPPORTED.iter().find(|e| e.pid == Some(pid)).unwrap();
    let alpha2 = find(0x08BE);
    let iface = |n: i32, page: u16, usage: u16| {
        crate::Interface::new(alpha2.vid, 0x08BE, n, page, usage, "x")
    };
    assert!(alpha2.matches_interface(&iface(2, 0xFF13, 0xFF00)));
    assert!(!alpha2.matches_interface(&iface(0, 0xFF13, 0xFF00)), "never interface 0");
    let wired = find(0x03CC);
    let w = |page: u16| crate::Interface::new(0x03F0, 0x03CC, 3, page, 0x0001, "x");
    assert!(wired.matches_interface(&w(0x01C0)));
    assert!(!wired.matches_interface(&w(0x000C)), "only with the 01C0:0001 collection");
    let stinger = find(0x170B);
    let s = |path: &str| crate::Interface::new(0x0951, 0x170B, 3, 0xFF00, 0x0001, path);
    assert!(stinger.matches_interface(&s(r"\\?\hid#vid_0951&pid_170b&mi_03&col03#x")));
    assert!(!stinger.matches_interface(&s(r"\\?\hid#vid_0951&pid_170b&mi_03&col01#x")));
    assert!(stinger.matches_interface(&s("/dev/hidraw4")));
}
