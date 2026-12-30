//! The headsets against `docs/protocols/corsair-headsets.md` (section numbers
//! below are that file's unless `corsair-peripherals.md` is named), on Candela's
//! own mocks only: the golden packets of section 13 byte for byte, the sequences
//! of section 7, the allow-list against section 11, the ids of section 2, and the
//! project lead's choices (question 6: software mode only while the user chose
//! Candela's colours; on-device settings written once, after 0.5 s untouched; a
//! change made while the headset is away kept for its return).
//!
//! The newer-protocol tests replay a script (`ReplayIo`): the driver must send
//! exactly the requests written in it, in that order, and each answer can only be
//! read once the request before it went out. Requests and answers are written as
//! section 13 writes them.

use super::gate::{self, Gate};
use super::headset::{self, Change, Notice, Settings};
use super::models::{self, Audio, Lights, Link, MODELS, Model};
use super::newer::{Framing, NewerDevice};
use super::tests::{
    VOID_LENS, advance, exchange, meta, model, msg64, nh, test_clock, variants_refused, void_device,
};
use super::*;
use crate::hid_util::{HidIo, MockIo, ReplayIo, TraceDir, TraceStep};
use candela_core::device::Battery;
use candela_core::{
    Device, DeviceError, DeviceOption, DeviceResult, OPTION_GROUP_AUDIO, OPTION_GROUP_LIGHTING,
    OptionKind, Rgb, SensorKind,
};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const A: Rgb = Rgb::new(0x80, 0x10, 0x40);
const B: Rgb = Rgb::new(0x00, 0x60, 0x20);

/// Report 02, 64 bytes with its id (3.2).
const NH64: Framing = Framing {
    report_id: 0x02,
    len: 63,
};

/// What fills an answer after the bytes section 13 shows: nothing may read it.
const JUNK: u8 = 0xEE;

/// Bytes as section 13 writes them, such as "02 09 12 00".
fn bytes(hex: &str) -> Vec<u8> {
    hex.split_whitespace()
        .map(|b| u8::from_str_radix(b, 16).unwrap_or_else(|_| panic!("not hex: {b}")))
        .collect()
}

/// → a request as section 13 shows it, zeros after it to 64 bytes.
fn sent(hex: &str) -> TraceStep {
    let mut r = bytes(hex);
    assert_eq!(r[0], 0x02, "a request is report 02");
    r.resize(64, 0x00);
    TraceStep::new(TraceDir::Out, r)
}

/// ← an input report as section 13 shows it, up to its last meaningful byte; the
/// rest of its 64 bytes is junk.
fn got(hex: &str) -> TraceStep {
    let mut r = bytes(hex);
    r.resize(64, JUNK);
    TraceStep::new(TraceDir::In, r)
}

// Answers of the XT behind its receiver (relayed, source 01).
const IS_ON: &str = "01 01 02 00 01 00 00 00";
const IS_OFF: &str = "01 01 02 00 00 00 00 00";
/// 300: 30 %.
const LEVEL_30: &str = "01 01 02 00 2C 01 00 00";
/// N8: 500.
const LEVEL_50: &str = "01 01 02 00 F4 01 00 00";
/// N12: 900 000 ms, 15 minutes.
const MINUTES_15: &str = "01 01 02 00 A0 BB 0D 00";
/// A set taken (N5, N6, N7, N9, N11).
const DONE: &str = "01 01 01 00";

/// A replay that also keeps what the driver wrote, so a test can look between
/// two steps.
#[derive(Clone)]
struct Logged {
    replay: ReplayIo,
    writes: Arc<Mutex<Vec<Vec<u8>>>>,
}

impl Logged {
    fn new(steps: Vec<TraceStep>) -> Self {
        Self {
            replay: ReplayIo::new(steps),
            writes: Arc::default(),
        }
    }

    /// What was written since the last call.
    fn take(&self) -> Vec<Vec<u8>> {
        std::mem::take(&mut *self.writes.lock().unwrap())
    }
}

impl HidIo for Logged {
    fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
        self.writes.lock().unwrap().push(data.to_vec());
        self.replay.write(data)
    }

    fn read_timeout(&mut self, buf: &mut [u8], timeout_ms: i32) -> DeviceResult<usize> {
        self.replay.read_timeout(buf, timeout_ms)
    }

    fn send_feature_report(&mut self, data: &[u8]) -> DeviceResult<()> {
        self.writes.lock().unwrap().push(data.to_vec());
        self.replay.send_feature_report(data)
    }

    fn get_feature_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
        self.replay.get_feature_report(buf)
    }

    fn get_input_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
        self.replay.get_input_report(buf)
    }
}

/// A headset or its receiver on report 02, replaying a script.
struct Rig {
    dev: NewerDevice<Logged>,
    io: Logged,
    notes: Vec<String>,
    clock: Arc<Mutex<Instant>>,
}

/// Opens model `pid` on a replay of `steps`.
fn rig(pid: u16, steps: Vec<TraceStep>) -> Rig {
    rig_as(model(pid), steps)
}

/// Opens model `m` on a replay of `steps`.
fn rig_as(m: &'static Model, steps: Vec<TraceStep>) -> Rig {
    let io = Logged::new(steps);
    let (clock, t) = test_clock();
    let (dev, notes) =
        NewerDevice::connect(io.clone(), NH64, m, m.lights, meta(), Timing::ZERO, clock).unwrap();
    io.take();
    Rig {
        dev,
        io,
        notes,
        clock: t,
    }
}

impl Rig {
    /// Moves the clock on by `d` and runs the timers, as the service's keepalive
    /// does.
    fn after(&mut self, d: Duration) -> DeviceResult<()> {
        advance(&self.clock, d);
        self.dev.keepalive()
    }

    /// What the driver wrote since the last look (or since it was opened).
    fn written(&self) -> Vec<Vec<u8>> {
        self.io.take()
    }

    /// The driver sent every request of the script, and nothing else.
    fn done(&self) {
        self.io.replay.finish().unwrap();
    }

    fn option(&self, key: &str) -> DeviceOption {
        self.dev
            .options()
            .into_iter()
            .find(|o| o.key == key)
            .unwrap_or_else(|| panic!("no option {key}"))
    }

    fn value(&self, key: &str) -> Value {
        self.option(key).value
    }
}

/// What opening an XT behind its receiver sends and gets (7.3 step 2, 10.1): the
/// receiver's firmware 1.2.3, N1 to N4, the headset's firmware 2.0.5, and its
/// settings, answered with `settings` (46, 47, 0D, 0E). No mode switch (7.3 step
/// 4) and no setting written (section 11).
fn xt_open(settings: [&str; 4]) -> Vec<TraceStep> {
    let mut steps = vec![
        // 7.3 step 2.1: the receiver answers for itself (source 00).
        sent("02 08 02 13 00"),
        got("01 00 02 00 01 02 03 00"),
        // N1.
        sent("02 09 12 00"),
        got("01 01 12 00"),
        // N2: 1000 tenths, 100 %.
        sent("02 09 02 0F 00"),
        got("01 01 02 00 E8 03 00 00"),
        // N3: charging.
        sent("02 09 02 10 00"),
        got("01 01 02 00 01 00 00 00"),
        // N4: muted.
        sent("02 09 02 8E 00"),
        got("01 01 02 00 01 00 00 00"),
        sent("02 09 02 13 00"),
        got("01 01 02 00 02 00 05 00"),
    ];
    steps.extend(xt_read_back(settings));
    steps
}

/// The XT's settings read behind its receiver (6.2, 7.5 step 4), answered with
/// `answers`.
fn xt_read_back(answers: [&str; 4]) -> Vec<TraceStep> {
    ["46", "47", "0D", "0E"]
        .into_iter()
        .zip(answers)
        .flat_map(|(p, a)| [sent(&format!("02 09 02 {p} 00")), got(a)])
        .collect()
}

/// What opening an HS80 RGB Wireless or HS80 MAX behind its receiver sends and
/// gets: the receiver's firmware (0.16.118, the one of 7.9), the ping, battery,
/// charge state, N14's mute and the headset's firmware 1.0.2.
fn hs80_open() -> Vec<TraceStep> {
    vec![
        sent("02 08 02 13 00"),
        got("01 00 02 00 00 10 76 00"),
        sent("02 09 12 00"),
        got("01 01 12 00"),
        sent("02 09 02 0F 00"),
        got("01 01 02 00 E8 03 00 00"),
        sent("02 09 02 10 00"),
        got("01 01 02 00 01 00 00 00"),
        // N14: live.
        sent("02 09 02 A6 00"),
        got("01 01 02 00 00 00 00 00"),
        sent("02 09 02 13 00"),
        got("01 01 02 00 01 00 02 00"),
    ]
}

fn away(result: DeviceResult<()>) {
    match result {
        Err(DeviceError::Unsupported(m)) => assert_eq!(m, headset::AWAY),
        other => panic!("{other:?}"),
    }
}

// ---- 13.2: the XT behind its receiver ----

#[test]
fn n1_to_n4_an_xt_behind_its_receiver() {
    let mut r = rig(0x0A64, xt_open([IS_ON, LEVEL_30, IS_ON, MINUTES_15]));
    r.done();
    assert_eq!(r.dev.info().name, "Virtuoso RGB Wireless XT");
    assert_eq!(
        r.dev.info().firmware.as_deref(),
        Some("2.0.5 (receiver 1.2.3)")
    );
    assert_eq!(
        r.dev.battery(),
        Some(Battery {
            percent: 100,
            charging: true
        })
    );
    assert_eq!(r.dev.total_leds(), 0);
    assert!(
        r.notes
            .iter()
            .any(|n| n.contains("doesn't drive its lighting")),
        "{:?}",
        r.notes
    );
    // 10.2: muted, from N4.
    let readings = r.dev.sensor_readings();
    assert_eq!(readings.len(), 1);
    let muted = &readings[0];
    assert_eq!(muted.id, "corsair_peripherals:test/microphone_muted");
    assert_eq!(muted.label, "Microphone muted");
    assert_eq!(muted.kind, SensorKind::Other);
    assert!(muted.unit.is_empty());
    assert_eq!(muted.value, 1.0);
    // 1.3: its settings, kept by the headset, in its Headset menu. No source
    // gives the headset's own defaults (headsets question 14), so each default is
    // the value shown: no reset is offered. No lighting choice: Candela doesn't
    // light it.
    let options = r.dev.options();
    let keys: Vec<&str> = options.iter().map(|o| o.key.as_str()).collect();
    assert_eq!(keys, ["sidetone", "sidetone_level", "auto_off"]);
    for o in &options {
        assert!(o.on_device, "{}", o.key);
        assert_eq!(o.group.as_deref(), Some(OPTION_GROUP_AUDIO));
        assert_eq!(o.default, o.value, "{}", o.key);
    }
    // Its timers run every 200 ms (half the keepalive), so a change goes out
    // 0.5 to 0.7 s after the user's last.
    assert_eq!(r.dev.capabilities().keepalive_ms, Some(400));
    assert_eq!(options[0].kind, OptionKind::Bool);
    assert_eq!(options[0].value, json!(true));
    assert_eq!(
        options[1].kind,
        OptionKind::Number {
            min: 0.0,
            max: 100.0,
            step: 1.0,
            unit: "%".into()
        }
    );
    assert_eq!(options[1].value, json!(30.0));
    let list = [
        "Off",
        "1 minute",
        "5 minutes",
        "10 minutes",
        "15 minutes",
        "30 minutes",
        "60 minutes",
    ];
    assert_eq!(
        options[2].kind,
        OptionKind::Choice {
            options: list.map(String::from).to_vec()
        }
    );
    assert_eq!(options[2].value, json!("15 minutes"));
    assert!(r.dev.set_option("mode", &json!("Candela colours")).is_err());
    // Started and kept alive, it gets nothing: no software mode (7.3 step 4),
    // no setting (section 11: none sent again at start).
    r.dev.start().unwrap();
    r.after(Duration::from_secs(1)).unwrap();
    r.dev.stop().unwrap();
    assert!(r.written().is_empty());
    r.done();
}

#[test]
fn n5_to_n12_the_user_changes_the_xt_settings() {
    let zero = "01 01 02 00 00 00 00 00";
    let mut steps = xt_open([IS_OFF, LEVEL_30, IS_OFF, zero]);
    steps.extend([
        // 7.5 step 2, N5.
        sent("02 09 01 03 00 02"),
        got(DONE),
        // Step 3 in its order, whatever the user's: N6, N7, N11.
        sent("02 09 01 46 00 01"),
        got(DONE),
        sent("02 09 01 47 00 F4 01"),
        got(DONE),
        sent("02 09 01 0D 00 01"),
        got(DONE),
        sent("02 09 01 0E 00 A0 BB 0D 00"),
        got(DONE),
    ]);
    // Step 4, N8 and N12 among them.
    steps.extend(xt_read_back([IS_ON, LEVEL_50, IS_ON, MINUTES_15]));
    // Step 5, N9.
    steps.extend([sent("02 09 01 03 00 01"), got(DONE)]);
    let mut r = rig(0x0A64, steps);
    assert_eq!(r.value("sidetone"), json!(false));
    assert_eq!(r.value("auto_off"), json!("Off"));
    r.dev.set_option("sidetone_level", &json!(50)).unwrap();
    r.dev.set_option("sidetone", &json!(true)).unwrap();
    r.dev.set_option("auto_off", &json!("15 minutes")).unwrap();
    // Shown as chosen; nothing goes out before 0.5 s untouched.
    assert_eq!(r.value("sidetone"), json!(true));
    assert_eq!(r.value("sidetone_level"), json!(50.0));
    assert_eq!(r.value("auto_off"), json!("15 minutes"));
    r.after(Duration::from_millis(499)).unwrap();
    assert!(r.written().is_empty());
    r.after(Duration::from_millis(1)).unwrap();
    assert_eq!(r.written().len(), 10);
    r.done();
    // As read back.
    assert_eq!(r.value("sidetone"), json!(true));
    assert_eq!(r.value("sidetone_level"), json!(50.0));
    assert_eq!(r.value("auto_off"), json!("15 minutes"));
    // Once.
    r.after(Duration::from_secs(1)).unwrap();
    assert!(r.written().is_empty());
}

#[test]
fn only_the_last_value_goes_out_after_half_a_second_untouched() {
    let mut steps = xt_open([IS_ON, LEVEL_30, IS_ON, MINUTES_15]);
    steps.extend([
        sent("02 09 01 03 00 02"),
        got(DONE),
        sent("02 09 01 47 00 F4 01"),
        got(DONE),
    ]);
    steps.extend(xt_read_back([IS_ON, LEVEL_50, IS_ON, MINUTES_15]));
    steps.extend([sent("02 09 01 03 00 01"), got(DONE)]);
    let mut r = rig(0x0A64, steps);
    // A slider moved three times: 40, 45, then 50.
    r.dev.set_option("sidetone_level", &json!(40)).unwrap();
    r.after(Duration::from_millis(300)).unwrap();
    r.dev.set_option("sidetone_level", &json!(45)).unwrap();
    r.after(Duration::from_millis(300)).unwrap();
    r.dev.set_option("sidetone_level", &json!(50)).unwrap();
    r.after(Duration::from_millis(499)).unwrap();
    assert!(r.written().is_empty());
    r.after(Duration::from_millis(1)).unwrap();
    r.done();
    assert_eq!(r.value("sidetone_level"), json!(50.0));
}

#[test]
fn a_change_back_to_what_the_headset_has_sends_nothing() {
    let mut r = rig(0x0A64, xt_open([IS_ON, LEVEL_30, IS_ON, MINUTES_15]));
    r.dev.set_option("sidetone_level", &json!(60)).unwrap();
    r.dev.set_option("sidetone_level", &json!(30)).unwrap();
    // What it shows already.
    r.dev.set_option("sidetone", &json!(true)).unwrap();
    r.dev.set_option("auto_off", &json!("15 minutes")).unwrap();
    r.after(Duration::from_secs(1)).unwrap();
    assert!(r.written().is_empty());
    r.done();
    assert_eq!(r.value("sidetone_level"), json!(30.0));
}

#[test]
fn n6_sidetone_on_is_the_switch_then_the_level_shown() {
    // 7.5 step 3: "46 = 1, then 47 = level × 10"; off is 46 = 0 alone.
    let mut steps = xt_open([IS_OFF, LEVEL_30, IS_ON, MINUTES_15]);
    steps.extend([
        sent("02 09 01 03 00 02"),
        got(DONE),
        // N6, then the level the options show: 300.
        sent("02 09 01 46 00 01"),
        got(DONE),
        sent("02 09 01 47 00 2C 01"),
        got(DONE),
    ]);
    steps.extend(xt_read_back([IS_ON, LEVEL_30, IS_ON, MINUTES_15]));
    steps.extend([sent("02 09 01 03 00 01"), got(DONE)]);
    steps.extend([
        sent("02 09 01 03 00 02"),
        got(DONE),
        sent("02 09 01 46 00 00"),
        got(DONE),
    ]);
    steps.extend(xt_read_back([IS_OFF, LEVEL_30, IS_ON, MINUTES_15]));
    steps.extend([sent("02 09 01 03 00 01"), got(DONE)]);
    let mut r = rig(0x0A64, steps);
    r.dev.set_option("sidetone", &json!(true)).unwrap();
    r.after(Duration::from_millis(500)).unwrap();
    assert_eq!(r.value("sidetone"), json!(true));
    r.dev.set_option("sidetone", &json!(false)).unwrap();
    r.after(Duration::from_millis(500)).unwrap();
    r.done();
    assert_eq!(r.value("sidetone"), json!(false));
    assert_eq!(r.value("sidetone_level"), json!(30.0));
}

#[test]
fn a_value_read_back_otherwise_shows_with_an_error() {
    // 7.5 step 4: the value read shows, and the user is told.
    let mut steps = xt_open([IS_ON, LEVEL_30, IS_ON, MINUTES_15]);
    steps.extend([
        sent("02 09 01 03 00 02"),
        got(DONE),
        sent("02 09 01 47 00 F4 01"),
        got(DONE),
    ]);
    steps.extend(xt_read_back([IS_ON, LEVEL_30, IS_ON, MINUTES_15]));
    steps.extend([sent("02 09 01 03 00 01"), got(DONE)]);
    let mut r = rig(0x0A64, steps);
    r.dev.set_option("sidetone_level", &json!(50)).unwrap();
    match r.after(Duration::from_millis(500)) {
        Err(DeviceError::Protocol(e)) => assert_eq!(
            e,
            "Candela wrote sidetone level 50 %, but the headset reads back sidetone level 30 %; \
             its settings show what it has"
        ),
        other => panic!("{other:?}"),
    }
    r.done();
    assert_eq!(r.value("sidetone_level"), json!(30.0));
    // Once: nothing goes out again.
    r.written();
    r.after(Duration::from_secs(1)).unwrap();
    assert!(r.written().is_empty());
}

#[test]
fn a_change_made_just_before_stop_goes_out_at_stop() {
    // The user's last change isn't lost when Candela stops within 0.5 s of it;
    // nothing else is written at stop.
    let mut steps = xt_open([IS_ON, LEVEL_30, IS_ON, MINUTES_15]);
    steps.extend([
        sent("02 09 01 03 00 02"),
        got(DONE),
        sent("02 09 01 47 00 F4 01"),
        got(DONE),
    ]);
    steps.extend(xt_read_back([IS_ON, LEVEL_50, IS_ON, MINUTES_15]));
    steps.extend([sent("02 09 01 03 00 01"), got(DONE)]);
    let mut r = rig(0x0A64, steps);
    r.dev.start().unwrap();
    r.dev.set_option("sidetone_level", &json!(50)).unwrap();
    r.after(Duration::from_millis(200)).unwrap();
    assert!(r.written().is_empty());
    r.dev.stop().unwrap();
    r.done();
    assert_eq!(r.value("sidetone_level"), json!(50.0));
    r.written();
    r.dev.stop().unwrap();
    assert!(r.written().is_empty());
}

#[test]
fn the_xt_settings_take_only_what_their_options_offer() {
    let mut r = rig(0x0A64, xt_open([IS_ON, LEVEL_30, IS_ON, MINUTES_15]));
    // A reset as the service makes it (the option's default, which is the value
    // shown) changes nothing; a null, which would ask for the headset's own
    // default (headsets question 14), is refused. Nothing is sent.
    for key in ["sidetone", "sidetone_level", "auto_off"] {
        let default = r.option(key).default;
        r.dev.set_option(key, &default).unwrap();
        assert!(
            matches!(
                r.dev.set_option(key, &Value::Null),
                Err(DeviceError::Unsupported(_))
            ),
            "{key}"
        );
    }
    // Not on the list (1.3), not a value of its kind, not a setting of the XT.
    for (key, value) in [
        ("auto_off", json!("20 minutes")),
        ("auto_off", json!("0 minutes")),
        ("auto_off", json!(15)),
        ("sidetone", json!("loud")),
        ("sidetone_level", json!("high")),
        ("noise_cancellation", json!(1)),
        ("microphone_light", json!(true)),
    ] {
        assert!(r.dev.set_option(key, &value).is_err(), "{key} {value}");
    }
    r.after(Duration::from_secs(1)).unwrap();
    assert!(r.written().is_empty());
    r.done();
    assert_eq!(r.value("auto_off"), json!("15 minutes"));
}

#[test]
fn n10_a_refused_write_is_tried_once_more_from_the_mode_switch() {
    let mut steps = xt_open([IS_ON, LEVEL_30, IS_ON, MINUTES_15]);
    steps.extend([
        sent("02 09 01 03 00 02"),
        got(DONE),
        // N10: the switch didn't take (7.5 step 7).
        sent("02 09 01 47 00 F4 01"),
        got("01 01 01 09"),
        sent("02 09 01 03 00 02"),
        got(DONE),
        sent("02 09 01 47 00 F4 01"),
        got(DONE),
    ]);
    steps.extend(xt_read_back([IS_ON, LEVEL_50, IS_ON, MINUTES_15]));
    steps.extend([sent("02 09 01 03 00 01"), got(DONE)]);
    // Refused once more after the retry: dropped, what the headset has shows, and
    // the user is told.
    steps.extend([
        sent("02 09 01 03 00 02"),
        got(DONE),
        sent("02 09 01 47 00 58 02"),
        got("01 01 01 09"),
        sent("02 09 01 03 00 02"),
        got(DONE),
        sent("02 09 01 47 00 58 02"),
        got("01 01 01 09"),
    ]);
    steps.extend(xt_read_back([IS_ON, LEVEL_50, IS_ON, MINUTES_15]));
    steps.extend([sent("02 09 01 03 00 01"), got(DONE)]);
    let mut r = rig(0x0A64, steps);
    r.dev.set_option("sidetone_level", &json!(50)).unwrap();
    r.after(Duration::from_millis(500)).unwrap();
    assert_eq!(r.value("sidetone_level"), json!(50.0));
    r.dev.set_option("sidetone_level", &json!(60)).unwrap();
    // The keepalive's error: the device's last error, on its page.
    match r.after(Duration::from_millis(500)) {
        Err(DeviceError::Protocol(e)) => {
            assert!(e.contains("refused") && e.contains("status 09"), "{e}");
        }
        other => panic!("{other:?}"),
    }
    r.done();
    assert_eq!(r.value("sidetone_level"), json!(50.0));
    r.written();
    r.after(Duration::from_secs(1)).unwrap();
    assert!(r.written().is_empty());
}

#[test]
fn silence_while_writing_means_the_headset_went_off() {
    let mut steps = xt_open([IS_ON, LEVEL_30, IS_ON, MINUTES_15]);
    steps.extend([
        sent("02 09 01 03 00 02"),
        got(DONE),
        // No answer (7.5 step 8) ...
        sent("02 09 01 47 00 F4 01"),
        // ... and control given back all the same (step 5).
        sent("02 09 01 03 00 01"),
        // 10 s on (section 8): the receiver, then its headset, which is back.
        sent("02 08 12 00"),
        got("01 00 12 00"),
        sent("02 09 12 00"),
        got("01 01 12 00"),
        // 3 s later it is read again (7.7): 69 %, not charging, live.
        sent("02 09 02 0F 00"),
        got("01 01 02 00 B2 02 00 00"),
        sent("02 09 02 10 00"),
        got("01 01 02 00 02 00 00 00"),
        sent("02 09 02 8E 00"),
        got(IS_OFF),
        sent("02 09 02 13 00"),
        got("01 01 02 00 02 00 05 00"),
    ]);
    steps.extend(xt_read_back([IS_ON, LEVEL_30, IS_ON, MINUTES_15]));
    // The change the user made meanwhile goes out, once; nothing else is sent
    // again (7.7).
    steps.extend([
        sent("02 09 01 03 00 02"),
        got(DONE),
        sent("02 09 01 47 00 58 02"),
        got(DONE),
    ]);
    steps.extend(xt_read_back([
        IS_ON,
        "01 01 02 00 58 02 00 00",
        IS_ON,
        MINUTES_15,
    ]));
    steps.extend([sent("02 09 01 03 00 01"), got(DONE)]);
    let mut r = rig(0x0A64, steps);
    r.dev.set_option("sidetone_level", &json!(50)).unwrap();
    // The user is told (step 8).
    away(r.after(Duration::from_millis(500)));
    // Off (7.7): no battery, no mute, no values.
    assert_eq!(r.dev.battery(), None);
    assert!(r.dev.sensor_readings().is_empty());
    for o in r.dev.options() {
        assert_eq!(o.value, Value::Null, "{}", o.key);
    }
    // A change now is refused with the reason, and kept (the project lead's
    // rule for every headset).
    away(r.dev.set_option("sidetone_level", &json!(60)));
    assert_eq!(r.value("sidetone_level"), Value::Null);
    r.after(Duration::from_secs(10)).unwrap();
    assert_eq!(r.dev.battery(), None);
    r.after(Duration::from_secs(3)).unwrap();
    r.done();
    assert_eq!(
        r.dev.battery(),
        Some(Battery {
            percent: 69,
            charging: false
        })
    );
    assert_eq!(r.dev.sensor_readings()[0].value, 0.0);
    assert_eq!(r.value("sidetone_level"), json!(60.0));
}

#[test]
fn an_xt_off_at_open_shows_no_values_and_keeps_a_change_for_its_return() {
    let mut steps = vec![
        sent("02 08 02 13 00"),
        got("01 00 02 00 01 02 03 00"),
        // No headset behind the receiver: silence on 09 (section 5).
        sent("02 09 12 00"),
        // 10 s on: the receiver answers, and so does its headset.
        sent("02 08 12 00"),
        got("01 00 12 00"),
        sent("02 09 12 00"),
        got("01 01 12 00"),
        // 3 s later: read (7.7).
        sent("02 09 02 0F 00"),
        got("01 01 02 00 E8 03 00 00"),
        sent("02 09 02 10 00"),
        got("01 01 02 00 02 00 00 00"),
        sent("02 09 02 8E 00"),
        got(IS_OFF),
        sent("02 09 02 13 00"),
        got("01 01 02 00 02 00 05 00"),
    ];
    steps.extend(xt_read_back([IS_ON, LEVEL_30, IS_ON, MINUTES_15]));
    // The change made while it was off: auto-off off (7.5 step 3).
    steps.extend([
        sent("02 09 01 03 00 02"),
        got(DONE),
        sent("02 09 01 0D 00 00"),
        got(DONE),
    ]);
    steps.extend(xt_read_back([IS_ON, LEVEL_30, IS_OFF, MINUTES_15]));
    steps.extend([sent("02 09 01 03 00 01"), got(DONE)]);
    let mut r = rig(0x0A64, steps);
    assert_eq!(r.dev.info().firmware.as_deref(), Some("receiver 1.2.3"));
    assert_eq!(r.dev.battery(), None);
    assert!(r.dev.sensor_readings().is_empty());
    for o in r.dev.options() {
        assert_eq!(o.value, Value::Null, "{}", o.key);
    }
    away(r.dev.set_option("auto_off", &json!("Off")));
    r.after(Duration::from_secs(10)).unwrap();
    assert_eq!(r.dev.battery(), None);
    r.after(Duration::from_secs(3)).unwrap();
    r.done();
    assert_eq!(
        r.dev.info().firmware.as_deref(),
        Some("2.0.5 (receiver 1.2.3)")
    );
    assert_eq!(r.value("auto_off"), json!("Off"));
}

#[test]
fn n18_no_headset_behind_the_receiver() {
    let mut steps = xt_open([IS_ON, LEVEL_30, IS_ON, MINUTES_15]);
    steps.extend([
        // The settings page reads: N18, nothing comes back.
        sent("02 09 02 0F 00"),
        sent("02 09 02 8E 00"),
        sent("02 09 02 46 00"),
        sent("02 09 02 47 00"),
        sent("02 09 02 0D 00"),
        sent("02 09 02 0E 00"),
        // 10 s on: the receiver answers, its headset doesn't, three times 2 s apart
        // (7.7: off).
        sent("02 08 12 00"),
        got("01 00 12 00"),
        sent("02 09 12 00"),
        sent("02 08 12 00"),
        got("01 00 12 00"),
        sent("02 09 12 00"),
        sent("02 08 12 00"),
        got("01 00 12 00"),
        sent("02 09 12 00"),
        // While it is off, the pings alone go out.
        sent("02 08 12 00"),
        got("01 00 12 00"),
        sent("02 09 12 00"),
    ]);
    let mut r = rig(0x0A64, steps);
    r.dev.refresh().unwrap();
    // Values not read show nothing.
    for o in r.dev.options() {
        assert_eq!(o.value, Value::Null, "{}", o.key);
    }
    r.after(Duration::from_secs(10)).unwrap();
    // One miss isn't off.
    assert!(r.dev.battery().is_some());
    r.after(Duration::from_secs(2)).unwrap();
    assert!(r.dev.battery().is_some());
    r.after(Duration::from_secs(2)).unwrap();
    assert_eq!(r.dev.battery(), None);
    assert!(r.dev.sensor_readings().is_empty());
    r.after(Duration::from_secs(9)).unwrap();
    r.after(Duration::from_secs(1)).unwrap();
    r.done();
}

/// A ping lost now and then forgets nothing (7.7).
#[test]
fn one_missed_ping_keeps_the_headset() {
    let mut steps = xt_open([IS_ON, LEVEL_30, IS_ON, MINUTES_15]);
    for answered in [false, false, true, false, false, true] {
        steps.extend([sent("02 08 12 00"), got("01 00 12 00"), sent("02 09 12 00")]);
        if answered {
            steps.push(got("01 01 12 00"));
        }
    }
    let mut r = rig(0x0A64, steps);
    for wait in [10, 2, 2, 10, 2, 2] {
        r.after(Duration::from_secs(wait)).unwrap();
        assert!(r.dev.battery().is_some());
        assert_eq!(r.value("sidetone"), json!(true));
    }
    r.done();
}

// ---- 13.3: other cases ----

#[test]
fn n13_an_xt_on_its_cable_answers_for_itself() {
    let read = |p: &str, answer: &str| [sent(&format!("02 08 02 {p} 00")), got(answer)];
    let mut steps = Vec::new();
    // 7.4: prefix 08, without asking. N13: 690, 69 %.
    steps.extend(read("0F", "01 00 02 00 B2 02 00 00"));
    steps.extend(read("10", "01 00 02 00 02 00 00 00"));
    steps.extend(read("8E", "01 00 02 00 00 00 00 00"));
    steps.extend(read("13", "01 00 02 00 02 00 05 00"));
    let settings = |auto_off: &str| {
        let mut s = Vec::new();
        s.extend(read("46", "01 00 02 00 01 00 00 00"));
        s.extend(read("47", "01 00 02 00 2C 01 00 00"));
        s.extend(read("0D", auto_off));
        s.extend(read("0E", "01 00 02 00 A0 BB 0D 00"));
        s
    };
    steps.extend(settings("01 00 02 00 01 00 00 00"));
    // The auto-off switched off (7.5).
    steps.extend([
        sent("02 08 01 03 00 02"),
        got("01 00 01 00"),
        sent("02 08 01 0D 00 00"),
        got("01 00 01 00"),
    ]);
    steps.extend(settings("01 00 02 00 00 00 00 00"));
    steps.extend([sent("02 08 01 03 00 01"), got("01 00 01 00")]);
    // A level the cable doesn't answer: the old value stays (7.5 step 8).
    steps.extend([
        sent("02 08 01 03 00 02"),
        got("01 00 01 00"),
        sent("02 08 01 47 00 F4 01"),
        sent("02 08 01 03 00 01"),
    ]);
    let mut r = rig(0x0A62, steps);
    assert_eq!(r.dev.info().name, "Virtuoso RGB Wireless XT");
    assert_eq!(r.dev.info().firmware.as_deref(), Some("2.0.5"));
    assert_eq!(
        r.dev.battery(),
        Some(Battery {
            percent: 69,
            charging: false
        })
    );
    assert_eq!(r.dev.sensor_readings()[0].value, 0.0);
    // On its cable too, its timers every 200 ms for the 0.5 s rule.
    assert_eq!(r.dev.capabilities().keepalive_ms, Some(400));
    r.dev.set_option("auto_off", &json!("Off")).unwrap();
    r.after(Duration::from_millis(500)).unwrap();
    assert_eq!(r.value("auto_off"), json!("Off"));
    r.dev.set_option("sidetone_level", &json!(50)).unwrap();
    match r.after(Duration::from_millis(500)) {
        Err(DeviceError::Protocol(e)) => assert!(e.contains("didn't answer"), "{e}"),
        other => panic!("{other:?}"),
    }
    r.done();
    assert_eq!(r.value("sidetone_level"), json!(30.0));
    assert!(r.dev.battery().is_some());
    r.written();
    r.after(Duration::from_secs(1)).unwrap();
    assert!(r.written().is_empty());
}

#[test]
fn a_cable_with_no_known_prefix_is_asked_on_09_then_08() {
    // 7.4: silence on 09, an answer on 08. The HS80 RGB Wireless: mute in A6.
    let mut r = rig(
        0x0A69,
        vec![
            sent("02 09 12 00"),
            sent("02 08 12 00"),
            got("01 00 12 00"),
            sent("02 08 02 0F 00"),
            got("01 00 02 00 B2 02 00 00"),
            sent("02 08 02 10 00"),
            got("01 00 02 00 01 00 00 00"),
            sent("02 08 02 A6 00"),
            got("01 00 02 00 01 00 00 00"),
            sent("02 08 02 13 00"),
            got("01 00 02 00 01 00 02 00"),
        ],
    );
    r.done();
    assert_eq!(
        r.dev.battery(),
        Some(Battery {
            percent: 69,
            charging: true
        })
    );
    assert_eq!(r.dev.sensor_readings()[0].value, 1.0);
    assert!(r.notes.iter().any(|n| n.contains("microphone light")));
    // The SE's way round: 09 answers, 08 is never asked.
    let r = rig(
        0x0A69,
        vec![
            sent("02 09 12 00"),
            got("01 01 12 00"),
            sent("02 09 02 0F 00"),
            got("01 01 02 00 E8 03 00 00"),
            sent("02 09 02 10 00"),
            got("01 01 02 00 02 00 00 00"),
            sent("02 09 02 A6 00"),
            got("01 01 02 00 00 00 00 00"),
            sent("02 09 02 13 00"),
            got("01 01 02 00 01 00 02 00"),
        ],
    );
    r.done();
    assert_eq!(r.dev.battery().map(|b| b.percent), Some(100));
    // Neither: 08, as on any device's own connection.
    let r = rig(
        0x0A69,
        vec![
            sent("02 09 12 00"),
            sent("02 08 12 00"),
            sent("02 08 02 0F 00"),
            sent("02 08 02 A6 00"),
            sent("02 08 02 13 00"),
        ],
    );
    r.done();
    assert_eq!(r.dev.battery(), None);
}

#[test]
fn the_se_on_its_cable_answers_on_09() {
    // 7.4: 09 without asking; either source taken on a cable (headsets question
    // 15). No
    // mute property, no settings, no lighting.
    let mut r = rig(
        0x0A3D,
        vec![
            sent("02 09 02 0F 00"),
            got("01 00 02 00 E8 03 00 00"),
            sent("02 09 02 10 00"),
            got("01 01 02 00 02 00 00 00"),
            sent("02 09 02 13 00"),
            got("01 00 02 00 01 00 02 00"),
        ],
    );
    r.done();
    assert_eq!(
        r.dev.battery(),
        Some(Battery {
            percent: 100,
            charging: false
        })
    );
    assert_eq!(r.dev.info().firmware.as_deref(), Some("1.0.2"));
    assert!(r.dev.sensor_readings().is_empty());
    assert!(r.dev.options().is_empty());
    assert!(r.dev.set_option("sidetone", &json!(true)).is_err());
    assert!(r.dev.set_option("mode", &json!("Candela colours")).is_err());
    assert!(r.written().is_empty());
}

#[test]
fn replies_are_report_01_from_the_right_source() {
    let reply = |hex: &str, prefix: u8, command: u8, receiver: bool| {
        headset::reply(&bytes(hex), prefix, command, receiver)
    };
    // N2 behind its receiver: status 00, the value from byte 4.
    assert_eq!(
        reply("01 01 02 00 E8 03 00 00", 0x09, 0x02, true),
        Some((0x00, bytes("E8 03 00 00")))
    );
    // N18: the receiver answering for itself (status 05) is never the
    // headset's answer, nor the headset's the receiver's.
    assert_eq!(reply("01 00 02 05", 0x09, 0x02, true), None);
    assert_eq!(
        reply("01 00 02 05", 0x08, 0x02, true),
        Some((0x05, Vec::new()))
    );
    assert_eq!(reply("01 01 12 00", 0x08, 0x12, true), None);
    // On a cable, either source (N13: 00).
    for hex in ["01 00 02 00 B2 02 00 00", "01 01 02 00 B2 02 00 00"] {
        for prefix in [0x08, 0x09] {
            assert_eq!(
                reply(hex, prefix, 0x02, false),
                Some((0x00, bytes("B2 02 00 00")))
            );
        }
    }
    // N10: status 09.
    assert_eq!(
        reply("01 01 01 09", 0x09, 0x01, true),
        Some((0x09, Vec::new()))
    );
    // Another source byte, another command, too short.
    assert_eq!(reply("01 02 02 00 E8 03 00 00", 0x09, 0x02, true), None);
    assert_eq!(reply("01 02 02 00 E8 03 00 00", 0x08, 0x02, false), None);
    assert_eq!(reply("01 01 01 00", 0x09, 0x02, true), None);
    assert_eq!(reply("01 01 02", 0x09, 0x02, true), None);
    // 3.2: corsair-peripherals.md G22's layout (report 02, the request's
    // layout) isn't a headset's answer, nor is a notification.
    assert_eq!(reply("02 09 02 00 E8 03 00 00", 0x09, 0x02, true), None);
    assert_eq!(reply("03 01 01 0F 00 B2 02", 0x09, 0x01, true), None);
}

#[test]
fn n15_to_n17_notifications() {
    let notice = |hex: &str, mute: Option<u8>| headset::notice(&bytes(hex), mute);
    assert_eq!(
        notice("03 01 01 0F 00 B2 02", Some(0xA6)),
        Some(Notice::Level(690))
    );
    assert_eq!(
        notice("03 01 01 A6 00 01", Some(0xA6)),
        Some(Notice::Muted(true))
    );
    assert_eq!(
        notice("03 01 01 A6 00 00", Some(0xA6)),
        Some(Notice::Muted(false))
    );
    assert_eq!(
        notice("03 00 01 36 00 02", None),
        Some(Notice::Present(true))
    );
    assert_eq!(
        notice("03 00 01 36 00 00", None),
        Some(Notice::Present(false))
    );
    assert_eq!(notice("03 01 01 10 00 01", None), Some(Notice::Charge(1)));
    // The XT's mute is 8E; A6 is nothing there.
    assert_eq!(notice("03 01 01 A6 00 01", Some(0x8E)), None);
    assert_eq!(
        notice("03 01 01 8E 00 01", Some(0x8E)),
        Some(Notice::Muted(true))
    );
    assert_eq!(notice("03 01 01 8E 00 01", None), None);
    // A button (kind 02), 36 from the headset, values no source gives, a reply.
    assert_eq!(notice("03 01 02 A6 00 01", Some(0xA6)), None);
    assert_eq!(notice("03 01 01 36 00 02", None), None);
    assert_eq!(notice("03 00 01 36 00 01", None), None);
    assert_eq!(notice("03 01 01 A6 00 02", Some(0xA6)), None);
    assert_eq!(notice("01 01 02 00 E8 03 00 00", Some(0xA6)), None);
    assert_eq!(notice("03 01 01 0F 00", Some(0xA6)), None);
}

#[test]
fn up_to_8_other_reports_are_skipped_and_what_waits_is_dropped_first() {
    // 7.3 step 5.
    let others = [
        // A button (4.3).
        "03 01 02 01 00 01",
        // The receiver answering for itself: never the headset's answer (3.2).
        "01 00 02 00 96 0A 00 00",
        // Consumer and keyboard reports of the same interface (3.2).
        "0E 01",
        "11 00 00 04",
        // Another command's answer.
        "01 01 12 00",
        // FF58's report.
        "58 01 02 03",
        "03 01 02 02 00 01",
        "0F 00 01",
    ];
    let mut steps = xt_open([IS_ON, LEVEL_30, IS_ON, MINUTES_15]);
    // Eight others, then the answer: taken.
    steps.push(sent("02 09 02 0F 00"));
    steps.extend(others.into_iter().map(got));
    steps.push(got("01 01 02 00 2C 01 00 00"));
    // Nine others: given up ...
    steps.push(sent("02 09 02 10 00"));
    steps.extend(others.into_iter().map(got));
    steps.push(got("03 01 02 03 00 01"));
    steps.push(got("01 01 02 00 01 00 00 00"));
    // ... and the late answer is read and dropped before the next request, so it
    // can't pass for the mute (section 5).
    steps.extend([sent("02 09 02 8E 00"), got(IS_OFF)]);
    steps.extend(xt_read_back([IS_ON, LEVEL_30, IS_ON, MINUTES_15]));
    let mut r = rig(0x0A64, steps);
    r.dev.refresh().unwrap();
    r.done();
    // 30 %, its charge state unknown this time; live.
    assert_eq!(
        r.dev.battery(),
        Some(Battery {
            percent: 30,
            charging: false
        })
    );
    assert_eq!(r.dev.sensor_readings()[0].value, 0.0);
}

#[test]
fn odd_battery_values_are_asked_again_three_times_in_all() {
    let mut r = rig(
        0x0A3D,
        vec![
            sent("02 09 02 0F 00"),
            got("01 00 02 00 E8 03 00 00"),
            sent("02 09 02 10 00"),
            got("01 00 02 00 02 00 00 00"),
            sent("02 09 02 13 00"),
            got("01 00 02 00 01 00 02 00"),
            // 7.3 step 6: 0, then 1001, then 690.
            sent("02 09 02 0F 00"),
            got("01 00 02 00 00 00 00 00"),
            sent("02 09 02 0F 00"),
            got("01 00 02 00 E9 03 00 00"),
            sent("02 09 02 0F 00"),
            got("01 00 02 00 B2 02 00 00"),
            sent("02 09 02 10 00"),
            got("01 00 02 00 01 00 00 00"),
            // Three odd values (0A96, a product id, as in section 5): no battery
            // this time, and no charge state asked.
            sent("02 09 02 0F 00"),
            got("01 00 02 00 96 0A 00 00"),
            sent("02 09 02 0F 00"),
            got("01 00 02 00 00 00 00 00"),
            sent("02 09 02 0F 00"),
            got("01 00 02 00 0F 27 00 00"),
        ],
    );
    let percent = Some(Battery {
        percent: 69,
        charging: true,
    });
    r.dev.refresh().unwrap();
    assert_eq!(r.dev.battery(), percent);
    r.dev.refresh().unwrap();
    r.done();
    assert_eq!(r.dev.battery(), percent);
}

#[test]
fn n15_to_n17_notifications_are_taken_between_requests() {
    let mut steps = hs80_open();
    // N15, N16 and a charge state come after the last answer, and wait.
    steps.extend([
        got("03 01 01 0F 00 B2 02"),
        got("03 01 01 A6 00 01"),
        got("03 01 01 10 00 02"),
    ]);
    steps.extend([
        // The settings page reads; the receiver says its headset is gone (N17
        // with 00) between two answers.
        sent("02 09 02 0F 00"),
        got("01 01 02 00 B2 02 00 00"),
        got("03 00 01 36 00 00"),
        sent("02 09 02 10 00"),
        got("01 01 02 00 02 00 00 00"),
        sent("02 09 02 A6 00"),
        got("01 01 02 00 01 00 00 00"),
        // 10 s on: the receiver answers, then says its headset is back (N17).
        sent("02 08 12 00"),
        got("01 00 12 00"),
        got("03 00 01 36 00 02"),
        sent("02 09 12 00"),
        got("01 01 12 00"),
        // 3 s later: read again (7.7).
        sent("02 09 02 0F 00"),
        got("01 01 02 00 E8 03 00 00"),
        sent("02 09 02 10 00"),
        got("01 01 02 00 02 00 00 00"),
        sent("02 09 02 A6 00"),
        got("01 01 02 00 00 00 00 00"),
        sent("02 09 02 13 00"),
        got("01 01 02 00 01 00 02 00"),
    ]);
    let mut r = rig(0x0A6B, steps);
    assert_eq!(r.dev.battery().map(|b| b.percent), Some(100));
    assert_eq!(r.dev.sensor_readings()[0].value, 0.0);
    // Taken at the next keepalive, from what waits: 69 %, muted, not charging.
    r.after(Duration::from_secs(1)).unwrap();
    assert!(r.written().is_empty());
    assert_eq!(
        r.dev.battery(),
        Some(Battery {
            percent: 69,
            charging: false
        })
    );
    assert_eq!(r.dev.sensor_readings()[0].value, 1.0);
    r.dev.refresh().unwrap();
    assert!(r.dev.battery().is_some());
    // The receiver's word is followed at the next keepalive: off (7.7).
    r.after(Duration::from_secs(1)).unwrap();
    assert_eq!(r.dev.battery(), None);
    assert!(r.dev.sensor_readings().is_empty());
    r.after(Duration::from_secs(8)).unwrap();
    assert_eq!(r.dev.battery(), None);
    r.after(Duration::from_secs(3)).unwrap();
    r.done();
    assert_eq!(r.dev.battery().map(|b| b.percent), Some(100));
    assert_eq!(r.dev.sensor_readings()[0].value, 0.0);
}

#[test]
fn a_receiver_that_stops_answering_is_opened_again() {
    // 7.9: the HS80 MAX receiver can wedge.
    let mut steps = hs80_open();
    steps.extend([
        // Section 8: every 10 s, the receiver and its headset.
        sent("02 08 12 00"),
        got("01 00 12 00"),
        sent("02 09 12 00"),
        got("01 01 12 00"),
        // It stops answering; the headset isn't asked meanwhile.
        sent("02 08 12 00"),
        sent("02 08 12 00"),
        sent("02 08 12 00"),
    ]);
    let mut r = rig(0x0A97, steps);
    assert_eq!(r.dev.info().name, "HS80 MAX Wireless");
    assert_eq!(
        r.dev.info().firmware.as_deref(),
        Some("1.0.2 (receiver 0.16.118)")
    );
    assert_eq!(r.dev.capabilities().keepalive_ms, Some(2_000));
    r.after(Duration::from_secs(9)).unwrap();
    assert!(r.written().is_empty());
    r.after(Duration::from_secs(1)).unwrap();
    assert_eq!(r.written(), vec![nh(&[0x08, 0x12]), nh(&[0x09, 0x12])]);
    for _ in 0..2 {
        r.after(Duration::from_secs(10)).unwrap();
        assert_eq!(r.written(), vec![nh(&[0x08, 0x12])]);
    }
    // The third miss in a row: the service closes it and opens it again; the
    // driver never loops.
    assert!(matches!(
        r.after(Duration::from_secs(10)),
        Err(DeviceError::Disconnected)
    ));
    r.done();
}

#[test]
fn a_receiver_that_never_answers_a_ping_is_kept() {
    // No headset at open, and a receiver that doesn't answer pings (it may not in
    // hardware mode: headsets question 17). Candela keeps asking every 10 s.
    let mut steps = vec![
        sent("02 08 02 13 00"),
        got("01 00 02 00 00 10 76 00"),
        sent("02 09 12 00"),
    ];
    for _ in 0..4 {
        steps.extend([sent("02 08 12 00"), sent("02 09 12 00")]);
    }
    let mut r = rig(0x0A97, steps);
    assert_eq!(r.dev.info().firmware.as_deref(), Some("receiver 0.16.118"));
    assert_eq!(r.dev.battery(), None);
    assert!(r.dev.sensor_readings().is_empty());
    for _ in 0..4 {
        r.after(Duration::from_secs(10)).unwrap();
    }
    r.done();
}

// ---- Question 6: software mode only for Candela's colours ----

#[test]
fn candela_takes_software_mode_only_for_its_colours() {
    let mut steps = hs80_open();
    steps.extend([
        // The user chooses Candela's colours: the receiver, then the headset
        // (corsair-peripherals.md 7.8 step 1, 7.7 steps 1 and 3).
        sent("02 08 01 03 00 02"),
        got("01 00 01 00"),
        sent("02 09 01 03 00 02"),
        got("01 01 01 00"),
        sent("02 09 0D 00 01 00"),
        got("01 01 0D 00"),
        // Three LEDs on resource 01, planar (corsair-peripherals.md 4.6).
        sent("02 09 06 00 09 00 00 00 80 00 80 10 60 10 40 20 40"),
        got("01 01 06 00"),
        // Its own lighting again: the handle, the headset, the receiver.
        sent("02 09 05 01 00"),
        got("01 01 05 00"),
        sent("02 09 01 03 00 01"),
        got("01 01 01 00"),
        sent("02 08 01 03 00 01"),
        got("01 00 01 00"),
    ]);
    let mut r = rig(0x0A6B, steps);
    assert_eq!(r.dev.total_leds(), 3);
    assert!(r.notes.iter().any(|n| n.contains("microphone light")));
    let mode = r.option("mode");
    assert_eq!(mode.group.as_deref(), Some(OPTION_GROUP_LIGHTING));
    assert_eq!(mode.value, json!("Headset's own lighting"));
    assert_eq!(mode.default, json!("Headset's own lighting"));
    assert!(mode.help.contains("mute button"), "{}", mode.help);
    assert!(!mode.on_device);
    // By default nothing at start, and no frames.
    r.dev.start().unwrap();
    r.dev.write_frame(&[A, B, A]).unwrap();
    assert!(r.written().is_empty());
    r.dev.set_option("mode", &json!("Candela colours")).unwrap();
    assert_eq!(r.value("mode"), json!("Candela colours"));
    r.dev.write_frame(&[A, B, A]).unwrap();
    r.dev.write_frame(&[A, B, A]).unwrap();
    r.dev
        .set_option("mode", &json!("Headset's own lighting"))
        .unwrap();
    r.dev.write_frame(&[B, A, B]).unwrap();
    r.dev.stop().unwrap();
    r.done();
}

/// Candela's colours taken on resource 22 behind a receiver.
fn take_22() -> [TraceStep; 6] {
    [
        sent("02 08 01 03 00 02"),
        got("01 00 01 00"),
        sent("02 09 01 03 00 02"),
        got("01 01 01 00"),
        sent("02 09 0D 00 22 00"),
        got("01 01 0D 00"),
    ]
}

#[test]
fn the_hs80_v2_max_shows_the_mute_on_its_microphone_light() {
    // corsair-peripherals.md 7.9: 12 00 and two triplets, the logo and the
    // microphone light, which Candela never colours.
    let mut steps = hs80_open();
    steps.extend(take_22());
    steps.extend([
        sent("02 09 02 A6 00"),
        got("01 01 02 00 00 00 00 00"),
        sent("02 09 06 00 08 00 00 00 12 00 80 10 40 00 00 00"),
        got("01 01 06 00"),
        // A second later: muted.
        sent("02 09 02 A6 00"),
        got("01 01 02 00 01 00 00 00"),
        sent("02 09 06 00 08 00 00 00 12 00 80 10 40 FF 00 00"),
        got("01 01 06 00"),
        // Still muted: no frame.
        sent("02 09 02 A6 00"),
        got("01 01 02 00 01 00 00 00"),
        sent("02 09 05 01 00"),
        got("01 01 05 00"),
        sent("02 09 01 03 00 01"),
        got("01 01 01 00"),
        sent("02 08 01 03 00 01"),
        got("01 00 01 00"),
    ]);
    let mut r = rig(0x2A1A, steps);
    assert_eq!(r.dev.zones()[0].led_names, ["Logo"]);
    let output = candela_core::Capabilities::live(V2_FPS).output;
    assert_eq!(r.dev.capabilities().output, output);
    assert!(
        r.notes
            .iter()
            .any(|n| n.contains("microphone light is red"))
    );
    r.dev.start().unwrap();
    // Its own lighting: the mute isn't followed.
    r.after(Duration::from_secs(1)).unwrap();
    assert!(r.written().is_empty());
    r.dev.set_option("mode", &json!("Candela colours")).unwrap();
    r.dev.write_frame(&[A]).unwrap();
    r.dev.write_frame(&[A]).unwrap();
    r.after(Duration::from_secs(1)).unwrap();
    r.after(Duration::from_secs(1)).unwrap();
    r.dev.stop().unwrap();
    r.done();
}

#[test]
fn a_void_v2_that_refuses_the_length_gets_the_other_one() {
    for pid in [0x2A08, 0x2A12, 0x2A05] {
        let mut steps = hs80_open();
        steps.extend(take_22());
        steps.extend([
            sent("02 09 06 00 08 00 00 00 12 00 80 10 40 00 60 20"),
            got("01 01 06 01"),
            // The colour bytes only.
            sent("02 09 06 00 06 00 00 00 12 00 80 10 40 00 60 20"),
            got("01 01 06 00"),
            // The one it took from then on.
            sent("02 09 06 00 06 00 00 00 12 00 00 60 20 80 10 40"),
            got("01 01 06 00"),
        ]);
        let mut r = rig(pid, steps);
        assert_eq!(r.dev.zones()[0].led_names, ["Upper light", "Lower light"]);
        r.dev.set_option("mode", &json!("Candela colours")).unwrap();
        r.dev.start().unwrap();
        r.dev.write_frame(&[A, B]).unwrap();
        r.dev.write_frame(&[B, A]).unwrap();
        r.done();
    }
}

#[test]
fn the_shorter_length_goes_to_headsets_on_resource_22_only() {
    // 7.9: 8 as 4.6 counts, or 6; nothing else, and nobody else gets 6.
    let frame = |count: u8| {
        nh(&[
            0x09, 0x06, 0x00, count, 0, 0, 0, 0x12, 0x00, 1, 2, 3, 4, 5, 6,
        ])
    };
    let open = |resource: u8| nh(&[0x09, 0x0D, 0x00, resource, 0x00]);
    for count in 0..=255u8 {
        let mut g = Gate::Newer(opened_gate(0x2A12));
        g.check(&open(0x22)).unwrap();
        let ok = g.check(&frame(count)).is_ok();
        assert_eq!(ok, matches!(count, 6 | 8), "{count}");
    }
    let mut lit = [None; 8];
    lit[0] = Some(2);
    let mut mouse = Gate::Newer(gate::Newer::new(0x00, 64, 0x08, lit));
    mouse
        .check(&msg64(&[0x08, 0x0D, 0x00, 0x22, 0x00]))
        .unwrap();
    let short = msg64(&[0x08, 0x06, 0x00, 6, 0, 0, 0, 0x12, 0x00, 1, 2, 3, 4, 5, 6]);
    assert!(mouse.check(&short).is_err());
}

#[test]
fn candela_colours_chosen_before_start_are_taken_at_start() {
    // The service gives the saved choice before it starts the device.
    let mut steps = hs80_open();
    steps.extend([
        sent("02 08 01 03 00 02"),
        got("01 00 01 00"),
        sent("02 09 01 03 00 02"),
        got("01 01 01 00"),
        sent("02 09 0D 00 01 00"),
        got("01 01 0D 00"),
        // Stop: handed back.
        sent("02 09 05 01 00"),
        got("01 01 05 00"),
        sent("02 09 01 03 00 01"),
        got("01 01 01 00"),
        sent("02 08 01 03 00 01"),
        got("01 00 01 00"),
    ]);
    let mut r = rig(0x0A6B, steps);
    r.dev.set_option("mode", &json!("Candela colours")).unwrap();
    assert!(r.written().is_empty());
    r.dev.start().unwrap();
    r.dev.stop().unwrap();
    r.dev.stop().unwrap();
    r.done();
}

#[test]
fn v1_v4_v6_a_void_wireless_keeps_its_lighting_and_mute_button_by_default() {
    // 7.1: V4, then V1.
    let (mut dev, io, _) = void_device(
        0x0A14,
        VOID_LENS,
        &[bytes("66 00 08 00 08"), bytes("64 00 3C B1 01")],
    );
    assert_eq!(io.writes(), vec![bytes("C9 66"), bytes("C9 64")]);
    assert_eq!(dev.info().firmware.as_deref(), Some("0.8 (receiver 0.8)"));
    assert_eq!(
        dev.battery(),
        Some(Battery {
            percent: 60,
            charging: false
        })
    );
    // 10.2: boom down.
    let readings = dev.sensor_readings();
    assert_eq!(readings.len(), 1);
    assert_eq!(readings[0].id, "corsair_peripherals:test/microphone_boom");
    assert_eq!(readings[0].label, "Microphone boom");
    assert_eq!(readings[0].kind, SensorKind::Other);
    assert_eq!(readings[0].value, 0.0);
    // Question 6: its own lighting, so no `C8 01 00` at all (7.2).
    let options = dev.options();
    assert_eq!(options.len(), 1);
    assert_eq!(options[0].group.as_deref(), Some(OPTION_GROUP_LIGHTING));
    assert_eq!(options[0].value, json!("Headset's own lighting"));
    let written = exchange(&io, &[], || {
        dev.start().unwrap();
        dev.write_frame(&[A, B]).unwrap();
    });
    assert!(written.is_empty());
    // Candela's colours: host control, then the colours.
    let written = exchange(&io, &[], || {
        dev.set_option("mode", &json!("Candela colours")).unwrap();
        dev.write_frame(&[A, B]).unwrap();
    });
    assert_eq!(written.len(), 2);
    assert_eq!(written[0], bytes("C8 01 00"));
    assert_eq!(written[1][0], 0xCB);
    // V6: lighting and the mute button back, once.
    let written = exchange(&io, &[], || {
        dev.set_option("mode", &json!("Headset's own lighting"))
            .unwrap();
        dev.write_frame(&[B, A]).unwrap();
        dev.stop().unwrap();
    });
    assert_eq!(written, vec![bytes("C8 00 00")]);
}

#[test]
fn v2_v3_the_boom_comes_by_itself_and_a_headset_back_is_asked_its_firmware() {
    // An HS70 Wireless receiver (2.1): battery and boom, no lighting.
    let lens = gate::Void {
        leds: 0,
        ..VOID_LENS
    };
    let (mut dev, io, t) = void_device(
        0x0A38,
        lens,
        &[bytes("66 00 08 00 08"), bytes("64 00 3C B1 01")],
    );
    assert_eq!(dev.info().name, "HS70 Wireless");
    assert_eq!(dev.total_leds(), 0);
    assert_eq!(dev.capabilities().keepalive_ms, Some(2_000));
    assert!(dev.options().is_empty());
    assert!(dev.set_option("mode", &json!("Candela colours")).is_err());
    // V2, unasked: what waits is read every second, without a request (10.1).
    advance(&t, Duration::from_secs(1));
    let written = exchange(&io, &[bytes("64 00 BC B1 05")], || dev.keepalive().unwrap());
    assert!(written.is_empty());
    assert_eq!(dev.sensor_readings()[0].value, 1.0);
    assert_eq!(
        dev.battery(),
        Some(Battery {
            percent: 6,
            charging: true
        })
    );
    // V3: no headset, so no boom and no battery (7.7).
    advance(&t, Duration::from_secs(1));
    let written = exchange(&io, &[bytes("64 00 00 33 00")], || dev.keepalive().unwrap());
    assert!(written.is_empty());
    assert!(dev.sensor_readings().is_empty());
    assert_eq!(dev.battery(), None);
    // V1 again: back, and its firmware is asked for again (7.7).
    advance(&t, Duration::from_secs(1));
    let written = exchange(&io, &[bytes("64 00 3C B1 01")], || dev.keepalive().unwrap());
    assert_eq!(written, vec![bytes("C9 66")]);
    assert_eq!(dev.sensor_readings()[0].value, 0.0);
}

#[test]
fn v7_a_mute_press_in_software_mode_is_read_as_status_only() {
    // The project lead's answer to question 6: while Candela's colours hold the
    // headset, its mute button does nothing (the lighting choice's help says so);
    // Candela doesn't mute the PC's microphone. V7 is read as status (60 %, boom
    // down) and answered with nothing.
    let (mut dev, io, t) = void_device(
        0x0A14,
        VOID_LENS,
        &[bytes("66 00 08 00 08"), bytes("64 00 3C B1 01")],
    );
    let written = exchange(&io, &[], || {
        dev.set_option("mode", &json!("Candela colours")).unwrap();
        dev.start().unwrap();
    });
    assert_eq!(written, vec![bytes("C8 01 00")]);
    assert!(dev.options()[0].help.contains("mute button"));
    advance(&t, Duration::from_secs(1));
    let written = exchange(&io, &[bytes("64 02 3C B1 01")], || dev.keepalive().unwrap());
    assert!(written.is_empty());
    assert_eq!(
        dev.battery(),
        Some(Battery {
            percent: 60,
            charging: false
        })
    );
    assert_eq!(dev.sensor_readings()[0].value, 0.0);
}

// ---- Section 11: the allow-list ----

/// The allow-list model `pid` gets once opened, with nothing answering (a
/// cable's prefix then falls back to 08).
fn opened_gate(pid: u16) -> gate::Newer {
    let m = model(pid);
    let (clock, _) = test_clock();
    let (dev, _) = NewerDevice::connect(
        MockIo::new(),
        NH64,
        m,
        m.lights,
        meta(),
        Timing::ZERO,
        clock,
    )
    .unwrap();
    match dev.gate() {
        Gate::Newer(g) => g,
        other => panic!("{other:?}"),
    }
}

/// Every one-byte change of a report of `allowed` is refused by `g`, unless it
/// makes another of them; the bytes `values` names are tested on their own.
fn exactly(g: &gate::Newer, allowed: &[Vec<u8>], values: &dyn Fn(&[u8]) -> Vec<usize>) {
    variants_refused(
        &mut |r| Gate::Newer(g.clone()).check(r).is_ok(),
        allowed,
        &|m: &[u8]| -> Vec<usize> {
            let skip = values(m);
            (0..m.len()).filter(|i| !skip.contains(i)).collect()
        },
    );
}

/// The value bytes of the XT's sets of 47 and 0E.
fn xt_values(m: &[u8]) -> Vec<usize> {
    match (m[2], m[3]) {
        (0x01, 0x47) => vec![5, 6],
        (0x01, 0x0E) => vec![5, 6, 7, 8],
        _ => Vec::new(),
    }
}

/// What Candela sends the XT at `prefix` (6.2, 7.5).
fn xt_allowed(prefix: u8) -> Vec<Vec<u8>> {
    let mut out = vec![nh(&[prefix, 0x12])];
    out.extend(
        [0x0F, 0x10, 0x13, 0x8E, 0x46, 0x47, 0x0D, 0x0E].map(|p| nh(&[prefix, 0x02, p, 0x00])),
    );
    for (p, v) in [
        (0x03, 0x01),
        (0x03, 0x02),
        (0x46, 0x00),
        (0x46, 0x01),
        (0x0D, 0x00),
        (0x0D, 0x01),
    ] {
        out.push(nh(&[prefix, 0x01, p, 0x00, v]));
    }
    out.push(nh(&[prefix, 0x01, 0x47, 0x00]));
    out.push(nh(&[prefix, 0x01, 0x47, 0x00, 0xF4, 0x01]));
    out.push(nh(&[prefix, 0x01, 0x0E, 0x00, 0xA0, 0xBB, 0x0D, 0x00]));
    out
}

#[test]
fn the_xt_gates_let_out_exactly_what_the_driver_sends() {
    // Behind its receiver: the receiver itself gets pings and its firmware read.
    let mut allowed = xt_allowed(0x09);
    allowed.extend([nh(&[0x08, 0x12]), nh(&[0x08, 0x02, 0x13, 0x00])]);
    exactly(&opened_gate(0x0A64), &allowed, &xt_values);
    // On its cable: 08 alone (7.4).
    exactly(&opened_gate(0x0A62), &xt_allowed(0x08), &xt_values);
}

#[test]
fn the_xt_settings_go_out_only_in_the_values_candela_builds() {
    let g = opened_gate(0x0A64);
    let ok = |m: &[u8]| Gate::Newer(g.clone()).check(&nh(m)).is_ok();
    // 47: 0 to 1000 in steps of 10 (1.3).
    for v in 0..=u16::MAX {
        let [lo, hi] = v.to_le_bytes();
        assert_eq!(
            ok(&[0x09, 0x01, 0x47, 0x00, lo, hi]),
            v <= 1000 && v % 10 == 0,
            "{v}"
        );
    }
    assert!(!ok(&[0x09, 0x01, 0x47, 0x00, 0xF4, 0x01, 0x01]));
    // 0E: whole minutes, 1 to 90 (4.2).
    for minutes in 0..=200u32 {
        let ms = minutes * 60_000;
        for v in [ms, ms + 1, ms.saturating_sub(1), ms + 30_000] {
            let b = v.to_le_bytes();
            assert_eq!(
                ok(&[0x09, 0x01, 0x0E, 0x00, b[0], b[1], b[2], b[3]]),
                v == ms && (1..=90).contains(&minutes),
                "{v}"
            );
        }
    }
    // 46 and 0D: 0 or 1.
    for v in 0..=255u8 {
        assert_eq!(ok(&[0x09, 0x01, 0x46, 0x00, v]), v <= 1, "{v}");
        assert_eq!(ok(&[0x09, 0x01, 0x0D, 0x00, v]), v <= 1, "{v}");
    }
}

/// A device a rule opens like a headset (its own ids aren't the entry's) opens
/// without the settings a headset keeps: the XT's sidetone and auto-off are neither
/// read, offered nor written, and its gate lets none of them out. Its battery,
/// mute reading and lighting stay as the model has them.
#[test]
fn a_device_a_rule_opens_like_the_xt_gets_no_settings() {
    for pid in [0x0A62, 0x0A64] {
        let own = model_for(VID, pid, Some(pid)).unwrap();
        assert!(matches!(own.link, Link::Report02 { audio, .. } if audio.settings), "{pid:04x}");
        for (vid, real) in [(0x1234, 0x5678), (VID, 0x0A99)] {
            let ruled = model_for(vid, real, Some(pid)).unwrap();
            assert!(matches!(ruled.link, Link::Report02 { audio, .. } if !audio.settings), "{pid:04x}");
        }
    }
    // Every model a rule opens is the model, but for that one flag.
    for m in MODELS {
        let mut want = *m;
        if let Link::Report02 { interface, receiver, resource, audio } = m.link {
            let audio = Audio { settings: false, ..audio };
            want.link = Link::Report02 { interface, receiver, resource, audio };
        }
        assert_eq!(models::find_for_rule(m.pid), Some(&want), "{:04x}", m.pid);
    }

    // Behind its receiver: the XT's open, without the four settings reads.
    let mut steps = xt_open([IS_ON, LEVEL_30, IS_ON, MINUTES_15]);
    steps.truncate(steps.len() - xt_read_back([IS_ON, LEVEL_30, IS_ON, MINUTES_15]).len());
    let mut r = rig_as(model_for(0x1234, 0x5678, Some(0x0A64)).unwrap(), steps);
    r.done();
    assert_eq!(r.dev.info().name, "Virtuoso RGB Wireless XT");
    assert_eq!(
        r.dev.battery(),
        Some(Battery {
            percent: 100,
            charging: true
        })
    );
    let readings = r.dev.sensor_readings();
    assert_eq!(readings.len(), 1);
    assert_eq!(readings[0].label, "Microphone muted");
    assert!(r.dev.options().is_empty(), "{:?}", r.dev.options());
    for (key, value) in [
        ("sidetone", json!(true)),
        ("sidetone_level", json!(50)),
        ("auto_off", json!("15 minutes")),
    ] {
        assert!(r.dev.set_option(key, &value).is_err(), "{key}");
    }
    assert!(r.written().is_empty());

    // Its gate: no read and no write of a setting, where the XT's own lets them out.
    let ruled = match r.dev.gate() {
        Gate::Newer(g) => g,
        other => panic!("{other:?}"),
    };
    let own = opened_gate(0x0A64);
    let reads = [0x46, 0x47, 0x0D, 0x0E].map(|p| nh(&[0x09, 0x02, p, 0x00]));
    let writes = [
        nh(&[0x09, 0x01, 0x46, 0x00, 0x01]),
        nh(&[0x09, 0x01, 0x47, 0x00, 0xF4, 0x01]),
        nh(&[0x09, 0x01, 0x0D, 0x00, 0x01]),
        nh(&[0x09, 0x01, 0x0E, 0x00, 0xA0, 0xBB, 0x0D, 0x00]),
    ];
    for m in reads.iter().chain(&writes) {
        assert!(Gate::Newer(own.clone()).check(m).is_ok(), "{m:02x?}");
        assert!(Gate::Newer(ruled.clone()).check(m).is_err(), "{m:02x?}");
    }
    // What it needs for its battery and mute still goes out.
    for p in [0x0F, 0x10, 0x8E] {
        assert!(Gate::Newer(ruled.clone()).check(&nh(&[0x09, 0x02, p, 0x00])).is_ok(), "{p:02x}");
    }
}

#[test]
fn the_other_gates_let_out_exactly_what_the_driver_sends() {
    let gets = |prefix: u8, properties: &[u8]| -> Vec<Vec<u8>> {
        properties
            .iter()
            .map(|&p| nh(&[prefix, 0x02, p, 0x00]))
            .collect()
    };
    let receiver = || {
        vec![
            nh(&[0x08, 0x12]),
            nh(&[0x09, 0x12]),
            nh(&[0x08, 0x02, 0x13, 0x00]),
        ]
    };
    // The HS80 RGB Wireless behind its receiver, lit: the mode of both for
    // Candela's colours, and the lighting handle of the headset.
    let mut allowed = receiver();
    allowed.extend(gets(0x09, &[0x0F, 0x10, 0x13, 0xA6]));
    for p in [0x08, 0x09] {
        for v in [0x01, 0x02] {
            allowed.push(nh(&[p, 0x01, 0x03, 0x00, v]));
        }
    }
    for resource in gate::LIGHTING {
        allowed.push(nh(&[0x09, 0x0D, 0x00, resource, 0x00]));
    }
    allowed.push(nh(&[0x09, 0x05, 0x01, 0x00]));
    exactly(&opened_gate(0x0A6B), &allowed, &|_| Vec::new());
    // The HS80 MAX, unlit: reads only, no mode at all.
    let mut allowed = receiver();
    allowed.extend(gets(0x09, &[0x0F, 0x10, 0x13, 0xA6]));
    exactly(&opened_gate(0x0A97), &allowed, &|_| Vec::new());
    // The Virtuoso MAX: no mute read (headsets question 13).
    let mut allowed = receiver();
    allowed.extend(gets(0x09, &[0x0F, 0x10, 0x13]));
    exactly(&opened_gate(0x2A02), &allowed, &|_| Vec::new());
    // The SE on its cable: 09 alone (7.4), no mute property.
    let mut allowed = vec![nh(&[0x09, 0x12])];
    allowed.extend(gets(0x09, &[0x0F, 0x10, 0x13]));
    exactly(&opened_gate(0x0A3D), &allowed, &|_| Vec::new());
}

#[test]
fn a_lit_headset_gets_full_frames_only() {
    let mut g = Gate::Newer(opened_gate(0x0A6B));
    let frame = bytes("02 09 06 00 09 00 00 00 80 00 80 10 60 10 40 20 40");
    let mut frame64 = frame.clone();
    frame64.resize(64, 0x00);
    // Nothing before its handle is open.
    assert!(g.check(&frame64).is_err());
    assert!(g.check(&nh(&[0x09, 0x0D, 0x00, 0x01, 0x00])).is_ok());
    assert!(g.check(&frame64).is_ok());
    // The write of button assignments (section 11): not a frame.
    assert!(
        g.check(&nh(&[
            0x09, 0x06, 0x00, 0x04, 0x00, 0x00, 0x00, 0x01, 0x01, 0x00, 0x00
        ]))
        .is_err()
    );
}

/// The commands sections 6 (and `corsair-peripherals.md`, for lighting) give the
/// headsets: set, get, close, write, more, open, ping.
const COMMANDS: [u8; 7] = [0x01, 0x02, 0x05, 0x06, 0x07, 0x0D, 0x12];
/// The prefixes a headset's gate knows: the device itself and the headset behind
/// it.
const PREFIXES: [u8; 2] = [0x08, 0x09];

/// Runs `check` for every headset and receiver on report 02 once opened, with its
/// model, its audio, whether it is a receiver, and an assertion that its
/// allow-list refuses a report (named after section 11's row `row`).
fn every_headset_gate(row: &str, check: impl Fn(&Model, Audio, bool, &dyn Fn(&[u8]))) {
    for m in MODELS {
        let Link::Report02 {
            receiver, audio, ..
        } = m.link
        else {
            continue;
        };
        let g = opened_gate(m.pid);
        let refused = |r: &[u8]| {
            assert!(
                Gate::Newer(g.clone()).check(r).is_err(),
                "{} ({:04x}): {row} let out: {r:02X?}",
                m.name,
                m.pid
            );
        };
        check(m, audio, receiver, &refused);
    }
}

#[test]
fn section_11_the_hs35_bootloader_and_update() {
    // Never opened (2.2), its bootloader neither, and no gate lets out a report
    // 55 or 41.
    for pid in [0x2A13, 0x2A14] {
        assert!(models::never_opened(VID, pid), "{pid:04x}");
    }
    assert!(models::never_opened(0x10D6, 0x10D6));
    every_headset_gate("the HS35's bootloader", |_, _, _, refused| {
        refused(&bytes("55 00"));
        refused(&bytes("55 55 00"));
        for id in [0x55, 0x41] {
            let mut r = nh(&[0x09, 0x12]);
            r[0] = id;
            refused(&r);
        }
    });
}

#[test]
fn section_11_firmware_update() {
    // Report 58 on FF58, and anything but report 02.
    every_headset_gate("firmware", |_, _, _, refused| {
        refused(&bytes("58 01 02 03"));
        for id in (0..=255u8).filter(|&id| id != 0x02) {
            let mut r = nh(&[0x09, 0x12]);
            r[0] = id;
            refused(&r);
        }
    });
}

#[test]
fn section_11_pairing() {
    every_headset_gate("pairing", |m, _, receiver, refused| {
        // No prefix but the device itself and the headset behind it.
        for p in (0..=255u8).filter(|p| !PREFIXES.contains(p)) {
            refused(&nh(&[p, 0x12]));
        }
        // The pairing resources (corsair-peripherals.md section 11).
        for p in PREFIXES {
            for resource in [0x05, 0x06] {
                refused(&nh(&[p, 0x0D, 0x00, resource, 0x00]));
            }
        }
        // No write to a receiver itself but its mode for Candela's lighting, and
        // no read of it but its firmware (the paired list among them).
        if receiver {
            if m.lights == Lights::None {
                refused(&nh(&[0x08, 0x01, 0x03, 0x00, 0x02]));
            }
            for property in (0..=255u8).filter(|&p| p != 0x03) {
                refused(&nh(&[0x08, 0x01, property, 0x00, 0x01]));
            }
            for property in (0..=255u8).filter(|&p| p != 0x13) {
                refused(&nh(&[0x08, 0x02, property, 0x00]));
            }
        }
    });
}

#[test]
fn section_11_factory_reset() {
    // None is known, so no command section 6 doesn't name goes out.
    every_headset_gate("a command", |_, _, _, refused| {
        for p in PREFIXES {
            for c in (0..=255u8).filter(|c| !COMMANDS.contains(c)) {
                refused(&nh(&[p, c]));
            }
        }
    });
}

#[test]
fn section_11_mode_values_other_than_01_and_02() {
    every_headset_gate("a mode", |m, audio, _, refused| {
        for p in PREFIXES {
            // 04 is a sleep mode.
            for v in (0..=255u8).filter(|v| !matches!(v, 0x01 | 0x02)) {
                refused(&nh(&[p, 0x01, 0x03, 0x00, v]));
            }
            // Software mode at all where Candela neither lights nor writes.
            if m.lights == Lights::None && !audio.settings {
                refused(&nh(&[p, 0x01, 0x03, 0x00, 0x02]));
            }
        }
    });
}

#[test]
fn section_11_brightness_and_stored_lighting() {
    every_headset_gate("stored lighting", |_, _, _, refused| {
        for p in PREFIXES {
            refused(&nh(&[p, 0x01, 0x02, 0x00, 0xE8, 0x03]));
            refused(&nh(&[p, 0x01, 0x02, 0x00]));
            refused(&nh(&[p, 0x01, 0x44, 0x00, 0x01]));
        }
    });
}

#[test]
fn section_11_button_and_wheel_assignments() {
    // A handle on resource 02, the write of `01 01 00 00`, another handle's
    // close.
    every_headset_gate("button assignments", |_, _, _, refused| {
        for p in PREFIXES {
            for handle in 0..=255u8 {
                refused(&nh(&[p, 0x0D, handle, 0x02, 0x00]));
            }
            for handle in [0x00, 0x01] {
                refused(&nh(&[
                    p, 0x06, handle, 0x04, 0x00, 0x00, 0x00, 0x01, 0x01, 0x00, 0x00,
                ]));
            }
            refused(&nh(&[p, 0x05, 0x01, 0x01]));
        }
    });
}

#[test]
fn section_11_property_37() {
    every_headset_gate("37", |_, _, _, refused| {
        for p in PREFIXES {
            refused(&nh(&[p, 0x01, 0x37, 0x00, 0xA0, 0xBB, 0x0D, 0x00]));
            refused(&nh(&[p, 0x02, 0x37, 0x00]));
        }
    });
}

#[test]
fn section_11_noise_cancellation() {
    // D1 on every model, the Virtuoso MAX's and the XT's included.
    every_headset_gate("noise cancellation", |_, _, _, refused| {
        for p in PREFIXES {
            for v in 0..=2 {
                refused(&nh(&[p, 0x01, 0xD1, 0x00, v]));
            }
            refused(&nh(&[p, 0x02, 0xD1, 0x00]));
        }
    });
}

#[test]
fn section_11_the_wheels_and_the_microphone_light() {
    every_headset_gate("the wheels or the microphone light", |_, _, _, refused| {
        for p in PREFIXES {
            for property in [0xD2, 0xD3, 0xD4] {
                for v in 0..=2 {
                    refused(&nh(&[p, 0x01, property, 0x00, v]));
                }
                refused(&nh(&[p, 0x02, property, 0x00]));
            }
        }
    });
}

#[test]
fn section_11_sidetone_and_auto_off_on_the_max_v2_and_other_models() {
    // On the XT alone (1.2); on the MAX, the V2s and every other model they stay
    // out until question 1 is answered for it.
    every_headset_gate("sidetone or auto-off", |_, audio, _, refused| {
        if audio.settings {
            return;
        }
        for p in PREFIXES {
            for property in [0x46, 0x47, 0x0D, 0x0E] {
                for v in [0x00, 0x01, 0x0A] {
                    refused(&nh(&[p, 0x01, property, 0x00, v]));
                }
                refused(&nh(&[p, 0x02, property, 0x00]));
            }
        }
    });
    // The MAX and V2 families by name (2.1): Virtuoso MAX, HS80 MAX, HS80 v2
    // MAX, Void Wireless V2, Void MAX Wireless V2.
    for pid in [
        0x2A02, 0x2A03, 0x0A97, 0x2A0F, 0x2A0C, 0x2A1A, 0x2A08, 0x2A12, 0x2A05, 0x2A1B, 0x2A09,
        0x2A10,
    ] {
        let g = opened_gate(pid);
        for property in [0x46, 0x47] {
            let r = nh(&[0x09, 0x01, property, 0x00, 0x00]);
            assert!(Gate::Newer(g.clone()).check(&r).is_err(), "{pid:04x}");
        }
    }
    // Nor to the keyboards and mice (corsair-peripherals.md section 11).
    let mut lit = [None; 8];
    lit[0] = Some(123);
    let g = gate::Newer::new(0x00, 64, 0x08, lit);
    for property in [0x46, 0x47, 0x0D, 0x0E, 0xD1, 0xD2, 0xD3, 0xD4] {
        let r = msg64(&[0x08, 0x01, property, 0x00, 0x01]);
        assert!(Gate::Newer(g.clone()).check(&r).is_err(), "{property:02X}");
    }
}

#[test]
fn section_11_sidetone_on_the_void_family() {
    // The sidetone level (feature report FF) and the sidetone switch (CA 05).
    let mut g = Gate::Void(VOID_LENS);
    let mut ff = bytes("FF 0B 00 FF 04 0E FF 05 01 04 00 C8");
    ff.resize(64, 0x00);
    assert!(g.check(&ff).is_err());
    for r in ["CA 05 00", "CA 05 01"] {
        assert!(g.check(&bytes(r)).is_err(), "{r}");
    }
}

#[test]
fn section_11_writing_the_mute_state() {
    every_headset_gate("the mute state", |_, _, _, refused| {
        for p in PREFIXES {
            for property in [0xA6, 0x8E] {
                for v in 0..=1 {
                    refused(&nh(&[p, 0x01, property, 0x00, v]));
                }
            }
        }
    });
}

#[test]
fn section_11_the_void_alert() {
    // Only ever on a user's press, and this version has no button for it.
    let mut g = Gate::Void(VOID_LENS);
    for r in ["CA 02 00", "CA 02 01"] {
        assert!(g.check(&bytes(r)).is_err(), "{r}");
    }
}

#[test]
fn section_11_the_void_led_driver_registers() {
    // Only the colour registers, in order.
    let mut g = Gate::Void(VOID_LENS);
    for register in (0..=255u8).filter(|r| !gate::VOID_REGISTERS.contains(r)) {
        let mut cb = vec![
            0xCB, 0x06, register, 0x40, 0x16, 0x00, 0x17, 0x00, 0x1D, 0x00, 0x18, 0x00, 0x19, 0x00,
        ];
        cb.resize(20, 0x00);
        assert!(g.check(&cb).is_err(), "{register:02X}");
    }
    // Lighting reports to a headset without lighting (the HS70): none.
    let mut g = Gate::Void(gate::Void {
        leds: 0,
        ..VOID_LENS
    });
    assert!(g.check(&bytes("C8 01 00")).is_err());
    assert!(g.check(&bytes("C9 64")).is_ok());
}

#[test]
fn section_11_void_messages_only_to_the_void_ids() {
    // The HS55 receiver and the HS70 Bluetooth are never opened (2.2), and the
    // headsets on report 02 let out no Void report.
    for pid in [0x0A8F, 0x0A61] {
        assert!(models::never_opened(VID, pid), "{pid:04x}");
    }
    every_headset_gate("a Void report", |_, _, _, refused| {
        for r in [
            "C8 01 00",
            "C8 00 00",
            "C9 64",
            "C9 66",
            "CA 02 00",
            "CB 06 1C 80",
        ] {
            refused(&bytes(r));
        }
    });
}

#[test]
fn section_11_anything_else_to_the_void_family() {
    // Mode values but 00 and 01, `C9 65`, which this version doesn't ask (7.1
    // step 3, headsets question 18), and the other reports of 3.1's listing.
    let mut g = Gate::Void(VOID_LENS);
    for r in ["C8 02 00", "C9 65", "C9 00", "CC 00", "D3 00", "D9 00"] {
        assert!(g.check(&bytes(r)).is_err(), "{r}");
    }
}

#[test]
fn section_11_no_setting_is_sent_at_open_start_or_reconnect() {
    // Opened (no set in `xt_open`), started, stopped and started again, gone and
    // back: reads and pings only, as the script has no set in it.
    let mut steps = xt_open([IS_ON, LEVEL_30, IS_ON, MINUTES_15]);
    steps.extend([
        // 10 s on: the headset is gone; the receiver says so with a status.
        sent("02 08 12 00"),
        got("01 00 12 00"),
        sent("02 09 12 00"),
        got("01 01 12 05"),
        // 10 s more: back.
        sent("02 08 12 00"),
        got("01 00 12 00"),
        sent("02 09 12 00"),
        got("01 01 12 00"),
        // 3 s later it is read (7.7).
        sent("02 09 02 0F 00"),
        got("01 01 02 00 E8 03 00 00"),
        sent("02 09 02 10 00"),
        got("01 01 02 00 02 00 00 00"),
        sent("02 09 02 8E 00"),
        got(IS_OFF),
        sent("02 09 02 13 00"),
        got("01 01 02 00 02 00 05 00"),
    ]);
    steps.extend(xt_read_back([IS_ON, LEVEL_30, IS_ON, MINUTES_15]));
    let mut r = rig(0x0A64, steps);
    r.dev.start().unwrap();
    r.dev.stop().unwrap();
    r.dev.start().unwrap();
    r.after(Duration::from_secs(10)).unwrap();
    assert_eq!(r.value("sidetone"), Value::Null);
    r.after(Duration::from_secs(10)).unwrap();
    r.after(Duration::from_secs(3)).unwrap();
    r.done();
    assert!(r.written().iter().all(|w| w[2] != 0x01), "a set went out");
    assert_eq!(r.value("sidetone"), json!(true));
}

#[test]
fn a_cable_is_spoken_to_on_its_one_prefix_once_known() {
    let ok = |g: &gate::Newer, m: &[u8]| Gate::Newer(g.clone()).check(&nh(m)).is_ok();
    // 7.4: neither answered, so 08 from then on.
    let g = opened_gate(0x0A69);
    assert!(ok(&g, &[0x08, 0x12]) && ok(&g, &[0x08, 0x02, 0x0F, 0x00]));
    assert!(!ok(&g, &[0x09, 0x12]) && !ok(&g, &[0x09, 0x02, 0x0F, 0x00]));
    // The SE: 09 only. The XT: 08 only.
    let g = opened_gate(0x0A3D);
    assert!(ok(&g, &[0x09, 0x12]) && !ok(&g, &[0x08, 0x12]));
    let g = opened_gate(0x0A62);
    assert!(ok(&g, &[0x08, 0x02, 0x47, 0x00]) && !ok(&g, &[0x09, 0x02, 0x47, 0x00]));
}

// ---- Section 2: devices ----

#[test]
fn the_headsets_of_section_2_1() {
    let audio = |pid| match model(pid).link {
        Link::Report02 { audio, .. } => audio,
        _ => panic!("{pid:04x} isn't on report 02"),
    };
    // 4.2: mute in 8E on the XT, A6 on the HS80 RGB Wireless, HS80 MAX and the
    // V2s; none on the Virtuoso and the SE, and none read on the Virtuoso MAX and
    // HS80 v2 MAX (headsets question 13).
    for pid in [0x0A62, 0x0A64] {
        assert_eq!(audio(pid).mute, Some(0x8E));
    }
    for pid in [
        0x0A69, 0x0A6A, 0x0A6B, 0x0A73, 0x0A97, 0x2A0F, 0x2A0C, 0x2A08, 0x2A12, 0x2A05, 0x2A1A,
        0x2A1B, 0x2A09, 0x2A10,
    ] {
        assert_eq!(audio(pid).mute, Some(0xA6), "{pid:04x}");
    }
    for pid in [
        0x0A41, 0x0A43, 0x0A42, 0x0A44, 0x0A3D, 0x0A3F, 0x0A3E, 0x0A40, 0x2A02, 0x2A03,
    ] {
        assert_eq!(audio(pid).mute, None, "{pid:04x}");
    }
    // 1.2: settings on the XT alone.
    for m in MODELS {
        if let Link::Report02 { audio, .. } = m.link {
            assert_eq!(
                audio.settings,
                matches!(m.pid, 0x0A62 | 0x0A64),
                "{}",
                m.name
            );
        }
    }
    // 7.4: the cable prefixes the sources give.
    assert_eq!(audio(0x0A62).cable, Some(0x08));
    assert_eq!(audio(0x0A3D).cable, Some(0x09));
    assert_eq!(audio(0x0A3F).cable, Some(0x09));
    assert_eq!(audio(0x0A69).cable, None);
    // 2.3: both cable ids of the HS80 RGB Wireless.
    assert_eq!(model(0x0A6A).link, model(0x0A69).link);
    assert_eq!(model(0x0A6A).lights, model(0x0A69).lights);
    // 2.1: the HS70 receivers are Void family, battery and boom only.
    for pid in [0x0A38, 0x0A4F] {
        assert_eq!(
            model(pid).link,
            Link::Void {
                leds: 0,
                battery: true
            }
        );
    }
}

#[test]
fn the_interface_is_the_one_with_the_ff42_pair() {
    // 2.1: the 0a42 receiver on interface 4, beside FF58 on 3; the 0a6b on 3 with
    // FF58; the 2a02 and 2a08 on 4, beside FF13 on 3.
    let virtuoso = [
        (3, 0xFF58, 0x0001),
        (3, 0x000C, 0x0001),
        (3, 0x000B, 0x0005),
        (4, PAGE_NEWER, 0x0001),
        (4, PAGE_NEWER, 0x0002),
    ];
    assert_eq!(headset_interface(&virtuoso), Some(4));
    let hs80 = [
        (3, PAGE_NEWER, 0x0001),
        (3, PAGE_NEWER, 0x0002),
        (3, 0xFF58, 0x0001),
    ];
    assert_eq!(headset_interface(&hs80), Some(3));
    let max = [
        (4, PAGE_NEWER, 0x0002),
        (3, 0xFF13, 0x0001),
        (3, 0x000C, 0x0001),
        (4, PAGE_NEWER, 0x0001),
    ];
    assert_eq!(headset_interface(&max), Some(4));
    // Half a pair, a pair split over two interfaces, other vendor pages: none.
    assert_eq!(headset_interface(&[(3, PAGE_NEWER, 0x0001)]), None);
    assert_eq!(
        headset_interface(&[(3, PAGE_NEWER, 0x0001), (4, PAGE_NEWER, 0x0002)]),
        None
    );
    assert_eq!(
        headset_interface(&[(3, 0xFF58, 0x0001), (3, 0xFF13, 0x0001)]),
        None
    );
}

#[test]
fn a_1b5e_with_the_void_collection_is_left_alone() {
    // 2.3: the Harpoon RGB Wireless's id, seen once on a wired Void PRO. The
    // collection decides: FF42 is the mouse; FFC5 alone is left alone.
    let e = choose(model(0x1B5E), &[(PAGE_VOID, 0x0001), (0x000C, 0x0001)]).unwrap_err();
    assert!(e.contains("FFC5:0001"), "{e}");
    assert!(matches!(
        choose(model(0x1B5E), &[(PAGE_NEWER, 0x0001)]),
        Ok(Choice::Newer { .. })
    ));
}

// ---- The options and their values (1.3, 10.1) ----

#[test]
fn the_auto_off_list_shows_a_time_the_headset_has() {
    // 10.1: a time not on the list is added to it, so the current value shows.
    let s = Settings {
        sidetone: Some(false),
        level: Some(780),
        auto_off: Some(true),
        time: Some(20 * 60_000),
    };
    let options = headset::settings_options(&s);
    assert_eq!(options[0].value, json!(false));
    assert_eq!(options[1].value, json!(78.0));
    assert_eq!(options[2].value, json!("20 minutes"));
    let OptionKind::Choice { options: list } = &options[2].kind else {
        panic!("{:?}", options[2].kind)
    };
    assert_eq!(list.len(), 8);
    assert_eq!(list.last().map(String::as_str), Some("20 minutes"));
    // Chosen again: nothing to write.
    assert_eq!(
        headset::change_of("auto_off", &json!("20 minutes"), &s).unwrap(),
        None
    );
    // Not whole minutes: shown as it is, never written.
    let odd = Settings {
        time: Some(450_000),
        ..s
    };
    assert_eq!(
        headset::settings_options(&odd)[2].value,
        json!("7.5 minutes")
    );
    assert_eq!(
        headset::change_of("auto_off", &json!("7.5 minutes"), &odd).unwrap(),
        None
    );
    // 0E matters only while 0D is on (1.5): off shows "Off", whatever 0E says.
    let off = Settings {
        auto_off: Some(false),
        ..s
    };
    assert_eq!(headset::settings_options(&off)[2].value, json!("Off"));
    // Away or not read: nothing.
    for o in headset::settings_options(&Settings::default()) {
        assert_eq!(o.value, Value::Null, "{}", o.key);
    }
}

#[test]
fn a_change_is_written_as_1_3_and_7_5_say() {
    let s = Settings {
        sidetone: Some(false),
        level: Some(780),
        auto_off: Some(true),
        time: Some(20 * 60_000),
    };
    let change = |key: &str, value: Value| headset::change_of(key, &value, &s).unwrap();
    // Whole percent, sent times ten.
    assert_eq!(
        change("sidetone_level", json!(55.4)),
        Some(Change::Level(550))
    );
    assert_eq!(
        change("sidetone_level", json!(150)),
        Some(Change::Level(1000))
    );
    assert_eq!(change("sidetone_level", json!(78)), None);
    assert_eq!(
        change("sidetone", json!(true)),
        Some(Change::Sidetone(true))
    );
    assert_eq!(change("sidetone", json!(false)), None);
    assert_eq!(
        change("auto_off", json!("Off")),
        Some(Change::AutoOff(None))
    );
    assert_eq!(
        change("auto_off", json!("1 minute")),
        Some(Change::AutoOff(Some(60_000)))
    );
    // What each sets (7.5 step 3).
    assert_eq!(Change::Sidetone(true).sets(), [(0x46, 1)]);
    assert_eq!(Change::Sidetone(false).sets(), [(0x46, 0)]);
    assert_eq!(Change::Level(500).sets(), [(0x47, 500)]);
    assert_eq!(Change::AutoOff(None).sets(), [(0x0D, 0)]);
    assert_eq!(
        Change::AutoOff(Some(900_000)).sets(),
        [(0x0D, 1), (0x0E, 900_000)]
    );
    // What goes out: sidetone on is 46 = 1, then 47 = the level shown; off is
    // 46 alone, and a level alone is 47 alone.
    let writes = |changes: &[Change]| {
        let mut shown = s;
        for c in changes {
            c.apply(&mut shown);
        }
        headset::writes(changes, &shown)
    };
    assert_eq!(writes(&[Change::Sidetone(true)]), [(0x46, 1), (0x47, 780)]);
    assert_eq!(writes(&[Change::Sidetone(false)]), [(0x46, 0)]);
    assert_eq!(writes(&[Change::Level(500)]), [(0x47, 500)]);
    // A level chosen with it goes out once, after the switch, and everything in
    // step 3's order, whatever the user's.
    assert_eq!(
        writes(&[
            Change::AutoOff(Some(900_000)),
            Change::Level(500),
            Change::Sidetone(true)
        ]),
        [(0x46, 1), (0x47, 500), (0x0D, 1), (0x0E, 900_000)]
    );
    // No level read: the switch alone.
    let unread = Settings { level: None, ..s };
    assert_eq!(
        headset::writes(&[Change::Sidetone(true)], &unread),
        [(0x46, 1)]
    );
}

#[test]
fn a_read_back_error_names_what_differs() {
    let s = Settings {
        sidetone: Some(true),
        level: Some(300),
        auto_off: Some(true),
        time: Some(15 * 60_000),
    };
    assert_eq!(
        headset::read_back_error(&[(0x47, 300), (0x46, 1)], &s),
        None
    );
    assert_eq!(
        headset::read_back_error(&[(0x47, 505)], &s).as_deref(),
        Some(
            "Candela wrote sidetone level 50.5 %, but the headset reads back sidetone level \
             30 %; its settings show what it has"
        )
    );
    assert_eq!(
        headset::read_back_error(&[(0x46, 0), (0x0E, 60_000)], &s).as_deref(),
        Some(
            "Candela wrote sidetone off, but the headset reads back sidetone on; Candela wrote \
             auto-off after 1 minute, but the headset reads back auto-off after 15 minutes; its \
             settings show what it has"
        )
    );
    let unread = Settings {
        auto_off: None,
        ..s
    };
    assert_eq!(
        headset::read_back_error(&[(0x0D, 0)], &unread).as_deref(),
        Some(
            "Candela wrote auto-off off, but the headset reads back nothing; its settings show \
             what it has"
        )
    );
}
