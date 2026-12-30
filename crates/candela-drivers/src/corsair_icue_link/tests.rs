//! The driver against a simulated hub that answers as the research note says the
//! real one does, records what it was sent, and fails the test on any report
//! outside the whitelist.

use super::*;
use candela_core::products::component::ComponentSource;
use std::collections::VecDeque;
use std::sync::Mutex;

const NO_WAIT: Timing = Timing {
    settle: Duration::ZERO,
    first_frame: Duration::ZERO,
    retry: Duration::ZERO,
};

const QX: u8 = 0x01;
const AIO: u8 = 0x07;
const RX: u8 = 0x13;

/// What is left of an open endpoint's answer.
struct Unread {
    data: Vec<u8>,
    data_type: [u8; 2],
    at: usize,
}

#[derive(Default)]
struct HubState {
    software: bool,
    colours_open: bool,
    /// Every device on the chains: channel, type, model, id.
    devices: Vec<(u8, u8, u8, String)>,
    /// Self-descriptions by channel: name, LEDs.
    descriptions: BTreeMap<u8, (String, u16)>,
    rpm: BTreeMap<u8, i16>,
    temps: BTreeMap<u8, i16>,
    open: Option<(u8, u8)>,
    unread: Option<Unread>,
    answers: VecDeque<Vec<u8>>,
    /// Every report written.
    log: Vec<Vec<u8>>,
    /// Colour frames shown (RGB bytes), and the one coming in: its block's size and bytes.
    frames: Vec<Vec<u8>>,
    incoming: Option<(usize, Vec<u8>)>,
    /// Speed writes: (channel, percent) each.
    speeds: Vec<Vec<(u8, u8)>>,
    /// What endpoint 20 answers after its data type.
    measured: Option<Vec<u8>>,
    /// The next this many speed writes arrive, and report an error all the same.
    speeds_fail: u32,
    /// Reads go unanswered.
    silent_reads: bool,
    /// The next this many hand-backs are neither heard nor answered.
    deaf_to_hand_backs: u32,
    /// What a hand-back is answered with instead (else `00`, or `03` from a hub that
    /// isn't in software mode).
    hand_back_status: Option<u8>,
    /// Nothing is heard or answered.
    silent: bool,
}

/// An answer: `00 00 <echo> <status> <rest>`, 512 bytes.
fn answer(echo: u8, status: u8, rest: &[u8]) -> Vec<u8> {
    let mut a = vec![0u8; protocol::PAYLOAD];
    a[2] = echo;
    a[3] = status;
    let n = rest.len().min(protocol::PAYLOAD - 4);
    a[4..4 + n].copy_from_slice(&rest[..n]);
    a
}

impl HubState {
    /// What an endpoint answers (after its data type), if anything.
    fn endpoint(&self, target: u8, e: u8) -> Option<(Vec<u8>, [u8; 2])> {
        let values = |map: &BTreeMap<u8, i16>| {
            let count = map.keys().max().map_or(1, |&c| c + 1);
            let mut d = vec![count];
            for ch in 0..count {
                match map.get(&ch) {
                    Some(v) if ch > 0 => d.extend([protocol::OK, v.to_le_bytes()[0], v.to_le_bytes()[1]]),
                    _ => d.extend([0x01, 0x00, 0x00]),
                }
            }
            d
        };
        match (target, e) {
            (HUB, ep::DEVICES) => {
                let highest = self.devices.iter().map(|d| d.0).max().unwrap_or(0);
                let mut d = vec![highest];
                for ch in 1..=highest {
                    match self.devices.iter().find(|d| d.0 == ch) {
                        Some((_, kind, model, id)) => {
                            d.extend([0x00, 0x00, *kind, *model, 0x00, 0x00, 0x05, id.len() as u8]);
                            d.extend(id.as_bytes());
                        }
                        None => d.extend([0u8; 8]),
                    }
                }
                Some((d, data_type::DEVICES))
            }
            (HUB, ep::MEASURED) => Some((self.measured.clone()?, [0x0F, 0x00])),
            (HUB, ep::SPEEDS) => Some((values(&self.rpm), data_type::SPEEDS)),
            (HUB, ep::TEMPERATURES) => Some((values(&self.temps), data_type::TEMPERATURES)),
            (ch, ep::DESCRIPTION) if ch != HUB => {
                let (name, leds) = self.descriptions.get(&ch)?;
                let mut fields = vec![3, name.len() as u8];
                fields.extend(name.as_bytes());
                fields.extend([12, *leds as u8]);
                fields.extend(std::iter::repeat_n(0x01, usize::from(*leds)));
                let mut d = vec![0x00, 0x00];
                d.extend((fields.len() as u16).to_le_bytes());
                d.extend(fields);
                Some((d, data_type::DESCRIPTION))
            }
            _ => None,
        }
    }

    fn read(&mut self) -> Vec<u8> {
        if !self.software {
            return answer(0x08, protocol::WRONG_MODE, &[]);
        }
        let Some(u) = &mut self.unread else {
            return answer(0x08, 0x01, &[]);
        };
        if u.at == 0 {
            let n = u.data.len().min(protocol::PAYLOAD - 6);
            let mut rest = u.data_type.to_vec();
            rest.extend(&u.data[..n]);
            u.at = n;
            answer(0x08, protocol::OK, &rest)
        } else {
            let from = u.at.min(u.data.len());
            let n = (u.data.len() - from).min(protocol::PAYLOAD - 4);
            u.at = from + n;
            answer(0x08, protocol::OK, &u.data[from..from + n])
        }
    }

    fn speed_write(&mut self, c: &[u8]) -> Vec<u8> {
        if !self.software {
            return answer(0x06, protocol::WRONG_MODE, &[]);
        }
        assert_eq!(self.open, Some((HUB, ep::SET_SPEEDS)), "speeds go to the open speed endpoint");
        let n = usize::from(c[8]);
        let sets: Vec<(u8, u8)> = (0..n)
            .map(|i| {
                let e = &c[9 + 4 * i..13 + 4 * i];
                assert_eq!((e[1], e[3]), (0x00, 0x00), "percent mode, at most 100");
                (e[0], e[2])
            })
            .collect();
        // The hub runs the fans on a COMMANDER DUO's headers, and an HXi SHIFT's fan:
        // their records are in every speed write (the description's items 11 and 14).
        for &(ch, kind, model, _) in &self.devices {
            let least = match (kind, model) {
                (types::COMMANDER_DUO, 0) => 20,
                (0x0B, 0..=2) => 50,
                _ => continue,
            };
            assert!(sets.iter().any(|&(c, p)| c == ch && p >= least), "channel {ch} in {sets:?}");
        }
        self.speeds.push(sets);
        answer(0x06, protocol::OK, &[])
    }

    fn colour_piece(&mut self, c: &[u8]) -> Vec<u8> {
        let piece = &c[2..];
        if c[0] == 0x06 {
            let total = usize::from(u16::from_le_bytes([piece[0], piece[1]])) + 4;
            self.incoming = Some((total, piece[..total.min(protocol::PIECE)].to_vec()));
        } else {
            let (total, buf) = self.incoming.as_mut().expect("a first piece before the rest");
            let take = (*total - buf.len()).min(protocol::PIECE);
            buf.extend(&piece[..take]);
        }
        if let Some((total, buf)) = &self.incoming
            && buf.len() == *total
        {
            assert_eq!(&buf[2..6], &[0x00, 0x00, 0x12, 0x00], "a colour block");
            if self.software && self.colours_open {
                self.frames.push(buf[6..].to_vec());
            }
            self.incoming = None;
        }
        answer(c[0], protocol::OK, &[])
    }
}

/// A simulated hub with devices `(channel, type, model)`.
#[derive(Clone, Default)]
struct FakeHub(Arc<Mutex<HubState>>);

impl FakeHub {
    fn with(devices: &[(u8, u8, u8)]) -> Self {
        let hub = Self::default();
        hub.state().devices = devices
            .iter()
            .map(|&(ch, kind, model)| (ch, kind, model, format!("{kind:02X}{model:02X}{ch:02X}{:020X}", 0x51DE_u64)))
            .collect();
        hub
    }

    fn state(&self) -> std::sync::MutexGuard<'_, HubState> {
        self.0.lock().unwrap()
    }

    /// Every command sent, without its target and the `01`, trailing zeros cut.
    fn commands(&self) -> Vec<Vec<u8>> {
        self.state()
            .log
            .iter()
            .map(|r| {
                let c = &r[3..];
                let end = c.iter().rposition(|&b| b != 0).map_or(0, |i| i + 1);
                c[..end].to_vec()
            })
            .collect()
    }

    fn clear(&self) {
        let mut s = self.state();
        s.log.clear();
        s.frames.clear();
        s.speeds.clear();
    }
}

impl HidIo for FakeHub {
    fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
        assert!(protocol::allowed(data), "a command outside the whitelist: {:02x?}", &data[..data.len().min(12)]);
        let mut s = self.state();
        s.log.push(data.to_vec());
        if s.silent {
            return Ok(data.len());
        }
        let target = data[1];
        let c = data[3..].to_vec();
        assert_ne!(target, protocol::PSU, "nothing goes to the power supply's address");
        let reply = match c[..] {
            [0x02, 0x13, ..] => answer(0x02, protocol::OK, &[2, 9, 0xE8, 0x01]),
            [0x01, 0x03, 0x00, 0x01, ..] if s.deaf_to_hand_backs > 0 => {
                s.deaf_to_hand_backs -= 1;
                return Ok(data.len());
            }
            [0x01, 0x03, 0x00, m, ..] => {
                // A hub not in software mode answers "not in software mode" (the
                // research note).
                let status = match s.hand_back_status {
                    Some(status) if m == 0x01 => status,
                    _ if m == 0x01 && !s.software => protocol::WRONG_MODE,
                    _ => protocol::OK,
                };
                s.software = m == 0x02;
                s.colours_open = false;
                s.open = None;
                answer(0x01, status, &[])
            }
            [0x05, 0x01, 0x01, _, ..] => {
                s.open = None;
                s.unread = None;
                answer(0x05, protocol::OK, &[])
            }
            [0x0D, 0x01, e, ..] => {
                s.open = Some((target, e));
                s.unread = s.endpoint(target, e).map(|(data, data_type)| Unread { data, data_type, at: 0 });
                answer(0x0D, protocol::OK, &[])
            }
            [0x08, 0x01, ..] if s.silent_reads => return Ok(data.len()),
            [0x08, 0x01, ..] => s.read(),
            [0x06, 0x01, ..] if s.speeds_fail > 0 => {
                s.speeds_fail -= 1;
                s.speed_write(&c);
                return Err(DeviceError::Io("the write failed".into()));
            }
            [0x06, 0x01, ..] => s.speed_write(&c),
            [0x0D, 0x00, 0x22, ..] => {
                s.colours_open = s.software;
                answer(0x0D, protocol::OK, &[])
            }
            [0x06 | 0x07, 0x00, ..] => s.colour_piece(&c),
            _ => panic!("unexpected command {:02x?}", &c[..4]),
        };
        s.answers.push_back(reply);
        Ok(data.len())
    }

    fn read_timeout(&mut self, buf: &mut [u8], _timeout_ms: i32) -> DeviceResult<usize> {
        match self.state().answers.pop_front() {
            Some(a) => {
                let n = a.len().min(buf.len());
                buf[..n].copy_from_slice(&a[..n]);
                Ok(n)
            }
            None => Err(DeviceError::Timeout),
        }
    }

    fn send_feature_report(&mut self, _data: &[u8]) -> DeviceResult<()> {
        panic!("the hub takes no feature reports")
    }

    fn get_feature_report(&mut self, _buf: &mut [u8]) -> DeviceResult<usize> {
        panic!("the hub takes no feature reports")
    }
}

fn info() -> DeviceInfo {
    DeviceInfo {
        id: "corsair_icue_link:1b1c:0c3f:TEST".into(),
        name: NAME.into(),
        vendor: "Corsair".into(),
        kind: DeviceKind::Fan,
        driver: DRIVER.into(),
        location: "test".into(),
        serial: None,
        firmware: None,
        product: Some(ICUE_LINK_HUB.into()),
    }
}

fn open_with(fake: &FakeHub, set: ComponentSet) -> LinkHub<FakeHub> {
    LinkHub::connect(fake.clone(), info(), Guard::none(), NO_WAIT, Arc::new(set)).unwrap()
}

fn open(fake: &FakeHub) -> LinkHub<FakeHub> {
    open_with(fake, ComponentSet::with_builtins())
}

fn zone_names(hub: &LinkHub<FakeHub>) -> Vec<(String, usize)> {
    hub.zones().iter().map(|z| (z.name.clone(), z.led_count)).collect()
}

/// Two QX fans, an empty channel, an H150i and an RX fan without lights.
fn rig() -> FakeHub {
    FakeHub::with(&[(1, QX, 0), (2, QX, 0), (4, AIO, 2), (5, RX, 0)])
}

/// A component of the user's: a ring of `leds` LEDs fitting `fits`.
fn user_layout(id: &str, name: &str, leds: u16, fits: &[&str]) -> ComponentDef {
    let json = serde_json::json!({
        "id": id, "name": name, "vendor": "Me", "size_mm": [100, 100],
        "groups": [{ "name": "Ring", "shape": "ring", "count": leds, "center": [50, 50], "radius": 40 }],
        "fits": fits,
    });
    ComponentDef::parse(&json.to_string()).unwrap()
}

/// Opening switches to software mode, reads the list and sets every speed at once
/// (the speed write at the end is new with the description's item 18: before, nothing
/// went out until the start).
#[test]
fn opening_reads_the_chain_and_lays_it_out() {
    let fake = rig();
    let hub = open(&fake);
    let cmds = fake.commands();
    assert_eq!(
        cmds[..6],
        [
            vec![0x02, 0x13],
            vec![0x01, 0x03, 0x00, 0x02],
            vec![0x05, 0x01, 0x01, 0x36],
            vec![0x0D, 0x01, 0x36],
            vec![0x08, 0x01],
            vec![0x05, 0x01, 0x01, 0x36],
        ]
    );
    assert_eq!(cmds[6..8], [vec![0x05, 0x01, 0x01, 0x18], vec![0x0D, 0x01, 0x18]]);
    assert_eq!(cmds[8][..2], [0x06, 0x01]);
    assert_eq!(cmds[9..], [vec![0x05, 0x01, 0x01, 0x18]]);
    assert_eq!(
        zone_names(&hub),
        [("1 · QX120 RGB".into(), 34), ("2 · QX120 RGB".into(), 34), ("4 · H150i pump head".into(), 20)]
    );
    assert_eq!(hub.info().kind, DeviceKind::Cooler, "a pump on the chain");
    assert_eq!(hub.info().firmware.as_deref(), Some("2.9.488"));
    // The two fans make a row, the pump another.
    let drawing = hub.drawing().unwrap();
    let rows: Vec<&str> = drawing.groups.iter().map(|g| g.name.as_str()).collect();
    assert_eq!(rows, ["QX120 RGB · 1–2", "H150i pump head · 4"]);
    // Every fan and pump is a channel, keyed by its own id, the RX too.
    let channels: Vec<(String, candela_core::FanKind, Option<f32>)> =
        hub.fan_channels().into_iter().map(|c| (c.name, c.kind, c.floor)).collect();
    assert_eq!(
        channels,
        [
            ("1 · QX120 RGB".into(), candela_core::FanKind::Fan, None),
            ("2 · QX120 RGB".into(), candela_core::FanKind::Fan, None),
            ("4 · H150i pump head".into(), candela_core::FanKind::Pump, Some(PUMP_FLOOR)),
            ("5 · RX".into(), candela_core::FanKind::Fan, None),
        ]
    );
    assert_eq!(hub.fan_channels()[0].id, "010001000000000000000051de");
    assert!(fake.state().software, "the hub stays taken for the start that follows");
}

#[test]
fn starting_opens_the_colour_stream_and_sets_every_speed() {
    let fake = rig();
    let mut hub = open(&fake);
    fake.clear();
    hub.start().unwrap();
    let cmds = fake.commands();
    assert_eq!(&cmds[..2], &[vec![0x05, 0x01, 0x01, 0x22], vec![0x0D, 0x00, 0x22]]);
    assert_eq!(cmds[2][..2], [0x06, 0x00], "then a black frame");
    // 88 LEDs, all black, as the first frame.
    assert_eq!(fake.state().frames, [vec![0u8; 3 * 88]]);
    // Every fan at 50 % (nothing read yet), the pump full (fan control not heard
    // yet), in channel order.
    assert_eq!(fake.state().speeds, [vec![(1, 50), (2, 50), (4, 100), (5, 50)]]);
    // Then the first readings.
    assert!(cmds.iter().any(|c| c[..] == [0x0D, 0x01, 0x17]) && cmds.iter().any(|c| c[..] == [0x0D, 0x01, 0x21]));
}

#[test]
fn frames_go_out_when_they_change() {
    let fake = rig();
    let mut hub = open(&fake);
    hub.start().unwrap();
    fake.clear();
    let red = vec![Rgb::new(255, 0, 0); 88];
    hub.write_frame(&red).unwrap();
    hub.write_frame(&red).unwrap();
    let mut blue = red.clone();
    blue[87] = Rgb::new(0, 0, 255);
    hub.write_frame(&blue).unwrap();
    let frames = fake.state().frames.clone();
    assert_eq!(frames.len(), 2, "the repeated frame isn't sent again");
    assert_eq!(&frames[0][..6], &[255, 0, 0, 255, 0, 0]);
    assert_eq!(&frames[1][87 * 3..], &[0, 0, 255], "the pump head's last LED");
    // A frame of the wrong length is refused.
    assert!(hub.write_frame(&red[..10]).is_err());
}

#[test]
fn the_hub_is_read_every_second_which_keeps_it_taken() {
    let fake = rig();
    fake.state().rpm = BTreeMap::from([(1, 900), (2, 910), (4, 2700)]);
    fake.state().temps = BTreeMap::from([(1, 251), (4, 342)]);
    let mut hub = open(&fake);
    hub.start().unwrap();
    fake.clear();
    // Within the second: nothing is read.
    hub.keepalive().unwrap();
    assert!(fake.commands().is_empty());
    // A second later.
    hub.polled = Some(Instant::now() - POLL);
    hub.keepalive().unwrap();
    let reads = fake.commands().iter().filter(|c| c[..] == [0x08, 0x01]).count();
    assert_eq!(reads, 2, "speeds and temperatures");
    let rpm: Vec<Option<u32>> = hub.fan_readings().into_iter().map(|r| r.rpm).collect();
    assert_eq!(rpm, [Some(900), Some(910), Some(2700), None]);
    let sensors: Vec<(String, f64)> = hub.sensor_readings().into_iter().map(|s| (s.label, s.value)).collect();
    assert_eq!(
        sensors,
        [("QX120 RGB air (1)".into(), 25.1), ("H150i pump head coolant (4)".into(), 34.2)]
    );
    assert!(hub.sensor_readings()[1].id.ends_with("/070204000000000000000051de/temp"));
}

#[test]
fn speeds_follow_the_user_and_never_drop_below_the_floors() {
    let fake = rig();
    let mut hub = open(&fake);
    hub.start().unwrap();
    let ids: Vec<String> = hub.fan_channels().into_iter().map(|c| c.id).collect();
    fake.clear();
    hub.set_fan(&ids[0], FanSet::Duty(10.0)).unwrap();
    hub.set_fan(&ids[2], FanSet::Duty(30.0)).unwrap();
    hub.set_fan(&ids[3], FanSet::Duty(80.4)).unwrap();
    assert_eq!(
        fake.state().speeds.last().unwrap(),
        &vec![(1, 20), (2, 50), (4, 50), (5, 80)],
        "fans at 20 % at least, the pump at 50 %; every device in every write"
    );
    // Handed back: the default again.
    hub.set_fan(&ids[2], FanSet::Release).unwrap();
    assert_eq!(fake.state().speeds.last().unwrap()[2], (4, 70));
    // Nothing changed, nothing sent.
    let before = fake.state().speeds.len();
    hub.set_fan(&ids[0], FanSet::Duty(5.0)).unwrap();
    assert_eq!(fake.state().speeds.len(), before);
    assert!(hub.set_fan("nope", FanSet::Duty(50.0)).is_err());
}

/// Speeds whose write reports an error may have arrived: the ones from before go
/// out again when they are wanted again.
#[test]
fn after_a_failed_write_the_old_speeds_go_out_again() {
    let fake = rig();
    let mut hub = open(&fake);
    hub.start().unwrap();
    let fan = hub.fan_channels()[0].id.clone();
    hub.set_fan(&fan, FanSet::Duty(80.0)).unwrap();
    fake.state().speeds_fail = 1;
    assert!(hub.set_fan(&fan, FanSet::Duty(30.0)).is_err());
    assert_eq!(fake.state().speeds.last().unwrap()[0], (1, 30));
    hub.set_fan(&fan, FanSet::Duty(80.0)).unwrap();
    assert_eq!(fake.state().speeds.last().unwrap()[0], (1, 80));
    let n = fake.state().speeds.len();
    hub.set_fan(&fan, FanSet::Duty(80.0)).unwrap();
    assert_eq!(fake.state().speeds.len(), n, "once is enough");
}

#[test]
fn unmanaged_fans_follow_the_coolant() {
    assert_eq!(default_duty(Control::Fan, None), 50.0);
    assert_eq!(default_duty(Control::Fan, Some(30.0)), 50.0);
    assert_eq!(default_duty(Control::Fan, Some(40.0)), 75.0);
    assert_eq!(default_duty(Control::Fan, Some(60.0)), 100.0);
    assert_eq!(default_duty(Control::Pump, None), 70.0);
    assert_eq!(default_duty(Control::Pump, Some(47.5)), 85.0);
    let fake = rig();
    fake.state().temps = BTreeMap::from([(4, 400)]);
    let mut hub = open(&fake);
    hub.start().unwrap();
    // The first poll reads 40 °C, so the fans go to 75 % (the pump full until fan
    // control speaks).
    assert_eq!(fake.state().speeds.last().unwrap(), &vec![(1, 75), (2, 75), (4, 100), (5, 75)]);
}

#[test]
fn a_long_chain_takes_two_reads_and_is_dimmed() {
    let devices: Vec<(u8, u8, u8)> = (1..=24).map(|ch| (ch, QX, 0)).collect();
    let fake = FakeHub::with(&devices);
    let mut hub = open(&fake);
    let reads = fake.commands().iter().filter(|c| c[..] == [0x08, 0x01]).count();
    assert_eq!(reads, 2, "1 + 24 × 34 bytes of device list");
    assert_eq!(hub.zones().len(), 24);
    // 12 fans a port: 408 LEDs, a third of full brightness by Open Link Hub's map,
    // which is lower than iCUE's half there (item 16: it was iCUE's map alone).
    let caps = hub.capabilities();
    assert!(caps.notes.iter().any(|n| n.contains("408 LEDs") && n.contains("33 %")), "{:?}", caps.notes);
    hub.start().unwrap();
    hub.write_frame(&vec![Rgb::new(255, 100, 0); 24 * 34]).unwrap();
    let last = fake.state().frames.last().unwrap().clone();
    assert_eq!(&last[..3], &[84, 33, 0]);
    // 2448 bytes of colour: five pieces.
    let pieces = fake.commands().iter().rev().take_while(|c| c[1] == 0x00 && (c[0] == 0x06 || c[0] == 0x07)).count();
    assert!(pieces >= 5, "{pieces}");
}

#[test]
fn an_unknown_device_leaves_the_rest_of_the_chain_dark() {
    let fake = FakeHub::with(&[(1, QX, 0), (2, 0x42, 3), (3, QX, 0), (4, QX, 0)]);
    let hub = open(&fake);
    assert_eq!(zone_names(&hub), [("1 · QX120 RGB".into(), 34)]);
    let note = hub.plan.notes.iter().find(|n| n.contains("gets no colours")).expect("a note");
    assert!(
        note.contains("position 2") && note.contains("corsair_icue_link:66:3") && note.contains("the 2 devices after it"),
        "{note}"
    );
    // Its fans still get speeds; the unknown device doesn't, and a note says so.
    let channels: Vec<String> = hub.fan_channels().into_iter().map(|c| c.name).collect();
    assert_eq!(channels, ["1 · QX120 RGB", "3 · QX120 RGB", "4 · QX120 RGB"]);
    let speed = format!(
        "{NAME}: the LINK device (type 66, model 3) at position 2 is a device type Candela doesn't know: Candela can't set its speed."
    );
    assert!(hub.plan.notes.contains(&speed), "{:?}", hub.plan.notes);
}

#[test]
fn a_users_layout_lights_an_unknown_device() {
    let fake = FakeHub::with(&[(1, QX, 0), (2, 0x42, 3), (3, QX, 0)]);
    let mut set = ComponentSet::with_builtins();
    set.add(user_layout("user.strange", "Strange thing", 12, &["corsair_icue_link:66"]), ComponentSource::User);
    let hub = open_with(&fake, set);
    assert_eq!(
        zone_names(&hub),
        [("1 · QX120 RGB".into(), 34), ("2 · Strange thing".into(), 12), ("3 · QX120 RGB".into(), 34)]
    );
    // Lit, but its speed still can't be set.
    assert_eq!(
        hub.plan.notes,
        [format!(
            "{NAME}: the LINK device (type 66, model 3) at position 2 is a device type Candela doesn't know: Candela can't set its speed."
        )]
    );
}

#[test]
fn qx_fans_are_120_or_140_mm_and_wrong_layouts_are_left_out() {
    let fake = FakeHub::with(&[(1, QX, 0), (2, QX, 0)]);
    let mut set = ComponentSet::with_builtins();
    set.add(user_layout("user.bad_qx", "My QX", 30, &["corsair_icue_link:1"]), ComponentSource::User);
    let mut hub = open_with(&fake, set);
    assert!(hub.plan.notes.iter().any(|n| n.contains("My QX has 30 LEDs")), "{:?}", hub.plan.notes);
    let options = hub.options();
    assert_eq!(options.len(), 2);
    let o = &options[0];
    assert_eq!(o.label, "QX RGB at position 1");
    assert_eq!(o.value, "QX120 RGB");
    assert!(matches!(&o.kind, candela_core::OptionKind::Choice { options } if options == &["QX120 RGB", "QX140 RGB"]));
    assert_eq!(hub.drawing().unwrap().size_mm[0], 240.0, "two 120 mm fans in a row");
    hub.set_option(&o.key, &serde_json::json!("QX140 RGB")).unwrap();
    assert_eq!(zone_names(&hub), [("1 · QX140 RGB".into(), 34), ("2 · QX120 RGB".into(), 34)]);
    // Different fans make different rows.
    let drawing = hub.drawing().unwrap();
    let rows: Vec<&str> = drawing.groups.iter().map(|g| g.name.as_str()).collect();
    assert_eq!(rows, ["QX140 RGB · 1", "QX120 RGB · 2"]);
    assert_eq!(drawing.size_mm[0], 140.0);
    assert!(hub.set_option(&o.key, &serde_json::json!("QX200 RGB")).is_err());
}

#[test]
fn an_adapter_lights_as_many_leds_as_set() {
    let fake = FakeHub::with(&[(1, types::ADAPTER, 0), (2, QX, 0)]);
    let mut hub = open(&fake);
    assert_eq!(zone_names(&hub), [("2 · QX120 RGB".into(), 34)], "nothing set: no LEDs");
    assert!(hub.capabilities().notes.iter().any(|n| n.contains("LINK adapter at position 1")));
    let key = hub.options()[0].key.clone();
    hub.set_option(&key, &serde_json::json!(80)).unwrap();
    assert_eq!(zone_names(&hub), [("1 · LINK adapter".into(), 80), ("2 · QX120 RGB".into(), 34)]);
    // The case lighting behind an adapter has its own model and layout.
    let case = open(&FakeHub::with(&[(1, types::ADAPTER, 2)]));
    assert_eq!(zone_names(&case), [("1 · 5000T RGB lighting".into(), 204)]);
}

#[test]
fn self_describing_devices_are_asked_on_their_channel() {
    let fake = FakeHub::with(&[(1, types::SELF_DESCRIBED, 1), (2, types::SELF_DESCRIBED, 0), (3, QX, 0)]);
    fake.state().descriptions = BTreeMap::from([(1, ("TITAN II 360".to_string(), 24)), (2, ("RX120 RGB II".to_string(), 10))]);
    let hub = open(&fake);
    assert_eq!(
        zone_names(&hub),
        [("1 · TITAN II 360".into(), 24), ("2 · RX120 RGB II".into(), 10), ("3 · QX120 RGB".into(), 34)]
    );
    // The description is asked of the device's channel, nothing else is.
    let log = fake.state().log.clone();
    assert!(log.iter().any(|r| r[1] == 1 && r[3..6] == [0x0D, 0x01, 0x40]));
    assert!(log.iter().filter(|r| r[1] != HUB).all(|r| matches!(r[3], 0x05 | 0x0D | 0x08)));
    let kinds: Vec<candela_core::FanKind> = hub.fan_channels().into_iter().map(|c| c.kind).collect();
    assert_eq!(kinds, [candela_core::FanKind::Pump, candela_core::FanKind::Fan, candela_core::FanKind::Fan]);
    // One that doesn't describe itself leaves the chain dark from there.
    let quiet = FakeHub::with(&[(1, QX, 0), (2, types::SELF_DESCRIBED, 0), (3, QX, 0)]);
    let hub = open(&quiet);
    assert_eq!(zone_names(&hub), [("1 · QX120 RGB".into(), 34)]);
    assert!(hub.plan.notes.iter().any(|n| n.contains("didn't say how many LEDs")));
    // At position 25, the power supply's address, it isn't asked (nothing goes there),
    // and its note gives that reason.
    let fake = FakeHub::with(&[(1, QX, 0), (25, types::SELF_DESCRIBED, 0)]);
    fake.state().descriptions = BTreeMap::from([(25, ("RX120 RGB II".to_string(), 10))]);
    let hub = open(&fake);
    assert_eq!(zone_names(&hub), [("1 · QX120 RGB".into(), 34)]);
    assert!(!fake.state().log.iter().any(|r| r[1] == protocol::PSU));
    let note = hub.plan.notes.iter().find(|n| n.contains("gets no colours")).expect("a note");
    assert!(note.contains("position 25") && note.contains("(the power supply's address)"), "{note}");
    assert!(!note.contains("didn't say"), "{note}");
}

#[test]
fn a_hub_that_fell_back_is_taken_again() {
    let fake = rig();
    let mut hub = open(&fake);
    hub.start().unwrap();
    let red = vec![Rgb::new(255, 0, 0); 88];
    hub.write_frame(&red).unwrap();
    // The hub went back to its own mode (another program, or a long silence).
    fake.state().software = false;
    fake.clear();
    hub.polled = None;
    let err = hub.keepalive().unwrap_err();
    assert!(err.to_string().contains("software mode"), "{err}");
    // The next frame takes it again: mode, colour stream, black frame, speeds, the frame.
    hub.retake_at = None;
    hub.write_frame(&red).unwrap();
    let cmds = fake.commands();
    assert!(cmds.iter().any(|c| c[..] == [0x01, 0x03, 0x00, 0x02]));
    assert!(fake.state().software);
    let frames = fake.state().frames.clone();
    assert_eq!(frames.len(), 2, "black, then the frame");
    assert_eq!(&frames[1][..3], &[255, 0, 0]);
    assert_eq!(fake.state().speeds.len(), 1, "every speed again");
}

#[test]
fn stop_and_drop_hand_the_hub_back() {
    let fake = rig();
    let mut hub = open(&fake);
    hub.start().unwrap();
    fake.clear();
    hub.stop().unwrap();
    assert_eq!(fake.commands(), [vec![0x01, 0x03, 0x00, 0x01]]);
    assert!(!fake.state().software);
    drop(hub);
    assert_eq!(fake.commands().len(), 1, "nothing more when dropped after stopping");
    // Opened but never started (a device turned off in Candela): dropping hands it back.
    let fake = rig();
    let hub = open(&fake);
    fake.clear();
    drop(hub);
    assert_eq!(fake.commands(), [vec![0x01, 0x03, 0x00, 0x01]]);
}

/// A hand-back at a stop that doesn't go through isn't forgotten (it was: tried once,
/// and the hub counted as handed back). A busy lock or an unanswered switch is tried
/// again; when it never goes through, the stop says so and dropping tries once more.
#[test]
fn a_stop_whose_hand_back_fails_tries_again() {
    use crate::corsair_guard::{TAKEN, TAKEN_NEXT};
    let hand_back: Vec<u8> = vec![0x01, 0x03, 0x00, 0x01];
    // Busy once, then free.
    let fake = rig();
    let mut hub = open(&fake);
    hub.start().unwrap();
    fake.clear();
    TAKEN_NEXT.set(1);
    hub.stop().unwrap();
    assert_eq!(fake.commands(), std::slice::from_ref(&hand_back), "sent once the lock was free");
    assert!(!hub.software && !fake.state().software);
    drop(hub);
    assert_eq!(fake.commands().len(), 1, "nothing more when dropped");
    // Unanswered once, then answered.
    let fake = rig();
    let mut hub = open(&fake);
    hub.start().unwrap();
    fake.clear();
    fake.state().deaf_to_hand_backs = 1;
    hub.stop().unwrap();
    assert_eq!(fake.commands(), [hand_back.clone(), hand_back.clone()]);
    assert!(!hub.software && !fake.state().software);
    drop(hub);
    // Never free: nothing goes out, the error comes back, and dropping tries once more.
    let fake = rig();
    let mut hub = open(&fake);
    hub.start().unwrap();
    fake.clear();
    TAKEN.set(true);
    let err = hub.stop().unwrap_err();
    assert!(matches!(&err, DeviceError::Io(m) if m.contains("kept the lock")), "{err:?}");
    assert!(fake.commands().is_empty());
    assert!(hub.software && fake.state().software, "still Candela's to hand back");
    TAKEN.set(false);
    drop(hub);
    assert_eq!(fake.commands(), std::slice::from_ref(&hand_back), "dropping tried once more");
    assert!(!fake.state().software);
    // Never answered: a few tries, the error, and one more try when dropped.
    let fake = rig();
    let mut hub = open(&fake);
    hub.start().unwrap();
    fake.clear();
    fake.state().deaf_to_hand_backs = u32::MAX;
    assert!(matches!(hub.stop(), Err(DeviceError::Timeout)));
    let tries = usize::try_from(HAND_BACK_TRIES).unwrap();
    assert_eq!(fake.commands(), vec![hand_back.clone(); tries]);
    drop(hub);
    assert_eq!(fake.commands(), vec![hand_back; tries + 1], "dropping tried once more");
}

#[test]
fn a_hub_whose_list_never_comes_is_handed_back() {
    // Nothing on the chains: a hub with no zones and no channels.
    let empty = open(&FakeHub::with(&[]));
    assert!(empty.zones().is_empty() && empty.fan_channels().is_empty());
    // Reads never answered: opening fails, and the hub is handed back.
    let fake = rig();
    fake.state().silent_reads = true;
    let err = LinkHub::connect(fake.clone(), info(), Guard::none(), NO_WAIT, Arc::new(ComponentSet::with_builtins()))
        .err()
        .expect("no device list");
    assert!(err.contains("couldn't read the devices"), "{err}");
    assert_eq!(fake.commands().last().unwrap(), &vec![0x01, 0x03, 0x00, 0x01]);
    assert!(!fake.state().software);
}

#[test]
fn fit_names_and_the_hardware_list() {
    assert_eq!(fit_name(1, None), "iCUE LINK QX RGB");
    assert_eq!(fit_name(7, Some(2)), "iCUE LINK H150i pump head");
    assert_eq!(fit_name(7, None), "iCUE LINK AIO pump head");
    assert_eq!(fit_name(5, Some(0)), "iCUE LINK adapter");
    assert_eq!(fit_name(66, None), "iCUE LINK device type 66");
    let list = chain_devices();
    let features = |name: &str| list.iter().find(|(n, _)| n == name).map(|(_, f)| f.clone());
    assert_eq!(features("iCUE LINK QX RGB"), Some(vec!["Lighting", "Fan speed"]));
    assert_eq!(features("iCUE LINK H150i pump head"), Some(vec!["Lighting", "Pump speed"]));
    assert_eq!(features("iCUE LINK RX"), Some(vec!["Fan speed"]));
    assert_eq!(features("iCUE LINK XC7 RGB ELITE"), Some(vec!["Lighting"]));
    assert_eq!(features("iCUE LINK adapter"), Some(vec!["Lighting"]));
    assert_eq!(features("iCUE LINK XG3 HYBRID"), Some(vec!["Fan speed"]), "its LEDs aren't counted");
    assert_eq!(features("iCUE LINK AIO pump head"), None, "catch-alls aren't devices");
    assert!(!list.iter().any(|(n, _)| n == "iCUE LINK HX1000i"), "a power supply's fan isn't the user's to set");
    // Switched off by the third check (item 13): it had "Lighting" and "Pin currents".
    assert_eq!(features("iCUE LINK HX1000i SHIFT CRYSTAL"), None);
    // Its fans run with the hub's (item 11): it had "Lighting" only.
    assert_eq!(features("iCUE LINK COMMANDER DUO"), Some(vec!["Lighting", "Fan speed"]));
    assert!(!list.iter().any(|(n, _)| n.contains("ORIGIN OA") || n.contains("ELITE LCD")), "nothing done with them");
    // Two listed models with one name are one device.
    for (i, (n, _)) in list.iter().enumerate() {
        assert!(!list[..i].iter().any(|(o, _)| o == n), "{n}");
    }
}

#[test]
fn detection_reports_the_chain_without_asking_the_hub() {
    let fake = FakeHub::with(&[(1, QX, 0), (2, QX, 0), (4, AIO, 2), (5, RX, 0), (13, types::ADAPTER, 0)]);
    let mut hub = open(&fake);
    assert_eq!(hub.detection(), Detection::READS);
    let before = fake.commands().len();
    let found = hub.detect_attached().unwrap();
    assert_eq!(fake.commands().len(), before, "nothing is sent");
    assert_eq!(found.channels.len(), 2);
    assert_eq!(found.channels[0].name, "LINK port 1");
    assert_eq!(
        found.channels[0].devices,
        vec![
            AttachedDevice::new("QX120 RGB", Some(34)).times(2),
            AttachedDevice::new("H150i pump head", Some(20)),
            AttachedDevice::new("RX", Some(0)),
        ]
    );
    assert_eq!(found.channels[0].leds, Some(88));
    assert_eq!(found.channels[1].devices.len(), 1, "the adapter on the second port");
    let fans: Vec<(&str, FanFound)> = found.fans.iter().map(|f| (f.name.as_str(), f.found)).collect();
    assert_eq!(
        fans,
        [
            ("1 · QX120 RGB", FanFound::Fan),
            ("2 · QX120 RGB", FanFound::Fan),
            ("4 · H150i pump head", FanFound::Pump),
            ("5 · RX", FanFound::Fan),
        ]
    );
    assert!(found.notes.iter().any(|n| n.contains("LINK adapter")));
    assert!(found.notes.iter().any(|n| n.contains("when Candela opened it")));
    // Only a device with a fan channel is a fan found: not a power supply, the CRYSTAL
    // or a device nobody knows.
    let chain = [(1, 0x0B, 0), (2, CRYSTAL.0, CRYSTAL.1), (3, 0x42, 0), (4, types::COMMANDER_DUO, 0)];
    let mut hub = open(&FakeHub::with(&chain));
    let found = hub.detect_attached().unwrap();
    let fans: Vec<(&str, FanFound)> = found.fans.iter().map(|f| (f.name.as_str(), f.found)).collect();
    assert_eq!(fans, [("4 · COMMANDER DUO", FanFound::Fan)]);
    let channels: Vec<String> = hub.fan_channels().into_iter().map(|c| c.name).collect();
    assert_eq!(channels, ["4 · COMMANDER DUO"]);
}

/// Taken before fan control has spoken, pumps run full (never a default of a curve
/// not known yet); once fan control speaks, or after [`SETTLE`], their default.
#[test]
fn pumps_run_full_until_fan_control_speaks() {
    let fake = rig();
    let mut hub = open(&fake);
    hub.start().unwrap();
    assert_eq!(fake.state().speeds.last().unwrap()[2], (4, 100), "never below the floor, never 0: full");
    // No word within SETTLE: the default at the next read.
    hub.settle_until = Some(Instant::now() - Duration::from_millis(1));
    hub.polled = None;
    hub.keepalive().unwrap();
    assert_eq!(fake.state().speeds.last().unwrap()[2], (4, 70));
    // Started again before fan control spoke: full again.
    hub.start().unwrap();
    assert_eq!(fake.state().speeds.last().unwrap()[2], (4, 100));
    // Fan control's first word (for a fan): the pump's default at once.
    let ids: Vec<String> = hub.fan_channels().into_iter().map(|c| c.id).collect();
    hub.set_fan(&ids[0], FanSet::Duty(40.0)).unwrap();
    assert_eq!(fake.state().speeds.last().unwrap(), &vec![(1, 40), (2, 50), (4, 70), (5, 50)]);
}

/// A hub that stops answering: every call says so, also between two tries, and
/// after a few tries in a row it is given up as not answering, restarts between them
/// or not. The duties Candela was asked for are kept, and it is handed back; a
/// hand-back it doesn't answer isn't taken as done.
#[test]
fn a_silent_hub_is_reported_and_given_up_after_a_few_tries() {
    let fake = rig();
    let mut dev = open(&fake);
    let fan = dev.fan_channels()[0].id.clone();
    dev.start().unwrap();
    let total = dev.total_leds();
    let frame = |v: u8| vec![Rgb::new(v, v, v); total];
    dev.write_frame(&frame(1)).unwrap();
    fake.state().silent = true;
    dev.polled = None;
    assert!(matches!(dev.write_frame(&frame(2)), Err(DeviceError::Timeout)), "the poll");
    assert!(matches!(dev.write_frame(&frame(3)), Err(DeviceError::Timeout)), "the first take");
    // Until the next try: the same error, without a word to it.
    let sent = fake.state().log.len();
    assert!(matches!(dev.write_frame(&frame(4)), Err(DeviceError::Timeout)));
    assert!(matches!(dev.keepalive(), Err(DeviceError::Timeout)));
    assert!(matches!(dev.set_fan(&fan, FanSet::Duty(80.0)), Err(DeviceError::Timeout)));
    assert_eq!(fake.state().log.len(), sent);
    for _ in 2..GIVE_UP_AFTER {
        assert!(matches!(dev.start(), Err(DeviceError::Timeout)));
    }
    let Err(DeviceError::NotAnswering(note)) = dev.start() else { panic!("given up") };
    assert!(note.contains("stopped answering"), "{note}");
    assert!(matches!(dev.stop(), Err(DeviceError::Timeout)), "the hand-back went unanswered");
    assert!(fake.commands().last().is_some_and(|c| c == &[0x01, 0x03, 0x00, 0x01]), "handed back, in case it still hears");
    // The hub may still run Candela's last speeds: handing a fan back isn't done
    // either, and it says why (it was: done, as if the hub ran its own settings).
    assert!(matches!(dev.set_fan(&fan, FanSet::Hardware), Err(DeviceError::NotAnswering(_))));
    assert!(matches!(dev.set_fan(&fan, FanSet::Release), Err(DeviceError::NotAnswering(_))));
    assert!(dev.set_fan(&fan, FanSet::Duty(80.0)).is_err());

    // It answers again: taken at once, with the duty asked for meanwhile.
    fake.state().silent = false;
    dev.start().unwrap();
    dev.write_frame(&frame(5)).unwrap();
    assert_eq!(dev.failed_takes, 0);
    assert!(fake.state().speeds.last().unwrap().contains(&(1, 80)), "the duty asked for");
}

/// Another program holding the lock isn't an error, however often it does.
#[test]
fn a_hub_whose_lock_is_busy_is_no_error() {
    let fake = rig();
    let mut dev = open(&fake);
    dev.start().unwrap();
    dev.heard = None;
    dev.retake_at = Some(Instant::now() + RETAKE_PAUSE);
    assert!(dev.keepalive().is_ok());
    assert!(dev.write_frame(&vec![Rgb::BLACK; dev.total_leds()]).is_ok());
}

#[test]
fn old_firmware_with_a_full_port_says_what_it_takes() {
    let note = |firmware, devices: u8| {
        let chain: Vec<(u8, u8, u8)> = (1..=devices).map(|ch| (ch, RX, 0)).collect();
        let mut hub = open(&FakeHub::with(&chain));
        hub.firmware = Some(firmware);
        hub.rebuild();
        hub.plan.notes.iter().any(|n| n.contains("at most 7 devices"))
    };
    let old = Firmware { major: 2, minor: 3, build: 427 };
    assert!(note(old, 7) && note(old, 10));
    assert!(!note(old, 6));
    assert!(!note(Firmware { major: 2, minor: 9, build: 488 }, 10));
}

// ── `docs/protocols/corsair-icue-link.md` ──

fn hex(s: &str) -> Vec<u8> {
    s.replace('|', " ")
        .split_whitespace()
        .map(|b| u8::from_str_radix(b, 16).unwrap())
        .collect()
}

const CRYSTAL: (u8, u8) = (types::CRYSTAL, 0);

/// What went to the power supply's address, padding cut.
fn to_psu(fake: &FakeHub) -> Vec<Vec<u8>> {
    let s = fake.state();
    s.log.iter().filter(|r| r[1] == protocol::PSU).cloned().collect()
}

fn round(hub: &mut LinkHub<FakeHub>) {
    hub.polled = None;
    hub.keepalive().unwrap();
}

fn currents(hub: &mut LinkHub<FakeHub>) -> Vec<f64> {
    let readings = hub.sensor_readings();
    readings.iter().filter(|s| s.kind == SensorKind::Current).map(|s| s.value).collect()
}

/// Switched off by the third check (item 13; no public driver knows it): it gave its
/// pin currents (K3, read once a second) and lit its fan with 8 LEDs. Now nothing goes
/// to its address, no pin current is shown, and its LEDs count as unknown, so it and
/// the devices after it stay dark, unless a layout of the user's lights it (Candela's
/// own doesn't).
#[test]
fn the_crystal_gets_nothing_and_stays_dark() {
    let fake = FakeHub::with(&[(1, CRYSTAL.0, CRYSTAL.1), (2, QX, 0)]);
    let mut hub = open(&fake);
    assert!(zone_names(&hub).is_empty());
    let note = hub.plan.notes.iter().find(|n| n.contains("gets no colours")).expect("a note");
    assert!(note.contains("HX1000i SHIFT CRYSTAL at position 1") && note.contains("the device after it"), "{note}");
    let speed = format!("{NAME}: Candela can't set the speed of the HX1000i SHIFT CRYSTAL at position 1.");
    assert!(hub.plan.notes.contains(&speed), "{:?}", hub.plan.notes);
    let channels: Vec<String> = hub.fan_channels().into_iter().map(|c| c.name).collect();
    assert_eq!(channels, ["2 · QX120 RGB"]);
    hub.start().unwrap();
    for _ in 0..3 {
        round(&mut hub);
    }
    hub.write_frame(&[]).unwrap();
    assert!(to_psu(&fake).is_empty());
    assert!(currents(&mut hub).is_empty());
    assert!(fake.state().speeds.iter().all(|s| s.iter().all(|&(ch, _)| ch != 1)), "no speed either");

    let mut set = ComponentSet::with_builtins();
    set.add(user_layout("user.crystal", "My CRYSTAL", 8, &["corsair_icue_link:29:0"]), ComponentSource::User);
    let hub = open_with(&FakeHub::with(&[(1, CRYSTAL.0, CRYSTAL.1), (2, QX, 0)]), set);
    assert_eq!(zone_names(&hub), [("1 · HX1000i SHIFT CRYSTAL".into(), 8), ("2 · QX120 RGB".into(), 34)]);
}

/// No power supply is ever asked anything (it was: the CRYSTAL's pin currents, when
/// the chains held exactly one; now nothing at all, item 13).
#[test]
fn no_power_supply_is_ever_asked_anything() {
    for chain in [
        vec![(1, 0x0B, 0)],
        vec![(1, CRYSTAL.0, CRYSTAL.1)],
        vec![(1, types::CRYSTAL, 1)],
        vec![(1, CRYSTAL.0, CRYSTAL.1), (2, CRYSTAL.0, CRYSTAL.1)],
        vec![(1, 0x0B, 1), (2, CRYSTAL.0, CRYSTAL.1)],
    ] {
        let fake = FakeHub::with(&chain);
        let mut hub = open(&fake);
        hub.start().unwrap();
        round(&mut hub);
        let _ = hub.stop();
        assert!(to_psu(&fake).is_empty(), "{chain:?}");
    }
}

/// Section 11, third check: any message at address 19, reads included (before, the
/// pin currents' open, read and close were allowed there).
#[test]
fn nothing_is_ever_asked_of_the_power_supply() {
    let ok = |c: &[u8]| protocol::allowed(&protocol::report(protocol::PSU, c));
    for r in 0..=255u8 {
        assert!(!ok(&protocol::open(r)), "{r:02x}");
        assert!(!ok(&protocol::close(r)), "{r:02x}");
        assert!(!ok(&[r, 0x01]), "{r:02x}");
        assert!(!ok(&[r, 0x00, 0x22]), "{r:02x}");
    }
    for bad in [
        "0D 01 4E",
        "08 01",
        "05 01 01 4E",
        "02 0E 01",
        "0D 01 28",
        "0D 01 29",
        "01 0B 01 01",
        "01 0C 01",
        "01 0D 01",
        "01 8C 00 01",
        "01 C2 00 01",
        "01 03 00 02",
        "06 01 05 00 00 00 73 00 01",
        "07 01 00",
        "17 01",
        "18 01",
        "0D 01 4F",
        "0D 01 42",
    ] {
        assert!(!ok(&hex(bad)), "{bad}");
    }
    // The hub's LED setup and its measuring stay forbidden too.
    let hub = |c: &str| protocol::allowed(&protocol::report(HUB, &hex(c)));
    assert!(hub("0D 01 20") && hub("05 01 01 20"));
    for bad in ["0D 01 1D", "0D 01 1E", "15 01", "14 01", "0D 01 4E", "06 01 05 00 00 00 0C 00 01"] {
        assert!(!hub(bad), "{bad}");
    }
}

/// K5: channels 3 and 4 with 30 and 24 LEDs.
fn k5() -> Vec<u8> {
    let reply = hex(
        "00 00 08 00 0F 00 05 | 00 00 00 00 | 02 00 22 00 | 02 00 22 00 | 02 00 1E 00 | 02 00 18 00",
    );
    assert_eq!((&reply[19..23], &reply[23..27]), (&hex("02 00 1E 00")[..], &hex("02 00 18 00")[..]));
    reply[6..].to_vec()
}

#[test]
fn a_duo_behind_the_hub_is_lit_with_the_measured_counts() {
    for (highest, last) in [(5, QX), (4, types::COMMANDER_DUO)] {
        // Its second channel empty in the list, or listed as a DUO's too.
        let fake = FakeHub::with(&[(1, QX, 0), (2, QX, 0), (3, types::COMMANDER_DUO, 0), (highest, last, 0)]);
        fake.state().measured = Some(k5());
        let mut hub = open(&fake);
        let mut want = vec![
            ("1 · QX120 RGB".to_string(), 34),
            ("2 · QX120 RGB".to_string(), 34),
            ("3 · COMMANDER DUO port 1".to_string(), 30),
            ("4 · COMMANDER DUO port 2".to_string(), 24),
        ];
        if last == QX {
            want.push(("5 · QX120 RGB".to_string(), 34));
        }
        assert_eq!(zone_names(&hub), want);
        let cmds = fake.commands();
        let at = cmds.iter().position(|c| *c == hex("0D 01 20")).unwrap();
        assert_eq!(cmds[at - 1..=at + 2], [hex("05 01 01 20"), hex("0D 01 20"), hex("08 01"), hex("05 01 01 20")]);
        hub.start().unwrap();
        // Port 1's LEDs, then port 2's, at the DUO's place in the stream.
        let total = hub.total_leds();
        let mut colors = vec![Rgb::BLACK; total];
        colors[68] = Rgb::new(1, 2, 3);
        colors[98] = Rgb::new(4, 5, 6);
        hub.write_frame(&colors).unwrap();
        let frame = fake.state().frames.last().unwrap().clone();
        assert_eq!((&frame[3 * 68..][..3], &frame[3 * 98..][..3]), (&[1, 2, 3][..], &[4, 5, 6][..]));
        // Ids stay apart.
        let ids: std::collections::BTreeSet<String> = hub.plan.devices.iter().map(|e| device_key(&e.record)).collect();
        assert_eq!(ids.len(), hub.plan.devices.len());
        // Item 11: each DUO record the list names is a fan channel in every speed
        // write; port 2 only where it has a record of its own.
        let duo: Vec<u8> = if last == QX { vec![3] } else { vec![3, 4] };
        let speeds = fake.state().speeds.clone();
        assert!(speeds.len() >= 2, "{speeds:?}");
        for sets in &speeds {
            let channels: Vec<u8> = sets.iter().map(|&(ch, _)| ch).collect();
            assert!(duo.iter().all(|ch| channels.contains(ch)), "{sets:?}");
            assert_eq!(channels.contains(&4), last != QX, "{sets:?}");
        }
    }
}

/// Section 7, corrected in the third check: byte 6 is the highest channel, which has
/// an entry too. Read as the number of entries, port 2 on channel 4 got none and the
/// DUO's 24 LEDs there were lost.
#[test]
fn the_measured_leds_include_the_highest_channel() {
    let fake = FakeHub::with(&[(1, QX, 0), (2, QX, 0), (3, types::COMMANDER_DUO, 0)]);
    fake.state().measured = Some(hex("04 | 00 00 00 00 | 02 00 22 00 | 02 00 22 00 | 02 00 1E 00 | 02 00 18 00"));
    let hub = open(&fake);
    assert_eq!(
        zone_names(&hub)[2..],
        [("3 · COMMANDER DUO port 1".into(), 30), ("4 · COMMANDER DUO port 2".into(), 24)]
    );
}

/// Item 11: a DUO's records get the fans' floor and default, also when its LEDs
/// can't be counted (it had no speed at all).
#[test]
fn a_duo_gets_the_fans_speeds_even_when_its_leds_cant_be_counted() {
    let fake = FakeHub::with(&[(1, QX, 0), (2, types::COMMANDER_DUO, 0), (4, AIO, 0)]);
    let mut hub = open(&fake);
    assert_eq!(zone_names(&hub).len(), 1, "dark from the DUO on");
    let channels = hub.fan_channels();
    let duo = channels.iter().find(|c| c.name == "2 · COMMANDER DUO").expect("a channel");
    assert_eq!((duo.kind, duo.min_duty, duo.floor), (candela_core::FanKind::Fan, FAN_MIN_DUTY, None));
    assert_eq!(channels.len(), 3, "no channel for a port without a record");
    // The first write, at open: fans 50 %, the pump full.
    assert_eq!(fake.state().speeds[0], vec![(1, 50), (2, 50), (4, 100)]);
    hub.start().unwrap();
    let id = duo.id.clone();
    hub.set_fan(&id, FanSet::Duty(5.0)).unwrap();
    assert_eq!(fake.state().speeds.last().unwrap(), &vec![(1, 50), (2, 20), (4, 70)], "never below the fans' floor");
    // The gate refuses a speed write without it (section 11, third check).
    let without = protocol::report(HUB, &protocol::speeds(&[(1, 50), (4, 70)]));
    assert!(!hub.link.gate.clone().pass(&without));
    let with = protocol::report(HUB, &protocol::speeds(&[(1, 50), (2, 20), (4, 70)]));
    assert!(hub.link.gate.clone().pass(&with));
}

/// Item 14: an HXi SHIFT power supply is in every speed write, on its own temperature
/// (it got nothing). Never below 50 %, full without a reading, not a fan channel.
#[test]
fn the_power_supply_follows_its_own_temperature() {
    assert_eq!(psu_duty(None), 100.0);
    assert_eq!(psu_duty(Some(25.0)), 50.0);
    assert_eq!(psu_duty(Some(40.0)), 50.0);
    assert_eq!(psu_duty(Some(47.5)), 75.0);
    assert_eq!(psu_duty(Some(55.0)), 100.0);
    assert_eq!(psu_duty(Some(80.0)), 100.0);
    let fake = FakeHub::with(&[(1, QX, 0), (2, 0x0B, 1)]);
    let mut hub = open(&fake);
    assert_eq!(fake.state().speeds[0], vec![(1, 50), (2, 100)], "no reading yet: full");
    assert_eq!(hub.fan_channels().len(), 1, "not the user's to set");
    assert!(hub.set_fan("0b0102000000000000000051de", FanSet::Duty(30.0)).is_err());
    assert!(hub.capabilities().notes.iter().any(|n| n.contains("50 % up to 40 °C")));
    for (tenths, want) in [(300, 50), (475, 75), (600, 100), (1500, 100)] {
        fake.state().temps = BTreeMap::from([(2, tenths)]);
        hub.start().unwrap();
        round(&mut hub);
        assert_eq!(fake.state().speeds.last().unwrap()[1], (2, want), "{tenths}");
    }
    // Its temperature is shown (a reading above 100 °C isn't believed).
    fake.state().temps = BTreeMap::from([(2, 412)]);
    round(&mut hub);
    let sensors: Vec<(String, f64)> = hub.sensor_readings().into_iter().map(|s| (s.label, s.value)).collect();
    assert_eq!(sensors, [("HX1200i temperature (2)".into(), 41.2)]);
    // A reading more than 5 s old counts as missing: full again.
    fake.state().temps = BTreeMap::from([(2, 300)]);
    round(&mut hub);
    assert_eq!(fake.state().speeds.last().unwrap()[1], (2, 50));
    hub.read_at = Some(Instant::now() - STALE_READINGS - Duration::from_secs(1));
    let qx = hub.fan_channels()[0].id.clone();
    hub.set_fan(&qx, FanSet::Duty(60.0)).unwrap();
    assert_eq!(fake.state().speeds.last().unwrap(), &vec![(1, 60), (2, 100)]);
    // A model no public driver lists gets nothing, and nobody knows its LEDs; a note
    // says so.
    let other = FakeHub::with(&[(1, 0x0B, 5), (2, QX, 0)]);
    let hub = open(&other);
    assert!(other.state().speeds.iter().all(|s| s == &vec![(2, 50)]));
    assert!(zone_names(&hub).is_empty());
    let speed = format!(
        "{NAME}: the HXi power supply at position 1 is a model Candela doesn't know: Candela can't set its speed."
    );
    assert!(hub.plan.notes.contains(&speed), "{:?}", hub.plan.notes);
}

/// Item 15, with the lead's decision: a model the public drivers don't list. Its LEDs
/// are unknown (Candela's own layouts for its type don't light it, one of the user's
/// does); a fan keeps the fans' speeds and a pump the pump's (a fan got none), each with
/// a note, and any other device gets none, with a note too. A self-describing one isn't
/// asked.
#[test]
fn models_nobody_lists_are_dark_and_fans_and_pumps_keep_their_speeds() {
    let fake = FakeHub::with(&[(1, QX, 3), (2, AIO, 9), (3, types::SELF_DESCRIBED, 5), (4, QX, 0)]);
    fake.state().descriptions = BTreeMap::from([(3, ("RX120 RGB III".to_string(), 10))]);
    let mut hub = open(&fake);
    assert!(zone_names(&hub).is_empty(), "dark from the first");
    let note = hub.plan.notes.iter().find(|n| n.contains("gets no colours")).expect("a note");
    assert!(note.contains("position 1") && note.contains("doesn't know this model"), "{note}");
    for want in [
        "the QX RGB at position 1 is a model Candela doesn't know; it still gets a fan's speeds, never below 20 %.",
        "the LINK AIO pump head at position 2 is a model Candela doesn't know; it still gets a pump's speeds, never below 50 %.",
        "the newer LINK device at position 3 is a model Candela doesn't know: Candela can't set its speed.",
    ] {
        assert!(hub.plan.notes.contains(&format!("{NAME}: {want}")), "{want} in {:?}", hub.plan.notes);
    }
    let channels: Vec<(String, candela_core::FanKind, Option<f32>)> =
        hub.fan_channels().into_iter().map(|c| (c.name, c.kind, c.floor)).collect();
    assert_eq!(
        channels,
        [
            ("1 · QX RGB".into(), candela_core::FanKind::Fan, None),
            ("2 · LINK AIO pump head".into(), candela_core::FanKind::Pump, Some(PUMP_FLOOR)),
            ("4 · QX120 RGB".into(), candela_core::FanKind::Fan, None),
        ]
    );
    assert_eq!(hub.fan_channels()[0].min_duty, FAN_MIN_DUTY);
    assert_eq!(fake.state().speeds[0], vec![(1, 50), (2, 100), (4, 50)]);
    assert!(!fake.state().log.iter().any(|r| r[1] == 3), "nothing asked of channel 3");
    // Never below the fans' floor.
    hub.start().unwrap();
    let qx = hub.fan_channels()[0].id.clone();
    hub.set_fan(&qx, FanSet::Duty(5.0)).unwrap();
    assert_eq!(fake.state().speeds.last().unwrap()[0], (1, 20));
    // A layout of the user's lights the QX nobody lists.
    let mut set = ComponentSet::with_builtins();
    set.add(user_layout("user.qx3", "My QX", 34, &["corsair_icue_link:1:3"]), ComponentSource::User);
    let hub = open_with(&FakeHub::with(&[(1, QX, 3), (2, QX, 0)]), set);
    assert_eq!(zone_names(&hub), [("1 · QX RGB".into(), 34), ("2 · QX120 RGB".into(), 34)]);
}

/// Item 18: the first speeds follow the switch to software mode at once, before the
/// rest of the chain is asked (they waited for the start).
#[test]
fn a_first_speed_write_follows_the_switch() {
    let fake = FakeHub::with(&[(1, types::SELF_DESCRIBED, 0), (2, AIO, 2)]);
    fake.state().descriptions = BTreeMap::from([(1, ("RX120 RGB II".to_string(), 10))]);
    let hub = open(&fake);
    let log = fake.state().log.clone();
    let switch = log.iter().position(|r| r[3..7] == [0x01, 0x03, 0x00, 0x02]).unwrap();
    let write = log.iter().position(|r| r[3..5] == [0x06, 0x01]).unwrap();
    let described = log.iter().position(|r| r[1] == 1).unwrap();
    assert!(switch < write && write < described, "{switch} {write} {described}");
    // Only the list's four between them.
    assert_eq!(write - switch, 1 + 4 + 2);
    assert_eq!(fake.state().speeds, [vec![(1, 50), (2, 100)]], "the defaults, the pump full");
    assert!(fake.state().software);
    drop(hub);

    // They don't go out, twice: the hub is handed back until the start takes it again.
    let fake = rig();
    fake.state().speeds_fail = 2;
    let mut hub = open(&fake);
    assert_eq!(fake.commands().last().unwrap(), &vec![0x01, 0x03, 0x00, 0x01]);
    assert!(!fake.state().software);
    fake.clear();
    hub.start().unwrap();
    assert_eq!(fake.commands()[0], [0x01, 0x03, 0x00, 0x02]);
    assert_eq!(fake.state().speeds.len(), 1);
    // Once: the second try made it.
    let fake = rig();
    fake.state().speeds_fail = 1;
    let _hub = open(&fake);
    assert!(fake.state().software);
    assert_eq!(fake.state().speeds.len(), 2);
    // Twice, and the hand-back goes unanswered: the hub stays Candela's to hand back,
    // and dropping it does.
    let fake = rig();
    fake.state().speeds_fail = 2;
    fake.state().deaf_to_hand_backs = 1;
    let hub = open(&fake);
    assert!(hub.software && fake.state().software);
    fake.clear();
    drop(hub);
    assert_eq!(fake.commands(), [vec![0x01, 0x03, 0x00, 0x01]]);
    assert!(!fake.state().software);
}

/// Item 12: the emergency service's rescue is the hand-back alone, and its answer (it
/// left the hub "by itself"). Every channel is only ever handed back.
#[test]
fn the_emergency_service_hands_the_hub_back_with_one_set() {
    let fake = FakeHub::with(&[(1, QX, 0), (2, types::COMMANDER_DUO, 0), (4, AIO, 2)]);
    let mut hub = open(&fake);
    let channels = hub.fan_channels();
    assert_eq!(channels.len(), 3);
    for c in &channels {
        assert!(c.can_hand_back && c.only_hands_back && c.rescued_by == candela_core::RescueBy::OneSet, "{}", c.name);
    }
    fake.clear();
    let sets = vec![
        (channels[2].id.clone(), FanSet::Hardware),
        (channels[0].id.clone(), FanSet::Duty(100.0)),
        (channels[1].id.clone(), FanSet::Hardware),
    ];
    let done = hub.rescue_fans(&sets);
    assert!(done.iter().all(|(_, r)| r.is_ok()), "{done:?}");
    assert_eq!(done.iter().map(|(c, _)| c.clone()).collect::<Vec<_>>(), sets.iter().map(|(c, _)| c.clone()).collect::<Vec<_>>());
    assert_eq!(fake.commands(), [vec![0x01, 0x03, 0x00, 0x01]], "the hand-back alone");
    assert!(!fake.state().software);
    drop(hub);
    assert_eq!(fake.commands().len(), 1, "nothing when dropped after it");

    // Unanswered: not done, and sent again at the next try.
    let fake = rig();
    let mut hub = open(&fake);
    let pump = hub.fan_channels()[2].id.clone();
    fake.state().silent = true;
    let done = hub.rescue_fans(&[(pump.clone(), FanSet::Hardware), ("nope".into(), FanSet::Hardware)]);
    assert!(done[0].1.is_err() && matches!(done[1].1, Err(DeviceError::Unsupported(_))), "{done:?}");
    fake.state().silent = false;
    fake.clear();
    assert!(hub.rescue_fans(&[(pump, FanSet::Hardware)])[0].1.is_ok());
    assert_eq!(fake.commands(), [vec![0x01, 0x03, 0x00, 0x01]]);
    // Nothing of its own asked for: nothing sent.
    fake.clear();
    assert!(hub.rescue_fans(&[("nope".into(), FanSet::Hardware)])[0].1.is_err());
    assert!(fake.commands().is_empty());

    // A hub that fell back by itself answers "not in software mode" (03): handed back
    // all the same (it was: not done, and asked again at every try).
    let fake = rig();
    let mut hub = open(&fake);
    let pump = hub.fan_channels()[2].id.clone();
    fake.state().software = false;
    fake.clear();
    assert!(hub.rescue_fans(&[(pump.clone(), FanSet::Hardware)])[0].1.is_ok());
    assert_eq!(fake.commands(), [vec![0x01, 0x03, 0x00, 0x01]]);
    assert!(!hub.software);
    // Any other status: not done.
    let fake = rig();
    let mut hub = open(&fake);
    fake.state().hand_back_status = Some(0x05);
    let done = hub.rescue_fans(&[(pump, FanSet::Hardware)]);
    assert!(matches!(&done[0].1, Err(DeviceError::Protocol(m)) if m.contains("status 05")), "{done:?}");
    assert!(hub.software, "still Candela's to hand back");
}

/// Item 17: handle 0 carries Candela's colour frames, and nothing else gets through
/// the hub's gate there.
#[test]
fn the_hubs_gate_lets_only_its_own_colour_frames_through() {
    let fake = rig();
    let mut hub = open(&fake);
    hub.start().unwrap();
    let mut gate = hub.link.gate.clone();
    let frame = protocol::colour_commands(&vec![1u8; 3 * 88]);
    assert!(gate.pass(&protocol::report(HUB, &frame[0])));
    assert!(!gate.pass(&protocol::report(HUB, &protocol::colour_commands(&vec![1u8; 3 * 89])[0])), "longer than the stream");
    assert!(!gate.pass(&protocol::report(HUB, &[0x07, 0x00, 0x01])), "no first piece before it");
    // A hub whose stream grew takes the longer frame.
    let fake = FakeHub::with(&[(1, types::ADAPTER, 0), (2, QX, 0)]);
    let mut hub = open(&fake);
    let key = hub.options()[0].key.clone();
    hub.set_option(&key, &serde_json::json!(80)).unwrap();
    hub.start().unwrap();
    hub.write_frame(&vec![Rgb::new(3, 2, 1); 114]).unwrap();
    assert_eq!(fake.state().frames.last().unwrap().len(), 3 * 114);
}

/// Every report goes through the hub's own gate, not the general allow-list alone (the
/// fake hub checks only the allow-list): a speed write without the DUO's record, one
/// with the pump under its floor and a frame longer than the stream have the
/// allow-list's form, and none of them goes out.
#[test]
fn the_hub_sends_only_what_its_own_gate_lets_through() {
    let fake = FakeHub::with(&[(1, QX, 0), (2, types::COMMANDER_DUO, 0), (4, AIO, 2)]);
    let mut hub = open(&fake);
    hub.start().unwrap();
    fake.clear();
    let refused = [
        protocol::speeds(&[(1, 50), (4, 70)]),
        protocol::speeds(&[(1, 50), (2, 50), (4, 40)]),
        protocol::colour_commands(&[1u8; 3 * 35])[0].clone(),
    ];
    for command in refused {
        assert!(protocol::allowed(&protocol::report(HUB, &command)), "{:02x?}", &command[..9]);
        assert!(hub.link.send(HUB, &command).is_err(), "{:02x?}", &command[..9]);
    }
    assert!(fake.state().log.is_empty(), "nothing went out");
    // What the hub would send itself gets through.
    hub.link.transaction(|l| l.write_speeds(&[(1, 50), (2, 20), (4, 50)])).unwrap();
    assert_eq!(fake.state().speeds, [vec![(1, 50), (2, 20), (4, 50)]]);
}

/// One rule for the speeds and the gate's floors: whole percent, rounded, never below
/// the floor rounded up (the gate rounded the floors up and the speeds to the nearest,
/// so a floor that isn't a whole number would have refused every write).
#[test]
fn speeds_and_the_gates_floors_round_alike() {
    assert_eq!(percent(80.4, 20.0), 80);
    assert_eq!(percent(80.5, 20.0), 81);
    assert_eq!(percent(10.0, 20.0), 20);
    assert_eq!(percent(20.0, 20.2), 21, "a floor that isn't whole, rounded up");
    assert_eq!(percent(0.0, 50.0), 50);
    assert_eq!(percent(150.0, 20.0), 100);
    assert_eq!(percent(f32::NAN, 20.0), 100, "not a number: full");
    assert_eq!(percent(f32::NEG_INFINITY, 20.0), 100);
    let gate = Gate::new(vec![(1, percent(0.0, 20.2))], 0);
    assert!(gate.clone().pass(&protocol::report(HUB, &protocol::speeds(&[(1, percent(20.0, 20.2))]))));
    assert!(!gate.clone().pass(&protocol::report(HUB, &protocol::speeds(&[(1, 20)]))));
    // Every hub's own speeds pass its gate.
    let fake = FakeHub::with(&[(1, QX, 0), (2, types::COMMANDER_DUO, 0), (4, AIO, 2), (5, 0x0B, 0)]);
    let hub = open(&fake);
    let sets = hub.speed_vector();
    assert!(hub.link.gate.clone().pass(&protocol::report(HUB, &protocol::speeds(&sets))), "{sets:?}");
}

#[test]
fn a_duo_nobody_can_count_leaves_the_chain_dark_from_there() {
    let duo = (2, types::COMMANDER_DUO, 0);
    let lit = |chain: &[(u8, u8, u8)], measured: Option<&str>| {
        let fake = FakeHub::with(chain);
        fake.state().measured = measured.map(hex);
        let hub = open(&fake);
        (zone_names(&hub).len(), hub.plan.notes.clone())
    };
    let ports = "05 00 00 00 00 02 00 22 00 02 00 08 00 02 00 08 00 02 00 22 00";
    let chain = [(1, QX, 0), duo, (4, QX, 0)];
    assert_eq!(lit(&chain, Some(ports)), (4, vec![]));
    // Its second channel is another device's; the read fails; 51 LEDs on a port;
    // another model.
    let (n, notes) = lit(&[(1, QX, 0), duo, (3, QX, 0), (4, QX, 0)], Some(ports));
    assert_eq!(n, 1);
    assert!(notes[0].contains("position 2") && notes[0].contains("the 2 devices after it"), "{notes:?}");
    assert_eq!(lit(&chain, None).0, 1);
    assert_eq!(lit(&chain, Some("05 00 00 00 00 02 00 22 00 02 00 33 00 02 00 08 00 02 00 22 00")).0, 1);
    assert_eq!(lit(&[(1, QX, 0), (2, types::COMMANDER_DUO, 1), (4, QX, 0)], Some(ports)).0, 1);
    // An empty reply, or nothing connected: 0 LEDs, the rest of the chain is lit.
    for empty in ["00", "05 00 00 00 00 02 00 22 00 03 00 08 00 03 00 00 00 02 00 22 00"] {
        let (n, notes) = lit(&chain, Some(empty));
        assert_eq!(n, 2, "{empty}");
        assert!(notes[0].contains("counted no LEDs"), "{notes:?}");
    }
}
