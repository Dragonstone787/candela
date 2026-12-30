//! The A50 driver against a simulated base station that answers as eh-fifty
//! describes and fails the test on any report Candela writes that isn't on the
//! allow-list.
//!
//! The headset's image header is eh-fifty's own test vector, from
//! `test_eh_fifty.py` (<https://github.com/tdryer/eh-fifty>, commit
//! 57066cc9f6ae2d2d7277a65d5f946d8044c4bf58, MIT, Copyright (c) 2022 Tom Dryer;
//! the licence is in the module docs of [`super`]).

use super::*;
use crate::hid_util::MockIo;
use protocol::{HEADSET_AWAY, REPORT};
use serde_json::json;
use std::collections::VecDeque;

/// The base station's firmware image header: ids 9886:002c, built 2023-05-17
/// 14:03:09, firmware major 8 (at 21).
fn base_header() -> Vec<u8> {
    let mut h = vec![0u8; 40];
    h[4..6].copy_from_slice(&0x9886u16.to_le_bytes());
    h[6..8].copy_from_slice(&0x002Cu16.to_le_bytes());
    h[8..10].copy_from_slice(&2023u16.to_le_bytes());
    h[10..15].copy_from_slice(&[5, 17, 14, 3, 9]);
    h[21..25].copy_from_slice(&8u32.to_le_bytes());
    h
}

/// eh-fifty's own test vector, a headset's header: built 2021-12-06 10:55:12.
fn headset_header() -> Vec<u8> {
    let hex = "f001010800002f00e5070c060a370c0000f80101081c9c000000fc0101080502010812020108";
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect()
}

/// The presets' names.
const NAMES: [&str; 3] = ["Flat", "Bass", "Voice"];

/// Preset `p`'s gains in dB.
fn gains(p: u8) -> [i8; 5] {
    let p = p as i8;
    [0, p, -p, 7, -7]
}

/// Band `b`'s bandwidth (times 4096) and centre frequency, in every preset.
fn band(b: u8) -> (u16, u16) {
    let centre = [80, 250, 1000, 4000, 12000][usize::from(b - 1)];
    let width = if b == 1 || b == 5 { 0 } else { 4096 };
    (width, centre)
}

fn done(data: &[u8]) -> Vec<u8> {
    let mut r = vec![REPORT, 0x02, data.len() as u8];
    r.extend(data);
    r.resize(64, 0);
    r
}

fn refused(message: &str) -> Vec<u8> {
    let mut data = vec![0, 0, 0, 0];
    data.extend(message.as_bytes());
    data.push(0);
    let mut r = vec![REPORT, 0x01, data.len() as u8];
    r.extend(data);
    r.resize(64, 0);
    r
}

/// The simulated base station and headset.
struct State {
    framing: Framing,
    /// Every report written, as written.
    writes: Vec<Vec<u8>>,
    /// Reports waiting to be read.
    replies: VecDeque<Vec<u8>>,
    /// A reply held back until the driver stopped waiting for it.
    late: Option<Vec<u8>>,
    on: bool,
    docked: bool,
    battery: u8,
    balance: u8,
    /// Active and saved values.
    mic: (u8, u8),
    sidetone: (u8, u8),
    gate: (u8, u8),
    alert: (u8, u8),
    preset: u8,
    /// Answers only this many more requests, then nothing.
    answers: Option<usize>,
    /// Answers this request after the driver stopped waiting.
    late_for: Option<Request>,
    /// Refuses every setting with this message.
    refuse_settings: Option<String>,
    /// Reports that come before every reply.
    noise: Vec<Vec<u8>>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            framing: Framing::Numbered,
            writes: Vec::new(),
            replies: VecDeque::new(),
            late: None,
            on: true,
            docked: false,
            battery: 76,
            balance: 128,
            mic: (70, 60),
            sidetone: (20, 10),
            gate: (2, 1),
            alert: (40, 50),
            preset: 2,
            answers: None,
            late_for: None,
            refuse_settings: None,
            noise: Vec::new(),
        }
    }
}

impl State {
    fn slider(&mut self, s: Slider) -> &mut (u8, u8) {
        match s {
            Slider::Microphone => &mut self.mic,
            Slider::Sidetone => &mut self.sidetone,
        }
    }

    /// The reply to `r`. Which requests need the headset eh-fifty doesn't say;
    /// here the settings, the battery and the headset's own requests do.
    fn answer(&mut self, r: Request) -> Vec<u8> {
        let needs_headset = r.changes()
            || matches!(
                r,
                Request::Battery
                    | Request::HeadsetInfo
                    | Request::HeadsetFirmwareMajor
                    | Request::HeadsetFirmwareMinor
            );
        if needs_headset && !self.on && !self.docked {
            return refused(HEADSET_AWAY);
        }
        if r.changes()
            && let Some(m) = &self.refuse_settings
        {
            return refused(m);
        }
        match r {
            Request::BaseInfo => done(&base_header()),
            Request::BaseFirmwareMinor => done(&[3]),
            Request::HeadsetStatus => done(&[u8::from(self.docked) | (u8::from(self.on) << 1)]),
            Request::SetSlider(s, v) => {
                self.slider(s).0 = v;
                done(&[0x62, s.number()])
            }
            Request::SetNoiseGate(m) => {
                self.gate.0 = m;
                done(&[m])
            }
            Request::SetEqPreset(p) => {
                self.preset = p;
                done(&[0x67, p])
            }
            Request::Slider(s) => {
                let (active, saved) = *self.slider(s);
                done(&[0x68, s.number(), active, saved])
            }
            Request::PresetGains(p) => {
                let mut d = vec![0x69, p];
                d.extend(gains(p).map(|g| (g + 12) as u8));
                d.extend([12; 5]);
                done(&d)
            }
            Request::NoiseGate => done(&[0x6A, self.gate.0, self.gate.1]),
            Request::EqPreset => done(&[self.preset]),
            Request::PresetName(p) => {
                let mut d = vec![0x6E, p];
                d.extend(NAMES[usize::from(p - 1)].as_bytes());
                d.push(0);
                done(&d)
            }
            Request::PresetBand(p, b) => {
                let (width, centre) = band(b);
                let mut d = vec![0x70, p, b];
                for v in [width, width, centre, centre] {
                    d.extend(v.to_le_bytes());
                }
                done(&d)
            }
            Request::Balance => done(&[self.balance]),
            Request::SetAlertVolume(v) => {
                self.alert.0 = v;
                done(&[0x76])
            }
            Request::AlertVolume { saved } => {
                done(&[if saved { self.alert.1 } else { self.alert.0 }])
            }
            Request::Battery => done(&[self.battery]),
            Request::HeadsetInfo if self.docked => done(&headset_header()),
            Request::HeadsetInfo => refused("HID_ERROR_NOT_DOCKED"),
            Request::HeadsetFirmwareMajor => done(&5u32.to_le_bytes()),
            Request::HeadsetFirmwareMinor => done(&[12]),
        }
    }

    /// A written report without its framing.
    fn unframed<'a>(&self, report: &'a [u8]) -> &'a [u8] {
        match self.framing {
            Framing::Numbered => report,
            Framing::Unnumbered => {
                assert_eq!(report.first(), Some(&0), "{report:02X?} lacks its 00");
                &report[1..]
            }
        }
    }
}

/// The base station as the driver's HID handle; clones share it.
#[derive(Clone, Default)]
struct Fake(Arc<Mutex<State>>);

impl Fake {
    fn with<T>(&self, f: impl FnOnce(&mut State) -> T) -> T {
        f(&mut self.0.lock().unwrap())
    }

    fn writes(&self) -> Vec<Vec<u8>> {
        self.with(|s| s.writes.clone())
    }

    /// Every request written so far.
    fn requests(&self) -> Vec<Request> {
        self.with(|s| {
            s.writes
                .iter()
                .map(|w| Request::parse(s.unframed(w)).unwrap())
                .collect()
        })
    }

    /// The requests written so far that change a setting.
    fn changes(&self) -> Vec<Request> {
        self.requests()
            .into_iter()
            .filter(|r| r.changes())
            .collect()
    }

    fn clear(&self) {
        self.with(|s| s.writes.clear());
    }
}

impl HidIo for Fake {
    fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
        let mut s = self.0.lock().unwrap();
        s.writes.push(data.to_vec());
        let request = s.unframed(data);
        assert!(
            protocol::allowed(request),
            "Candela wrote {request:02X?}, which isn't on the allow-list"
        );
        let r = Request::parse(request).unwrap();
        match &mut s.answers {
            Some(0) => return Ok(data.len()),
            Some(n) => *n -= 1,
            None => {}
        }
        let reply = s.answer(r);
        if s.late_for == Some(r) {
            s.late_for = None;
            s.late = Some(reply);
            return Ok(data.len());
        }
        let noise = s.noise.clone();
        s.replies.extend(noise);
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
            None => {
                // A late reply arrives just after the wait for it ended.
                if let Some(late) = s.late.take() {
                    s.replies.push_back(late);
                }
                Err(DeviceError::Timeout)
            }
        }
    }

    fn send_feature_report(&mut self, data: &[u8]) -> DeviceResult<()> {
        panic!("the base station gets no feature reports: {data:02X?}")
    }

    fn get_feature_report(&mut self, _buf: &mut [u8]) -> DeviceResult<usize> {
        panic!("Candela reads no feature reports from the base station")
    }
}

/// A base station set up by `setup`, opened.
fn rig(setup: impl FnOnce(&mut State)) -> (Astro<Fake>, Fake, Arc<Mutex<Instant>>) {
    let fake = Fake::default();
    fake.with(setup);
    let clock = Arc::new(Mutex::new(Instant::now()));
    let d = try_open(&fake, &clock).unwrap();
    (d, fake, clock)
}

fn try_open(fake: &Fake, clock: &Arc<Mutex<Instant>>) -> DeviceResult<Astro<Fake>> {
    let meta = Meta {
        id: "astro:9886:002c:test".into(),
        location: "test".into(),
        serial: None,
    };
    let framing = fake.with(|s| s.framing);
    Astro::connect(
        Port::new(fake.clone(), framing),
        meta,
        Clock(Some(clock.clone())),
    )
}

fn advance(clock: &Arc<Mutex<Instant>>, by: Duration) {
    *clock.lock().unwrap() += by;
}

fn option(d: &Astro<Fake>, key: &str) -> DeviceOption {
    d.options().into_iter().find(|o| o.key == key).unwrap()
}

#[test]
fn opening_reads_what_eh_fifty_reads() {
    let (d, fake, _) = rig(|_| {});
    let mut want = vec![
        Request::BaseInfo,
        Request::BaseFirmwareMinor,
        Request::HeadsetStatus,
        Request::Battery,
        Request::Slider(Slider::Microphone),
        Request::Slider(Slider::Sidetone),
        Request::NoiseGate,
        Request::AlertVolume { saved: false },
        Request::AlertVolume { saved: true },
        Request::EqPreset,
    ];
    for p in 1..=3 {
        want.push(Request::PresetName(p));
        want.push(Request::PresetGains(p));
        want.extend((1..=5).map(|b| Request::PresetBand(p, b)));
    }
    want.extend([
        Request::Balance,
        Request::HeadsetFirmwareMajor,
        Request::HeadsetFirmwareMinor,
    ]);
    assert_eq!(fake.requests(), want);
    assert_eq!(fake.writes()[0], [0x02, 0x03], "eh-fifty's bytes, unpadded");

    assert_eq!(d.info().name, "ASTRO A50 (Gen 4)");
    assert_eq!(d.info().kind, DeviceKind::Headset);
    assert_eq!(d.info().firmware.as_deref(), Some("8.3"));
    assert!(d.zones().is_empty());
    assert_eq!(
        d.battery(),
        Some(Battery {
            percent: 76,
            charging: false
        })
    );
    let caps = d.capabilities();
    assert_eq!(caps.output, OutputMode::EffectsOnly);
    assert_eq!(caps.keepalive_ms, Some(10_000));
    assert!(caps.notes.iter().any(|n| n == NOTE_LIVE));
    assert!(caps.notes.iter().any(|n| n == NOTE_APP));
    assert!(!caps.notes.iter().any(|n| n == NOTE_AWAY));
    assert!(caps.notes.contains(
        &"Base station firmware 8.3, built 2023-05-17 14:03; headset firmware 5.12.".to_string()
    ));
    assert_eq!(d.resend(), Resend::NEVER);
}

#[test]
fn the_options_are_the_base_stations_values_and_defaults() {
    let (d, _, _) = rig(|_| {});
    let options = d.options();
    let keys: Vec<&str> = options.iter().map(|o| o.key.as_str()).collect();
    assert_eq!(
        keys,
        [
            "microphone_level",
            "sidetone",
            "noise_gate",
            "alert_volume",
            "eq_preset"
        ]
    );
    // Plain options in the Headset menu: the service keeps the user's values.
    for o in &options {
        assert_eq!(o.group.as_deref(), Some(OPTION_GROUP_AUDIO), "{}", o.key);
        assert!(!o.on_device, "{}", o.key);
    }
    // The active values, and what the base station keeps as the defaults.
    let values = |key: &str| {
        let o = option(&d, key);
        (o.value, o.default)
    };
    assert_eq!(values("microphone_level"), (json!(70.0), json!(60.0)));
    assert_eq!(values("sidetone"), (json!(20.0), json!(10.0)));
    assert_eq!(values("noise_gate"), (json!("Home"), json!("Night")));
    assert_eq!(values("alert_volume"), (json!(40.0), json!(50.0)));
    // eh-fifty reads no saved preset choice: the first preset is the default.
    assert_eq!(values("eq_preset"), (json!("Preset 2"), json!("Preset 1")));
    let help = option(&d, "eq_preset").help;
    assert!(
        help.contains("1 \"Flat\", 2 \"Bass\", 3 \"Voice\""),
        "{help}"
    );
    match option(&d, "noise_gate").kind {
        candela_core::OptionKind::Choice { options } => {
            assert_eq!(options, ["Streaming", "Night", "Home", "Tournament"]);
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_docked_headset_also_tells_its_firmware_build() {
    let (d, fake, _) = rig(|s| s.docked = true);
    assert_eq!(fake.requests().last(), Some(&Request::HeadsetInfo));
    let notes = d.capabilities().notes;
    assert!(
        notes.contains(&"Base station firmware 8.3, built 2023-05-17 14:03; headset firmware 5.12, built 2021-12-06 10:55.".to_string()),
        "{notes:?}"
    );
}

#[test]
fn settings_go_out_as_eh_fifty_sends_them() {
    let (mut d, fake, _) = rig(|_| {});
    fake.clear();
    d.set_option("microphone_level", &json!(80)).unwrap();
    d.set_option("sidetone", &json!(0)).unwrap();
    d.set_option("noise_gate", &json!("Tournament")).unwrap();
    d.set_option("alert_volume", &json!(100)).unwrap();
    d.set_option("eq_preset", &json!("Preset 3")).unwrap();
    assert_eq!(
        fake.writes(),
        [
            vec![0x02, 0x62, 0x02, 0x04, 80],
            vec![0x02, 0x62, 0x02, 0x05, 0],
            vec![0x02, 0x64, 0x01, 0x03],
            vec![0x02, 0x76, 0x01, 100],
            vec![0x02, 0x67, 0x01, 0x03],
        ]
    );
    fake.with(|s| {
        assert_eq!(
            (s.mic.0, s.sidetone.0, s.gate.0, s.alert.0, s.preset),
            (80, 0, 3, 100, 3)
        );
    });
    assert_eq!(option(&d, "microphone_level").value, json!(80.0));
    assert_eq!(option(&d, "noise_gate").value, json!("Tournament"));
    assert_eq!(option(&d, "eq_preset").value, json!("Preset 3"));

    // Numbers are rounded and kept in range; anything else goes nowhere.
    fake.clear();
    d.set_option("sidetone", &json!(150)).unwrap();
    d.set_option("alert_volume", &json!(37.6)).unwrap();
    assert_eq!(
        fake.writes(),
        [
            vec![0x02, 0x62, 0x02, 0x05, 100],
            vec![0x02, 0x76, 0x01, 38]
        ]
    );
    fake.clear();
    assert!(d.set_option("noise_gate", &json!("Loud")).is_err());
    assert!(d.set_option("eq_preset", &json!("Preset 4")).is_err());
    assert!(d.set_option("microphone_level", &json!("high")).is_err());
    assert!(d.set_option("save", &json!(true)).is_err());
    assert!(d.set_option("default_balance", &json!(128)).is_err());
    assert!(fake.writes().is_empty());
}

#[test]
fn nothing_outside_the_allow_list_ever_goes_out() {
    // A whole session: the fake fails the test on any report that isn't allowed.
    let (mut d, fake, clock) = rig(|s| s.docked = true);
    d.start().unwrap();
    for v in [0.0, 1.0, 50.0, 99.4, 100.0] {
        for key in ["microphone_level", "sidetone", "alert_volume"] {
            d.set_option(key, &json!(v)).unwrap();
        }
    }
    for gate in protocol::NOISE_GATES {
        d.set_option("noise_gate", &json!(gate)).unwrap();
    }
    for preset in PRESET_CHOICES {
        d.set_option("eq_preset", &json!(preset)).unwrap();
    }
    d.refresh().unwrap();
    for (on, docked) in [(false, false), (true, false), (false, true), (true, true)] {
        fake.with(|s| (s.on, s.docked) = (on, docked));
        advance(&clock, Duration::from_secs(61));
        d.keepalive().unwrap();
        d.write_frame(&[]).unwrap();
        d.refresh().unwrap();
        let _ = d.sensor_readings();
    }
    d.stop().unwrap();
    // Only eh-fifty's requests Candela uses went out, and never a save
    // (0x61), a preset edit (0x63, 0x6D, 0x6F), the microphone EQ (0x71), the
    // default balance (0x73), the auto shut-off or brightness (0x74, 0x75).
    let kinds: std::collections::BTreeSet<u8> =
        fake.with(|s| s.writes.iter().map(|w| s.unframed(w)[1]).collect());
    let allowed = [
        0x03, 0x54, 0x55, 0x62, 0x64, 0x67, 0x68, 0x69, 0x6A, 0x6C, 0x6E, 0x70, 0x72, 0x76, 0x7A,
        0x7C, 0x83, 0xD6, 0xDA,
    ];
    assert!(kinds.iter().all(|k| allowed.contains(k)), "{kinds:02X?}");
    for never in [0x61, 0x63, 0x6D, 0x6F, 0x71, 0x73, 0x74, 0x75] {
        assert!(!kinds.contains(&never), "{never:02X}");
    }
}

#[test]
fn the_only_write_refuses_what_the_allow_list_refuses() {
    // Requests built out of range in code never reach the device.
    let mock = MockIo::new();
    let mut port = Port::new(mock.clone(), Framing::Numbered);
    for r in [
        Request::SetSlider(Slider::Microphone, 101),
        Request::SetSlider(Slider::Sidetone, 255),
        Request::SetNoiseGate(4),
        Request::SetEqPreset(0),
        Request::SetEqPreset(4),
        Request::SetAlertVolume(200),
        Request::PresetGains(9),
        Request::PresetName(0),
        Request::PresetBand(1, 6),
    ] {
        let e = port.send(r).unwrap_err();
        assert!(e.to_string().contains("allow-list"), "{r:?}: {e}");
    }
    assert!(mock.writes().is_empty());
    port.send(Request::Battery).unwrap();
    assert_eq!(mock.writes(), [vec![0x02, 0x7C]]);
}

#[test]
fn starting_and_stopping_send_nothing() {
    let (mut d, fake, _) = rig(|_| {});
    fake.clear();
    d.start().unwrap();
    d.stop().unwrap();
    assert!(fake.writes().is_empty());
    assert!(d.sleep_lighting().note.is_some());
}

#[test]
fn a_setting_waits_for_the_headset_and_goes_out_when_it_is_back() {
    let (mut d, fake, _) = rig(|s| s.on = false);
    assert!(d.capabilities().notes.iter().any(|n| n == NOTE_AWAY));
    fake.clear();
    let e = d.set_option("sidetone", &json!(30)).unwrap_err();
    assert!(e.to_string().contains("off or out of range"), "{e}");
    assert_eq!(fake.writes(), [vec![0x02, 0x62, 0x02, 0x05, 30]]);
    // The value stays the user's.
    assert_eq!(option(&d, "sidetone").value, json!(30.0));
    // While the headset is away, nothing goes out again.
    fake.clear();
    d.keepalive().unwrap();
    d.keepalive().unwrap();
    assert!(fake.changes().is_empty());
    // It comes back: the next keepalive sends it, once.
    fake.with(|s| s.on = true);
    d.keepalive().unwrap();
    assert_eq!(fake.changes(), [Request::SetSlider(Slider::Sidetone, 30)]);
    assert_eq!(fake.with(|s| s.sidetone.0), 30);
    fake.clear();
    d.keepalive().unwrap();
    assert!(fake.changes().is_empty());
    assert!(!d.capabilities().notes.iter().any(|n| n == NOTE_AWAY));
}

#[test]
fn every_value_the_user_chose_goes_out_again_when_the_headset_comes_back() {
    let (mut d, fake, _) = rig(|_| {});
    d.set_option("alert_volume", &json!(35)).unwrap();
    d.set_option("eq_preset", &json!("Preset 1")).unwrap();
    // Off, then in its dock: it can be reached again.
    fake.with(|s| s.on = false);
    d.keepalive().unwrap();
    fake.with(|s| s.docked = true);
    fake.clear();
    d.keepalive().unwrap();
    assert_eq!(
        fake.changes(),
        [Request::SetAlertVolume(35), Request::SetEqPreset(1)]
    );
}

#[test]
fn values_the_user_did_not_choose_are_never_sent() {
    let (mut d, fake, clock) = rig(|_| {});
    for (on, docked) in [(false, false), (true, false), (false, false), (false, true)] {
        fake.with(|s| (s.on, s.docked) = (on, docked));
        advance(&clock, Duration::from_secs(61));
        d.keepalive().unwrap();
        d.refresh().unwrap();
    }
    d.stop().unwrap();
    assert!(fake.changes().is_empty(), "{:?}", fake.changes());
    // A reset sends the default the user chose by it: what the base station keeps.
    d.set_option("microphone_level", &json!(60.0)).unwrap();
    assert_eq!(fake.changes(), [Request::SetSlider(Slider::Microphone, 60)]);
}

#[test]
fn a_setting_the_base_station_refuses_is_tried_a_few_times() {
    let (mut d, fake, _) = rig(|s| s.refuse_settings = Some("HID_ERROR_BUSY".into()));
    fake.clear();
    let e = d.set_option("microphone_level", &json!(10)).unwrap_err();
    assert!(e.to_string().contains("HID_ERROR_BUSY"), "{e}");
    for _ in 0..5 {
        d.keepalive().unwrap();
    }
    assert_eq!(fake.changes().len(), usize::from(TRIES));
    // When the headset comes back it is tried again, and taken.
    fake.with(|s| {
        s.refuse_settings = None;
        s.on = false;
    });
    d.keepalive().unwrap();
    fake.with(|s| s.on = true);
    d.keepalive().unwrap();
    d.keepalive().unwrap();
    assert_eq!(fake.changes().len(), usize::from(TRIES) + 1);
    assert_eq!(fake.with(|s| s.mic.0), 10);
}

#[test]
fn a_base_station_that_does_not_answer_is_not_opened() {
    let fake = Fake::default();
    fake.with(|s| s.answers = Some(0));
    let clock = Arc::new(Mutex::new(Instant::now()));
    let e = try_open(&fake, &clock).err().unwrap();
    assert!(e.to_string().contains("doesn't answer"), "{e}");
    assert_eq!(fake.requests(), [Request::BaseInfo]);
}

#[test]
fn a_quiet_base_station_is_not_asked_on_and_on() {
    // It answers what it is, then nothing: two requests more, and the open stops.
    let (mut d, fake, _) = rig(|s| s.answers = Some(1));
    assert_eq!(
        fake.requests(),
        [
            Request::BaseInfo,
            Request::BaseFirmwareMinor,
            Request::HeadsetStatus
        ]
    );
    assert!(d.capabilities().notes.iter().any(|n| n == NOTE_NO_STATUS));
    assert_eq!(d.info().firmware, None);
    // Each keepalive asks once and says the base station didn't answer.
    fake.clear();
    assert!(matches!(d.keepalive(), Err(DeviceError::Timeout)));
    assert!(matches!(d.refresh(), Err(DeviceError::Timeout)));
    assert_eq!(
        fake.requests(),
        [Request::HeadsetStatus, Request::HeadsetStatus]
    );
    // A setting is still sent when the user changes it.
    fake.clear();
    assert!(d.set_option("sidetone", &json!(5)).is_err());
    assert_eq!(fake.changes(), [Request::SetSlider(Slider::Sidetone, 5)]);
}

#[test]
fn a_late_reply_is_read_away_before_the_next_request() {
    let (mut d, fake, _) = rig(|s| s.battery = 0x80 | 40);
    fake.with(|s| s.late_for = Some(Request::Battery));
    d.read_battery().unwrap();
    // The battery's reply (A8: neither docked nor on, read as a status) comes
    // after the wait; the status read next isn't fooled by it.
    assert!(d.poll_status().unwrap());
    assert_eq!(
        d.status,
        Some(HeadsetStatus {
            on: true,
            docked: false
        })
    );
    assert_eq!(fake.with(|s| s.replies.len()), 0);
}

#[test]
fn other_reports_and_other_requests_replies_are_skipped() {
    let (mut d, fake, _) = rig(|_| {});
    fake.with(|s| {
        s.noise = vec![
            vec![0x01, 0x02, 0x01, 0x05],
            done(&[0x68, 0x05, 99, 99]),
            done(&[0x67, 0x01]),
        ]
    });
    fake.with(|s| s.mic = (33, 44));
    let read = d
        .read(Request::Slider(Slider::Microphone), |r| {
            protocol::slider(r, Slider::Microphone)
        })
        .unwrap();
    assert_eq!(read, Some((33, 44)));
    d.set_option("eq_preset", &json!("Preset 3")).unwrap();
    assert_eq!(fake.with(|s| s.preset), 3);
}

#[test]
fn an_unnumbered_interface_gets_a_zero_before_each_request() {
    let (mut d, fake, _) = rig(|s| s.framing = Framing::Unnumbered);
    d.set_option("sidetone", &json!(42)).unwrap();
    let writes = fake.writes();
    assert_eq!(writes[0], [0x00, 0x02, 0x03]);
    assert_eq!(writes.last().unwrap(), &[0x00, 0x02, 0x62, 0x02, 0x05, 42]);
    assert!(writes.iter().all(|w| w[0] == 0x00));
}

#[test]
fn the_framing_follows_the_report_descriptor() {
    // A vendor collection with input and output report 2, 63 bytes each.
    let numbered = [
        0x06, 0x00, 0xFF, 0x09, 0x01, 0xA1, 0x01, 0x85, 0x02, 0x09, 0x01, 0x15, 0x00, 0x26, 0xFF,
        0x00, 0x75, 0x08, 0x95, 0x3F, 0x81, 0x02, 0x09, 0x01, 0x95, 0x3F, 0x91, 0x02, 0xC0,
    ];
    // The same without report ids, 64 bytes each.
    let unnumbered = [
        0x06, 0x00, 0xFF, 0x09, 0x01, 0xA1, 0x01, 0x09, 0x01, 0x15, 0x00, 0x26, 0xFF, 0x00, 0x75,
        0x08, 0x95, 0x40, 0x81, 0x02, 0x09, 0x01, 0x95, 0x40, 0x91, 0x02, 0xC0,
    ];
    // Another collection's report 1.
    let other = [
        0x06, 0x00, 0xFF, 0x09, 0x02, 0xA1, 0x01, 0x85, 0x01, 0x09, 0x01, 0x15, 0x00, 0x26, 0xFF,
        0x00, 0x75, 0x08, 0x95, 0x08, 0x91, 0x02, 0xC0,
    ];
    let parse = |d: &[u8]| descriptor::parse(d).unwrap();
    assert_eq!(framing(Some(&parse(&numbered)[..])), Framing::Numbered);
    assert_eq!(framing(Some(&parse(&unnumbered)[..])), Framing::Unnumbered);
    assert_eq!(framing(Some(&parse(&other)[..])), Framing::Numbered);
    assert_eq!(framing(Some(&[][..])), Framing::Numbered);
    assert_eq!(framing(None), Framing::Numbered);
    assert!(declares_requests(&parse(&numbered)));
    assert!(!declares_requests(&parse(&unnumbered)));
    assert!(!declares_requests(&parse(&other)));
}

#[test]
fn console_mode_is_recognised_and_left_alone() {
    let pc = &SUPPORTED[0];
    let console = &SUPPORTED[1];
    assert_eq!(
        (pc.vid, pc.pid, pc.interface),
        (0x9886, Some(0x002C), Some(6))
    );
    assert_eq!((console.vid, console.pid), (0x9886, Some(0x002B)));
    assert!(
        SUPPORTED
            .iter()
            .all(|e| e.experimental && e.driver == DRIVER)
    );
    assert_eq!(left_alone(pc, 0x002C), None);
    assert!(
        left_alone(console, 0x002B)
            .unwrap()
            .contains("console mode")
    );
    // Also when a device rule opens it as the PC-mode base station.
    assert!(left_alone(pc, 0x002B).is_some());
}

#[test]
fn the_status_comes_as_sensors_and_the_battery() {
    let (mut d, fake, _) = rig(|s| {
        s.docked = true;
        s.battery = 0x80 | 55;
        s.balance = 255;
    });
    assert_eq!(
        d.battery(),
        Some(Battery {
            percent: 55,
            charging: true
        })
    );
    // From what was read: no I/O.
    fake.clear();
    let readings = d.sensor_readings();
    assert!(fake.writes().is_empty());
    let value = |id: &str| {
        readings
            .iter()
            .find(|r| r.id == format!("astro:9886:002c:test/{id}"))
            .map(|r| (r.value, r.unit.clone(), r.label.clone()))
    };
    assert_eq!(
        value("balance"),
        Some((100.0, "% game".into(), "Game/voice balance".into()))
    );
    assert_eq!(value("headset_on").map(|v| v.0), Some(1.0));
    assert_eq!(value("docked").map(|v| v.0), Some(1.0));
    assert!(readings.iter().all(|r| r.hardware == "ASTRO A50 (Gen 4)"));
    // The keepalive reads them again.
    fake.with(|s| {
        s.balance = 0;
        s.docked = false;
    });
    d.keepalive().unwrap();
    let readings = d.sensor_readings();
    let value = |id: &str| {
        readings
            .iter()
            .find(|r| r.id.ends_with(id))
            .map(|r| r.value)
    };
    assert_eq!(value("/balance"), Some(0.0));
    assert_eq!(value("/docked"), Some(0.0));
}

#[test]
fn the_battery_is_read_every_minute_and_when_the_status_changes() {
    let (mut d, fake, clock) = rig(|_| {});
    let batteries = || {
        fake.requests()
            .into_iter()
            .filter(|r| *r == Request::Battery)
            .count()
    };
    fake.clear();
    advance(&clock, Duration::from_secs(5));
    d.keepalive().unwrap();
    assert_eq!(batteries(), 0);
    assert_eq!(fake.requests(), [Request::HeadsetStatus, Request::Balance]);
    advance(&clock, Duration::from_secs(55));
    d.keepalive().unwrap();
    assert_eq!(batteries(), 1);
    advance(&clock, Duration::from_secs(5));
    fake.with(|s| s.docked = true);
    d.keepalive().unwrap();
    assert_eq!(batteries(), 2);
}

#[test]
fn the_presets_are_shown_read_only() {
    let (d, _, _) = rig(|_| {});
    let notes = d.capabilities().notes;
    assert!(
        notes.contains(&"Equaliser preset 2 \"Bass\" (active), read only: 80 Hz +0 dB; 250 Hz +2 dB, width 1.00; 1000 Hz -2 dB, width 1.00; 4000 Hz +7 dB, width 1.00; 12000 Hz -7 dB.".to_string()),
        "{notes:?}"
    );
    assert!(
        notes
            .iter()
            .any(|n| n.starts_with("Equaliser preset 1 \"Flat\", read only"))
    );
    assert!(
        notes
            .iter()
            .any(|n| n.starts_with("Equaliser preset 3 \"Voice\", read only"))
    );
}

#[test]
fn a_refresh_reads_everything_again() {
    let (mut d, fake, _) = rig(|_| {});
    fake.with(|s| {
        s.mic = (12, 34);
        s.gate = (0, 3);
        s.preset = 1;
        s.battery = 9;
    });
    d.refresh().unwrap();
    assert_eq!(option(&d, "microphone_level").value, json!(12.0));
    assert_eq!(option(&d, "microphone_level").default, json!(34.0));
    assert_eq!(option(&d, "noise_gate").value, json!("Streaming"));
    assert_eq!(option(&d, "noise_gate").default, json!("Tournament"));
    assert_eq!(option(&d, "eq_preset").value, json!("Preset 1"));
    assert_eq!(d.battery().map(|b| b.percent), Some(9));
}
