//! Tests of the HyperX headset driver, against a scripted headset (no real
//! device is opened).

use super::*;
use crate::hid_util::MockIo;
use candela_core::OptionKind;
use protocol::{Message, allowed};
use serde_json::json;

/// No pauses and no waits.
const ZERO: Timing = Timing {
    reply_delay: Duration::ZERO,
    reply_wait: Duration::ZERO,
    late_wait: Duration::ZERO,
    gap: Duration::ZERO,
    eq_gap: Duration::ZERO,
};

const ALL_LINES: [Line; 7] = [
    Line::CloudII,
    Line::CloudIIDts,
    Line::CloudIICore,
    Line::CloudIII,
    Line::CloudIIIS,
    Line::CloudAlpha,
    Line::CloudFlight,
];

/// A packet and the reports the headset answers it with.
type Answer = (Vec<u8>, Vec<Vec<u8>>);

/// A headset behind its dongle: it answers each packet with the reports set for
/// it, and records what was sent ([`MockIo`]).
#[derive(Clone, Default)]
struct Fake {
    io: MockIo,
    answers: Arc<Mutex<Vec<Answer>>>,
    /// Writes fail as on Windows when a dongle takes only feature reports.
    refuse_writes: bool,
}

impl Fake {
    fn answer(&self, packet: Vec<u8>, replies: Vec<Vec<u8>>) {
        let mut a = self.answers.lock().unwrap();
        a.retain(|(p, _)| *p != packet);
        a.push((packet, replies));
    }

    fn answer_all(&self, answers: Vec<Answer>) {
        self.answers.lock().unwrap().clear();
        for (p, r) in answers {
            self.answer(p, r);
        }
    }

    fn reply_to(&self, packet: &[u8]) {
        let a = self.answers.lock().unwrap();
        if let Some((_, replies)) = a.iter().find(|(p, _)| p == packet) {
            for r in replies {
                self.io.push_reply(r.clone());
            }
        }
    }

    fn writes(&self) -> Vec<Vec<u8>> {
        self.io.writes()
    }
}

impl HidIo for Fake {
    fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
        if self.refuse_writes {
            return Err(DeviceError::Io(
                "hidapi error: WriteFile: (0x00000001) Incorrect function.".into(),
            ));
        }
        let n = self.io.write(data)?;
        self.reply_to(data);
        Ok(n)
    }

    fn read_timeout(&mut self, buf: &mut [u8], timeout_ms: i32) -> DeviceResult<usize> {
        self.io.read_timeout(buf, timeout_ms)
    }

    fn send_feature_report(&mut self, data: &[u8]) -> DeviceResult<()> {
        self.io.send_feature_report(data)?;
        self.reply_to(data);
        Ok(())
    }

    fn get_feature_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
        self.io.get_feature_report(buf)
    }

    fn get_input_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
        self.io.get_input_report(buf)
    }
}

fn report(bytes: &[u8]) -> Vec<u8> {
    let mut r = vec![0u8; 64];
    r[..bytes.len()].copy_from_slice(bytes);
    r
}

fn packet(len: usize, bytes: &[u8]) -> Vec<u8> {
    let mut p = vec![0u8; len];
    p[..bytes.len()].copy_from_slice(bytes);
    p
}

/// The Cloud II Wireless' (Kingston era) packet of a command and its value.
fn kingston(cmd: u8, value: u8) -> Vec<u8> {
    let mut p = packet(62, &protocol_header_kingston());
    p[15] = cmd;
    p[16] = value;
    p
}

fn protocol_header_kingston() -> [u8; 15] {
    [
        0x06, 0x00, 0x02, 0x00, 0x9A, 0x00, 0x00, 0x68, 0x4A, 0x8E, 0x0A, 0x00, 0x00, 0x00, 0xBB,
    ]
}

fn iiis(cmd: u8, value: &[u8]) -> Vec<u8> {
    let mut r = vec![0x0C, 0x02, 0x03, 0x01, 0x00, cmd];
    r.extend_from_slice(value);
    report(&r)
}

/// What a headset that is on answers to each query of its line.
fn headset(line: Line, connected: bool) -> Vec<Answer> {
    use Query::*;
    let c = u8::from(connected);
    let replies: Vec<(Query, Vec<u8>)> = match line {
        Line::CloudII => vec![
            (Charging, report(&[0x0B, 0, 0xBB, 3, 0])),
            (Battery, report(&[0x0B, 0, 0xBB, 2, 0, 0, 0, 70])),
            (AutoOff, report(&[0x0B, 0, 0xBB, 26, 10])),
            (
                Status,
                report(&[0x0B, 0, 0xBB, 1, if connected { 1 } else { 2 }]),
            ),
        ],
        Line::CloudIIDts => vec![
            (Charging, report(&[0x06, 0xFF, 0xBB, 3, 1])),
            (Battery, report(&[0x06, 0xFF, 0xBB, 2, 0, 0, 0, 90])),
            (AutoOff, report(&[0x06, 0xFF, 0xBB, 7, 20])),
            (Mute, report(&[0x06, 0xFF, 0xBB, 5, 0])),
            (MicConnected, report(&[0x06, 0xFF, 0xBB, 8, 1])),
            (Sidetone, report(&[0x06, 0xFF, 0xBB, 6, 1])),
            (SidetoneLevel, report(&[0x06, 0xFF, 0xBB, 11, 40])),
        ],
        Line::CloudIICore => vec![
            (Status, report(&[0x66, 130, c])),
            (Charging, report(&[0x66, 138, 2])),
            (Battery, report(&[0x66, 137, 0, 1, 77])),
            (AutoOff, report(&[0x66, 133, 15])),
            (Mute, report(&[0x66, 134, 0])),
            (MicConnected, report(&[0x66, 140, 1])),
            (Sidetone, report(&[0x66, 132, 1])),
            (SidetoneLevel, report(&[0x66, 136, 0xFD])),
            (NoiseGate, report(&[0x66, 141, 1])),
        ],
        Line::CloudIII => vec![
            (Status, report(&[0x66, 130, c])),
            (Charging, report(&[0x66, 138, 0])),
            (Battery, report(&[0x66, 137, 0, 1, 60])),
            (AutoOff, report(&[0x66, 133, 30])),
            (Mute, report(&[0x66, 134, 1])),
        ],
        Line::CloudIIIS => vec![
            (Status, iiis(0x02, &[if connected { 2 } else { 1 }])),
            (Charging, iiis(0x48, &[1])),
            (Battery, iiis(0x06, &[80])),
            (AutoOff, iiis(0x4B, &[0x02, 0x58])),
            (Mute, iiis(0x04, &[0])),
            (Sidetone, iiis(0x16, &[1])),
            (VoicePrompts, iiis(0x14, &[1])),
        ],
        Line::CloudAlpha => vec![
            (
                Status,
                report(&[0x21, 0xBB, 3, if connected { 2 } else { 1 }]),
            ),
            (Charging, report(&[0x21, 0xBB, 12, 0])),
            (Battery, report(&[0x21, 0xBB, 11, 85])),
            (AutoOff, report(&[0x21, 0xBB, 7, 40])),
            (Mute, report(&[0x21, 0xBB, 10, 0])),
            (MicConnected, report(&[0x21, 0xBB, 8, 1])),
            (Sidetone, report(&[0x21, 0xBB, 5, 0])),
            (VoicePrompts, report(&[0x21, 0xBB, 9, 1])),
        ],
        Line::CloudFlight => vec![(Battery, report(&[0x21, 0xFF, 0x05, 0x0F, 0x00]))],
    };
    let mut out: Vec<_> = replies
        .into_iter()
        .map(|(q, r)| (line.query(q).unwrap(), vec![r]))
        .collect();
    if !connected && line.reports_status() {
        // An away headset: the dongle answers only that it is away.
        out.retain(|(p, _)| Some(p) == line.query(Query::Status).as_ref());
    }
    out
}

fn meta() -> Meta {
    Meta {
        id: "hyperx_headset/test".into(),
        location: "test".into(),
        serial: None,
    }
}

struct Rig {
    dev: HyperxHeadset<Fake>,
    fake: Fake,
    time: Arc<Mutex<Instant>>,
}

impl Rig {
    fn later(&self, d: Duration) {
        *self.time.lock().unwrap() += d;
    }

    /// What was sent since the last call.
    fn sent(&self) -> Vec<Vec<u8>> {
        let w = self.fake.writes();
        self.fake.io.clear();
        w
    }

    fn option(&self, key: &str) -> DeviceOption {
        self.dev
            .options()
            .into_iter()
            .find(|o| o.key == key)
            .unwrap_or_else(|| panic!("no option {key}"))
    }
}

fn open_fake(vid: u16, pid: u16, fake: Fake) -> Rig {
    open_fake_with(vid, pid, fake, true)
}

/// [`open_fake`], with or without settings (without: as a device rule opens it).
fn open_fake_with(vid: u16, pid: u16, fake: Fake, settings: bool) -> Rig {
    let model = models::find(vid, pid).unwrap();
    let time = Arc::new(Mutex::new(Instant::now()));
    let port = Port {
        io: fake.clone(),
        line: model.line,
        settings,
    };
    let dev = HyperxHeadset::connect(port, model, meta(), ZERO, Clock(Some(time.clone())))
        .expect("opens");
    Rig { dev, fake, time }
}

/// Opens a headset of `line` that is on, and starts it.
fn open_line(line: Line) -> Rig {
    let model = models::MODELS.iter().find(|m| m.line == line).unwrap();
    let fake = Fake::default();
    fake.answer_all(headset(line, true));
    let mut rig = open_fake(model.vid, model.pid, fake);
    rig.dev.start().unwrap();
    rig
}

fn queries_of(line: Line) -> Vec<Vec<u8>> {
    line.queries()
        .iter()
        .map(|&q| line.query(q).unwrap())
        .collect()
}

/// Every packet that can go out: the queries and every offered setting over its
/// whole range.
fn every_offered_packet(line: Line) -> Vec<Vec<u8>> {
    let mut out = queries_of(line);
    for s in line.settings() {
        let writes: Vec<Write> = match s {
            Setting::Sidetone => vec![Write::Sidetone(false), Write::Sidetone(true)],
            Setting::MicMute => vec![Write::Mute(false), Write::Mute(true)],
            Setting::VoicePrompts => vec![Write::VoicePrompts(false), Write::VoicePrompts(true)],
            Setting::NoiseGate => vec![Write::NoiseGate(false), Write::NoiseGate(true)],
            Setting::AutoOff => line
                .auto_off_minutes()
                .into_iter()
                .map(Write::AutoOff)
                .collect(),
            Setting::SidetoneLevel => {
                let (lo, hi) = line.level_range().unwrap();
                (lo..=hi).map(Write::SidetoneLevel).collect()
            }
            Setting::EqBand(band) => [-1200, -350, 0, 1, 600, 1200]
                .into_iter()
                .map(|centi_db| Write::EqBand { band, centi_db })
                .collect(),
        };
        for w in writes {
            out.push(
                line.write(w)
                    .unwrap_or_else(|| panic!("{line:?} offers {s:?} but can't build {w:?}")),
            );
        }
    }
    out
}

#[test]
fn query_packets_are_the_sources() {
    let mut charging = protocol_header_kingston().to_vec();
    charging.push(3);
    assert_eq!(
        Line::CloudII.query(Query::Charging),
        Some(packet(62, &charging))
    );
    assert_eq!(
        Line::CloudIIDts.query(Query::SidetoneLevel),
        Some(packet(20, &[0x06, 0xFF, 0xBB, 11]))
    );
    assert_eq!(
        Line::CloudIICore.query(Query::NoiseGate),
        Some(packet(64, &[0x66, 141]))
    );
    assert_eq!(
        Line::CloudIII.query(Query::Battery),
        Some(packet(62, &[0x66, 137]))
    );
    assert_eq!(
        Line::CloudIIIS.query(Query::Status),
        Some(packet(64, &[0x0C, 0x02, 0x03, 0x01, 0x00, 0x02]))
    );
    assert_eq!(
        Line::CloudAlpha.query(Query::VoicePrompts),
        Some(packet(64, &[0x21, 0xBB, 9]))
    );
    assert_eq!(
        Line::CloudFlight.query(Query::Battery),
        Some(packet(64, &[0x21, 0xFF, 5]))
    );
    // Every query of a round has its line's length and report id.
    for line in ALL_LINES {
        for p in queries_of(line) {
            assert_eq!(p.len(), line.len(), "{line:?}");
            assert_eq!(p[0], line.report_id(), "{line:?}");
        }
    }
}

#[test]
fn settings_packets_are_the_sources() {
    let w = |line: Line, w: Write| line.write(w);
    // Auto-off in seconds, big-endian, on the Cloud III S.
    assert_eq!(
        w(Line::CloudIIIS, Write::AutoOff(10)),
        Some(packet(
            64,
            &[0x0C, 0x02, 0x03, 0x00, 0x00, 0x4A, 0x02, 0x58]
        ))
    );
    // One equaliser band per packet, hundredths of a dB, big-endian.
    assert_eq!(
        w(
            Line::CloudIIIS,
            Write::EqBand {
                band: 0,
                centi_db: 600
            }
        ),
        Some(packet(
            64,
            &[0x0C, 0x02, 0x03, 0x00, 0x00, 0x5F, 0x00, 0x02, 0x58]
        ))
    );
    assert_eq!(
        w(
            Line::CloudIIIS,
            Write::EqBand {
                band: 9,
                centi_db: -350
            }
        ),
        Some(packet(
            64,
            &[0x0C, 0x02, 0x03, 0x00, 0x00, 0x5F, 0x09, 0xFE, 0xA2]
        ))
    );
    assert_eq!(
        w(Line::CloudIIIS, Write::Sidetone(true)),
        Some(packet(64, &[0x0C, 0x02, 0x03, 0x00, 0x00, 0x0D, 0x01]))
    );
    assert_eq!(
        w(Line::CloudIIIS, Write::VoicePrompts(false)),
        Some(packet(64, &[0x0C, 0x02, 0x03, 0x00, 0x00, 0x0B, 0x00]))
    );
    assert_eq!(
        w(Line::CloudIIIS, Write::Mute(true)),
        Some(packet(64, &[0x0C, 0x02, 0x03, 0x00, 0x00, 0x01, 0x01]))
    );
    // The Cloud II Core's level is a signed byte.
    assert_eq!(
        w(Line::CloudIICore, Write::SidetoneLevel(-3)),
        Some(packet(64, &[0x66, 5, 0xFD]))
    );
    assert_eq!(
        w(Line::CloudIICore, Write::NoiseGate(true)),
        Some(packet(64, &[0x66, 15, 1]))
    );
    assert_eq!(
        w(Line::CloudIII, Write::Mute(true)),
        Some(packet(62, &[0x66, 3, 1]))
    );
    assert_eq!(
        w(Line::CloudIII, Write::AutoOff(20)),
        Some(packet(62, &[0x66, 2, 20]))
    );
    assert_eq!(
        w(Line::CloudIIDts, Write::SidetoneLevel(40)),
        Some(packet(20, &[0x06, 0xFF, 0xBB, 35, 40]))
    );
    assert_eq!(
        w(Line::CloudIIDts, Write::Sidetone(true)),
        Some(packet(20, &[0x06, 0xFF, 0xBB, 33, 1]))
    );
    assert_eq!(
        w(Line::CloudII, Write::Sidetone(true)),
        Some(kingston(25, 1))
    );
    assert_eq!(w(Line::CloudII, Write::AutoOff(30)), Some(kingston(24, 30)));
    assert_eq!(
        w(Line::CloudAlpha, Write::VoicePrompts(false)),
        Some(packet(64, &[0x21, 0xBB, 19, 0]))
    );
    assert_eq!(
        w(Line::CloudAlpha, Write::AutoOff(5)),
        Some(packet(64, &[0x21, 0xBB, 18, 5]))
    );
    // Out of range, or not offered.
    assert_eq!(w(Line::CloudII, Write::AutoOff(31)), None);
    assert_eq!(w(Line::CloudIIIS, Write::AutoOff(61)), None);
    assert_eq!(w(Line::CloudIICore, Write::SidetoneLevel(6)), None);
    assert_eq!(w(Line::CloudIIDts, Write::SidetoneLevel(101)), None);
    assert_eq!(
        w(
            Line::CloudIIIS,
            Write::EqBand {
                band: 0,
                centi_db: 1201
            }
        ),
        None
    );
    assert_eq!(
        w(
            Line::CloudIIIS,
            Write::EqBand {
                band: 10,
                centi_db: 0
            }
        ),
        None
    );
    assert_eq!(w(Line::CloudAlpha, Write::SidetoneLevel(50)), None);
    assert_eq!(w(Line::CloudIIDts, Write::Mute(true)), None);
    assert_eq!(w(Line::CloudIIDts, Write::VoicePrompts(true)), None);
    assert_eq!(w(Line::CloudIII, Write::NoiseGate(true)), None);
    assert_eq!(w(Line::CloudIIIS, Write::SidetoneLevel(50)), None);
    for line in ALL_LINES {
        if line != Line::CloudIIIS {
            assert_eq!(
                w(
                    line,
                    Write::EqBand {
                        band: 0,
                        centi_db: 0
                    }
                ),
                None
            );
        }
    }
    for s in [
        Write::Sidetone(true),
        Write::AutoOff(10),
        Write::Mute(true),
        Write::VoicePrompts(true),
    ] {
        assert_eq!(w(Line::CloudFlight, s), None);
    }
}

#[test]
fn replies_say_what_the_source_reads() {
    use Event::*;
    let p = |line: Line, r: &[u8]| line.parse(r);
    // Cloud II Wireless (Kingston era): report 0B.
    assert_eq!(p(Line::CloudII, &[0x0B, 0, 0xBB, 1, 4]), [Connected(true)]);
    assert_eq!(p(Line::CloudII, &[0x0B, 0, 0xBB, 1, 2]), [Connected(false)]);
    assert_eq!(
        p(Line::CloudII, &[0x0B, 0, 0xBB, 2, 0, 0, 0, 55]),
        [Battery(55)]
    );
    assert_eq!(p(Line::CloudII, &[0x0B, 0, 0xBB, 8, 1]), [Muted(true)]);
    assert_eq!(p(Line::CloudII, &[0x0B, 0, 0xBB, 26, 15]), [AutoOff(15)]);
    assert!(p(Line::CloudII, &[0x0B, 0, 0xBA, 2, 0, 0, 0, 55]).is_empty());
    // Cloud II Wireless (HP era).
    assert_eq!(
        p(Line::CloudIIDts, &[0x06, 0xFF, 0xBB, 3, 2]),
        [Charging(Charge::Full)]
    );
    assert_eq!(
        p(Line::CloudIIDts, &[0x06, 0xFF, 0xBB, 32, 1]),
        [Muted(true)]
    );
    assert_eq!(
        p(Line::CloudIIDts, &[0x06, 0xFF, 0xBB, 33, 0]),
        [Sidetone(false)]
    );
    assert_eq!(
        p(Line::CloudIIDts, &[0x06, 0xFF, 0xBB, 11, 75]),
        [SidetoneLevel(75)]
    );
    // Cloud II Core Wireless: the level is signed; anything else reads 0.
    assert_eq!(
        p(Line::CloudIICore, &[0x66, 136, 0xFD]),
        [SidetoneLevel(-3)]
    );
    assert_eq!(p(Line::CloudIICore, &[0x66, 5, 4]), [SidetoneLevel(4)]);
    assert_eq!(p(Line::CloudIICore, &[0x66, 136, 0x40]), [SidetoneLevel(0)]);
    assert_eq!(p(Line::CloudIICore, &[0x66, 137, 0, 1, 42]), [Battery(42)]);
    assert!(p(Line::CloudIICore, &[0x66, 137, 0, 0, 42]).is_empty());
    assert_eq!(p(Line::CloudIICore, &[0x66, 10, 1]), [Muted(true)]);
    assert_eq!(p(Line::CloudIICore, &[0x66, 15, 1]), [NoiseGate(true)]);
    assert_eq!(p(Line::CloudIICore, &[0x66, 11, 0]), [Connected(false)]);
    // Cloud III Wireless.
    assert_eq!(p(Line::CloudIII, &[0x66, 133, 10]), [AutoOff(10)]);
    assert_eq!(
        p(Line::CloudIII, &[0x66, 12, 1]),
        [Charging(Charge::Charging)]
    );
    assert!(p(Line::CloudIII, &[0x66, 132, 1]).is_empty());
    // Cloud III S Wireless: replies, notifications and the microphone report.
    assert_eq!(p(Line::CloudIIIS, &iiis(0x02, &[2])), [Connected(true)]);
    assert_eq!(p(Line::CloudIIIS, &iiis(0x02, &[1])), [Connected(false)]);
    assert_eq!(
        p(Line::CloudIIIS, &iiis(0x4B, &[0x04, 0xB0])),
        [AutoOff(20)]
    );
    assert!(p(Line::CloudIIIS, &iiis(0x06, &[0xFF])).is_empty());
    assert_eq!(p(Line::CloudIIIS, &[0x0D, 0, 0, 0, 1, 55]), [Battery(55)]);
    assert_eq!(
        p(Line::CloudIIIS, &[0x0D, 0, 0, 0, 12, 0]),
        [Connected(false)]
    );
    assert_eq!(p(Line::CloudIIIS, &[0x05, 0x02]), [Muted(true)]);
    assert_eq!(p(Line::CloudIIIS, &[0x05, 0x00]), [Muted(false)]);
    // Cloud Alpha Wireless, among them a report from the source's issue 26.
    assert_eq!(p(Line::CloudAlpha, &[33, 187, 8, 1]), [MicConnected(true)]);
    assert_eq!(p(Line::CloudAlpha, &[0x21, 0xBB, 36, 2]), [Connected(true)]);
    assert_eq!(p(Line::CloudAlpha, &[0x21, 0xBB, 35, 1]), [Muted(true)]);
    assert_eq!(
        p(Line::CloudAlpha, &[0x21, 0xBB, 19, 0]),
        [VoicePrompts(false)]
    );
    // Cloud Flight Wireless: power, the microphone and the battery's voltage.
    assert_eq!(p(Line::CloudFlight, &[0x64, 1]), [Connected(true)]);
    assert_eq!(p(Line::CloudFlight, &[0x65, 4]), [Muted(true)]);
    assert_eq!(p(Line::CloudFlight, &[0x65, 1]), [Muted(false)]);
    assert!(p(Line::CloudFlight, &[0x64, 2]).is_empty());
}

#[test]
fn the_cloud_flight_battery_comes_from_its_voltage_table() {
    let battery = |hi: u8, lo: u8| Line::CloudFlight.parse(&[0x21, 0xFF, 0x05, hi, lo]);
    let at = |pct: u8| vec![Event::Battery(pct), Event::Charging(Charge::NotCharging)];
    assert_eq!(battery(0x0F, 0x00), at(70)); // 3840 mV
    assert_eq!(battery(0x0F, 0x82), at(100)); // 3970 mV
    assert_eq!(battery(0x0E, 0x00), at(10)); // 3584 mV
    assert_eq!(battery(0x0E, 0x01), at(10)); // between two steps: the lower
    assert_eq!(battery(0x0C, 0x00), at(5)); // below the table
    assert_eq!(battery(16, 20), [Event::Charging(Charge::Charging)]);
    assert_eq!(battery(17, 0), [Event::Charging(Charge::Charging)]);
}

#[test]
fn the_allow_list_takes_every_query_and_offered_setting() {
    for line in ALL_LINES {
        for q in line.queries() {
            let p = line.query(*q).unwrap();
            assert_eq!(allowed(line, &p), Ok(Message::Query(*q)), "{line:?}");
        }
        for p in every_offered_packet(line) {
            assert!(allowed(line, &p).is_ok(), "{line:?}: {}", protocol::hex(&p));
        }
    }
}

#[test]
fn the_allow_list_refuses_what_candela_never_sends() {
    let refused = |line: Line, p: Vec<u8>| {
        assert!(
            allowed(line, &p).is_err(),
            "{line:?} allowed {}",
            protocol::hex(&p)
        )
    };
    // The Cloud II Wireless DTS: its mute command (the mute is the button's) and
    // its connection query (it resets the headset).
    refused(Line::CloudIIDts, packet(20, &[0x06, 0xFF, 0xBB, 32, 1]));
    refused(Line::CloudIIDts, packet(20, &[0x06, 0xFF, 0xBB, 1]));
    // Pairing.
    refused(Line::CloudIIDts, packet(20, &[0x06, 0xFF, 0xBB, 9]));
    refused(Line::CloudIICore, packet(64, &[0x66, 129]));
    refused(Line::CloudAlpha, packet(64, &[0x21, 0xBB, 4]));
    // The Cloud III Wireless' identity key and its reset, silent mode and
    // playback mute.
    refused(Line::CloudIII, packet(62, &[0x66, 131]));
    refused(Line::CloudIII, packet(62, &[0x66, 30]));
    refused(Line::CloudIII, packet(62, &[0x66, 4, 1]));
    refused(Line::CloudIII, packet(62, &[0x66, 135]));
    refused(Line::CloudIICore, packet(64, &[0x66, 4, 1]));
    // Its sidetone queries, whose replies the source doesn't read.
    refused(Line::CloudIII, packet(62, &[0x66, 132]));
    refused(Line::CloudIII, packet(62, &[0x66, 136]));
    // Colours.
    refused(Line::CloudIII, packet(62, &[0x66, 143]));
    refused(
        Line::CloudIIIS,
        packet(64, &[0x0C, 0x02, 0x03, 0x01, 0x00, 0x4D]),
    );
    refused(Line::CloudAlpha, packet(64, &[0x21, 0xBB, 14]));
    // The Cloud Alpha Wireless' sidetone level, which doesn't work there.
    refused(Line::CloudAlpha, packet(64, &[0x21, 0xBB, 17, 50]));
    refused(Line::CloudAlpha, packet(64, &[0x21, 0xBB, 6]));
    // The Cloud II Wireless' (Kingston era) start-up messages the source leaves
    // commented out.
    for cmd in [17, 29, 9] {
        refused(Line::CloudII, kingston(cmd, 0));
    }
    // Settings out of range.
    refused(Line::CloudII, kingston(24, 40));
    refused(
        Line::CloudIIIS,
        packet(64, &[0x0C, 0x02, 0x03, 0x00, 0x00, 0x4A, 0x02, 0x59]),
    );
    refused(
        Line::CloudIIIS,
        packet(64, &[0x0C, 0x02, 0x03, 0x00, 0x00, 0x5F, 0x0A, 0x00, 0x00]),
    );
    refused(
        Line::CloudIIIS,
        packet(64, &[0x0C, 0x02, 0x03, 0x00, 0x00, 0x5F, 0x00, 0x04, 0xB1]),
    );
    // The Cloud Flight Wireless takes no settings.
    refused(Line::CloudFlight, packet(64, &[0x21, 0xFF, 1, 1]));
    // Wrong lengths, and another line's packets.
    let status = Line::CloudIIIS.query(Query::Status).unwrap();
    refused(Line::CloudIIIS, status[..63].to_vec());
    let mut long = status.clone();
    long.push(0);
    refused(Line::CloudIIIS, long);
    refused(
        Line::CloudIII,
        Line::CloudIICore.query(Query::NoiseGate).unwrap()[..62].to_vec(),
    );
    refused(
        Line::CloudAlpha,
        Line::CloudFlight.query(Query::Battery).unwrap(),
    );
}

#[test]
fn nothing_rides_along_with_an_allowed_packet() {
    // Any byte changed in a query or an on/off setting makes it a packet the
    // allow-list refuses.
    for line in ALL_LINES {
        let mut packets = queries_of(line);
        for w in [
            Write::Sidetone(true),
            Write::Mute(false),
            Write::VoicePrompts(true),
            Write::NoiseGate(false),
        ] {
            packets.extend(line.write(w));
        }
        for p in packets {
            for i in 0..p.len() {
                let mut bad = p.clone();
                bad[i] ^= 0xA5;
                assert!(
                    allowed(line, &bad).is_err(),
                    "{line:?} allowed {} (byte {i} of {})",
                    protocol::hex(&bad),
                    protocol::hex(&p)
                );
            }
        }
    }
}

#[test]
fn a_refused_packet_never_reaches_the_device() {
    for line in ALL_LINES {
        let fake = Fake::default();
        let mut port = Port {
            io: fake.clone(),
            line,
            settings: true,
        };
        let bad = packet(
            line.len(),
            &[line.report_id(), 0xEE, 0xEE, 0xEE, 0xEE, 0xEE],
        );
        match port.send(&bad) {
            Err(DeviceError::Protocol(why)) => assert!(why.contains("refused"), "{why}"),
            other => panic!("{line:?}: {other:?}"),
        }
        assert!(fake.io.sequence().is_empty(), "{line:?}");
        assert_eq!(fake.io.input_requests(), 0, "{line:?}");
    }
}

/// A device a rule opened as one of these headsets (its own ids aren't the entry's)
/// gets none of its settings: none offered, every set refused, no setting written,
/// and its port lets no setting out. Its battery and status stay.
#[test]
fn a_device_a_rule_opens_gets_no_settings() {
    for e in SUPPORTED {
        let pid = e.pid.expect("exact ids");
        assert!(own_ids(e.vid, pid, e), "{}", e.name);
        assert!(!own_ids(0x1234, 0x5678, e), "{}", e.name);
        assert!(!own_ids(e.vid, pid ^ 0x0001, e), "{}", e.name);
        assert!(!own_ids(e.vid ^ 0x0001, pid, e), "{}", e.name);
    }
    for line in ALL_LINES {
        let model = models::MODELS.iter().find(|m| m.line == line).unwrap();
        let open = |settings: bool| {
            let fake = Fake::default();
            fake.answer_all(headset(line, true));
            let mut rig = open_fake_with(model.vid, model.pid, fake, settings);
            rig.dev.start().unwrap();
            rig
        };
        let mut own = open(true);
        let mut ruled = open(false);
        assert_eq!(ruled.sent(), queries_of(line), "{line:?}: its round, as its own");
        assert!(ruled.dev.options().is_empty(), "{line:?}");
        let notes = ruled.dev.capabilities().notes;
        assert!(notes.iter().any(|n| n == NOTE_RULE) && notes.iter().any(|n| n == NOTE_STATUS), "{line:?}");
        for s in line.settings() {
            let o = ruled.dev.option(s);
            for value in [o.default.clone(), o.value.clone()] {
                match ruled.dev.set_option(&o.key, &value) {
                    Err(DeviceError::Unsupported(m)) => assert_eq!(m, format!("no option {}", o.key)),
                    other => panic!("{line:?} {}: {other:?}", o.key),
                }
            }
        }
        ruled.later(Duration::from_secs(60));
        ruled.dev.keepalive().unwrap();
        assert!(ruled.sent().iter().all(|p| queries_of(line).contains(p)), "{line:?}: queries only");
        assert_eq!(ruled.dev.battery(), own.dev.battery(), "{line:?}");
        own.later(Duration::from_secs(60));
        own.dev.keepalive().unwrap();
        assert_eq!(ruled.dev.sensor_readings(), own.dev.sensor_readings(), "{line:?}");

        // The port: every query goes out, no setting does.
        let fake = Fake::default();
        let mut port = Port {
            io: fake.clone(),
            line,
            settings: false,
        };
        for p in every_offered_packet(line) {
            let query = matches!(allowed(line, &p), Ok(Message::Query(_)));
            assert_eq!(port.send(&p).is_ok(), query, "{line:?} {p:02x?}");
        }
        assert_eq!(fake.writes(), queries_of(line), "{line:?}");
    }
}

#[test]
fn a_round_asks_the_lines_queries_in_order_and_reads_the_headset() {
    for line in ALL_LINES {
        let rig = open_line(line);
        assert_eq!(rig.sent(), queries_of(line), "{line:?}");
        assert!(rig.dev.here, "{line:?}");
        assert!(rig.dev.battery().is_some(), "{line:?}");
    }
    let rig = open_line(Line::CloudIIIS);
    assert_eq!(
        rig.dev.battery(),
        Some(Battery {
            percent: 80,
            charging: true
        })
    );
    assert_eq!(rig.option("auto_off").value, json!("10 minutes"));
    assert_eq!(rig.option("sidetone").value, json!(true));
    assert_eq!(rig.option("voice_prompts").value, json!(true));
    assert_eq!(rig.option("mic_mute").value, json!(false));
    // The equaliser isn't read: unknown until the user sets it.
    assert_eq!(rig.option("eq_band_1").value, Value::Null);

    let rig = open_line(Line::CloudIICore);
    assert_eq!(rig.option("sidetone_level").value, json!(-3));
    assert_eq!(rig.option("noise_gate").value, json!(true));
    assert_eq!(rig.option("auto_off").value, json!("15 minutes"));
    assert_eq!(
        rig.dev.battery(),
        Some(Battery {
            percent: 77,
            charging: false
        })
    );

    let rig = open_line(Line::CloudFlight);
    assert_eq!(
        rig.dev.battery(),
        Some(Battery {
            percent: 70,
            charging: false
        })
    );
    assert!(rig.dev.options().is_empty());
}

#[test]
fn the_kingston_dongle_is_asked_for_an_input_report_before_each_write() {
    let rig = open_line(Line::CloudII);
    let writes = rig.fake.writes().len();
    assert_eq!(writes, Line::CloudII.queries().len());
    assert_eq!(rig.fake.io.input_requests(), writes);
    let rig = open_line(Line::CloudIIIS);
    assert_eq!(rig.fake.io.input_requests(), 0);
}

#[test]
fn every_option_is_kept_by_the_headset_in_the_audio_group() {
    let keys = |line: Line| -> Vec<String> {
        open_line(line)
            .dev
            .options()
            .into_iter()
            .map(|o| o.key)
            .collect()
    };
    assert_eq!(keys(Line::CloudII), ["sidetone", "auto_off"]);
    assert_eq!(
        keys(Line::CloudIIDts),
        ["sidetone", "sidetone_level", "auto_off"]
    );
    assert_eq!(
        keys(Line::CloudIICore),
        [
            "sidetone",
            "sidetone_level",
            "auto_off",
            "mic_mute",
            "noise_gate"
        ]
    );
    assert_eq!(
        keys(Line::CloudIII),
        ["sidetone", "sidetone_level", "auto_off", "mic_mute"]
    );
    assert_eq!(
        keys(Line::CloudAlpha),
        ["sidetone", "auto_off", "mic_mute", "voice_prompts"]
    );
    let iiis = keys(Line::CloudIIIS);
    assert_eq!(
        iiis[..4],
        ["sidetone", "auto_off", "mic_mute", "voice_prompts"]
    );
    assert_eq!(iiis.len(), 14);
    assert_eq!(iiis[4], "eq_band_1");
    assert_eq!(iiis[13], "eq_band_10");
    assert!(keys(Line::CloudFlight).is_empty());
    for line in ALL_LINES {
        for o in open_line(line).dev.options() {
            assert!(o.on_device, "{line:?} {}", o.key);
            assert_eq!(
                o.group.as_deref(),
                Some(OPTION_GROUP_AUDIO),
                "{line:?} {}",
                o.key
            );
        }
    }
    // The Cloud II Wireless (Kingston era) turns off after 30 minutes at most.
    let rig = open_line(Line::CloudII);
    match rig.option("auto_off").kind {
        OptionKind::Choice { options } => assert_eq!(
            options,
            [
                "Never",
                "5 minutes",
                "10 minutes",
                "15 minutes",
                "20 minutes",
                "30 minutes"
            ]
        ),
        k => panic!("{k:?}"),
    }
}

#[test]
fn an_odd_auto_off_the_headset_reports_is_offered_too() {
    let fake = Fake::default();
    fake.answer_all(headset(Line::CloudIII, true));
    fake.answer(
        Line::CloudIII.query(Query::AutoOff).unwrap(),
        vec![report(&[0x66, 133, 7])],
    );
    let rig = open_fake(0x03F0, 0x05B7, fake);
    let o = rig.option("auto_off");
    assert_eq!(o.value, json!("7 minutes"));
    match o.kind {
        OptionKind::Choice { options } => assert!(options.contains(&"7 minutes".to_string())),
        k => panic!("{k:?}"),
    }
}

#[test]
fn a_change_goes_out_once_with_its_last_value_after_half_a_second() {
    let mut rig = open_line(Line::CloudIIIS);
    rig.sent();
    rig.dev.set_option("sidetone", &json!(false)).unwrap();
    rig.later(Duration::from_millis(100));
    rig.dev.set_option("sidetone", &json!(true)).unwrap();
    rig.later(Duration::from_millis(100));
    rig.dev.set_option("sidetone", &json!(false)).unwrap();
    // Shown at once, sent only once it stood for half a second.
    assert_eq!(rig.option("sidetone").value, json!(false));
    rig.later(Duration::from_millis(300));
    rig.dev.keepalive().unwrap();
    assert!(rig.sent().is_empty());
    rig.later(Duration::from_millis(250));
    rig.dev.keepalive().unwrap();
    let mut expected = vec![packet(64, &[0x0C, 0x02, 0x03, 0x00, 0x00, 0x0D, 0x00])];
    // Then the headset is read again, as the source does after a setting.
    expected.extend(queries_of(Line::CloudIIIS));
    assert_eq!(rig.sent(), expected);
    rig.later(Duration::from_secs(1));
    rig.dev.keepalive().unwrap();
    assert!(rig.sent().is_empty(), "sent once");
}

#[test]
fn values_are_sent_in_the_form_the_headset_takes() {
    let mut rig = open_line(Line::CloudIICore);
    rig.sent();
    rig.dev.set_option("sidetone_level", &json!(2.6)).unwrap();
    rig.dev.set_option("auto_off", &json!("Never")).unwrap();
    rig.dev.set_option("noise_gate", &json!(false)).unwrap();
    rig.later(SETTLE);
    rig.dev.keepalive().unwrap();
    let sent = rig.sent();
    assert_eq!(
        sent[..3],
        [
            packet(64, &[0x66, 5, 3]),
            packet(64, &[0x66, 2, 0]),
            packet(64, &[0x66, 15, 0]),
        ]
    );

    // Clamped to the range.
    let mut rig = open_line(Line::CloudIIDts);
    rig.sent();
    rig.dev.set_option("sidetone_level", &json!(250)).unwrap();
    rig.later(SETTLE);
    rig.dev.keepalive().unwrap();
    assert_eq!(rig.sent()[0], packet(20, &[0x06, 0xFF, 0xBB, 35, 100]));
}

#[test]
fn equaliser_bands_go_out_one_per_packet_in_band_order() {
    let mut rig = open_line(Line::CloudIIIS);
    rig.sent();
    rig.dev.set_option("eq_band_3", &json!(2.5)).unwrap();
    rig.dev.set_option("eq_band_1", &json!(-1.004)).unwrap();
    rig.dev.set_option("eq_band_10", &json!(99)).unwrap();
    assert_eq!(rig.option("eq_band_1").value, json!(-1.0));
    rig.later(SETTLE);
    rig.dev.keepalive().unwrap();
    let sent = rig.sent();
    let eq =
        |band: u8, hi: u8, lo: u8| packet(64, &[0x0C, 0x02, 0x03, 0x00, 0x00, 0x5F, band, hi, lo]);
    assert_eq!(
        sent[..3],
        [eq(0, 0xFF, 0x9C), eq(2, 0x00, 0xFA), eq(9, 0x04, 0xB0)]
    );
    // What was sent is shown, as the headset doesn't report it.
    assert_eq!(rig.option("eq_band_3").value, json!(2.5));
    assert_eq!(rig.option("eq_band_10").value, json!(12.0));
}

#[test]
fn only_what_the_user_changes_goes_out() {
    let mut rig = open_line(Line::CloudAlpha);
    for _ in 0..10 {
        rig.later(STATUS_EVERY);
        rig.dev.keepalive().unwrap();
    }
    rig.dev.refresh().unwrap();
    rig.dev.stop().unwrap();
    for p in rig.fake.writes() {
        assert!(
            matches!(allowed(Line::CloudAlpha, &p), Ok(Message::Query(_))),
            "{}",
            protocol::hex(&p)
        );
    }
    assert!(rig.fake.io.features().is_empty());
}

#[test]
fn rounds_come_every_three_minutes_and_stop_sends_nothing() {
    let mut rig = open_line(Line::CloudIII);
    rig.sent();
    rig.later(STATUS_EVERY - Duration::from_secs(1));
    rig.dev.keepalive().unwrap();
    assert!(rig.sent().is_empty());
    rig.later(Duration::from_secs(1));
    rig.dev.keepalive().unwrap();
    assert_eq!(rig.sent(), queries_of(Line::CloudIII));
    rig.dev.stop().unwrap();
    assert!(rig.sent().is_empty());
}

#[test]
fn an_away_headset_keeps_the_change_and_gets_it_when_back() {
    let fake = Fake::default();
    fake.answer_all(headset(Line::CloudIIIS, false));
    let mut rig = open_fake(0x03F0, 0x06BE, fake);
    rig.dev.start().unwrap();
    // Asked only whether it is there.
    assert_eq!(rig.sent(), [Line::CloudIIIS.query(Query::Status).unwrap()]);
    assert!(!rig.dev.here);
    assert_eq!(rig.dev.battery(), None);
    assert!(rig.dev.options().iter().all(|o| o.value.is_null()));

    let err = rig
        .dev
        .set_option("auto_off", &json!("10 minutes"))
        .unwrap_err()
        .to_string();
    assert!(err.contains("off or out of range"), "{err}");
    // Still unknown while away; nothing goes out.
    assert_eq!(rig.option("auto_off").value, Value::Null);
    rig.later(Duration::from_secs(5));
    rig.dev.keepalive().unwrap();
    assert!(rig.sent().is_empty());

    // Asked again a while later: still away.
    rig.later(PROBE_EVERY - Duration::from_secs(5));
    rig.dev.keepalive().unwrap();
    assert_eq!(rig.sent(), [Line::CloudIIIS.query(Query::Status).unwrap()]);

    // Switched on: it says so, and gets the change after a round.
    rig.fake.answer_all(headset(Line::CloudIIIS, true));
    rig.fake.io.push_reply(report(&[0x0D, 0, 0, 0, 12, 1]));
    rig.later(Duration::from_secs(1));
    rig.dev.keepalive().unwrap();
    let mut expected = queries_of(Line::CloudIIIS);
    expected.push(packet(
        64,
        &[0x0C, 0x02, 0x03, 0x00, 0x00, 0x4A, 0x02, 0x58],
    ));
    expected.extend(queries_of(Line::CloudIIIS));
    assert_eq!(rig.sent(), expected);
    assert!(rig.dev.here);
    assert_eq!(rig.option("auto_off").value, json!("10 minutes"));
}

#[test]
fn a_probe_finds_the_headset_back() {
    let fake = Fake::default();
    fake.answer_all(headset(Line::CloudAlpha, false));
    let mut rig = open_fake(0x03F0, 0x098D, fake);
    rig.dev.start().unwrap();
    rig.sent();
    rig.fake.answer_all(headset(Line::CloudAlpha, true));
    rig.later(PROBE_EVERY);
    rig.dev.keepalive().unwrap();
    let mut expected = vec![Line::CloudAlpha.query(Query::Status).unwrap()];
    expected.extend(queries_of(Line::CloudAlpha));
    assert_eq!(rig.sent(), expected);
    assert!(rig.dev.here);
    assert!(rig.dev.battery().is_some());
}

#[test]
fn a_headset_switched_off_goes_away_and_its_values_are_unknown() {
    let mut rig = open_line(Line::CloudAlpha);
    assert!(rig.dev.battery().is_some());
    rig.sent();
    rig.fake.io.push_reply(report(&[0x21, 0xBB, 36, 1]));
    rig.dev.keepalive().unwrap();
    assert!(!rig.dev.here);
    assert_eq!(rig.dev.battery(), None);
    assert!(rig.dev.options().iter().all(|o| o.value.is_null()));
    assert!(rig.sent().is_empty());
    let sensors = rig.dev.sensor_readings();
    assert_eq!(sensors.len(), 1);
    assert_eq!(sensors[0].value, 0.0);
}

#[test]
fn a_dongle_that_answers_nothing_has_no_headset() {
    // The Cloud II Wireless DTS has no status query: no answer means away.
    let fake = Fake::default();
    let mut rig = open_fake(0x03F0, 0x018B, fake);
    rig.dev.start().unwrap();
    assert_eq!(rig.sent(), queries_of(Line::CloudIIDts)[..1]);
    assert!(!rig.dev.here);
    // Any answer to the probe says it is back.
    rig.fake.answer_all(headset(Line::CloudIIDts, true));
    rig.later(PROBE_EVERY);
    rig.dev.keepalive().unwrap();
    assert!(rig.dev.here);
    assert_eq!(rig.option("sidetone_level").value, json!(40));
}

#[test]
fn a_round_stops_after_two_unanswered_queries() {
    // A Cloud III S dongle on Linux without its quirk answers only whether the
    // headset is there.
    let fake = Fake::default();
    fake.answer(
        Line::CloudIIIS.query(Query::Status).unwrap(),
        vec![iiis(0x02, &[2])],
    );
    let rig = open_fake(0x03F0, 0x02CC, fake);
    assert_eq!(rig.sent(), queries_of(Line::CloudIIIS)[..3]);
    assert!(rig.dev.here);
    assert_eq!(rig.dev.battery(), None);
}

#[test]
fn reports_from_the_headset_are_taken_between_rounds() {
    let mut rig = open_line(Line::CloudIICore);
    rig.sent();
    assert_eq!(rig.option("mic_mute").value, json!(false));
    rig.fake.io.push_reply(report(&[0x66, 10, 1]));
    rig.fake.io.push_reply(report(&[0x66, 13, 0, 1, 64]));
    rig.dev.keepalive().unwrap();
    assert_eq!(rig.option("mic_mute").value, json!(true));
    assert_eq!(rig.dev.battery().unwrap().percent, 64);
    assert!(rig.sent().is_empty());
    // A headset that says it is connected right after a round answers it late;
    // later it may have been switched on, and is read again.
    rig.fake.io.push_reply(report(&[0x66, 11, 1]));
    rig.dev.keepalive().unwrap();
    assert!(rig.sent().is_empty());
    rig.later(LATE_REPLY);
    rig.fake.io.push_reply(report(&[0x66, 11, 1]));
    rig.dev.keepalive().unwrap();
    assert_eq!(rig.sent(), queries_of(Line::CloudIICore));
}

#[test]
fn changes_wait_while_candela_is_paused() {
    let fake = Fake::default();
    fake.answer_all(headset(Line::CloudIII, true));
    let mut rig = open_fake(0x03F0, 0x0C9D, fake);
    rig.sent();
    let err = rig
        .dev
        .set_option("mic_mute", &json!(true))
        .unwrap_err()
        .to_string();
    assert!(err.contains("paused"), "{err}");
    rig.later(SETTLE);
    rig.dev.keepalive().unwrap();
    assert!(
        rig.sent()
            .iter()
            .all(|p| matches!(allowed(Line::CloudIII, p), Ok(Message::Query(_))))
    );
    rig.dev.start().unwrap();
    rig.dev.keepalive().unwrap();
    assert_eq!(rig.sent()[0], packet(62, &[0x66, 3, 1]));
}

#[test]
fn options_the_line_leaves_out_are_refused() {
    let mut rig = open_line(Line::CloudAlpha);
    for (key, value) in [
        ("sidetone_level", json!(50)),
        ("noise_gate", json!(true)),
        ("eq_band_1", json!(0)),
        ("surround", json!(true)),
        ("sidetone", json!("on")),
        ("auto_off", json!("7 minutes")),
        ("auto_off", json!(10)),
    ] {
        assert!(rig.dev.set_option(key, &value).is_err(), "{key} {value}");
    }
    let mut rig = open_line(Line::CloudIIIS);
    assert!(rig.dev.set_option("eq_band_11", &json!(0)).is_err());
    assert!(rig.dev.set_option("sidetone_level", &json!(50)).is_err());
    let mut rig = open_line(Line::CloudFlight);
    assert!(rig.dev.set_option("sidetone", &json!(true)).is_err());
    let mut rig = open_line(Line::CloudIIDts);
    assert!(rig.dev.set_option("mic_mute", &json!(true)).is_err());
    assert!(rig.dev.set_option("voice_prompts", &json!(true)).is_err());
    rig.later(SETTLE);
    rig.sent();
    rig.dev.keepalive().unwrap();
    assert!(rig.sent().is_empty());
}

#[test]
fn sensors_tell_the_connection_and_the_microphone() {
    let mut rig = open_line(Line::CloudIICore);
    let readings = rig.dev.sensor_readings();
    let value = |id: &str| {
        readings
            .iter()
            .find(|r| r.id == format!("hyperx_headset/test/{id}"))
            .map(|r| r.value)
    };
    assert_eq!(value("headset_connected"), Some(1.0));
    assert_eq!(value("mic_muted"), Some(0.0));
    assert_eq!(value("mic_connected"), Some(1.0));
    assert!(
        readings
            .iter()
            .all(|r| r.hardware == "HyperX Cloud II Core Wireless")
    );
    // Lines that don't report the microphone's plug leave it out.
    let mut rig = open_line(Line::CloudIII);
    let ids: Vec<String> = rig
        .dev
        .sensor_readings()
        .into_iter()
        .map(|r| r.id)
        .collect();
    assert_eq!(
        ids,
        [
            "hyperx_headset/test/headset_connected",
            "hyperx_headset/test/mic_muted"
        ]
    );
}

#[test]
fn the_headset_is_described_as_a_headset_without_lighting() {
    let rig = open_line(Line::CloudIIIS);
    let info = rig.dev.info();
    assert_eq!(info.name, "HyperX Cloud III S Wireless");
    assert_eq!(info.vendor, "HyperX");
    assert_eq!(info.kind, DeviceKind::Headset);
    assert!(rig.dev.zones().is_empty());
    let caps = rig.dev.capabilities();
    assert_eq!(caps.keepalive_ms, Some(500));
    assert!(caps.notes.iter().any(|n| n.contains("NGENUITY")));
    assert_eq!(
        caps.notes
            .iter()
            .any(|n| n.contains("usbcore.quirks=03f0:06be:r")),
        cfg!(target_os = "linux")
    );
    let caps = open_line(Line::CloudAlpha).dev.capabilities();
    assert!(!caps.notes.iter().any(|n| n.contains("quirks")));
}

#[test]
fn windows_takes_the_packet_as_a_feature_report_when_it_refuses_the_write() {
    let fake = Fake {
        refuse_writes: true,
        ..Fake::default()
    };
    fake.answer_all(headset(Line::CloudIIIS, true));
    let model = models::find(0x03F0, 0x06BE).unwrap();
    let port = Port {
        io: fake.clone(),
        line: model.line,
        settings: true,
    };
    let time = Arc::new(Mutex::new(Instant::now()));
    let opened = HyperxHeadset::connect(port, model, meta(), ZERO, Clock(Some(time)));
    if cfg!(windows) {
        assert!(opened.is_ok());
        assert_eq!(fake.io.features(), queries_of(Line::CloudIIIS));
    } else {
        assert!(opened.is_err());
        assert!(fake.io.features().is_empty());
    }
    assert_eq!(
        write_refused("hidapi error: WriteFile: (0x00000001) Incorrect function."),
        cfg!(windows)
    );
    assert!(!write_refused("hidapi error: No such device (os error 19)"));
}

#[test]
fn the_collection_is_the_one_whose_descriptor_declares_the_report() {
    // Vendor page FF00, report 0C: 63 bytes out; report 0D: 63 bytes in.
    let desc = [
        0x06, 0x00, 0xFF, 0x09, 0x01, 0xA1, 0x01, 0x85, 0x0C, 0x75, 0x08, 0x95, 0x3F, 0x09, 0x01,
        0x91, 0x02, 0x85, 0x0D, 0x09, 0x01, 0x81, 0x02, 0xC0,
    ];
    assert!(declares_report(&desc, 0x0C));
    assert!(!declares_report(&desc, 0x0D));
    assert!(!declares_report(&desc, 0x66));
    assert!(!declares_report(&[0xFF, 0x01], 0x0C));
}

#[test]
fn every_model_is_listed_once_as_an_experimental_headset() {
    assert_eq!(SUPPORTED.len(), models::MODELS.len());
    for (i, d) in SUPPORTED.iter().enumerate() {
        assert_eq!(d.driver, DRIVER);
        assert!(d.experimental);
        assert!(matches!(d.vid, models::KINGSTON | models::HP), "{d:?}");
        assert_eq!(models::find(d.vid, d.pid.unwrap()).unwrap().name, d.name);
        assert!(
            !SUPPORTED[..i]
                .iter()
                .any(|e| e.vid == d.vid && e.pid == d.pid),
            "{d:?} twice"
        );
    }
    // The pairs HyperHeadset's tables only make by crossing its ids are left out.
    for (vid, pid) in [(0x03F0, 0x1718), (0x03F0, 0x16C4), (0x0951, 0x0E90)] {
        assert!(models::find(vid, pid).is_none());
    }
}

#[test]
fn auto_off_labels_and_minutes_agree() {
    for m in [0, 1, 5, 30, 60] {
        assert_eq!(label_minutes(&minutes_label(m)), Some(m));
    }
    assert_eq!(minutes_label(0), "Never");
    assert_eq!(minutes_label(1), "1 minute");
    assert_eq!(label_minutes("soon"), None);
}
