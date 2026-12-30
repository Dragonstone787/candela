//! The driver against a simulated controller that answers as the research note's
//! captures do, refuses reads outside software mode, and checks every report
//! against the whitelist.

use super::*;
use protocol::cmd;
use std::collections::VecDeque;
use std::sync::Mutex;

const NO_WAIT: Timing = Timing {
    settle: Duration::ZERO,
    first_frame: Duration::ZERO,
    retry: Duration::ZERO,
    ring_reads: [Duration::ZERO; 2],
    after_write: Duration::ZERO,
};

/// What the simulated controller holds and what it was sent.
struct HubState {
    out_len: usize,
    mode: u8,
    /// The endpoint open on handle 0 and handle 1.
    open: [Option<u8>; 2],
    /// Per LED channel: (state, LEDs).
    detect: Vec<(u16, u16)>,
    /// What the first reads of the LED detection answer instead of `detect`, one each.
    detect_first: VecDeque<Vec<(u16, u16)>>,
    /// Channel 0 reads (2, this) once its port type is set to the pump head by a
    /// write (until then, `detect` or `detect_first` say).
    ring_after_setup: Option<u16>,
    /// Reads of the LED detection so far.
    detect_reads: usize,
    /// Properties 57 (pump version) and 65 (pump port); `None` unsupported.
    pump_version: Option<u32>,
    pump_port: Option<u32>,
    fans: Vec<u8>,
    rpm: Vec<u16>,
    /// Tenths of a degree; `None` absent.
    temps: Vec<Option<i16>>,
    types: Vec<Vec<u8>>,
    counts: Vec<u16>,
    radiator: u16,
    // What was sent.
    payloads: Vec<Vec<u8>>,
    type_writes: Vec<Vec<Vec<u8>>>,
    applies: usize,
    speed_writes: Vec<Vec<(u8, u8)>>,
    frames: Vec<Vec<u8>>,
    /// A colour frame being put together: its length and what came so far.
    partial: Option<(usize, Vec<u8>)>,
    /// A notice (a report not starting with `00`) before every answer.
    notices: bool,
    /// Nothing is heard or answered.
    silent: bool,
    /// Closing the colour stream isn't answered.
    close_fails: bool,
    /// The next speeds arrive, and the write reports an error all the same.
    speeds_fail: bool,
    /// Hand-backs (hardware mode) still to be answered with status 03, the mode kept.
    hand_backs_refused: usize,
    /// Speed writes still to be answered with status 03, nothing set.
    speeds_refused: usize,
    /// Reads of these endpoints are answered with status 03.
    refused_reads: Vec<u8>,
    replies: VecDeque<Vec<u8>>,
}

impl HubState {
    fn new(out_len: usize) -> Self {
        Self {
            out_len,
            mode: 1,
            open: [None, None],
            detect: vec![(3, 0); 7],
            detect_first: VecDeque::new(),
            ring_after_setup: None,
            detect_reads: 0,
            pump_version: None,
            pump_port: None,
            fans: vec![1; 7],
            rpm: vec![0; 7],
            temps: vec![None, None],
            types: vec![Vec::new(); 7],
            counts: vec![0; 7],
            radiator: 0,
            payloads: Vec::new(),
            type_writes: Vec::new(),
            applies: 0,
            speed_writes: Vec::new(),
            frames: Vec::new(),
            partial: None,
            notices: false,
            silent: false,
            close_fails: false,
            speeds_fail: false,
            hand_backs_refused: 0,
            speeds_refused: 0,
            refused_reads: Vec::new(),
            replies: VecDeque::new(),
        }
    }

    fn data(&mut self, endpoint: u8) -> Option<([u8; 2], Vec<u8>)> {
        let count = |n: usize| u8::try_from(n).unwrap();
        Some(match endpoint {
            ep::LED_DETECT => {
                self.detect_reads += 1;
                let mut detect = self.detect_first.pop_front().unwrap_or_else(|| self.detect.clone());
                if let Some(n) = self.ring_after_setup
                    && self.types.first().is_some_and(|t| t == &[PUMP_TYPE])
                    && !self.type_writes.is_empty()
                {
                    detect[0] = (2, n);
                }
                let mut d = vec![count(detect.len())];
                for &(state, leds) in &detect {
                    d.extend(state.to_le_bytes());
                    d.extend(leds.to_le_bytes());
                }
                (data_type::LED_DETECT, d)
            }
            ep::FAN_STATES => {
                let mut d = vec![count(self.fans.len())];
                d.extend(&self.fans);
                (data_type::FAN_STATES, d)
            }
            ep::SPEEDS => {
                let mut d = vec![count(self.rpm.len())];
                for r in &self.rpm {
                    d.extend(r.to_le_bytes());
                }
                (data_type::SPEEDS, d)
            }
            ep::TEMPERATURES => {
                let mut d = vec![count(self.temps.len())];
                for t in &self.temps {
                    d.push(u8::from(t.is_none()));
                    d.extend(t.unwrap_or(0).to_le_bytes());
                }
                (data_type::TEMPERATURES, d)
            }
            ep::LED_TYPES => {
                let mut d = vec![count(self.types.len())];
                for t in &self.types {
                    d.extend(protocol::led_entry(t));
                }
                (data_type::LED_TYPES, d)
            }
            ep::LED_COUNTS => {
                let mut d = vec![count(self.counts.len())];
                for c in &self.counts {
                    d.extend(c.to_le_bytes());
                }
                (data_type::LED_COUNTS, d)
            }
            _ => return None,
        })
    }

    /// Collects colour bytes; a frame is done when its length is reached.
    fn collect(&mut self, bytes: &[u8]) {
        if let Some((len, got)) = &mut self.partial {
            let take = (*len - got.len()).min(bytes.len());
            got.extend_from_slice(&bytes[..take]);
            if got.len() == *len {
                let (_, frame) = self.partial.take().unwrap();
                self.frames.push(frame);
            }
        }
    }

    /// Answers one command (payload, no report id).
    fn answer(&mut self, p: &[u8]) -> Vec<u8> {
        let (command, ok) = (p[1], vec![0x00, p[1], protocol::OK]);
        let refused = vec![0x00, p[1], 0x03];
        match command {
            cmd::GET_PROPERTY => {
                let v: [u8; 4] = match p[2] {
                    protocol::prop::MODE => [self.mode, 0, 0, 0],
                    protocol::prop::FIRMWARE => [2, 11, 221, 0],
                    protocol::prop::RADIATOR => {
                        let r = self.radiator.to_le_bytes();
                        [r[0], r[1], 0, 0]
                    }
                    protocol::prop::PUMP_VERSION if self.pump_version.is_some() => self.pump_version.unwrap().to_le_bytes(),
                    protocol::prop::PUMP_PORT if self.pump_port.is_some() => self.pump_port.unwrap().to_le_bytes(),
                    // Section 4.5: not supported, with the filler value.
                    _ => return vec![0x00, p[1], 0x05, 0xA5, 0xA5, 0xA5, 0xA5],
                };
                [&ok[..], &v[..]].concat()
            }
            cmd::SET_PROPERTY => {
                if p[4] == 1 && self.hand_backs_refused > 0 {
                    self.hand_backs_refused -= 1;
                    return refused;
                }
                self.mode = p[4];
                if self.mode == 1 {
                    self.open = [None, None];
                }
                ok
            }
            cmd::OPEN => {
                let h = usize::from(p[2]);
                if self.mode != 2 || self.open[h].is_some() {
                    return refused;
                }
                self.open[h] = Some(p[3]);
                ok
            }
            cmd::CLOSE => {
                self.open[usize::from(p[3])] = None;
                ok
            }
            cmd::READ => {
                let Some(e) = self.open[1].filter(|_| self.mode == 2) else { return refused };
                if self.refused_reads.contains(&e) {
                    return refused;
                }
                match self.data(e) {
                    Some((t, d)) => [&ok[..], &t[..], &d[..]].concat(),
                    None => refused,
                }
            }
            cmd::WRITE => {
                let h = usize::from(p[2]);
                if self.mode != 2 || self.open[h].is_none() {
                    return refused;
                }
                let len = usize::from(u16::from_le_bytes([p[3], p[4]])) - 2;
                let dtype = [p[7], p[8]];
                let data = &p[9..];
                if h == 0 {
                    assert_eq!(dtype, data_type::COLOURS);
                    self.partial = Some((len, Vec::new()));
                    self.collect(data);
                } else if dtype == data_type::SET_SPEEDS {
                    if self.speeds_refused > 0 {
                        self.speeds_refused -= 1;
                        return refused;
                    }
                    let k = usize::from(data[0]);
                    let sets = (0..k).map(|i| (data[1 + 4 * i], data[3 + 4 * i])).collect();
                    self.speed_writes.push(sets);
                } else if dtype == data_type::LED_TYPES {
                    let types = protocol::parse_led_types(&data[..len]).unwrap();
                    self.types = types.clone();
                    self.type_writes.push(types);
                }
                ok
            }
            cmd::WRITE_MORE => {
                self.collect(&p[3..]);
                ok
            }
            cmd::APPLY => {
                self.applies += 1;
                ok
            }
            _ => vec![0x00, p[1], 0x01],
        }
    }
}

struct FakeCore(Arc<Mutex<HubState>>);

impl HidIo for FakeCore {
    fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
        let mut s = self.0.lock().unwrap();
        assert_eq!(data.len(), s.out_len + 1, "reports are padded to the output length");
        assert_eq!(data[0], 0x00, "no report id");
        let p = &data[1..];
        assert!(protocol::allowed(p), "sent {:02x?}", &p[..p.len().min(10)]);
        s.payloads.push(p.to_vec());
        if s.silent || (s.close_fails && p[..4] == protocol::close(protocol::COLOURS_HANDLE)) {
            return Ok(data.len());
        }
        let sent = s.speed_writes.len();
        let mut reply = s.answer(p);
        if s.speed_writes.len() > sent && std::mem::take(&mut s.speeds_fail) {
            return Err(DeviceError::Io("the write failed".into()));
        }
        reply.resize(s.out_len, 0);
        if s.notices {
            let mut notice = vec![0xF0, 0x01, 0x02];
            notice.resize(s.out_len, 0);
            s.replies.push_back(notice);
        }
        s.replies.push_back(reply);
        Ok(data.len())
    }

    fn read_timeout(&mut self, buf: &mut [u8], _timeout_ms: i32) -> DeviceResult<usize> {
        let mut s = self.0.lock().unwrap();
        match s.replies.pop_front() {
            Some(r) => {
                let n = r.len().min(buf.len());
                buf[..n].copy_from_slice(&r[..n]);
                Ok(n)
            }
            None => Err(DeviceError::Timeout),
        }
    }

    fn send_feature_report(&mut self, _data: &[u8]) -> DeviceResult<()> {
        Err(DeviceError::Unsupported("feature reports".into()))
    }

    fn get_feature_report(&mut self, _buf: &mut [u8]) -> DeviceResult<usize> {
        Err(DeviceError::Unsupported("feature reports".into()))
    }
}

fn info(name: &str) -> DeviceInfo {
    DeviceInfo {
        id: "corsair_commander_core:test".into(),
        name: name.into(),
        vendor: VENDOR.into(),
        kind: DeviceKind::Fan,
        driver: DRIVER.into(),
        location: "fake".into(),
        serial: None,
        firmware: None,
        product: None,
    }
}

/// A COMMANDER CORE as iCUE leaves it: an H150i ELITE CAPELLIX (29 LEDs, 360 mm),
/// QL fans on RGB ports 1 and 2 and an 8-LED fan on port 3, the pump and three fans
/// on their headers, the LED port types set to match.
fn icue_core(out_len: usize) -> HubState {
    let mut s = HubState::new(out_len);
    s.detect = vec![(2, 29), (2, 34), (2, 34), (2, 8), (3, 0), (3, 0), (3, 0)];
    s.fans = vec![7, 7, 7, 7, 1, 1, 1];
    s.rpm = vec![2356, 846, 827, 900, 0, 0, 0];
    s.temps = vec![Some(331), None];
    s.types = vec![vec![PUMP_TYPE], vec![6], vec![6], vec![5], vec![], vec![], vec![]];
    s.radiator = 360;
    s
}

fn connect(pid: u16, state: HubState) -> (Result<Core<FakeCore>, String>, Arc<Mutex<HubState>>) {
    let out_len = state.out_len;
    let shared = Arc::new(Mutex::new(state));
    let product = product_for(pid).unwrap();
    let core = Core::connect(
        FakeCore(Arc::clone(&shared)),
        product,
        info(SUPPORTED.iter().find(|s| s.pid == Some(pid)).unwrap().name),
        out_len,
        Guard::none(),
        NO_WAIT,
        Arc::new(ComponentSet::with_builtins()),
    );
    (core, shared)
}

fn open(pid: u16, state: HubState) -> (Core<FakeCore>, Arc<Mutex<HubState>>) {
    let (core, shared) = connect(pid, state);
    (core.expect("opens"), shared)
}

fn zones(core: &Core<FakeCore>) -> Vec<(String, usize)> {
    core.zones().iter().map(|z| (z.name.clone(), z.led_count)).collect()
}

#[test]
fn opening_reads_what_is_plugged_in_and_leaves_icues_port_types() {
    let (core, hub) = open(PID_CORE, icue_core(96));
    assert_eq!(
        zones(&core),
        [
            ("Pump · H150i ELITE CAPELLIX pump head".to_string(), 29),
            ("Fan 1 · QL120 RGB".to_string(), 34),
            ("Fan 2 · QL120 RGB".to_string(), 34),
            ("Fan 3 · RGB ELITE fan 120 (8 LEDs)".to_string(), 8),
        ]
    );
    assert_eq!(core.info.firmware.as_deref(), Some("2.11.221"));
    assert_eq!(core.info.kind, DeviceKind::Cooler);
    let h = hub.lock().unwrap();
    assert_eq!(h.mode, 2, "reading needs software mode");
    assert!(h.type_writes.is_empty() && h.applies == 0, "the port types already match");
    // The two QL fans make a row; the drawing is the controller's.
    let d = core.drawing().unwrap();
    assert_eq!(d.product.id, catalog::COMMANDER_CORE);
    assert!(d.groups.iter().any(|g| g.name == "QL120 RGB · fans 1–2"));
    let channels: Vec<String> = core.fan_channels().iter().map(|c| c.id.clone()).collect();
    assert_eq!(channels, ["pump", "fan1", "fan2", "fan3"]);
}

#[test]
fn port_types_that_dont_match_are_rewritten_once() {
    // OpenRGB's table (every fan port a QL), with an LL fan on port 1 and nothing else.
    let mut s = icue_core(64);
    s.detect = vec![(2, 29), (2, 16), (3, 0), (3, 0), (3, 0), (3, 0), (3, 0)];
    s.types = vec![vec![PUMP_TYPE], vec![6], vec![6], vec![6], vec![6], vec![6], vec![6]];
    let (core, hub) = open(PID_CORE, s);
    {
        let h = hub.lock().unwrap();
        assert_eq!(h.type_writes, [vec![vec![PUMP_TYPE], vec![2], vec![], vec![], vec![], vec![], vec![]]]);
        assert_eq!(h.applies, 1);
    }
    assert_eq!(zones(&core)[1], ("Fan 1 · LL120 RGB".to_string(), 16));
    assert!(core.capabilities().notes.iter().any(|n| n.contains("LED port types")));
    drop(core);
    // Opened again, the table matches: nothing is written.
    let state = std::mem::replace(&mut *hub.lock().unwrap(), HubState::new(64));
    let (_again, hub) = open(PID_CORE, HubState { type_writes: Vec::new(), applies: 0, payloads: Vec::new(), ..state });
    assert!(hub.lock().unwrap().type_writes.is_empty());
}

#[test]
fn a_device_no_fan_type_has_stays_dark_and_is_noted() {
    let mut s = icue_core(96);
    s.detect[4] = (2, 6);
    let (core, hub) = open(PID_CORE, s);
    assert!(zones(&core).iter().all(|(n, _)| !n.starts_with("Fan 4")));
    assert!(core.plan.notes.iter().any(|n| n.contains("RGB port 4 has 6 LEDs")));
    assert!(hub.lock().unwrap().type_writes.is_empty(), "nothing to write for it");
    // A count without a layout but with a type gets a plain ring.
    let mut s = icue_core(96);
    s.detect[4] = (2, 10);
    s.types[4] = vec![1];
    let (core, _) = open(PID_CORE, s);
    assert!(zones(&core).iter().any(|(n, c)| n.starts_with("Fan 4 · ") && *c == 10));
}

#[test]
fn frames_are_cut_to_the_report_length_and_resent_when_due() {
    let (mut core, hub) = open(PID_CORE, icue_core(64));
    core.start().unwrap();
    let leds = core.total_leds();
    assert_eq!(leds, 29 + 34 + 34 + 8);
    {
        let h = hub.lock().unwrap();
        assert_eq!(h.frames, [vec![0u8; 3 * leds]], "a black first frame");
        assert_eq!(h.open[0], Some(ep::COLOURS), "the colour stream stays open");
        assert!(h.payloads.iter().all(|p| p.len() == 64));
    }
    let colors: Vec<Rgb> = (0..leds).map(|i| Rgb::new(i as u8, 2, 3)).collect();
    core.write_frame(&colors).unwrap();
    let want: Vec<u8> = colors.iter().flat_map(|c| [c.r, c.g, c.b]).collect();
    assert_eq!(hub.lock().unwrap().frames.last(), Some(&want));
    // The same frame again: nothing, until it is due again.
    let sent = hub.lock().unwrap().frames.len();
    core.write_frame(&colors).unwrap();
    assert_eq!(hub.lock().unwrap().frames.len(), sent);
    if let Some((_, at)) = &mut core.shown {
        *at = Instant::now().checked_sub(REFRESH).unwrap();
    }
    core.keepalive().unwrap();
    assert_eq!(hub.lock().unwrap().frames.len(), sent + 1, "sent again after {REFRESH:?}");
    assert!(core.write_frame(&colors[1..]).is_err(), "wrong length");
}

#[test]
fn every_header_gets_a_speed_with_the_floors_kept() {
    let (mut core, hub) = open(PID_CORE, icue_core(96));
    core.start().unwrap();
    // 33.1 °C coolant, fan control not heard yet: the pump full, fans at 50 %,
    // empty headers at 50 % too.
    let first = hub.lock().unwrap().speed_writes.last().cloned().unwrap();
    assert_eq!(first, [(0, 100), (1, 50), (2, 50), (3, 50), (4, 50), (5, 50), (6, 50)]);
    core.set_fan("pump", FanSet::Duty(10.0)).unwrap();
    core.set_fan("fan2", FanSet::Duty(5.0)).unwrap();
    core.set_fan("fan3", FanSet::Duty(85.0)).unwrap();
    let last = hub.lock().unwrap().speed_writes.last().cloned().unwrap();
    assert_eq!(last, [(0, 60), (1, 50), (2, 20), (3, 85), (4, 50), (5, 50), (6, 50)]);
    assert!(core.set_fan("fan5", FanSet::Duty(50.0)).is_err(), "no fan on header 5");
    // Released: back to the default.
    core.set_fan("fan3", FanSet::Release).unwrap();
    assert_eq!(hub.lock().unwrap().speed_writes.last().unwrap()[3], (3, 50));
    let readings = core.fan_readings();
    assert_eq!(readings[0].rpm, Some(2356));
    assert_eq!(readings[0].duty, Some(60.0));
}

/// Speeds whose write reports an error may have arrived: the ones from before go
/// out again when they are wanted again.
#[test]
fn after_a_failed_write_the_old_speeds_go_out_again() {
    let (mut core, hub) = open(PID_CORE, icue_core(96));
    core.start().unwrap();
    core.set_fan("fan2", FanSet::Duty(80.0)).unwrap();
    hub.lock().unwrap().speeds_fail = true;
    assert!(core.set_fan("fan2", FanSet::Duty(30.0)).is_err());
    assert_eq!(hub.lock().unwrap().speed_writes.last().unwrap()[2], (2, 30));
    core.set_fan("fan2", FanSet::Duty(80.0)).unwrap();
    assert_eq!(hub.lock().unwrap().speed_writes.last().unwrap()[2], (2, 80));
    let n = hub.lock().unwrap().speed_writes.len();
    core.set_fan("fan2", FanSet::Duty(80.0)).unwrap();
    assert_eq!(hub.lock().unwrap().speed_writes.len(), n, "once is enough");
}

#[test]
fn a_stopped_pump_reads_0_rpm_not_nothing() {
    let mut s = icue_core(96);
    s.rpm[0] = 0;
    s.rpm[2] = 14;
    let (mut core, _hub) = open(PID_CORE, s);
    core.start().unwrap();
    let rpm = |core: &mut Core<FakeCore>, id: &str| {
        core.fan_readings()
            .into_iter()
            .find(|r| r.channel == id)
            .unwrap()
            .rpm
    };
    assert_eq!(rpm(&mut core, "pump"), Some(0), "the stall checks see it");
    assert_eq!(
        rpm(&mut core, "fan2"),
        Some(0),
        "noise under 20 rpm is stopped"
    );
    assert_eq!(rpm(&mut core, "fan1"), Some(846));
    // Readings that went stale are none at all.
    core.read_at = Instant::now().checked_sub(STALE_READINGS);
    core.polled = Some(Instant::now());
    assert_eq!(rpm(&mut core, "pump"), None);
}

#[test]
fn hot_coolant_raises_the_defaults() {
    let mut s = icue_core(96);
    s.temps = vec![Some(475), Some(301)];
    let (mut core, hub) = open(PID_CORE, s);
    core.start().unwrap();
    // Fan control speaks (a header back to the default): the pump's default too.
    core.set_fan("fan1", FanSet::Release).unwrap();
    let sets = hub.lock().unwrap().speed_writes.last().cloned().unwrap();
    assert_eq!(sets[0], (0, 88), "75 % at 45 °C to 100 % at 50 °C");
    assert_eq!(sets[1], (1, 100), "fans full from 45 °C");
    let sensors = core.sensor_readings();
    let ids: Vec<&str> = sensors.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(ids, ["corsair_commander_core:test/coolant", "corsair_commander_core:test/probe"]);
    assert_eq!(sensors[0].value, 47.5);
    assert_eq!(default_duty(true, None), 75.0);
    assert_eq!(default_duty(false, Some(20.0)), 50.0);
}

#[test]
fn the_xt_has_no_pump_and_keeps_its_3pin_port() {
    let mut s = HubState::new(384);
    s.detect = vec![(0, 0), (2, 16), (2, 16), (2, 16), (3, 0), (3, 0), (3, 0)];
    s.fans = vec![7, 7, 7, 1, 1, 1];
    s.rpm = vec![900, 910, 920, 0, 0, 0];
    s.temps = vec![Some(301), None];
    // iCUE set a 40-LED strip up on the 3-pin port.
    s.types = vec![vec![1], vec![2], vec![2], vec![2], vec![], vec![], vec![]];
    s.counts = vec![40, 0, 0, 0, 0, 0, 0];
    let (mut core, hub) = open(PID_CORE_XT, s);
    assert_eq!(
        zones(&core),
        [
            ("RGB port".to_string(), 40),
            ("Fan 1 · LL120 RGB".to_string(), 16),
            ("Fan 2 · LL120 RGB".to_string(), 16),
            ("Fan 3 · LL120 RGB".to_string(), 16),
        ]
    );
    assert!(hub.lock().unwrap().type_writes.is_empty());
    assert_eq!(core.info.kind, DeviceKind::Fan);
    let channels: Vec<String> = core.fan_channels().iter().map(|c| c.id.clone()).collect();
    assert_eq!(channels, ["fan1", "fan2", "fan3"], "no pump; header 1 is channel 0");
    core.start().unwrap();
    let sets = hub.lock().unwrap().speed_writes.last().cloned().unwrap();
    assert_eq!(sets.len(), 6);
    assert_eq!(sets[0], (0, 50));
    let sensors = core.sensor_readings();
    assert_eq!(sensors.len(), 1);
    assert_eq!(sensors[0].label, "Temperature probe 1");

    // A type Candela doesn't know on the 3-pin port, with no count: it is left as
    // iCUE set it, and nothing is lit (every fan after it would be off by its LEDs).
    let mut s = HubState::new(384);
    s.detect = vec![(0, 0), (2, 16), (3, 0), (3, 0), (3, 0), (3, 0), (3, 0)];
    s.fans = vec![7, 1, 1, 1, 1, 1];
    s.types = vec![vec![0x09], vec![2], vec![], vec![], vec![], vec![], vec![]];
    let (core, hub) = open(PID_CORE_XT, s);
    assert!(hub.lock().unwrap().type_writes.is_empty(), "the 3-pin port is never rewritten");
    assert!(zones(&core).is_empty());
    assert!(core.plan.notes.iter().any(|n| n.contains("doesn't know")));
    // With a count set (a 5000T's case lighting, 160 LEDs), it is lit by that count.
    let mut s = HubState::new(384);
    s.detect = vec![(2, 160), (2, 16), (3, 0), (3, 0), (3, 0), (3, 0), (3, 0)];
    s.fans = vec![7, 1, 1, 1, 1, 1];
    s.types = vec![vec![0x09], vec![2], vec![], vec![], vec![], vec![], vec![]];
    s.counts = vec![160, 0, 0, 0, 0, 0, 0];
    let (core, hub) = open(PID_CORE_XT, s);
    assert!(hub.lock().unwrap().type_writes.is_empty());
    assert_eq!(zones(&core), [("RGB port".to_string(), 160), ("Fan 1 · LL120 RGB".to_string(), 16)]);
}

#[test]
fn a_ports_layout_can_be_the_140_mm_fan() {
    let (mut core, _) = open(PID_CORE, icue_core(96));
    let options = core.options();
    let keys: Vec<&str> = options.iter().map(|o| o.key.as_str()).collect();
    assert!(keys.contains(&"layout_port1") && keys.contains(&"layout_port2"));
    let o = options.iter().find(|o| o.key == "layout_port1").unwrap();
    assert_eq!(o.group.as_deref(), Some(OPTION_GROUP_LAYOUT));
    core.set_option("layout_port1", &serde_json::json!("QL140 RGB")).unwrap();
    assert_eq!(zones(&core)[1].0, "Fan 1 · QL140 RGB");
    assert_eq!(zones(&core)[2].0, "Fan 2 · QL120 RGB", "only that port");
    assert!(core.set_option("layout_port1", &serde_json::json!("LL120 RGB")).is_err(), "not a choice");
}

#[test]
fn a_refused_read_takes_the_controller_again() {
    let (mut core, hub) = open(PID_CORE, icue_core(96));
    core.start().unwrap();
    // It fell back to hardware mode on its own.
    hub.lock().unwrap().mode = 1;
    hub.lock().unwrap().open = [None, None];
    core.polled = None;
    assert!(core.keepalive().is_err(), "the read is refused");
    assert!(!core.software);
    core.retake_at = None;
    let colors = vec![Rgb::new(9, 9, 9); core.total_leds()];
    core.write_frame(&colors).unwrap();
    let h = hub.lock().unwrap();
    assert_eq!(h.mode, 2, "taken again");
    assert_eq!(h.open[0], Some(ep::COLOURS));
    assert_eq!(h.frames.last().unwrap()[0], 9);
}

#[test]
fn notices_between_answers_are_skipped() {
    let mut s = icue_core(96);
    s.notices = true;
    let (mut core, hub) = open(PID_CORE, s);
    core.start().unwrap();
    assert_eq!(zones(&core).len(), 4);
    assert!(!hub.lock().unwrap().speed_writes.is_empty());
}

#[test]
fn stop_and_drop_hand_it_back() {
    let (mut core, hub) = open(PID_CORE, icue_core(96));
    core.start().unwrap();
    core.stop().unwrap();
    {
        let h = hub.lock().unwrap();
        assert_eq!(h.mode, 1);
        let n = h.payloads.len();
        assert_eq!(h.payloads[n - 2][..4], protocol::close(protocol::COLOURS_HANDLE));
        assert_eq!(h.payloads[n - 1][..5], protocol::HARDWARE_MODE);
    }
    drop(core);
    // Opened (software mode) but never started: dropping hands it back.
    let (core, hub) = open(PID_CORE, icue_core(96));
    assert_eq!(hub.lock().unwrap().mode, 2);
    drop(core);
    assert_eq!(hub.lock().unwrap().mode, 1);
}

#[test]
fn a_controller_that_never_answers_is_not_opened() {
    let s = icue_core(96);
    let shared = Arc::new(Mutex::new(s));
    struct Silent;
    impl HidIo for Silent {
        fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
            Ok(data.len())
        }
        fn read_timeout(&mut self, _buf: &mut [u8], _timeout_ms: i32) -> DeviceResult<usize> {
            Err(DeviceError::Timeout)
        }
        fn send_feature_report(&mut self, _data: &[u8]) -> DeviceResult<()> {
            Ok(())
        }
        fn get_feature_report(&mut self, _buf: &mut [u8]) -> DeviceResult<usize> {
            Ok(0)
        }
    }
    let r = Core::connect(Silent, product_for(PID_CORE).unwrap(), info("x"), 96, Guard::none(), NO_WAIT, Arc::new(ComponentSet::with_builtins()));
    assert!(r.is_err());
    drop(shared);
}

#[test]
fn products_and_fallback_report_lengths() {
    assert_eq!(SUPPORTED.len(), 4);
    assert_eq!(product_for(PID_DUO).unwrap().fallback_out_len(), 64);
    for s in SUPPORTED {
        assert!(product_for(s.pid.unwrap()).is_some());
        assert_eq!((s.interface, s.usage_page, s.usage), (Some(0), Some(0xFF42), Some(0x01)));
    }
    assert_eq!(product_for(PID_CORE_2022).unwrap().fallback_out_len(), 64);
    assert_eq!(product_for(PID_CORE_XT).unwrap().fallback_out_len(), 384);
    assert_eq!(product_for(PID_CORE).unwrap().fallback_out_len(), 96);
    assert_eq!(aio_model(Some(360)), Some("H150i"));
    assert_eq!(aio_model(Some(123)), None);
}

/// A COMMANDER DUO (section 4.4 of `docs/protocols/corsair-coolers-psu.md`): a fan
/// on header 1, nothing on header 2, a probe on 1, LEDs on both ARGB ports.
fn duo() -> HubState {
    let mut s = HubState::new(64);
    s.detect = vec![(2, 8), (2, 16)];
    s.fans = vec![0x03, 0x01];
    s.rpm = vec![1150, 0];
    s.temps = vec![Some(285), None];
    s.types = vec![Vec::new(); 2];
    s.counts = vec![0; 2];
    s
}

#[test]
fn the_duo_drives_its_fans_and_sends_no_colours_until_they_are_chosen() {
    let (mut core, shared) = open(PID_DUO, duo());
    assert_eq!(zones(&core), [("ARGB port 1".to_string(), 8), ("ARGB port 2".to_string(), 16)]);
    assert_eq!(core.info().kind, DeviceKind::Fan);
    let caps = core.capabilities();
    assert_eq!(caps.output, Capabilities::live(20.0).output);
    let dark = vec![Rgb::new(9, 9, 9); 24];
    assert_eq!(caps.keepalive_ms, Some(2000));
    assert!(caps.notes.iter().any(|n| n.contains("ARGB")));
    let ids: Vec<String> = core.fan_channels().into_iter().map(|c| c.id).collect();
    assert_eq!(ids, ["fan1"]);
    // Opening it read what is connected and handed it straight back; until fan
    // control manages one of its fans it is left alone, and not read.
    {
        let s = shared.lock().unwrap();
        assert_eq!(s.mode, 1, "back to what is stored in it");
        assert!(s.speed_writes.is_empty());
    }
    core.start().unwrap();
    core.write_frame(&dark).unwrap();
    core.keepalive().unwrap();
    assert_eq!(core.fan_readings()[0].rpm, None);
    assert!(core.sensor_readings().is_empty());
    {
        let s = shared.lock().unwrap();
        assert_eq!(s.mode, 1, "still left alone");
        assert!(s.speed_writes.is_empty());
    }
    // Fan control manages its fan: it is taken.
    core.set_fan("fan1", FanSet::Duty(70.0)).unwrap();
    assert_eq!(shared.lock().unwrap().mode, 2);
    core.write_frame(&dark).unwrap();
    core.keepalive().unwrap();
    {
        let s = shared.lock().unwrap();
        // Nothing of the LED port setup or the colour stream, not even a read of
        // the port setup.
        assert!(s.payloads.iter().all(|p| !protocol::port_setup_command(p) && !protocol::colour_command(p)), "{:02x?}", s.payloads);
        assert!(s.type_writes.is_empty() && s.applies == 0 && s.frames.is_empty());
        // Both headers in every speed write: the user's duty, else 50 %.
        assert_eq!(s.speed_writes.last().unwrap(), &vec![(0, 70), (1, 50)]);
    }
    let sensors = core.sensor_readings();
    assert_eq!(sensors.len(), 1);
    assert_eq!((sensors[0].label.as_str(), sensors[0].value), ("Temperature probe 1", 28.5));
    assert_eq!(core.fan_readings()[0].rpm, Some(1150));
    // Letting go of its last managed fan hands it back: hardware mode, no colour
    // stream to close, and nothing more until a fan is managed again.
    core.set_fan("fan1", FanSet::Release).unwrap();
    let writes = {
        let s = shared.lock().unwrap();
        assert_eq!(s.mode, 1);
        s.speed_writes.len()
    };
    core.keepalive().unwrap();
    core.set_fan("fan1", FanSet::Duty(40.0)).unwrap();
    {
        let s = shared.lock().unwrap();
        assert_eq!(s.mode, 2, "taken again");
        assert_eq!(s.speed_writes.len(), writes + 1);
        assert_eq!(s.speed_writes.last().unwrap(), &vec![(0, 40), (1, 50)]);
    }
    // Stopping hands it back.
    core.stop().unwrap();
    let s = shared.lock().unwrap();
    assert_eq!(s.mode, 1);
    assert!(s.payloads.iter().all(|p| !protocol::port_setup_command(p) && !protocol::colour_command(p)));
}

/// The hand-back of its last fan isn't answered once (another program talks to it): the
/// next round, or the stop, sends it again rather than taking it for done.
#[test]
fn an_unanswered_hand_back_of_the_duo_is_sent_again() {
    for stop in [false, true] {
        let (mut core, shared) = open(PID_DUO, duo());
        core.start().unwrap();
        core.set_fan("fan1", FanSet::Duty(70.0)).unwrap();
        shared.lock().unwrap().silent = true;
        assert!(matches!(core.set_fan("fan1", FanSet::Release), Err(DeviceError::Timeout)));
        {
            let mut s = shared.lock().unwrap();
            assert_eq!(s.mode, 2, "not handed back");
            s.silent = false;
        }
        if stop {
            core.stop().unwrap();
        } else {
            core.keepalive().unwrap();
        }
        assert_eq!(shared.lock().unwrap().mode, 1, "stop: {stop}");
    }
}

#[test]
fn a_duo_fan_reads_03() {
    let mut state = duo();
    // 07 and 02 are a fan on a CORE, not on a DUO.
    state.fans = vec![0x07, 0x03];
    let (core, _) = open(PID_DUO, state);
    let ids: Vec<String> = core.fan_channels().into_iter().map(|c| c.id).collect();
    assert_eq!(ids, ["fan2"]);
    // The emergency service hands the DUO back (it was "not known" before it had that
    // rescue: `the_emergency_service_hands_the_duo_back_with_one_set`), and since the
    // third check a CORE the same way (it was left to itself before, "by itself":
    // `the_emergency_service_hands_the_cores_back_with_one_set`).
    use candela_core::RescueBy;
    assert!(core.fan_channels().iter().all(|c| c.rescued_by == RescueBy::OneSet));
    let mut core_state = icue_core(96);
    core_state.fans = vec![7, 3, 7, 1, 1, 1, 1];
    let (core, _) = open(PID_CORE, core_state);
    let ids: Vec<String> = core.fan_channels().into_iter().map(|c| c.id).collect();
    assert_eq!(ids, ["pump", "fan2"]);
    assert!(core.fan_channels().iter().all(|c| c.rescued_by == RescueBy::OneSet));
}

#[test]
fn the_duo_never_gets_its_led_port_setup_nor_colours_without_leds() {
    let shared = Arc::new(Mutex::new(HubState::new(64)));
    let mut link = Link {
        io: FakeCore(Arc::clone(&shared)),
        guard: Guard::none(),
        out_len: 64,
        port_setup: false,
        colour_max: 0,
        pump: false,
        pumps: Vec::new(),
    };
    let mut counts = vec![protocol::PREFIX, cmd::WRITE, protocol::DATA_HANDLE, 0x05, 0x00, 0x00, 0x00];
    counts.extend(data_type::LED_COUNTS);
    counts.extend([0x02, 0x08, 0x00]);
    let mut refused = vec![
        protocol::open(ep::LED_TYPES).to_vec(),
        protocol::open(ep::LED_COUNTS).to_vec(),
        protocol::led_types(&[vec![], vec![]]),
        counts,
        protocol::APPLY.to_vec(),
        protocol::OPEN_COLOURS.to_vec(),
        protocol::close(protocol::COLOURS_HANDLE).to_vec(),
    ];
    refused.extend(protocol::colour_commands(&[0x10; 3 * 24], 64));
    for p in &refused {
        assert!(protocol::port_setup_command(p) || protocol::colour_command(p), "{p:02x?}");
        assert!(link.send(p).is_err(), "{p:02x?}");
    }
    assert!(shared.lock().unwrap().payloads.is_empty());
    // What the DUO needs still goes out.
    for p in [
        protocol::open(ep::FAN_STATES).to_vec(),
        protocol::open(ep::SPEEDS).to_vec(),
        protocol::open(ep::TEMPERATURES).to_vec(),
        protocol::open(ep::SET_SPEEDS).to_vec(),
        protocol::speeds(&[(0, 50), (1, 50)]),
        protocol::SOFTWARE_MODE.to_vec(),
        protocol::HARDWARE_MODE.to_vec(),
        protocol::close(protocol::DATA_HANDLE).to_vec(),
    ] {
        assert!(!protocol::port_setup_command(&p) && !protocol::colour_command(&p), "{p:02x?}");
        assert!(link.send(&p).is_ok(), "{p:02x?}");
    }
}

/// Everything sent after `from`, without the padding.
fn sent_after(shared: &Arc<Mutex<HubState>>, from: usize) -> Vec<Vec<u8>> {
    let trimmed = |p: &Vec<u8>| p[..p.iter().rposition(|&b| b != 0).map_or(0, |n| n + 1)].to_vec();
    shared.lock().unwrap().payloads[from..].iter().map(trimmed).collect()
}

fn hex(s: &str) -> Vec<u8> {
    s.split_whitespace().map(|b| u8::from_str_radix(b, 16).unwrap()).collect()
}

#[test]
fn the_duo_lights_its_ports_with_the_counts_it_gave() {
    // Section 7.4's example: a strip of 2 LEDs on port 1, red and blue.
    let mut state = duo();
    state.detect = vec![(2, 2), (3, 0)];
    let (mut core, shared) = open(PID_DUO, state);
    let reads = sent_after(&shared, 0);
    let at = reads.iter().position(|p| *p == hex("08 0D 01 20")).expect("reads the counts");
    assert_eq!(reads[at + 1..at + 3], [hex("08 08 01"), hex("08 05 01 01")]);
    core.set_option("mode", &serde_json::json!("Candela colours")).unwrap();
    assert_eq!(shared.lock().unwrap().mode, 1, "not before it starts");
    assert_eq!(core.fan_readings()[0].rpm, None);
    core.start().unwrap();
    let from = shared.lock().unwrap().payloads.len();
    core.write_frame(&[Rgb::new(0xFF, 0, 0), Rgb::new(0, 0, 0xFF)]).unwrap();
    assert_eq!(sent_after(&shared, from), [hex("08 06 00 08 00 00 00 12 00 FF 00 00 00 00 FF")]);
    // The same picture: nothing.
    core.write_frame(&[Rgb::new(0xFF, 0, 0), Rgb::new(0, 0, 0xFF)]).unwrap();
    assert_eq!(sent_after(&shared, from).len(), 1);
    {
        let s = shared.lock().unwrap();
        assert_eq!(s.mode, 2);
        assert_eq!(s.open[0], Some(ep::COLOURS));
        // The stored fan settings can't run: both headers get a speed.
        assert_eq!(s.speed_writes.last().unwrap(), &vec![(0, 50), (1, 50)]);
        assert!(s.payloads.iter().all(|p| !protocol::port_setup_command(p)));
    }
    // A fan managed, then the lighting given back: only the colours end.
    core.set_fan("fan1", FanSet::Duty(70.0)).unwrap();
    core.set_option("mode", &serde_json::json!("Own lighting")).unwrap();
    {
        let s = shared.lock().unwrap();
        assert_eq!((s.mode, s.open[0]), (2, None));
        assert_eq!(s.speed_writes.last().unwrap(), &vec![(0, 70), (1, 50)]);
    }
    let from = shared.lock().unwrap().payloads.len();
    core.write_frame(&[Rgb::new(1, 1, 1); 2]).unwrap();
    core.keepalive().unwrap();
    assert!(sent_after(&shared, from).iter().all(|p| !protocol::colour_command(p)));
    core.set_fan("fan1", FanSet::Release).unwrap();
    assert_eq!(shared.lock().unwrap().mode, 1);
    // Lit again with no fan managed: stopping closes the colours and hands it back.
    core.set_option("mode", &serde_json::json!("Candela colours")).unwrap();
    core.write_frame(&[Rgb::new(1, 1, 1); 2]).unwrap();
    let from = shared.lock().unwrap().payloads.len();
    core.stop().unwrap();
    assert_eq!(sent_after(&shared, from), [hex("08 05 01"), hex("08 01 03 00 01")]);
}

#[test]
fn the_duos_second_port_follows_the_first_in_pieces_of_61() {
    let (mut core, shared) = open(PID_DUO, duo());
    core.set_option("mode", &serde_json::json!("Candela colours")).unwrap();
    core.start().unwrap();
    let from = shared.lock().unwrap().payloads.len();
    let mut colors = vec![Rgb::new(1, 2, 3); 8];
    colors.extend(vec![Rgb::new(4, 5, 6); 16]);
    core.write_frame(&colors).unwrap();
    let s = shared.lock().unwrap();
    // 24 LEDs: 74 bytes with the header's two.
    assert_eq!(s.payloads[from][..9], hex("08 06 00 4A 00 00 00 12 00"));
    assert_eq!(s.payloads[from + 1][..3], hex("08 07 00"));
    assert_eq!(s.payloads.len(), from + 2);
    let want: Vec<u8> = colors.iter().flat_map(|c| [c.r, c.g, c.b]).collect();
    assert_eq!(s.frames.last(), Some(&want));
}

#[test]
fn the_duo_is_never_sent_more_leds_than_it_counted() {
    let (mut core, _) = open(PID_DUO, duo());
    core.link.send(&protocol::OPEN_COLOURS).unwrap();
    for leds in 0..=200usize {
        let frame = protocol::colour_commands(&vec![0; 3 * leds], 64);
        assert_eq!(core.link.send(&frame[0]).is_ok(), leds <= 24, "{leds}");
    }
    assert!(core.link.send(&protocol::APPLY).is_err());
    assert!(core.link.send(&protocol::led_types(&[vec![1], vec![1]])).is_err());
}

#[test]
fn a_duo_port_with_too_many_leds_stays_dark_with_those_after_it() {
    let mut state = duo();
    state.detect = vec![(2, 51), (2, 8)];
    let (core, _) = open(PID_DUO, state);
    assert!(core.zones().is_empty());
    // No lighting option; since the third check, only what each fan header drives.
    let keys: Vec<String> = core.options().into_iter().map(|o| o.key).collect();
    assert_eq!(keys, ["fan1_drives", "fan2_drives"]);
    assert!(core.capabilities().notes.iter().any(|n| n.contains("51 LEDs")));
    // Nothing counted: only the fans, and the note that says why.
    let mut state = duo();
    state.detect = vec![(3, 0), (3, 0)];
    let (mut core, shared) = open(PID_DUO, state);
    assert_eq!(core.capabilities().output, OutputMode::EffectsOnly);
    assert!(core.drawing().is_none());
    // A saved choice restores without complaint, and changes nothing.
    core.set_option("mode", &serde_json::json!("Candela colours")).unwrap();
    core.start().unwrap();
    core.write_frame(&[]).unwrap();
    assert_eq!(shared.lock().unwrap().mode, 1);
}

// ── An LCD pump head (`docs/protocols/corsair-commander-core-lcd.md`) ──

/// An H150i ELITE LCD as the user has it: pump version 3, a cooler on the pump port,
/// six 8-LED fans on the six RGB ports and the six fan headers, iCUE's port types
/// (the pump `01 08`, the fans `01 05`), and channel 0's ring not reported (`03`).
fn elite_lcd(out_len: usize) -> HubState {
    let mut s = HubState::new(out_len);
    s.detect = vec![(3, 0), (2, 8), (2, 8), (2, 8), (2, 8), (2, 8), (2, 8)];
    s.fans = vec![7; 7];
    s.rpm = vec![2527, 858, 823, 866, 850, 840, 860];
    s.temps = vec![Some(331), None];
    s.types = vec![vec![PUMP_TYPE], vec![5], vec![5], vec![5], vec![5], vec![5], vec![5]];
    s.radiator = 360;
    s.pump_version = Some(3);
    s.pump_port = Some(0);
    s
}

/// Opened with an LCD module in the USB listing.
fn open_with_module(pid: u16, state: HubState) -> (Core<FakeCore>, Arc<Mutex<HubState>>) {
    let (mut core, hub) = open(pid, state);
    core.lcd_module_listed(true);
    (core, hub)
}

fn option_value(core: &Core<FakeCore>, key: &str) -> Option<Value> {
    core.options().into_iter().find(|o| o.key == key).map(|o| o.value)
}

/// Nothing the description forbids went out: no `14`, nothing outside the
/// whitelist, no port types that empty channel 0 while `pump`.
fn nothing_forbidden(hub: &Arc<Mutex<HubState>>, pump: bool) {
    let h = hub.lock().unwrap();
    for p in &h.payloads {
        assert!(protocol::allowed(p), "{:02x?}", &p[..8]);
        assert_ne!(p[1], 0x14, "the LED port command");
        assert!(!(pump && protocol::empties_pump_channel(p)), "{:02x?}", &p[..12]);
    }
}

#[test]
fn an_lcd_head_whose_ring_isnt_reported_keeps_its_pump_type_and_is_drawn() {
    let (core, hub) = open_with_module(PID_CORE_2022, elite_lcd(64));
    {
        let h = hub.lock().unwrap();
        // 150 ms after software mode, then at 0.5 s and 2 s: reads only.
        assert_eq!(h.detect_reads, 3);
        assert!(h.type_writes.is_empty() && h.applies == 0, "iCUE's table, the pump type kept");
        assert_eq!(h.types[0], [PUMP_TYPE]);
    }
    nothing_forbidden(&hub, true);
    assert_eq!(core.info.name, "iCUE H150i ELITE LCD");
    assert_eq!(core.info.kind, DeviceKind::Cooler);
    let z = zones(&core);
    assert_eq!(z[0], ("Pump · H150i ELITE LCD pump head".to_string(), 24), "24 for pump version 3");
    assert_eq!(z.len(), 7);
    for (i, (name, leds)) in z[1..].iter().enumerate() {
        assert_eq!((name.as_str(), *leds), (format!("Fan {} · ML120 RGB ELITE", i + 1).as_str(), 8), "the ELITE LCD's own fans");
    }
    assert_eq!(core.total_leds(), 24 + 6 * 8);
    // The size wasn't measured: the device says so and offers the choice.
    assert_eq!(option_value(&core, OPT_RING), Some(serde_json::json!("24 LEDs")));
    let notes = core.capabilities().notes;
    assert!(notes.iter().any(|n| n.contains("didn't measure the pump head's ring") && n.contains("24 LEDs")), "{notes:?}");
    assert!(!notes.iter().any(|n| n.contains("as iCUE does")), "{notes:?}");
    // The screen inside the ring, for the service to pair with a module.
    let d = core.drawing().unwrap();
    let screen = d.screen.as_ref().expect("a screen");
    assert_eq!(screen.pairs_with, ["corsair_lcd:1b1c:0c33:", "corsair_lcd:1b1c:0c39:"]);
    assert_eq!(screen.lcd, None);
    let pump = d.zones[0].rect_mm;
    let [x, y, w, h] = screen.rect_mm;
    assert!(x > pump[0] && y > pump[1] && x + w < pump[0] + pump[2] && y + h < pump[1] + pump[3], "{:?} in {pump:?}", screen.rect_mm);
    assert!(d.paths.iter().any(|p| p.role == PathRole::Screen));
    // All six fans and the pump under fan control, as 13.2's headers say.
    let channels: Vec<String> = core.fan_channels().iter().map(|c| c.id.clone()).collect();
    assert_eq!(channels, ["pump", "fan1", "fan2", "fan3", "fan4", "fan5", "fan6"]);
}

#[test]
fn a_ring_reported_late_is_taken_from_the_later_reads() {
    let late = vec![(2, 24), (2, 8), (2, 8), (2, 8), (2, 8), (2, 8), (2, 8)];
    // Not at 150 ms nor at 0.5 s, but at 2 s.
    let mut s = elite_lcd(64);
    s.detect_first = VecDeque::from([s.detect.clone(), s.detect.clone()]);
    s.detect = late.clone();
    let (core, hub) = open_with_module(PID_CORE_2022, s);
    assert_eq!(hub.lock().unwrap().detect_reads, 3);
    assert_eq!(zones(&core)[0], ("Pump · H150i ELITE LCD pump head".to_string(), 24));
    assert_eq!(option_value(&core, OPT_RING), None, "measured: nothing to choose");
    assert!(!core.capabilities().notes.iter().any(|n| n.contains("didn't measure")));
    // At 0.5 s: no third read.
    let mut s = elite_lcd(64);
    s.detect_first = VecDeque::from([s.detect.clone()]);
    s.detect = late.clone();
    let (_, hub) = open(PID_CORE_2022, s);
    assert_eq!(hub.lock().unwrap().detect_reads, 2);
    // Reported at once (13.1's answer for an ELITE LCD head and six 8-LED fans):
    // read once.
    let mut s = elite_lcd(64);
    s.detect = late;
    let (core, hub) = open(PID_CORE_2022, s);
    assert_eq!(hub.lock().unwrap().detect_reads, 1);
    assert_eq!(core.plan.ring, Some(Ring::Measured(24)));
    // A fan port the first read missed is taken from a later one too.
    let mut s = elite_lcd(64);
    let mut first = s.detect.clone();
    first[6] = (3, 0);
    s.detect_first = VecDeque::from([first]);
    let (core, hub) = open(PID_CORE_2022, s);
    assert_eq!(zones(&core).len(), 7);
    assert!(hub.lock().unwrap().type_writes.is_empty());
}

#[test]
fn channel_0_left_empty_gets_the_pump_type_back_with_the_described_bytes() {
    // What Candela did before: channel 0 emptied. An ELITE LCD head and three 8-LED
    // fans on ports 1–3 (13.5).
    let mut s = elite_lcd(1024);
    s.detect = vec![(3, 0), (2, 8), (2, 8), (2, 8), (3, 0), (3, 0), (3, 0)];
    s.fans = vec![7, 7, 7, 7, 1, 1, 1];
    s.types = vec![vec![], vec![5], vec![5], vec![5], vec![], vec![], vec![]];
    // The count appears once channel 0 is set up as a pump head.
    s.ring_after_setup = Some(24);
    let (core, hub) = open_with_module(PID_CORE, s);
    let h = hub.lock().unwrap();
    assert_eq!(h.type_writes.len(), 1);
    let write = h.payloads.iter().find(|p| p[..3] == [0x08, 0x06, 0x01] && p[7..9] == data_type::LED_TYPES).unwrap();
    assert_eq!(&write[..9], &[0x08, 0x06, 0x01, 0x0e, 0x00, 0x00, 0x00, 0x0d, 0x00]);
    assert_eq!(&write[9..21], &[0x07, 0x01, 0x08, 0x01, 0x05, 0x01, 0x05, 0x01, 0x05, 0x00, 0x00, 0x00]);
    let at = h.payloads.iter().position(|p| std::ptr::eq(p, write)).unwrap();
    let apply = h.payloads[at + 1..].iter().find(|p| p[1] == cmd::APPLY).unwrap();
    assert_eq!(&apply[..3], &[0x08, 0x15, 0x01]);
    assert!(apply[3..].iter().all(|&b| b == 0));
    // Three reads before the write, one 0.5 s after it, which measured the ring.
    assert_eq!(h.detect_reads, 4);
    drop(h);
    nothing_forbidden(&hub, true);
    assert_eq!(core.plan.ring, Some(Ring::Measured(24)));
    assert_eq!(core.total_leds(), 48, "13.6: 24 + 8 + 8 + 8");
    assert!(core.capabilities().notes.iter().any(|n| n == REWROTE_NOTE));
}

#[test]
fn without_a_pump_channel_0_is_set_to_nothing_as_icue_does() {
    // The cooler unplugged (13.1, 13.3): header 0 reads 00, property 65 reads 3.
    let mut s = elite_lcd(96);
    s.detect[0] = (3, 0);
    s.fans[0] = 0x00;
    s.rpm[0] = 0;
    s.pump_port = Some(3);
    let (core, hub) = open_with_module(PID_CORE, s);
    {
        let h = hub.lock().unwrap();
        assert_eq!(h.detect_reads, 1, "no pump: no ring to wait for");
        assert_eq!(h.type_writes, [vec![vec![], vec![5], vec![5], vec![5], vec![5], vec![5], vec![5]]]);
        assert_eq!(h.applies, 1);
    }
    nothing_forbidden(&hub, false);
    assert_eq!(core.info.name, "iCUE COMMANDER CORE", "no cooler to name it after");
    assert_eq!(core.info.kind, DeviceKind::Fan);
    assert!(zones(&core).iter().all(|(n, _)| n.starts_with("Fan ")));
    assert!(core.drawing().unwrap().screen.is_none(), "no pump head, no screen");
    assert!(option_value(&core, OPT_RING).is_none());
    // The pump isn't in the fan channels (fans only), nor in the speed write.
    assert!(!core.fan_channels().iter().any(|c| c.id == "pump"));
}

#[test]
fn each_sign_of_a_pump_counts() {
    // Only property 65: header 0 still starting, the pump not turning yet.
    let mut s = elite_lcd(96);
    s.fans[0] = 0x04;
    s.rpm[0] = 0;
    s.types[0] = Vec::new();
    let (core, hub) = open(PID_CORE, s);
    assert_eq!(core.found.pump, Pump::Attached);
    assert_eq!(hub.lock().unwrap().type_writes[0][0], [PUMP_TYPE]);
    // Only the speed: header 0 reads 01 and property 65 is unknown.
    let mut s = elite_lcd(96);
    s.fans[0] = 0x01;
    s.pump_port = None;
    let (core, _) = open(PID_CORE, s);
    assert_eq!(core.found.pump, Pump::Attached);
    // Header 0 reads 02 (13.2): a pump too.
    let mut s = elite_lcd(96);
    s.fans[0] = 0x02;
    s.rpm[0] = 0;
    s.pump_port = None;
    let (core, _) = open(PID_CORE, s);
    assert_eq!(core.found.pump, Pump::Attached);
    // Header 0 still starting and nothing else says: channel 0 is left as set,
    // whatever it is.
    for set in [Vec::new(), vec![PUMP_TYPE]] {
        let mut s = elite_lcd(96);
        s.fans[0] = 0x04;
        s.rpm[0] = 0;
        s.pump_port = None;
        s.types[0] = set.clone();
        let (core, hub) = open(PID_CORE, s);
        assert_eq!(core.found.pump, Pump::Unsure);
        assert!(hub.lock().unwrap().type_writes.is_empty(), "{set:?}");
        assert!(core.plan.notes.iter().any(|n| n.contains("still starting up")));
    }
}

#[test]
fn the_rings_size_without_a_count_follows_the_version_the_module_and_the_choice() {
    let size = |version: Option<u32>, module: bool| {
        let mut s = elite_lcd(96);
        s.pump_version = version;
        let (mut core, _) = open(PID_CORE, s);
        core.lcd_module_listed(module);
        zones(&core)[0].clone()
    };
    assert_eq!(size(Some(3), true), ("Pump · H150i ELITE LCD pump head".to_string(), 24));
    assert_eq!(size(Some(5), true).1, 24);
    assert_eq!(size(Some(6), false).1, 24);
    assert_eq!(size(Some(1), false), ("Pump · H150i ELITE CAPELLIX pump head".to_string(), 29));
    assert_eq!(size(Some(2), true).1, 29, "the upgrade kit leaves the CAPELLIX pump as it was");
    assert_eq!(size(None, true).1, 24);
    assert_eq!(size(None, false).1, 29);
    assert_eq!(size(Some(4), false).1, 29, "a version nobody reported is unknown");
    // The user's choice wins, and is kept as an option (per device, so per serial).
    let (mut core, _) = open_with_module(PID_CORE, elite_lcd(96));
    core.set_option(OPT_RING, &serde_json::json!("29 LEDs")).unwrap();
    assert_eq!(zones(&core)[0], ("Pump · H150i ELITE CAPELLIX pump head".to_string(), 29));
    assert_eq!(core.plan.ring, Some(Ring::Chosen(29)));
    assert_eq!(option_value(&core, OPT_RING), Some(serde_json::json!("29 LEDs")));
    assert!(core.capabilities().notes.iter().any(|n| n.contains("as you chose")));
    // Not lit: no colours for it, the fans from the first LED, no screen spot.
    core.set_option(OPT_RING, &serde_json::json!("Not lit")).unwrap();
    assert!(zones(&core).iter().all(|(n, _)| n.starts_with("Fan ")));
    assert_eq!(core.total_leds(), 6 * 8);
    assert!(core.drawing().unwrap().screen.is_none());
    assert!(core.set_option(OPT_RING, &serde_json::json!("21 LEDs")).is_err());
    // Measured, a saved size is taken without complaint and changes nothing.
    let mut s = elite_lcd(96);
    s.detect[0] = (2, 24);
    let (mut core, _) = open(PID_CORE, s);
    core.set_option(OPT_RING, &serde_json::json!("29 LEDs")).unwrap();
    assert_eq!(zones(&core)[0].1, 24);
    assert!(option_value(&core, OPT_RING).is_none());
}

#[test]
fn a_pump_layout_saved_for_another_size_waits_for_it() {
    // Options come back in key order: the pump's layout before the ring's size.
    let (mut core, _) = open_with_module(PID_CORE, elite_lcd(96));
    core.set_option("layout_port0", &serde_json::json!("ELITE CAPELLIX pump head")).unwrap();
    assert_eq!(zones(&core)[0].1, 24, "not a 24-LED layout: the size decides");
    core.set_option(OPT_RING, &serde_json::json!("29 LEDs")).unwrap();
    assert_eq!(zones(&core)[0], ("Pump · H150i ELITE CAPELLIX pump head".to_string(), 29));
    // A fan port's layout is still checked.
    assert!(core.set_option("layout_port1", &serde_json::json!("QL120 RGB")).is_err());
    // So is the pump's while the ring is measured.
    let (mut core, _) = open(PID_CORE, icue_core(96));
    assert!(core.set_option("layout_port0", &serde_json::json!("ELITE LCD pump head")).is_err());
}

#[test]
fn the_link_never_sends_port_types_that_empty_a_pumps_channel() {
    let shared = Arc::new(Mutex::new(HubState::new(96)));
    let mut link = Link {
        io: FakeCore(Arc::clone(&shared)),
        guard: Guard::none(),
        out_len: 96,
        port_setup: true,
        colour_max: usize::MAX,
        pump: true,
        pumps: vec![0],
    };
    let emptied = protocol::led_types(&[vec![], vec![5], vec![5], vec![5], vec![], vec![], vec![]]);
    assert!(link.send(&emptied).is_err());
    assert!(shared.lock().unwrap().payloads.is_empty(), "nothing went out");
    // With the pump type it goes; with no pump attached, the empty channel goes too.
    let kept = protocol::led_types(&[vec![PUMP_TYPE], vec![5], vec![5], vec![5], vec![], vec![], vec![]]);
    assert!(link.send(&kept).is_ok());
    link.pump = false;
    assert!(link.send(&emptied).is_ok());
    // Section 11's other commands never pass, pump or not.
    link.pump = true;
    for bad in [vec![0x08, 0x14, 0x00, 0x01], vec![0x08, 0x15], vec![0x08, 0x01, 0x58, 0x00, 0x68]] {
        assert!(link.send(&bad).is_err(), "{bad:02x?}");
    }
}

#[test]
fn the_cooler_is_named_from_its_radiator_version_and_module() {
    let name = |r: Option<u16>, v: Option<u32>, m: bool| cooler_name(r, v, m);
    assert_eq!(name(Some(240), Some(3), true).as_deref(), Some("iCUE H100i ELITE LCD"));
    assert_eq!(name(Some(280), Some(5), true).as_deref(), Some("iCUE H115i ELITE LCD XT"));
    assert_eq!(name(Some(360), Some(1), false).as_deref(), Some("iCUE H150i ELITE CAPELLIX"));
    assert_eq!(name(Some(360), Some(2), true).as_deref(), Some("iCUE H150i ELITE CAPELLIX (LCD upgrade kit)"));
    assert_eq!(name(Some(360), Some(3), false).as_deref(), Some("iCUE H150i ELITE CAPELLIX"));
    assert_eq!(name(Some(420), Some(6), false).as_deref(), Some("iCUE H170i ELITE CAPELLIX XT"));
    assert_eq!(name(Some(420), Some(6), true).as_deref(), Some("iCUE H170i ELITE LCD XT"));
    assert_eq!(name(Some(360), None, true).as_deref(), Some("iCUE H150i"));
    assert_eq!(name(Some(360), Some(4), true).as_deref(), Some("iCUE H150i"));
    assert_eq!(name(Some(123), Some(3), true).as_deref(), Some("iCUE ELITE LCD"));
    assert_eq!(name(None, None, true), None);
    // The device takes the name only with a cooler attached (see the test without a
    // pump), and keeps the controller's when nothing names the cooler.
    let mut s = elite_lcd(96);
    s.radiator = 0;
    s.pump_version = None;
    let (core, _) = open_with_module(PID_CORE, s);
    assert_eq!(core.info.name, "iCUE COMMANDER CORE");
    assert_eq!(zones(&core)[0].0, "Pump · ELITE LCD pump head");
}

#[test]
fn a_coolers_ports_start_with_the_fans_from_its_box() {
    // An H170i ELITE LCD XT: AF140 RGB ELITE fans.
    let mut s = elite_lcd(64);
    s.radiator = 420;
    s.pump_version = Some(5);
    let (core, _) = open_with_module(PID_CORE_2022, s);
    assert_eq!(core.info.name, "iCUE H170i ELITE LCD XT");
    assert_eq!(zones(&core)[1].0, "Fan 1 · AF140 RGB ELITE");
    // Any other 8-LED layout can still be chosen.
    let o = core.options().into_iter().find(|o| o.key == "layout_port1").unwrap();
    let names = serde_json::to_value(&o).unwrap()["options"].clone();
    for n in ["RGB ELITE fan 120 (8 LEDs)", "ML140 RGB ELITE", "AF120 RGB ELITE"] {
        assert!(names.as_array().unwrap().iter().any(|v| v == n), "{n}: {names}");
    }
    // QL fans on a 280 mm radiator: the 140 mm ones.
    let mut s = elite_lcd(96);
    s.radiator = 280;
    s.detect = vec![(2, 29), (2, 34), (2, 34), (3, 0), (3, 0), (3, 0), (3, 0)];
    s.types = vec![vec![PUMP_TYPE], vec![6], vec![6], vec![], vec![], vec![], vec![]];
    s.pump_version = Some(1);
    let (core, _) = open(PID_CORE, s);
    assert_eq!(core.info.name, "iCUE H115i ELITE CAPELLIX");
    assert_eq!(zones(&core)[1].0, "Fan 1 · QL140 RGB");
    // A CAPELLIX's 8-LED fans keep the layout that names them all.
    let (core, _) = open(PID_CORE, icue_core(96));
    assert_eq!(zones(&core)[3].0, "Fan 3 · RGB ELITE fan 120 (8 LEDs)");
    // Without a cooler, nothing is known about the fans.
    let mut s = elite_lcd(96);
    s.fans[0] = 0x00;
    s.rpm[0] = 0;
    s.pump_port = Some(3);
    s.radiator = 420;
    let (core, _) = open(PID_CORE, s);
    assert_eq!(zones(&core)[0].0, "Fan 1 · RGB ELITE fan 120 (8 LEDs)");
}

#[test]
fn a_layout_of_the_users_own_stays_first() {
    let mut set = ComponentSet::with_builtins();
    let mut mine = (*set.all_for_corsair_rgb(Some(8))[0]).clone();
    mine.id = "user.my_fan".into();
    mine.name = "My fan".into();
    set.add(mine, component::ComponentSource::User);
    let shared = Arc::new(Mutex::new(elite_lcd(96)));
    let mut core = Core::connect(
        FakeCore(Arc::clone(&shared)),
        product_for(PID_CORE).unwrap(),
        info("iCUE COMMANDER CORE"),
        96,
        Guard::none(),
        NO_WAIT,
        Arc::new(set),
    )
    .unwrap();
    core.lcd_module_listed(true);
    assert_eq!(zones(&core)[1].0, "Fan 1 · My fan");
}

#[test]
fn no_screen_without_a_module_or_on_the_xt() {
    let (core, _) = open(PID_CORE, elite_lcd(96));
    assert!(core.drawing().unwrap().screen.is_none(), "no LCD module listed");
    assert_eq!(core.info.name, "iCUE H150i ELITE CAPELLIX", "version 3 without a module");
    let mut s = HubState::new(384);
    s.detect = vec![(0, 0), (2, 16), (3, 0), (3, 0), (3, 0), (3, 0), (3, 0)];
    s.fans = vec![7, 1, 1, 1, 1, 1];
    s.types = vec![vec![], vec![2], vec![], vec![], vec![], vec![], vec![]];
    let (mut core, hub) = open(PID_CORE_XT, s);
    core.lcd_module_listed(true);
    assert!(core.drawing().unwrap().screen.is_none());
    assert_eq!(core.info.name, "iCUE COMMANDER CORE XT");
    let h = hub.lock().unwrap();
    assert!(!h.payloads.iter().any(|p| p[1] == cmd::GET_PROPERTY && p[2] != protocol::prop::FIRMWARE), "the XT's properties aren't read");
}

#[test]
fn detect_connected_devices_reports_what_opening_found_and_sends_nothing() {
    let (mut core, hub) = open_with_module(PID_CORE_2022, elite_lcd(64));
    let sent = hub.lock().unwrap().payloads.len();
    assert_eq!(core.detection(), candela_core::attached::Detection::READS);
    let found = core.detect_attached().unwrap();
    assert_eq!(hub.lock().unwrap().payloads.len(), sent, "nothing is sent");
    let channels: Vec<(&str, Option<usize>, bool)> =
        found.channels.iter().map(|c| (c.name.as_str(), c.leds, c.unknown)).collect();
    assert_eq!(channels[0], ("Pump head", None, true), "a pump whose ring wasn't measured");
    assert_eq!(channels[1..], [1, 2, 3, 4, 5, 6].map(|n| (format!("RGB port {n}"), Some(8), false)).iter().map(|(n, l, u)| (n.as_str(), *l, *u)).collect::<Vec<_>>()[..]);
    let fans: Vec<(&str, candela_core::attached::FanFound)> = found.fans.iter().map(|f| (f.name.as_str(), f.found)).collect();
    assert_eq!(fans[0], ("Pump", candela_core::attached::FanFound::Pump));
    assert!(fans[1..].iter().all(|(_, f)| *f == candela_core::attached::FanFound::Fan));
    assert_eq!(fans.len(), 7);
    assert!(found.notes.iter().any(|n| n.contains("ring wasn't measured")), "{:?}", found.notes);
}

/// Taken before fan control has spoken, the pump runs full (never a default of a
/// curve not known yet); once fan control speaks, or after [`SETTLE`], the default.
#[test]
fn the_pump_runs_full_until_fan_control_speaks() {
    let (mut core, hub) = open(PID_CORE, icue_core(96));
    core.start().unwrap();
    let first = hub.lock().unwrap().speed_writes.last().cloned().unwrap();
    assert_eq!(first[0], (0, 100), "never below the floor, never 0: full");
    // No word within SETTLE: the default at the next read.
    core.settle_until = Some(Instant::now() - Duration::from_millis(1));
    core.polled = None;
    core.keepalive().unwrap();
    assert_eq!(hub.lock().unwrap().speed_writes.last().unwrap()[0], (0, 75));
    // Started again before fan control spoke: full again.
    core.start().unwrap();
    assert_eq!(hub.lock().unwrap().speed_writes.last().unwrap()[0], (0, 100));
    // Fan control's first word (for a fan): the pump's default at once.
    core.set_fan("fan1", FanSet::Duty(40.0)).unwrap();
    assert_eq!(hub.lock().unwrap().speed_writes.last().unwrap()[..2], [(0, 75), (1, 40)]);
    // A restart after that keeps the defaults and the user's duties.
    core.start().unwrap();
    assert_eq!(hub.lock().unwrap().speed_writes.last().unwrap()[..2], [(0, 75), (1, 40)]);
}

#[test]
fn a_port_offers_every_plain_argb_fan_with_its_led_count_after_corsairs() {
    // Fan 1 has 8 LEDs: Corsair's 8-LED fans first (the default), then the generic
    // 8-LED fans, which fit any plain port.
    let (mut core, _) = open(PID_CORE, elite_lcd(96));
    let option = core.options().into_iter().find(|o| o.key == "layout_port1").expect("a choice on port 1");
    let candela_core::OptionKind::Choice { options } = &option.kind else { panic!("{:?}", option.kind) };
    assert_eq!(options[0], "RGB ELITE fan 120 (8 LEDs)");
    let generic: Vec<&String> = options.iter().filter(|o| o.starts_with("ARGB fan")).collect();
    assert_eq!(generic, ["ARGB fan 120 mm, 8 LEDs", "ARGB fan 140 mm, 8 LEDs"]);
    assert!(options.iter().position(|o| o.starts_with("ARGB fan")) > options.iter().position(|o| o.starts_with("RGB ELITE")));
    core.set_option("layout_port1", &serde_json::json!("ARGB fan 140 mm, 8 LEDs")).unwrap();
    assert_eq!(zones(&core)[1], ("Fan 1 · ARGB fan 140 mm, 8 LEDs".to_string(), 8));
}

/// A controller that stops answering: every call says so, also between two tries, and
/// after a few tries in a row it is given up as not answering, restarts between them
/// or not. The duties Candela was asked for are kept, and it is handed back.
#[test]
fn a_silent_controller_is_reported_and_given_up_after_a_few_tries() {
    let (mut dev, hub) = open(PID_CORE, icue_core(96));
    dev.start().unwrap();
    let total = dev.total_leds();
    let frame = |v: u8| vec![Rgb::new(v, v, v); total];
    dev.write_frame(&frame(1)).unwrap();
    hub.lock().unwrap().silent = true;
    dev.polled = None;
    assert!(matches!(dev.write_frame(&frame(2)), Err(DeviceError::Timeout)), "the poll");
    assert!(matches!(dev.write_frame(&frame(3)), Err(DeviceError::Timeout)), "the first take");
    // Until the next try: the same error, without a word to it.
    let sent = hub.lock().unwrap().payloads.len();
    assert!(matches!(dev.write_frame(&frame(4)), Err(DeviceError::Timeout)));
    assert!(matches!(dev.keepalive(), Err(DeviceError::Timeout)));
    assert!(matches!(dev.set_fan("fan1", FanSet::Duty(80.0)), Err(DeviceError::Timeout)));
    assert_eq!(hub.lock().unwrap().payloads.len(), sent);
    for _ in 2..GIVE_UP_AFTER {
        assert!(matches!(dev.start(), Err(DeviceError::Timeout)));
    }
    let Err(DeviceError::NotAnswering(note)) = dev.start() else { panic!("given up") };
    assert!(note.contains("stopped answering"), "{note}");
    let _ = dev.stop();
    assert!(hub.lock().unwrap().payloads.last().is_some_and(|p| p.starts_with(&protocol::HARDWARE_MODE)), "handed back, in case it still hears");
    // It runs its own settings, or falls back to them: nothing is left to do for its fans.
    dev.set_fan("fan1", FanSet::Hardware).unwrap();
    dev.set_fan("fan1", FanSet::Release).unwrap();
    assert!(dev.set_fan("fan1", FanSet::Duty(80.0)).is_err());

    // It answers again: taken at once, with the duty asked for meanwhile.
    hub.lock().unwrap().silent = false;
    dev.start().unwrap();
    dev.write_frame(&frame(5)).unwrap();
    assert_eq!(dev.failed_takes, 0);
    assert!(hub.lock().unwrap().speed_writes.last().unwrap().contains(&(1, 80)), "the duty asked for");
}

/// Another program holding the lock isn't an error, however often it does.
#[test]
fn a_controller_whose_lock_is_busy_is_no_error() {
    let (mut dev, _hub) = open(PID_CORE, icue_core(96));
    dev.start().unwrap();
    dev.heard = None;
    dev.retake_at = Some(Instant::now() + RETAKE_PAUSE);
    assert!(dev.keepalive().is_ok());
    assert!(dev.write_frame(&vec![Rgb::BLACK; dev.total_leds()]).is_ok());
}

#[test]
fn it_goes_back_to_its_own_mode_even_if_the_colour_stream_doesnt_close() {
    let (mut core, hub) = open(PID_CORE, icue_core(96));
    core.start().unwrap();
    hub.lock().unwrap().close_fails = true;
    core.stop().unwrap();
    assert_eq!(hub.lock().unwrap().mode, 1);
    // A DUO whose ports Candela lights.
    let (mut core, hub) = open(PID_DUO, duo());
    core.set_option(OPT_MODE, &serde_json::json!(MODE_CANDELA)).unwrap();
    core.start().unwrap();
    core.write_frame(&[Rgb::new(9, 9, 9); 24]).unwrap();
    assert!(core.colours_open);
    hub.lock().unwrap().close_fails = true;
    core.stop().unwrap();
    assert_eq!(hub.lock().unwrap().mode, 1);
    assert!(!core.software);
}

/// The other makers' parts changed nothing about what a port starts with: for every
/// LED count its device types can add up to, with and without a cooler, the same
/// layout as without them, and the layouts offered before still come first in the
/// same order.
#[test]
fn a_port_starts_with_the_same_layout_as_before_the_other_makers_parts() {
    let now = ComponentSet::with_builtins();
    let mut before = ComponentSet::default();
    for r in now.iter().filter(|r| !parts::added(&r.def.id)) {
        before.add((*r.def).clone(), r.source);
    }
    let (core, _) = open(PID_CORE, elite_lcd(96));
    let mut offered_more = 0;
    for a in 1..=6u8 {
        for b in 0..=6u8 {
            for (radiator, version, module) in [(None, None, false), (Some(360), Some(3), true), (Some(280), Some(5), true), (Some(420), Some(1), false)] {
                let mut found = core.found.clone();
                found.types[1] = std::iter::once(a).chain((b > 0).then_some(b)).collect();
                (found.radiator, found.pump_version, found.lcd_module) = (radiator, version, module);
                let plan = |set: &ComponentSet| make_plan(core.product, &found, set, &Choices::default(), "Core");
                let (old, new) = (plan(&before), plan(&now));
                assert_eq!(old.ports.len(), new.ports.len());
                for (o, n) in old.ports.iter().zip(&new.ports) {
                    assert_eq!(o.layout, n.layout, "channel {} with types {:?}", o.channel, found.types[1]);
                    let ids = |p: &Port| p.choices.iter().map(|c| c.id.clone()).collect::<Vec<_>>();
                    let (o, n) = (ids(o), ids(n));
                    if !o.is_empty() {
                        assert_eq!(n[..o.len()], o[..]);
                    }
                    offered_more += usize::from(n.len() > o.len());
                }
                assert_eq!(old.model.zones, new.model.zones);
            }
        }
    }
    assert!(offered_more > 0);
    // As a list, for the counts Corsair's types have.
    let first = |leds: u16| {
        let mut found = core.found.clone();
        found.types[1] = vec![protocol::type_for(leds).unwrap()];
        (found.radiator, found.pump_version, found.lcd_module) = (None, None, false);
        make_plan(core.product, &found, &now, &Choices::default(), "Core").ports[1].layout.id.clone()
    };
    assert_eq!(
        [34, 16, 12, 8, 4].map(first),
        ["corsair.rgb.ql120", "corsair.rgb.ll120", "corsair.rgb.hd120", "corsair.rgb.elite_8led_120", "corsair.rgb.ml_pro120"]
    );
}

#[test]
fn a_count_only_other_makers_have_stays_a_plain_ring_until_one_is_chosen() {
    let mut s = elite_lcd(96);
    // 4 + 16 LEDs on one port.
    s.types[1] = vec![3, 2];
    s.detect[1] = (2, 20);
    let (mut core, _) = open(PID_CORE, s);
    core.found.types[1] = vec![3, 2];
    core.plan = make_plan(core.product, &core.found, &core.set, &core.choices, "Core");
    assert_eq!(zones(&core)[1].1, 20);
    assert_eq!(core.plan.ports[1].layout.id, "generic.corsair_rgb_20");
    let choices = &core.plan.ports[1].choices;
    assert!(choices[1..].iter().any(|c| c.id == "nzxt.f120_rgb_duo"));
    core.set_option("layout_port1", &serde_json::json!("F120 RGB Duo")).unwrap();
    assert_eq!(core.choices.layouts[&1], "F120 RGB Duo");
}

#[test]
fn a_saved_layout_is_found_by_its_name_when_another_got_the_same() {
    let set = ComponentSet::with_builtins();
    let mut twins = set.all_for_corsair_rgb(Some(34));
    let mut other = (*twins[0]).clone();
    other.id = "user.ql".into();
    twins.push(Arc::new(other));
    assert_eq!(chosen_layout("QL120 RGB", &twins).unwrap().id, "corsair.rgb.ql120");
    assert_eq!(chosen_layout("QL120 RGB (user.ql)", &twins).unwrap().id, "user.ql");
    assert!(chosen_layout("QL200", &twins).is_none());
}

/// Opened as the emergency service opens it (no start), the DUO reads what is
/// connected and is handed straight back to its own mode: that answered hand-back is
/// the rescue of both headers, whatever each was recorded with. Nothing more goes out,
/// not when it is dropped either.
#[test]
fn the_emergency_service_hands_the_duo_back_with_one_set() {
    use candela_core::RescueBy;
    let (mut core, hub) = open(PID_DUO, duo());
    assert!(core.fan_channels().iter().all(|c| c.rescued_by == RescueBy::OneSet));
    // Only ever handed back: the emergency service records and logs a hand-back.
    assert!(core.fan_channels().iter().all(|c| c.can_hand_back && c.only_hands_back));
    let opening = [
        "08 02 13", "08 01 03 00 02", "08 05 01 01", "08 0D 01 1A", "08 08 01", "08 05 01 01", "08 05 01 01",
        "08 0D 01 20", "08 08 01", "08 05 01 01", "08 01 03 00 01",
    ]
    .map(hex);
    assert_eq!(sent_after(&hub, 0), opening);
    // Fan 1 recorded with full speed, the empty header 2 with its hand-back: both are
    // back on the settings stored in it.
    let done = core.rescue_fans(&[("fan1".to_string(), FanSet::Duty(100.0)), ("fan2".to_string(), FanSet::Hardware)]);
    assert!(done.iter().all(|(_, r)| r.is_ok()), "{done:?}");
    // A channel it hasn't.
    let other = core.rescue_fans(&[("fan3".to_string(), FanSet::Duty(100.0))]);
    assert!(matches!(other[0].1, Err(DeviceError::Unsupported(_))));
    drop(core);
    let s = hub.lock().unwrap();
    assert_eq!(s.mode, 1);
    assert_eq!(s.payloads.len(), opening.len(), "nothing but the opening");
    assert!(s.speed_writes.is_empty() && s.frames.is_empty());
}

/// A hand-back the DUO refused, or one that wasn't answered, isn't a rescue: both
/// headers get full speed, the hand-back goes out again (the emergency service asks
/// 2 s later), and counts once it is answered with 00. A DUO Candela still holds is
/// handed back the same way.
#[test]
fn the_emergency_service_hands_the_duo_back_again_until_it_says_so() {
    let mut state = duo();
    state.hand_backs_refused = 2;
    let (mut core, hub) = open(PID_DUO, state);
    assert_eq!(hub.lock().unwrap().mode, 2, "it said no");
    let opened = hub.lock().unwrap().payloads.len();
    let sets = [("fan1".to_string(), FanSet::Duty(100.0))];
    let done = core.rescue_fans(&sets);
    assert!(matches!(&done[0].1, Err(DeviceError::Protocol(e)) if e.contains("status 03")), "{done:?}");
    // Not answered at all.
    hub.lock().unwrap().silent = true;
    let done = core.rescue_fans(&sets);
    assert!(matches!(done[0].1, Err(DeviceError::Timeout)), "{done:?}");
    hub.lock().unwrap().silent = false;
    assert!(core.rescue_fans(&sets)[0].1.is_ok());
    // Since the reviewer's finding 2, each hand-back not answered 00 is followed by
    // full speed on both headers (unanswered too while it hears nothing).
    let full: [(u8, u8); 2] = [(0, 100), (1, 100)];
    let back = hex("08 01 03 00 01");
    let want = [
        back.clone(),
        hex("08 05 01 01"),
        hex("08 0D 01 18"),
        speed_write(&full),
        hex("08 05 01 01"),
        back.clone(),
        hex("08 05 01 01"),
        back,
    ];
    assert_eq!(sent_after(&hub, opened), want);
    assert_eq!(hub.lock().unwrap().speed_writes, [full.to_vec()]);
    // Done: asked again, it sends nothing.
    assert!(core.rescue_fans(&sets)[0].1.is_ok());
    assert_eq!(hub.lock().unwrap().payloads.len(), opened + want.len());
    assert_eq!(hub.lock().unwrap().mode, 1);

    // Held by Candela's fan control: handed back.
    let (mut core, hub) = open(PID_DUO, duo());
    core.set_fan("fan1", FanSet::Duty(70.0)).unwrap();
    assert_eq!(hub.lock().unwrap().mode, 2);
    let from = hub.lock().unwrap().payloads.len();
    assert!(core.rescue_fans(&sets)[0].1.is_ok());
    assert_eq!(sent_after(&hub, from), [hex("08 01 03 00 01")]);
    assert_eq!(hub.lock().unwrap().mode, 1);
    drop(core);
    assert_eq!(hub.lock().unwrap().payloads.len(), from + 1);
}

// ── The third check (14.4 of `docs/protocols/corsair-commander-core-lcd.md`) ──

/// A COMMANDER CORE XT: LL fans on RGB ports 1–3 and fan headers 1–3, a 40-LED strip
/// iCUE set up on the 3-pin port.
fn xt() -> HubState {
    let mut s = HubState::new(384);
    s.detect = vec![(0, 0), (2, 16), (2, 16), (2, 16), (3, 0), (3, 0), (3, 0)];
    s.fans = vec![7, 7, 7, 1, 1, 1];
    s.rpm = vec![900, 910, 920, 0, 0, 0];
    s.temps = vec![Some(301), None];
    s.types = vec![vec![1], vec![2], vec![2], vec![2], vec![], vec![], vec![]];
    s.counts = vec![40, 0, 0, 0, 0, 0, 0];
    s
}

/// The start-up speeds as they go out (without the padding): `08 06 01`, the
/// block's length, the data type `07 00`, then per header `<header> 00 <percent> 00`.
fn speed_write(sets: &[(u8, u8)]) -> Vec<u8> {
    let p = protocol::speeds(sets);
    p[..p.iter().rposition(|&b| b != 0).unwrap() + 1].to_vec()
}

/// Item 3: opening ends with the start-up speeds, as soon as the fan headers are
/// known (it read them and wrote nothing before): the pump full, the fans at their
/// default, which follows the coolant read while opening, never below the floors. A
/// DUO is handed straight back instead. Speeds that can't be set fail the opening,
/// and the controller is handed back.
#[test]
fn the_start_up_speeds_go_out_at_the_end_of_the_opening() {
    let (_core, hub) = open(PID_CORE, icue_core(96));
    let opening = [
        "08 02 13", "08 02 03", "08 02 65", "08 02 57", "08 02 58", "08 01 03 00 02",
        "08 05 01 01", "08 0D 01 20", "08 08 01", "08 05 01 01",
        "08 05 01 01", "08 0D 01 1A", "08 08 01", "08 05 01 01",
        "08 05 01 01", "08 0D 01 17", "08 08 01", "08 05 01 01",
        "08 05 01 01", "08 0D 01 21", "08 08 01", "08 05 01 01",
        "08 05 01 01", "08 0D 01 1E", "08 08 01", "08 05 01 01",
        "08 05 01 01", "08 0D 01 18",
    ]
    .map(hex);
    let mut want = opening.to_vec();
    // 33.1 °C coolant: the fans' default is 50 %; the pump full, as fan control hasn't spoken.
    let sets = [(0, 100), (1, 50), (2, 50), (3, 50), (4, 50), (5, 50), (6, 50)];
    want.extend([speed_write(&sets), hex("08 05 01 01")]);
    assert_eq!(sent_after(&hub, 0), want);
    assert_eq!(hub.lock().unwrap().speed_writes, [sets.to_vec()]);
    assert_eq!(hub.lock().unwrap().mode, 2);
    // Hot coolant (47.5 °C): the fans' default is already full at the opening.
    let mut hot = icue_core(96);
    hot.temps = vec![Some(475), Some(301)];
    let (_core, hub) = open(PID_CORE, hot);
    assert_eq!(hub.lock().unwrap().speed_writes, [vec![(0, 100), (1, 100), (2, 100), (3, 100), (4, 100), (5, 100), (6, 100)]]);
    // The CORE (2022) with an LCD head whose ring isn't reported: the same, after
    // the ring was read again.
    let (_core, hub) = open(PID_CORE_2022, elite_lcd(64));
    assert_eq!(hub.lock().unwrap().speed_writes, [vec![(0, 100), (1, 50), (2, 50), (3, 50), (4, 50), (5, 50), (6, 50)]]);
    // The XT: six fan headers, no pump.
    let (_core, hub) = open(PID_CORE_XT, xt());
    assert_eq!(hub.lock().unwrap().speed_writes, [vec![(0, 50), (1, 50), (2, 50), (3, 50), (4, 50), (5, 50)]]);
    // The DUO is handed straight back: no speed.
    let (_core, hub) = open(PID_DUO, duo());
    assert!(hub.lock().unwrap().speed_writes.is_empty());
    assert_eq!(hub.lock().unwrap().mode, 1);
    // A write that reports an error is tried again (since the reviewer's finding 3;
    // before, one failure failed the opening): opened.
    let mut failing = icue_core(96);
    failing.speeds_fail = true;
    let (core, hub) = connect(PID_CORE, failing);
    assert!(core.is_ok());
    assert_eq!(hub.lock().unwrap().speed_writes, [sets.to_vec(), sets.to_vec()]);
    // Speeds that never go out: not opened, and handed back.
    let mut failing = icue_core(96);
    failing.speeds_refused = 3;
    let (core, hub) = connect(PID_CORE, failing);
    assert!(core.is_err_and(|e| e.contains("fans and pump")));
    assert_eq!(hub.lock().unwrap().mode, 1);
    assert_eq!(sent_after(&hub, 0).last(), Some(&hex("08 01 03 00 01")));
}

/// Items 1 and 2: opened as the emergency service opens it (no start), a COMMANDER
/// CORE, CORE (2022) or CORE XT holds the start-up speeds; the rescue is the hand-back
/// to its own mode, of every header at once, done once it is answered with 00. Every
/// header is only ever handed back. Nothing but the hand-back goes out after the
/// opening, not when it is asked again nor when it is dropped.
#[test]
fn the_emergency_service_hands_the_cores_back_with_one_set() {
    use candela_core::RescueBy;
    for (pid, state, sets) in [
        (PID_CORE, icue_core(96), vec![("pump", FanSet::Duty(100.0)), ("fan1", FanSet::Hardware), ("fan3", FanSet::Duty(100.0))]),
        (PID_CORE_2022, elite_lcd(64), vec![("pump", FanSet::Hardware), ("fan6", FanSet::Duty(100.0))]),
        (PID_CORE_XT, xt(), vec![("fan1", FanSet::Duty(100.0)), ("fan2", FanSet::Hardware)]),
    ] {
        let (mut core, hub) = open(pid, state);
        let channels = core.fan_channels();
        assert!(!channels.is_empty());
        assert!(channels.iter().all(|c| c.rescued_by == RescueBy::OneSet), "{pid:04x}");
        // Only ever handed back: no stop speed is offered, the emergency service
        // records and logs a hand-back.
        assert!(channels.iter().all(|c| c.can_hand_back && c.only_hands_back), "{pid:04x}");
        assert!(core.capabilities().notes.iter().any(|n| n.contains("runs the speeds set in it (by iCUE)")));
        let opened = hub.lock().unwrap().payloads.len();
        assert_eq!(hub.lock().unwrap().mode, 2, "{pid:04x}: opening holds it");
        let sets: Vec<(String, FanSet)> = sets.into_iter().map(|(c, s)| (c.to_string(), s)).collect();
        let done = core.rescue_fans(&sets);
        assert!(done.iter().all(|(_, r)| r.is_ok()), "{pid:04x}: {done:?}");
        assert_eq!(sent_after(&hub, opened), [hex("08 01 03 00 01")], "{pid:04x}");
        assert_eq!(hub.lock().unwrap().mode, 1);
        // Done: asked again, nothing goes out; a channel it hasn't isn't rescued.
        assert!(core.rescue_fans(&sets).iter().all(|(_, r)| r.is_ok()));
        let other = core.rescue_fans(&[("fan9".to_string(), FanSet::Duty(100.0))]);
        assert!(matches!(other[0].1, Err(DeviceError::Unsupported(_))));
        drop(core);
        assert_eq!(hub.lock().unwrap().payloads.len(), opened + 1, "{pid:04x}");
    }
}

/// Item 1: a hand-back the CORE refused or didn't answer isn't a rescue: every header
/// gets full speed, the hand-back goes out again when the emergency service asks
/// again, and counts once answered with 00. A
/// CORE Candela holds (started, lit) is handed back the same way, the colour stream
/// closed first.
#[test]
fn the_emergency_service_hands_a_core_back_again_until_it_says_so() {
    let mut state = icue_core(96);
    state.hand_backs_refused = 1;
    let (mut core, hub) = open(PID_CORE, state);
    let opened = hub.lock().unwrap().payloads.len();
    let sets = [("pump".to_string(), FanSet::Duty(100.0))];
    let done = core.rescue_fans(&sets);
    assert!(matches!(&done[0].1, Err(DeviceError::Protocol(e)) if e.contains("status 03")), "{done:?}");
    assert_eq!(hub.lock().unwrap().mode, 2, "it said no");
    hub.lock().unwrap().silent = true;
    assert!(matches!(core.rescue_fans(&sets)[0].1, Err(DeviceError::Timeout)));
    hub.lock().unwrap().silent = false;
    assert!(core.rescue_fans(&sets)[0].1.is_ok());
    // Since the reviewer's finding 2, each hand-back not answered 00 is followed by
    // full speed on every header (unanswered too while it hears nothing).
    let full: [(u8, u8); 7] = [(0, 100), (1, 100), (2, 100), (3, 100), (4, 100), (5, 100), (6, 100)];
    let back = hex("08 01 03 00 01");
    let want = [
        back.clone(),
        hex("08 05 01 01"),
        hex("08 0D 01 18"),
        speed_write(&full),
        hex("08 05 01 01"),
        back.clone(),
        hex("08 05 01 01"),
        back,
    ];
    assert_eq!(sent_after(&hub, opened), want);
    assert_eq!(hub.lock().unwrap().speed_writes.last(), Some(&full.to_vec()));
    assert_eq!(hub.lock().unwrap().mode, 1);

    let (mut core, hub) = open(PID_CORE, icue_core(96));
    core.start().unwrap();
    let from = hub.lock().unwrap().payloads.len();
    assert!(core.rescue_fans(&sets)[0].1.is_ok());
    // The colour stream's close (`08 05 01 00`, its zero cut as padding), then the hand-back.
    assert_eq!(sent_after(&hub, from), [hex("08 05 01"), hex("08 01 03 00 01")]);
    assert_eq!(hub.lock().unwrap().mode, 1);
}

/// Item 4 of 14.4 and question 34 of `docs/protocols/corsair-coolers-psu.md`: any fan
/// header of the CORE XT or the DUO can be marked as a pump's (the Commander Pro's
/// option): while Candela sets the speeds it then is a pump channel that never gets
/// less than 60 %, at once, by default and in the link, also with no fan seen on it.
/// The CORE, with its pump port, has no such option.
#[test]
fn a_header_of_the_xt_or_the_duo_marked_as_a_pump_never_gets_less_than_60() {
    let (mut core, hub) = open(PID_CORE_XT, xt());
    let keys: Vec<String> = core.options().into_iter().filter(|o| o.key.ends_with("_drives")).map(|o| o.key).collect();
    assert_eq!(keys, ["fan1_drives", "fan2_drives", "fan3_drives", "fan4_drives", "fan5_drives", "fan6_drives"]);
    let option = core.options().into_iter().find(|o| o.key == "fan2_drives").unwrap();
    assert_eq!((option.label.as_str(), option.group.as_deref()), ("Fan header 2", Some(OPTION_GROUP_LAYOUT)));
    assert_eq!((option.help.as_str(), option.value.clone()), (DRIVES_HELP, serde_json::json!("Fan")));
    core.start().unwrap();
    core.set_fan("fan2", FanSet::Duty(30.0)).unwrap();
    assert_eq!(hub.lock().unwrap().speed_writes.last().unwrap()[1], (1, 30));
    // Marked: raised to 60 % at once, and its channel is a pump's.
    core.set_option("fan2_drives", &serde_json::json!("Pump")).unwrap();
    assert_eq!(hub.lock().unwrap().speed_writes.last().unwrap()[1], (1, 60));
    let pump = core.fan_channels().into_iter().find(|c| c.id == "fan2").unwrap();
    assert_eq!((pump.kind, pump.lowest_duty()), (candela_core::FanKind::Pump, 60.0));
    assert!(pump.only_hands_back && pump.rescued_by == candela_core::RescueBy::OneSet);
    assert_eq!(option_value(&core, "fan2_drives"), Some(serde_json::json!("Pump")));
    let writes = hub.lock().unwrap().speed_writes.len();
    core.set_fan("fan2", FanSet::Duty(10.0)).unwrap();
    assert_eq!(hub.lock().unwrap().speed_writes.len(), writes, "already at 60 %");
    core.set_fan("fan2", FanSet::Duty(80.0)).unwrap();
    assert_eq!(hub.lock().unwrap().speed_writes.last().unwrap()[1], (1, 80));
    // A header with no fan seen, marked: the pump's default (fan control has spoken).
    core.set_option("fan5_drives", &serde_json::json!("Pump")).unwrap();
    assert_eq!(hub.lock().unwrap().speed_writes.last().unwrap()[4], (4, 75));
    let found = core.detect_attached().unwrap();
    assert_eq!(found.fans[1].found, candela_core::attached::FanFound::Pump);
    assert_eq!(found.fans[0].found, candela_core::attached::FanFound::Fan);
    // Below 60 % can't go out for a pump's header, 20 % still for the others.
    assert!(core.link.transaction(|l| l.write_endpoint(ep::SET_SPEEDS, &protocol::speeds(&[(1, 59)]))).is_err());
    assert!(core.link.transaction(|l| l.write_endpoint(ep::SET_SPEEDS, &protocol::speeds(&[(4, 59)]))).is_err());
    assert!(core.link.transaction(|l| l.write_endpoint(ep::SET_SPEEDS, &protocol::speeds(&[(0, 20), (1, 60)]))).is_ok());
    assert!(core.set_option("fan7_drives", &serde_json::json!("Pump")).is_err());
    assert!(core.set_option("fan1_drives", &serde_json::json!("Heater")).is_err());
    // Back to a fan: 20 % at least again.
    core.set_option("fan2_drives", &serde_json::json!("Fan")).unwrap();
    assert_eq!(core.fan_channels()[1].lowest_duty(), 20.0);
    assert!(core.link.transaction(|l| l.write_endpoint(ep::SET_SPEEDS, &protocol::speeds(&[(1, 20)]))).is_ok());

    // A mark the service restores right after the opening, before the start: at
    // once, at full speed while fan control hasn't spoken.
    let (mut core, hub) = open(PID_CORE_XT, xt());
    core.set_option("fan1_drives", &serde_json::json!("Pump")).unwrap();
    assert_eq!(hub.lock().unwrap().speed_writes.last().unwrap()[0], (0, 100));

    // The DUO, left alone: marked without a word to it; taken by fan control, 60 % at least.
    let (mut core, hub) = open(PID_DUO, duo());
    let keys: Vec<String> = core.options().into_iter().filter(|o| o.key.ends_with("_drives")).map(|o| o.key).collect();
    assert_eq!(keys, ["fan1_drives", "fan2_drives"]);
    let sent = hub.lock().unwrap().payloads.len();
    core.set_option("fan1_drives", &serde_json::json!("Pump")).unwrap();
    assert_eq!(hub.lock().unwrap().payloads.len(), sent);
    core.set_fan("fan1", FanSet::Duty(30.0)).unwrap();
    assert_eq!(hub.lock().unwrap().speed_writes.last().unwrap(), &[(0, 60), (1, 50)]);
    assert_eq!(core.fan_channels()[0].kind, candela_core::FanKind::Pump);

    // The CORE has its pump port: no such option.
    let (core, _) = open(PID_CORE, icue_core(96));
    assert!(core.options().iter().all(|o| !o.key.ends_with("_drives")));
    assert!(core.link.pumps == [0], "its attached pump is held to its floor in the link too");
}

// ── After the review of the third check ──

/// Finding 1: a stop whose hand-back the shared lock kept back (another program held
/// it for over a second) tries again, and the controller counts as handed back only
/// once it answered. One that never got through is the stop's error, and dropping the
/// device tries once more.
#[test]
fn a_stop_tries_the_hand_back_again_while_the_lock_is_busy() {
    use crate::corsair_guard::TAKEN_NEXT;
    let back = [hex("08 05 01"), hex("08 01 03 00 01")];
    // Busy once, then free: handed back by the second try, once.
    let (mut core, hub) = open(PID_CORE, icue_core(96));
    core.start().unwrap();
    let from = hub.lock().unwrap().payloads.len();
    TAKEN_NEXT.set(1);
    core.stop().unwrap();
    assert_eq!(TAKEN_NEXT.get(), 0, "it asked for the lock again");
    assert_eq!(sent_after(&hub, from), back);
    assert_eq!(hub.lock().unwrap().mode, 1);
    assert!(!core.software);
    drop(core);
    assert_eq!(hub.lock().unwrap().payloads.len(), from + back.len(), "nothing at the drop");
    // Busy for every try: the stop fails with nothing sent, still holding it, and the
    // drop hands it back.
    let (mut core, hub) = open(PID_CORE, icue_core(96));
    core.start().unwrap();
    let from = hub.lock().unwrap().payloads.len();
    TAKEN_NEXT.set(BACK_TRIES);
    assert!(matches!(core.stop(), Err(DeviceError::Io(e)) if e.contains("lock")));
    assert_eq!(TAKEN_NEXT.get(), 0, "{BACK_TRIES} tries");
    assert_eq!(hub.lock().unwrap().payloads.len(), from, "nothing went out");
    assert!(core.software && core.colours_open);
    assert_eq!(hub.lock().unwrap().mode, 2);
    drop(core);
    assert_eq!(sent_after(&hub, from), back);
    assert_eq!(hub.lock().unwrap().mode, 1);
    // A DUO held by fan control, the same.
    let (mut core, hub) = open(PID_DUO, duo());
    core.set_fan("fan1", FanSet::Duty(70.0)).unwrap();
    let from = hub.lock().unwrap().payloads.len();
    TAKEN_NEXT.set(BACK_TRIES);
    assert!(core.stop().is_err());
    assert_eq!(hub.lock().unwrap().payloads.len(), from);
    TAKEN_NEXT.set(1);
    core.stop().unwrap();
    assert_eq!(sent_after(&hub, from), [hex("08 01 03 00 01")]);
    assert_eq!(hub.lock().unwrap().mode, 1);
    drop(core);
    assert_eq!(hub.lock().unwrap().payloads.len(), from + 1);
}

/// Finding 2: a rescue whose hand-back went out and wasn't answered with 00 sets every
/// header to full speed (the speed message every opening sends) before the next try,
/// so a controller that never takes the hand-back isn't left at the start-up speeds of
/// the fresh opening (on an XT 50 %, also on a header with a pump, as a rescue doesn't
/// know the user's marks). Answered 00 at once, nothing more goes out.
#[test]
fn a_hand_back_the_rescue_doesnt_get_through_leaves_every_header_at_full_speed() {
    let sets = [("fan1".to_string(), FanSet::Duty(100.0))];
    let back = hex("08 01 03 00 01");
    // Answered 00 at once: the hand-back alone.
    let (mut core, hub) = open(PID_CORE_XT, xt());
    let opened = hub.lock().unwrap().payloads.len();
    assert_eq!(hub.lock().unwrap().speed_writes, [vec![(0, 50), (1, 50), (2, 50), (3, 50), (4, 50), (5, 50)]]);
    assert!(core.rescue_fans(&sets)[0].1.is_ok());
    assert_eq!(sent_after(&hub, opened), std::slice::from_ref(&back));
    assert_eq!(hub.lock().unwrap().speed_writes.len(), 1, "no speed");
    // Not 00: all six headers at full speed, then the hand-back again at the next try.
    let mut state = xt();
    state.hand_backs_refused = 1;
    let (mut core, hub) = open(PID_CORE_XT, state);
    let opened = hub.lock().unwrap().payloads.len();
    assert!(core.rescue_fans(&sets)[0].1.is_err());
    let full: [(u8, u8); 6] = [(0, 100), (1, 100), (2, 100), (3, 100), (4, 100), (5, 100)];
    assert_eq!(hub.lock().unwrap().speed_writes.last(), Some(&full.to_vec()));
    assert!(core.rescue_fans(&sets)[0].1.is_ok());
    let want = [back.clone(), hex("08 05 01 01"), hex("08 0D 01 18"), speed_write(&full), hex("08 05 01 01"), back.clone()];
    assert_eq!(sent_after(&hub, opened), want);
    assert_eq!(hub.lock().unwrap().mode, 1);
    drop(core);
    assert_eq!(hub.lock().unwrap().payloads.len(), opened + want.len(), "done: nothing at the drop");
    // Never taken: left at full speed; dropped, it is handed back once more.
    let mut state = icue_core(96);
    state.hand_backs_refused = 9;
    let (mut core, hub) = open(PID_CORE, state);
    let opened = hub.lock().unwrap().payloads.len();
    let pump = [("pump".to_string(), FanSet::Duty(100.0))];
    for _ in 0..2 {
        assert!(core.rescue_fans(&pump)[0].1.is_err());
    }
    let full: Vec<(u8, u8)> = (0..7).map(|ch| (ch, 100)).collect();
    assert_eq!(hub.lock().unwrap().speed_writes[1..], [full.clone(), full]);
    drop(core);
    let sent = sent_after(&hub, opened);
    assert_eq!(sent.len(), 2 * 5 + 1);
    assert_eq!(sent.last(), Some(&back));
    assert_eq!(hub.lock().unwrap().mode, 2, "it never took it: at full speed");
}

/// Finding 3: a start-up speed write the controller refuses is tried again, three
/// times in all (Open Link Hub repeats one while the answer isn't 00, 4.4 of the
/// coolers' description); refused every time, the opening fails and the controller
/// is handed back.
#[test]
fn a_refused_start_up_speed_write_is_tried_again() {
    let sets: [(u8, u8); 7] = [(0, 100), (1, 50), (2, 50), (3, 50), (4, 50), (5, 50), (6, 50)];
    let tried = [hex("08 05 01 01"), hex("08 0D 01 18"), speed_write(&sets), hex("08 05 01 01")];
    let mut state = icue_core(96);
    state.speeds_refused = 2;
    let (core, hub) = connect(PID_CORE, state);
    assert!(core.is_ok());
    let sent = sent_after(&hub, 0);
    assert!(sent.ends_with(&[tried.clone(), tried.clone(), tried.clone()].concat()), "{sent:02x?}");
    assert_eq!(hub.lock().unwrap().speed_writes, [sets.to_vec()]);
    assert_eq!(hub.lock().unwrap().mode, 2);
    drop(core);
    let mut state = icue_core(96);
    state.speeds_refused = 3;
    let (core, hub) = connect(PID_CORE, state);
    assert!(core.is_err_and(|e| e.contains("couldn't set its fans and pump")));
    let mut want = [tried.clone(), tried.clone(), tried].concat();
    want.push(hex("08 01 03 00 01"));
    let sent = sent_after(&hub, 0);
    assert!(sent.ends_with(&want), "{sent:02x?}");
    assert!(hub.lock().unwrap().speed_writes.is_empty());
    assert_eq!(hub.lock().unwrap().mode, 1);
}

/// A CORE whose pump header is still starting up, with nothing else saying a pump is
/// there.
fn unsure() -> HubState {
    let mut s = elite_lcd(96);
    s.fans[0] = 0x04;
    s.rpm[0] = 0;
    s.pump_port = None;
    s
}

/// Finding 4: while it is unsure what is on the pump port, the port still gets the
/// pump's speeds in every write (iCUE names all seven channels in every write,
/// connected or not, research note §5.3): full at first, then the pump's default,
/// never below its floor. A pump port known to be empty is left out, as before.
#[test]
fn an_unsure_pump_port_gets_the_pumps_speeds() {
    let (mut core, hub) = open(PID_CORE, unsure());
    assert_eq!(core.found.pump, Pump::Unsure);
    assert!(!core.fan_channels().iter().any(|c| c.id == "pump"), "nothing to set by hand");
    assert_eq!(hub.lock().unwrap().speed_writes, [vec![(0, 100), (1, 50), (2, 50), (3, 50), (4, 50), (5, 50), (6, 50)]]);
    core.settle_until = None;
    core.start().unwrap();
    assert_eq!(hub.lock().unwrap().speed_writes.last().unwrap()[0], (0, 75));
    core.set_fan("fan1", FanSet::Duty(30.0)).unwrap();
    assert_eq!(hub.lock().unwrap().speed_writes.last().unwrap()[..2], [(0, 75), (1, 30)]);
    // Known to be empty (header 0 reads 00, property 65 reads 3): left out.
    let mut s = elite_lcd(96);
    s.detect[0] = (3, 0);
    s.fans[0] = 0x00;
    s.rpm[0] = 0;
    s.pump_port = Some(3);
    let (_core, hub) = open(PID_CORE, s);
    assert_eq!(hub.lock().unwrap().speed_writes, [vec![(1, 50), (2, 50), (3, 50), (4, 50), (5, 50), (6, 50)]]);
}

/// Finding 8: the CORE's link refuses a speed write that gives its pump port less than
/// the pump's floor, whatever asked for it, with the pump attached or unsure; 60 %
/// goes, and the fans' 20 %.
#[test]
fn the_cores_link_never_sends_its_pump_port_less_than_60() {
    for state in [icue_core(96), unsure()] {
        let (mut core, hub) = open(PID_CORE, state);
        let writes = hub.lock().unwrap().speed_writes.len();
        let mut write = |sets: &[(u8, u8)]| core.link.transaction(|l| l.write_endpoint(ep::SET_SPEEDS, &protocol::speeds(sets)));
        assert!(matches!(write(&[(0, 59), (1, 50)]), Err(CoreError::Garbled(e)) if e.contains("below 60 %")));
        assert!(write(&[(1, 20), (0, 0)]).is_err());
        assert_eq!(hub.lock().unwrap().speed_writes.len(), writes, "neither went out");
        assert!(write(&[(0, 60), (1, 20)]).is_ok());
        assert_eq!(hub.lock().unwrap().speed_writes.last().unwrap(), &[(0, 60), (1, 20)]);
    }
}

/// Finding 8: an opening that fails half-way, as the emergency service's fresh one
/// can (the fan headers' read refused after the LED detection). What went out, in
/// order: the reads, then the hand-back; no port types, no speeds, no colours.
#[test]
fn an_opening_that_fails_half_way_hands_it_back_and_sends_nothing_else() {
    let mut state = icue_core(96);
    state.refused_reads = vec![ep::FAN_STATES];
    let (core, hub) = connect(PID_CORE, state);
    assert!(core.is_err_and(|e| e.contains("couldn't read what is connected")));
    let want = [
        "08 02 13", "08 02 03", "08 02 65", "08 02 57", "08 02 58", "08 01 03 00 02",
        "08 05 01 01", "08 0D 01 20", "08 08 01", "08 05 01 01",
        "08 05 01 01", "08 0D 01 1A", "08 08 01", "08 05 01 01",
        "08 01 03 00 01",
    ]
    .map(hex);
    assert_eq!(sent_after(&hub, 0), want);
    let h = hub.lock().unwrap();
    assert_eq!(h.mode, 1);
    assert!(h.type_writes.is_empty() && h.speed_writes.is_empty() && h.frames.is_empty());
}
