//! Tests of the A50 (5th generation) and A50 X driver: the golden packets of
//! section 13 byte for byte, the allow-list against sections 6 and 11 (an oracle
//! written from the description's table, apart from the gate), reply matching,
//! events, the write gap of section 7 and the open of section 7.

use super::protocol::{self, feature::*};
use super::*;
use crate::hid_lamparray::descriptor;
use crate::hid_util::MockIo;
use serde_json::json;
use std::collections::HashSet;

// ---------------------------------------------------------------------------
// Helpers

/// A report from hex, zero-padded to 64 bytes.
fn h(hex: &str) -> Vec<u8> {
    let mut v: Vec<u8> = hex
        .split_whitespace()
        .map(|b| u8::from_str_radix(b, 16).unwrap())
        .collect();
    assert!(v.len() <= LEN, "{hex}");
    v.resize(LEN, 0);
    v
}

/// The end of what is queued: the drain before a request stops here.
fn quiet(io: &MockIo) {
    io.push_reply(Vec::new());
}

/// Queues the answer to the next request (after the drain's end).
fn answer(io: &MockIo, reply: Vec<u8>) {
    quiet(io);
    io.push_reply(reply);
}

fn left(io: &MockIo) -> usize {
    io.replies.lock().unwrap().len()
}

/// A lookup of `id` and its answer: index `index`, type 0, version 1; or error
/// 0x05 when `index` is `None`.
fn lookup_step(id: u16, index: Option<u8>) -> (Vec<u8>, Vec<u8>) {
    let [hi, lo] = id.to_be_bytes();
    let req = h(&format!("02 0C 05 00 00 09 {hi:02X} {lo:02X}"));
    let reply = match index {
        Some(i) => h(&format!("02 0C 06 00 00 09 {i:02X} 00 01")),
        None => h("02 0C 05 00 FF 00 09 05"),
    };
    (req, reply)
}

/// Ten bands of five bytes: the fixed frequencies, Q `q`, the gains in dB.
fn bands(freqs: [u16; 10], q: u8, db: [f64; 10]) -> Vec<u8> {
    let mut v = Vec::new();
    for (f, g) in freqs.into_iter().zip(db) {
        let step = (g * 20.0 + 120.0).round() as u16;
        v.extend_from_slice(&f.to_be_bytes());
        v.push(q);
        v.extend_from_slice(&step.to_be_bytes());
    }
    v
}

const HEADPHONE_HZ: [u16; 10] = [20, 50, 125, 250, 500, 1000, 2500, 5000, 10000, 20000];
const MIC_HZ: [u16; 10] = [80, 150, 250, 400, 800, 1500, 2500, 5000, 10000, 19000];
const FLAT: [f64; 10] = [0.0; 10];
/// The built-in curves of section 4.4.9.
const COMPETITION: [f64; 10] = [-3.0, -3.0, -1.5, 0.0, 0.0, 1.0, 1.5, 1.5, 1.5, 2.0];
const BROADCAST: [f64; 10] = [4.0, 4.0, 2.5, 1.5, 0.0, 0.0, 0.0, 0.0, 0.5, 1.0];
const GAMING: [f64; 10] = [-5.0, -4.5, -3.5, -2.0, 0.0, 2.0, 3.0, 3.0, 3.0, 3.0];
const MEDIA: [f64; 10] = [4.0, 3.0, 2.0, -0.5, -0.5, 1.0, 2.0, 1.5, 0.5, -0.5];

fn with_data(head: &str, data: &[u8]) -> Vec<u8> {
    let mut v = h(head);
    let at = head.split_whitespace().count();
    v[at..at + data.len()].copy_from_slice(data);
    v
}

/// The A50 X's feature table on firmware 1.2.18 (section 4.3), as the driver
/// looks it up.
const A50X_INDEXES: [(u16, u8); 12] = [
    (INFO, 0x04),
    (BATTERY, 0x06),
    (VOLUME, 0x08),
    (SIDETONE, 0x09),
    (MIX, 0x0A),
    (NOISE_GATE, 0x16),
    (EQUALISER, 0x0D),
    (LIGHT, 0x0F),
    (TONES, 0x10),
    (SLEEP, 0x07),
    (DOCK, 0x13),
    (MIXER, 0x0C),
];

/// Every request of an A50 X's open, in order, with its answer.
fn a50x_open() -> Vec<(Vec<u8>, Vec<u8>)> {
    let mut s: Vec<(Vec<u8>, Vec<u8>)> = A50X_INDEXES
        .iter()
        .map(|(id, i)| lookup_step(*id, Some(*i)))
        .collect();
    // Golden packet 2: the noise gate's lookup.
    assert_eq!(s[5].0, h("02 0C 05 00 00 09 08 01"));
    assert_eq!(s[5].1, h("02 0C 06 00 00 09 16 00 01"));
    let step = |req: &str, reply: Vec<u8>| (h(req), reply);
    s.extend([
        // Golden 6: the firmware.
        step(
            "02 0C 04 00 04 19 00",
            h("02 0C 0D 00 04 19 01 02 00 12 04 6D 61 69 6E 00"),
        ),
        step("02 0C 03 00 06 09", h("02 0C 06 00 06 09 5F 5F 00")),
        // Golden 9 and 10: sidetone.
        step("02 0C 03 00 09 09", h("02 0C 07 00 09 09 01 01 FF 06")),
        step("02 0C 03 00 09 29", h("02 0C 06 00 09 29 EE 00 07")),
        // Golden 17 and 18: the noise gates and the gate.
        step("02 0C 03 00 16 39", h("02 0C 08 00 16 39 04 00 01 02 04")),
        step("02 0C 03 00 16 19", h("02 0C 04 00 16 19 00")),
        step("02 0C 03 00 0F 09", h("02 0C 04 00 0F 09 64")),
        // Golden 22: the tones.
        step("02 0C 03 00 10 09", h("02 0C 04 00 10 09 01")),
        step("02 0C 03 00 07 09", h("02 0C 05 00 07 09 3C 1E")),
        // Golden 12 and 14: the mix and the volume.
        step("02 0C 03 00 0A 09", h("02 0C 04 00 0A 09 06")),
        step("02 0C 03 00 08 09", h("02 0C 06 00 08 09 1F 00 15")),
        // Golden 23: the equalisers' description.
        step(
            "02 0C 03 00 0D 09",
            h("02 0C 1C 00 0D 09 02 \
               31 FA 06 00 F1 00 00 00 01 0A 55 F0 \
               31 FA 06 00 F1 00 00 00 1E 0A 55 F0"),
        ),
    ]);
    // The microphone: slot 3 holds Broadcast as G HUB writes it (Q 0x16), its
    // built-in curves read back Q 0x00.
    s.push(step("02 0C 04 00 0D 39 00", h("02 0C 04 00 0D 39 03")));
    s.push(step(
        "02 0C 05 00 0D 19 00 03",
        with_data("02 0C 36 00 0D 19 00", &bands(MIC_HZ, 0x16, BROADCAST)),
    ));
    for (c, g) in [FLAT, COMPETITION, BROADCAST].into_iter().enumerate() {
        s.push(step(
            &format!("02 0C 05 00 0D 59 00 {c:02X}"),
            with_data("02 0C 35 00 0D 59", &bands(MIC_HZ, 0x00, g)),
        ));
    }
    // The headphones: golden 24 and 25, a flat curve.
    s.push(step("02 0C 04 00 0D 39 01", h("02 0C 04 00 0D 39 03")));
    let flat = with_data("02 0C 36 00 0D 19 00", &bands(HEADPHONE_HZ, 0x16, FLAT));
    assert_eq!(
        flat,
        h("02 0C 36 00 0D 19 00 \
           00 14 16 00 78  00 32 16 00 78  00 7D 16 00 78  00 FA 16 00 78 \
           01 F4 16 00 78  03 E8 16 00 78  09 C4 16 00 78  13 88 16 00 78 \
           27 10 16 00 78  4E 20 16 00 78"),
        "golden 25"
    );
    s.push(step("02 0C 05 00 0D 19 01 03", flat));
    for (c, g) in [FLAT, GAMING, MEDIA].into_iter().enumerate() {
        s.push(step(
            &format!("02 0C 05 00 0D 59 01 {c:02X}"),
            with_data("02 0C 35 00 0D 59", &bands(HEADPHONE_HZ, 0x16, g)),
        ));
    }
    // Golden 28: the microphone state, open.
    s.push(step("02 0C 03 00 0C 29", h("02 0C 07 00 0C 29 00 00 00 0B")));
    s
}

/// Every request of a 5th generation's open: no device information, tones,
/// sleep timer or equaliser in this made-up table, the gate at 0x14 and the dock
/// events at 0x12 (section 4.3).
fn gen5_open() -> Vec<(Vec<u8>, Vec<u8>)> {
    let table = [
        (INFO, None),
        (BATTERY, Some(0x06)),
        (VOLUME, Some(0x08)),
        (SIDETONE, Some(0x09)),
        (MIX, Some(0x0A)),
        (NOISE_GATE, Some(0x14)),
        (EQUALISER, None),
        (LIGHT, Some(0x0F)),
        (TONES, None),
        (SLEEP, None),
        (DOCK, Some(0x12)),
    ];
    let mut s: Vec<(Vec<u8>, Vec<u8>)> = table.iter().map(|(id, i)| lookup_step(*id, *i)).collect();
    let step = |req: &str, reply: &str| (h(req), h(reply));
    s.extend([
        // Golden 7: the battery read answered by an event-shaped frame.
        step("02 0C 03 00 06 09", "02 0C 06 00 06 00 57 57 00"),
        step("02 0C 03 00 09 09", "02 0C 07 00 09 09 01 01 FF 00"),
        step("02 0C 03 00 09 29", "02 0C 06 00 09 29 EE 00 07"),
        step("02 0C 03 00 14 39", "02 0C 07 00 14 39 03 00 01 04"),
        step("02 0C 03 00 14 19", "02 0C 04 00 14 19 01"),
        step("02 0C 03 00 0F 09", "02 0C 04 00 0F 09 64"),
        step("02 0C 03 00 0A 09", "02 0C 04 00 0A 09 06"),
        step("02 0C 03 00 08 09", "02 0C 06 00 08 09 0E 00 0A"),
    ]);
    s
}

fn info(model: &Model) -> DeviceInfo {
    DeviceInfo {
        id: format!("{DRIVER}:test"),
        name: model.name.into(),
        vendor: VENDOR.into(),
        kind: DeviceKind::Headset,
        driver: DRIVER.into(),
        location: "test".into(),
        serial: None,
        firmware: None,
        product: None,
    }
}

/// Opens a base on a scripted wire: the script's answers are queued, the
/// requests must be the script's, byte for byte and in order.
fn open_with(
    model: &'static Model,
    script: &[(Vec<u8>, Vec<u8>)],
) -> (AstroGen5<MockIo>, MockIo, Clock) {
    let io = MockIo::new();
    for (_, reply) in script {
        answer(&io, reply.clone());
    }
    let clock = Clock::manual();
    let port = Port::new(io.clone(), Gate::new(model.a50x));
    let d = AstroGen5::connect(port, model, info(model), clock.clone()).expect("opens");
    let sent = io.writes();
    let want: Vec<Vec<u8>> = script.iter().map(|s| s.0.clone()).collect();
    assert_eq!(sent.len(), want.len(), "requests sent");
    for (i, (s, w)) in sent.iter().zip(&want).enumerate() {
        assert_eq!(s, w, "request {i}: {} != {}", protocol::hex(s), protocol::hex(w));
    }
    assert_eq!(left(&io), 0, "every answer read");
    io.clear();
    (d, io, clock)
}

fn a50x() -> (AstroGen5<MockIo>, MockIo, Clock) {
    open_with(&MODELS[1], &a50x_open())
}

fn gen5() -> (AstroGen5<MockIo>, MockIo, Clock) {
    open_with(&MODELS[0], &gen5_open())
}

fn option(d: &AstroGen5<MockIo>, key: &str) -> DeviceOption {
    d.options()
        .into_iter()
        .find(|o| o.key == key)
        .unwrap_or_else(|| panic!("no option {key}"))
}

fn sensor(d: &mut AstroGen5<MockIo>, key: &str) -> Option<f64> {
    let id = format!("{}/{key}", d.info.id);
    d.sensor_readings()
        .into_iter()
        .find(|r| r.id == id)
        .map(|r| r.value)
}

// ---------------------------------------------------------------------------
// Golden packets (section 13)

#[test]
fn requests_are_built_as_the_golden_packets() {
    let cases: [(u8, u8, &[u8], &str); 20] = [
        (0x00, 0, &[0x00, 0x01], "02 0C 05 00 00 09 00 01"),
        (0x00, 0, &[0x08, 0x01], "02 0C 05 00 00 09 08 01"),
        (0x00, 0, &[0x83, 0x00], "02 0C 05 00 00 09 83 00"),
        (0x01, 0, &[], "02 0C 03 00 01 09"),
        (0x01, 1, &[0x10], "02 0C 04 00 01 19 10"),
        (0x04, 1, &[0x00], "02 0C 04 00 04 19 00"),
        (0x06, 0, &[], "02 0C 03 00 06 09"),
        (0x09, 0, &[], "02 0C 03 00 09 09"),
        (0x09, 2, &[], "02 0C 03 00 09 29"),
        (0x09, 1, &[0x01, 0xFF, 0x03], "02 0C 06 00 09 19 01 FF 03"),
        (0x0A, 0, &[], "02 0C 03 00 0A 09"),
        (0x08, 3, &[], "02 0C 03 00 08 39"),
        (0x16, 3, &[], "02 0C 03 00 16 39"),
        (0x16, 1, &[], "02 0C 03 00 16 19"),
        (0x14, 2, &[0x04], "02 0C 04 00 14 29 04"),
        (0x0F, 1, &[0x32], "02 0C 04 00 0F 19 32"),
        (0x07, 1, &[0x3C, 0x1E], "02 0C 05 00 07 19 3C 1E"),
        (0x10, 0, &[], "02 0C 03 00 10 09"),
        (0x0D, 3, &[0x01], "02 0C 04 00 0D 39 01"),
        (0x0C, 2, &[], "02 0C 03 00 0C 29"),
    ];
    for (index, function, params, hex) in cases {
        assert_eq!(protocol::request(index, function, params).to_vec(), h(hex), "{hex}");
    }
}

#[test]
fn golden_replies_and_events_are_read() {
    use protocol::Frame;
    // 1 and 2: lookups.
    assert_eq!(
        protocol::frame(&h("02 0C 06 00 00 09 16 00 01")),
        Frame::Answer {
            index: 0,
            fs: 0x09,
            data: vec![0x16, 0x00, 0x01]
        }
    );
    assert_eq!(protocol::lookup(&[0x16, 0x00, 0x01]), Some((0x16, 1)));
    // 3: error 0x05 against index 0, function byte 09.
    assert_eq!(
        protocol::frame(&h("02 0C 05 00 FF 00 09 05")),
        Frame::Error {
            index: 0,
            fs: 0x09,
            code: 0x05
        }
    );
    // 6: firmware 1.2.18.
    assert_eq!(
        protocol::firmware(&[1, 2, 0, 0x12, 4, b'm', b'a', b'i', b'n']).as_deref(),
        Some("1.2.18")
    );
    // 7: an event-shaped battery answer, 87 %, off the dock.
    let golden_7 = h("02 0C 06 00 06 00 57 57 00");
    let Frame::Event { index: 6, event: 0, data } = protocol::frame(&golden_7) else {
        panic!("golden 7 is an event");
    };
    assert_eq!(protocol::battery(&data), Some((0x57, 0)));
    // 8: docked at 92 %; the first byte is the percent.
    let Frame::Event { data, .. } = protocol::frame(&h("02 0C 06 00 06 00 5C 5F 03")) else {
        panic!("golden 8 is an event");
    };
    assert_eq!(protocol::battery(&data), Some((0x5C, 0x03)));
    assert!(protocol::docked(0x03));
    // 11: the bare acknowledgement, then the event with step 3.
    assert_eq!(
        protocol::frame(&h("02 0C 03 00 09 19")),
        Frame::Answer {
            index: 9,
            fs: 0x19,
            data: vec![]
        }
    );
    let Frame::Event { data, .. } = protocol::frame(&h("02 0C 07 00 09 00 01 01 FF 03")) else {
        panic!("golden 11's event");
    };
    assert_eq!(protocol::sidetone(&data), Some(3));
    // 13: the mix toward voice; 16: the wheel at level 10.
    let Frame::Event { data, .. } = protocol::frame(&h("02 0C 04 00 0A 00 05")) else {
        panic!("golden 13");
    };
    assert_eq!(protocol::mix(&data), Some(5));
    let Frame::Event { data, .. } = protocol::frame(&h("02 0C 06 00 08 00 0E 00 0A")) else {
        panic!("golden 16");
    };
    assert_eq!(protocol::volume(&data), Some(10));
    // 17: four gates.
    assert_eq!(protocol::gate_list(&[4, 0, 1, 2, 4]), Some(vec![0, 1, 2, 4]));
    // 21: the sleep timer's event.
    let Frame::Event { data, .. } = protocol::frame(&h("02 0C 05 00 07 00 3C 1E")) else {
        panic!("golden 21");
    };
    assert_eq!(protocol::sleep(&data), Some(30));
    // 27: dock events.
    let on = |hex: &str| match protocol::frame(&h(hex)) {
        Frame::Event { data, .. } => protocol::headset_on(&data),
        _ => None,
    };
    assert_eq!(on("02 0C 04 00 13 00 05"), Some(false));
    assert_eq!(on("02 0C 04 00 13 00 00"), Some(true));
    // 28: the microphone open, then muted.
    assert_eq!(protocol::mic_open(&[0, 0, 0, 0x0B]), Some(true));
    assert_eq!(protocol::mic_open(&[0, 0, 0, 0x0A]), Some(false));
    // 29 and 30: errors 0x0B and 0x02.
    assert_eq!(
        protocol::frame(&h("02 0C 05 00 FF 09 19 0B")),
        Frame::Error {
            index: 9,
            fs: 0x19,
            code: 0x0B
        }
    );
    assert_eq!(
        protocol::frame(&h("02 0C 05 00 FF 0F 79 02")),
        Frame::Error {
            index: 0x0F,
            fs: 0x79,
            code: 0x02
        }
    );
    // Another program's traffic (software id 0xC) is no answer and no event.
    assert_eq!(protocol::frame(&h("02 0C 06 00 06 0C 57 57 00")), Frame::Other);
    // Bytes past the length are ignored.
    let mut r = h("02 0C 04 00 0A 09 06");
    r[7] = 0xAA;
    assert_eq!(
        protocol::frame(&r),
        Frame::Answer {
            index: 0x0A,
            fs: 0x09,
            data: vec![6]
        }
    );
}

// ---------------------------------------------------------------------------
// Open (section 7)

#[test]
fn an_a50x_opens_reads_its_state_and_writes_nothing() {
    let (mut d, _io, _) = a50x();
    assert_eq!(d.info.firmware.as_deref(), Some("1.2.18"));
    assert_eq!(
        d.battery(),
        Some(Battery {
            percent: 0x5F,
            charging: false
        })
    );
    let keys: Vec<String> = d.options().into_iter().map(|o| o.key).collect();
    assert_eq!(
        keys,
        ["sidetone", "noise_gate", "base_light", "headset_tones", "sleep_timer"]
    );
    for o in d.options() {
        assert!(o.on_device, "{} is on_device", o.key);
        assert_eq!(o.group.as_deref(), Some(OPTION_GROUP_AUDIO), "{}", o.key);
    }
    assert_eq!(option(&d, "sidetone").value, json!(6));
    assert_eq!(option(&d, "noise_gate").value, json!("Off"));
    assert_eq!(
        option(&d, "noise_gate").kind,
        candela_core::OptionKind::Choice {
            options: ["Off", "Gate 1", "Gate 2", "Tournament"]
                .map(String::from)
                .to_vec()
        }
    );
    assert_eq!(option(&d, "base_light").value, json!(100));
    assert_eq!(option(&d, "headset_tones").value, json!("All"));
    assert_eq!(option(&d, "sleep_timer").value, json!("30 minutes"));
    assert_eq!(sensor(&mut d, "mix"), Some(6.0));
    assert_eq!(sensor(&mut d, "volume"), Some(21.0));
    assert_eq!(sensor(&mut d, "mic_muted"), Some(0.0));
    assert_eq!(sensor(&mut d, "docked"), Some(0.0));
    // Unknown until the first dock event (section 10).
    assert_eq!(sensor(&mut d, "headset_on"), None);
    let notes = d.capabilities().notes;
    assert!(
        notes.iter().any(|n| n.starts_with("Microphone equaliser: Broadcast")),
        "{notes:?}"
    );
    assert!(
        notes.iter().any(|n| n.starts_with("Headphone equaliser: Flat")),
        "{notes:?}"
    );
}

#[test]
fn a_5th_generation_opens_with_what_its_lookup_finds() {
    let (mut d, _io, _) = gen5();
    let keys: Vec<String> = d.options().into_iter().map(|o| o.key).collect();
    assert_eq!(keys, ["sidetone", "noise_gate", "base_light"]);
    assert_eq!(option(&d, "sidetone").value, json!(0));
    assert_eq!(option(&d, "noise_gate").value, json!("Gate 1"));
    assert_eq!(
        d.battery(),
        Some(Battery {
            percent: 87,
            charging: false
        })
    );
    assert_eq!(sensor(&mut d, "volume"), Some(10.0));
    // No microphone state on the 5th generation (section 10).
    assert_eq!(sensor(&mut d, "mic_muted"), None);
    assert!(d.set_option("headset_tones", &json!("All")).is_err());
    assert!(d.set_option("sleep_timer", &json!("Never")).is_err());
}

#[test]
fn a_root_that_doesnt_answer_gets_nothing_more() {
    let io = MockIo::new();
    let model = &MODELS[0];
    let port = Port::new(io.clone(), Gate::new(false));
    let r = AstroGen5::connect(port, model, info(model), Clock::manual());
    assert!(r.is_err());
    // Two lookups, each asked again once; no fixed index is tried.
    let lookups = [lookup_step(INFO, None).0, lookup_step(BATTERY, None).0];
    assert_eq!(
        io.writes(),
        [&lookups[0], &lookups[0], &lookups[1], &lookups[1]].map(|v| v.clone())
    );
}

#[test]
fn another_programs_answers_are_skipped() {
    let mut script = gen5_open();
    // G HUB's answer to its own battery read (software id 0xD) comes first.
    let ours = script[11].1.clone();
    let io = MockIo::new();
    for (i, (_, reply)) in script.iter_mut().enumerate() {
        quiet(&io);
        if i == 11 {
            io.push_reply(h("02 0C 06 00 06 0D 10 10 00"));
        }
        io.push_reply(reply.clone());
    }
    let model = &MODELS[0];
    let port = Port::new(io.clone(), Gate::new(false));
    let d = AstroGen5::connect(port, model, info(model), Clock::manual()).unwrap();
    assert_eq!(protocol::battery(&ours[6..9]), Some((87, 0)));
    assert_eq!(d.battery().map(|b| b.percent), Some(87));
}

// ---------------------------------------------------------------------------
// Writes (sections 6 and 7)

#[test]
fn sidetone_is_set_as_golden_11() {
    let (mut d, io, _) = a50x();
    answer(&io, h("02 0C 03 00 09 19"));
    io.push_reply(h("02 0C 07 00 09 00 01 01 FF 03"));
    d.set_option("sidetone", &json!(3)).unwrap();
    assert_eq!(io.writes(), [h("02 0C 06 00 09 19 01 FF 03")]);
    assert_eq!(option(&d, "sidetone").value, json!(3));
    // The event that followed is read at the next keepalive.
    quiet(&io);
    d.keepalive().unwrap();
    assert_eq!(left(&io), 0);
    assert_eq!(option(&d, "sidetone").value, json!(3));
}

#[test]
fn the_same_sidetone_is_written_again() {
    // Section 4.4.3: setting the same step again brings missing sidetone back.
    let (mut d, io, _) = a50x();
    answer(&io, h("02 0C 03 00 09 19"));
    d.set_option("sidetone", &json!(6)).unwrap();
    assert_eq!(io.writes(), [h("02 0C 06 00 09 19 01 FF 06")]);
}

#[test]
fn the_noise_gate_is_set_as_golden_19() {
    let (mut d, io, _) = gen5();
    answer(&io, h("02 0C 03 00 14 29"));
    d.set_option("noise_gate", &json!("Tournament")).unwrap();
    assert_eq!(io.writes(), [h("02 0C 04 00 14 29 04")]);
    assert_eq!(option(&d, "noise_gate").value, json!("Tournament"));
    // Gate 2 isn't on this base's list: not offered, not sent.
    assert!(d.set_option("noise_gate", &json!("Gate 2")).is_err());
}

#[test]
fn the_light_sleep_timer_and_tones_are_set_as_section_6_says() {
    let (mut d, io, clock) = a50x();
    // Golden 20, with the checksum event after it.
    answer(&io, h("02 0C 03 00 0F 19"));
    io.push_reply(h("02 0C 09 00 12 00 00 00 F8 72 0E AD"));
    d.set_option("base_light", &json!(50)).unwrap();
    clock.advance(WRITE_GAP);
    // Golden 21: both bytes.
    answer(&io, h("02 0C 03 00 07 19"));
    io.push_reply(h("02 0C 05 00 07 00 3C 1E"));
    d.set_option("sleep_timer", &json!("15 minutes")).unwrap();
    clock.advance(WRITE_GAP);
    answer(&io, h("02 0C 03 00 10 19"));
    d.set_option("headset_tones", &json!("Minimal")).unwrap();
    assert_eq!(
        io.writes(),
        [
            h("02 0C 04 00 0F 19 32"),
            h("02 0C 05 00 07 19 3C 0F"),
            h("02 0C 04 00 10 19 02"),
        ]
    );
    // The sleep event read on the way (30 minutes) came before the tones' write:
    // the base's own value is shown.
    assert_eq!(option(&d, "sleep_timer").value, json!("30 minutes"));
    assert_eq!(option(&d, "base_light").value, json!(50));
    assert_eq!(option(&d, "headset_tones").value, json!("Minimal"));
}

#[test]
fn values_out_of_range_never_go_out() {
    let (mut d, io, _) = a50x();
    // Clamped to the option's range: sidetone 9 (golden 29) becomes 6.
    answer(&io, h("02 0C 03 00 09 19"));
    d.set_option("sidetone", &json!(9)).unwrap();
    assert_eq!(io.writes(), [h("02 0C 06 00 09 19 01 FF 06")]);
    io.clear();
    assert!(d.set_option("sleep_timer", &json!("45 minutes")).is_err());
    assert!(d.set_option("headset_tones", &json!("Loud")).is_err());
    assert!(d.set_option("headset_volume", &json!(10)).is_err());
    assert!(d.set_option("equaliser", &json!("Gaming")).is_err());
    assert!(io.writes().is_empty());
}

#[test]
fn a_refused_write_keeps_the_old_value() {
    let (mut d, io, _) = a50x();
    answer(&io, h("02 0C 05 00 FF 0F 19 0B"));
    let e = d.set_option("base_light", &json!(40)).unwrap_err();
    assert!(e.to_string().contains("0x0b"), "{e}");
    assert_eq!(io.writes().len(), 1, "not retried");
    assert_eq!(option(&d, "base_light").value, json!(100));
}

#[test]
fn a_write_without_answer_is_sent_once_more() {
    let (mut d, io, _) = a50x();
    let e = d.set_option("base_light", &json!(40)).unwrap_err();
    assert!(matches!(e, DeviceError::Timeout), "{e}");
    assert_eq!(
        io.writes(),
        [h("02 0C 04 00 0F 19 28"), h("02 0C 04 00 0F 19 28")]
    );
}

#[test]
fn writes_are_200_ms_apart() {
    let (mut d, io, clock) = a50x();
    answer(&io, h("02 0C 03 00 0F 19"));
    d.set_option("base_light", &json!(10)).unwrap();
    // Two more changes inside the gap: only the last goes out, at the keepalive.
    d.set_option("base_light", &json!(20)).unwrap();
    d.set_option("base_light", &json!(30)).unwrap();
    assert_eq!(io.writes().len(), 1);
    // A keepalive inside the gap writes nothing.
    quiet(&io);
    d.keepalive().unwrap();
    assert_eq!(io.writes().len(), 1);
    clock.advance(WRITE_GAP);
    quiet(&io);
    answer(&io, h("02 0C 03 00 0F 19"));
    d.keepalive().unwrap();
    assert_eq!(
        io.writes(),
        [h("02 0C 04 00 0F 19 0A"), h("02 0C 04 00 0F 19 1E")]
    );
    assert_eq!(option(&d, "base_light").value, json!(30));
}

#[test]
fn changes_to_different_settings_inside_the_gap_all_go_out() {
    let (mut d, io, clock) = a50x();
    answer(&io, h("02 0C 03 00 0F 19"));
    d.set_option("base_light", &json!(10)).unwrap();
    d.set_option("sidetone", &json!(3)).unwrap();
    d.set_option("headset_tones", &json!("Minimal")).unwrap();
    // One at each keepalive, 200 ms apart at least.
    for reply in ["02 0C 03 00 09 19", "02 0C 03 00 10 19"] {
        clock.advance(WRITE_GAP);
        quiet(&io);
        answer(&io, h(reply));
        d.keepalive().unwrap();
    }
    assert_eq!(
        io.writes(),
        [
            h("02 0C 04 00 0F 19 0A"),
            h("02 0C 06 00 09 19 01 FF 03"),
            h("02 0C 04 00 10 19 02"),
        ]
    );
    assert_eq!(option(&d, "sidetone").value, json!(3));
    // The reset of the sidetone is off, not its top step.
    assert_eq!(option(&d, "sidetone").default, json!(0.0));
}

// ---------------------------------------------------------------------------
// Events (section 7)

#[test]
fn events_keep_the_state_current() {
    let (mut d, io, _) = a50x();
    io.push_reply(h("02 0C 04 00 0A 00 05"));
    io.push_reply(h("02 0C 06 00 08 00 0E 00 0A"));
    io.push_reply(h("02 0C 07 00 0C 00 00 00 00 0A"));
    io.push_reply(h("02 0C 04 00 16 00 04"));
    io.push_reply(h("02 0C 04 00 10 00 02"));
    // The equaliser event after G HUB wrote Gaming into headphone slot 3
    // (golden 26's bands).
    io.push_reply(with_data(
        "02 0C 38 00 0D 00 01 03 00",
        &bands(HEADPHONE_HZ, 0x16, GAMING),
    ));
    // Index 0x05's frame and an event of an index no lookup found are ignored.
    io.push_reply(h("02 0C 04 00 05 00 01"));
    io.push_reply(h("02 0C 04 00 14 00 04"));
    quiet(&io);
    d.keepalive().unwrap();
    assert!(io.writes().is_empty(), "events need no request");
    assert_eq!(sensor(&mut d, "mix"), Some(5.0));
    assert_eq!(sensor(&mut d, "volume"), Some(10.0));
    assert_eq!(sensor(&mut d, "mic_muted"), Some(1.0));
    assert_eq!(option(&d, "noise_gate").value, json!("Tournament"));
    assert_eq!(option(&d, "headset_tones").value, json!("Minimal"));
    let notes = d.capabilities().notes;
    assert!(
        notes.iter().any(|n| n.starts_with("Headphone equaliser: Gaming")),
        "{notes:?}"
    );
}

#[test]
fn docking_reads_the_battery_and_coming_back_reads_the_state() {
    let (mut d, io, _) = a50x();
    // Golden 27: onto the dock (or off). The battery is read: docked.
    io.push_reply(h("02 0C 04 00 13 00 05"));
    quiet(&io);
    answer(&io, h("02 0C 06 00 06 09 5C 5F 03"));
    d.keepalive().unwrap();
    assert_eq!(io.writes(), [h("02 0C 03 00 06 09")]);
    assert_eq!(sensor(&mut d, "headset_on"), Some(0.0));
    assert_eq!(sensor(&mut d, "docked"), Some(1.0));
    assert_eq!(
        d.battery(),
        Some(Battery {
            percent: 0x5C,
            charging: true
        })
    );
    // Docked, not off: no stale-battery note.
    assert!(!d.capabilities().notes.iter().any(|n| n == NOTE_OFF));
    io.clear();
    // Lifted: battery, sidetone, the gate, light, tones, sleep, mix, volume
    // read again; nothing written (question 9).
    io.push_reply(h("02 0C 04 00 13 00 00"));
    quiet(&io);
    let back = [
        ("02 0C 03 00 06 09", "02 0C 06 00 06 09 5B 5B 00"),
        ("02 0C 03 00 09 09", "02 0C 07 00 09 09 01 01 FF 06"),
        ("02 0C 03 00 09 29", "02 0C 06 00 09 29 EE 00 07"),
        ("02 0C 03 00 16 39", "02 0C 08 00 16 39 04 00 01 02 04"),
        ("02 0C 03 00 16 19", "02 0C 04 00 16 19 00"),
        ("02 0C 03 00 0F 09", "02 0C 04 00 0F 09 64"),
        ("02 0C 03 00 10 09", "02 0C 04 00 10 09 01"),
        ("02 0C 03 00 07 09", "02 0C 05 00 07 09 3C 1E"),
        ("02 0C 03 00 0A 09", "02 0C 04 00 0A 09 06"),
        ("02 0C 03 00 08 09", "02 0C 06 00 08 09 1F 00 15"),
    ];
    for (_, reply) in back {
        answer(&io, h(reply));
    }
    d.keepalive().unwrap();
    assert_eq!(io.writes(), back.map(|(req, _)| h(req)));
    assert_eq!(left(&io), 0);
    assert_eq!(sensor(&mut d, "headset_on"), Some(1.0));
    assert_eq!(sensor(&mut d, "docked"), Some(0.0));
}

#[test]
fn switched_off_away_from_the_dock_marks_the_battery_stale() {
    let (mut d, io, _) = a50x();
    // The mix event with 6 comes first at switch-off (section 4.4.4).
    io.push_reply(h("02 0C 04 00 0A 00 06"));
    io.push_reply(h("02 0C 04 00 13 00 05"));
    quiet(&io);
    answer(&io, h("02 0C 06 00 06 09 5F 5F 00"));
    d.keepalive().unwrap();
    assert_eq!(sensor(&mut d, "headset_on"), Some(0.0));
    assert!(d.capabilities().notes.iter().any(|n| n == NOTE_OFF));
    // Settings stay readable and changeable: they are the base's (question 8).
    answer(&io, h("02 0C 03 00 0F 19"));
    d.set_option("base_light", &json!(0)).unwrap();
}

#[test]
fn the_battery_is_read_every_minute() {
    let (mut d, io, clock) = a50x();
    quiet(&io);
    d.keepalive().unwrap();
    assert!(io.writes().is_empty());
    clock.advance(BATTERY_EVERY);
    quiet(&io);
    answer(&io, h("02 0C 06 00 06 09 50 50 00"));
    d.keepalive().unwrap();
    assert_eq!(io.writes(), [h("02 0C 03 00 06 09")]);
    assert_eq!(d.battery().map(|b| b.percent), Some(0x50));
}

#[test]
fn a_silent_base_fails_the_keepalive() {
    let (mut d, io, clock) = a50x();
    clock.advance(BATTERY_EVERY);
    assert!(matches!(d.keepalive(), Err(DeviceError::Timeout)));
    // One retry, then nothing more in that batch.
    assert_eq!(io.writes().len(), 2);
}

// ---------------------------------------------------------------------------
// The allow-list (sections 6 and 11)

/// Every report section 6 lets this driver send to an A50 X with the feature
/// table of section 4.3, written out from the description's table: the
/// oracle the gate is checked against.
fn section_6(gates: &[u8]) -> HashSet<Vec<u8>> {
    let idx = |id: u16| A50X_INDEXES.iter().find(|f| f.0 == id).unwrap().1;
    let r = |index: u8, hex: &str| {
        h(&format!(
            "02 0C {:02X} 00 {index:02X} {hex}",
            2 + hex.split_whitespace().count()
        ))
    };
    let mut s = HashSet::new();
    for (id, _) in A50X_INDEXES {
        let [hi, lo] = id.to_be_bytes();
        s.insert(r(0, &format!("09 {hi:02X} {lo:02X}")));
    }
    s.insert(r(idx(INFO), "19 00"));
    s.insert(r(idx(BATTERY), "09"));
    s.insert(r(idx(SIDETONE), "09"));
    s.insert(r(idx(SIDETONE), "29"));
    for st in 0..=6 {
        s.insert(r(idx(SIDETONE), &format!("19 01 FF {st:02X}")));
    }
    s.insert(r(idx(MIX), "09"));
    s.insert(r(idx(MIX), "29"));
    s.insert(r(idx(VOLUME), "09"));
    s.insert(r(idx(VOLUME), "39"));
    s.insert(r(idx(NOISE_GATE), "19"));
    s.insert(r(idx(NOISE_GATE), "39"));
    for g in gates {
        s.insert(r(idx(NOISE_GATE), &format!("29 {g:02X}")));
    }
    s.insert(r(idx(LIGHT), "09"));
    for b in 0..=100 {
        s.insert(r(idx(LIGHT), &format!("19 {b:02X}")));
    }
    s.insert(r(idx(TONES), "09"));
    for t in 0..=2 {
        s.insert(r(idx(TONES), &format!("19 {t:02X}")));
    }
    s.insert(r(idx(SLEEP), "09"));
    for m in [0, 15, 30, 60] {
        s.insert(r(idx(SLEEP), &format!("19 3C {m:02X}")));
    }
    s.insert(r(idx(EQUALISER), "09"));
    for i in 0..=1 {
        s.insert(r(idx(EQUALISER), &format!("39 {i:02X}")));
        s.insert(r(idx(EQUALISER), &format!("19 {i:02X} 03")));
        for c in 0..=2 {
            s.insert(r(idx(EQUALISER), &format!("59 {i:02X} {c:02X}")));
        }
    }
    s.insert(r(idx(MIXER), "29"));
    s
}

/// Candidate requests: every index of the A50 X's table and some others, every
/// function and software id byte, and parameters covering every listed value
/// and their neighbours.
fn candidates() -> Vec<Vec<u8>> {
    let mut params: Vec<Vec<u8>> = vec![vec![]];
    params.extend((0..=255u8).map(|b| vec![b]));
    let some = [0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x0F, 0x1E, 0x2D, 0x3C, 0x3D, 0xFF];
    for a in some {
        for b in some {
            params.push(vec![a, b]);
        }
    }
    for st in 0..=9 {
        params.push(vec![0x01, 0xFF, st]);
        params.push(vec![0x01, 0x01, st]);
        params.push(vec![0xFF, st, 0x00]);
    }
    let mut eq = vec![0x01, 0x03, 0x00];
    eq.extend(bands(HEADPHONE_HZ, 0x16, GAMING));
    params.push(eq);
    let mut out = Vec::new();
    for index in (0x00..=0x18).chain([0x20, 0x7F, 0xFF]) {
        for f in 0..=255u8 {
            for p in &params {
                // Every function and software id byte, Candela's or not.
                let mut r = protocol::request(index, f >> 4, p);
                r[5] = f;
                out.push(r.to_vec());
            }
        }
    }
    // Every two-byte lookup.
    for n in 0..=u16::MAX {
        out.push(protocol::request(ROOT, 0, &n.to_be_bytes()).to_vec());
    }
    out
}

#[test]
fn the_gate_lets_out_exactly_section_6() {
    let (d, _io, _) = a50x();
    let gate = &d.port.gate;
    let allowed = section_6(&[0, 1, 2, 4]);
    for r in &allowed {
        assert!(gate.check(r).is_ok(), "section 6 refused: {}", protocol::hex(r));
    }
    let mut checked = 0usize;
    for r in candidates() {
        assert_eq!(
            gate.check(&r).is_ok(),
            allowed.contains(&r),
            "{}",
            protocol::hex(&r)
        );
        checked += 1;
    }
    assert!(checked > 1_000_000, "{checked}");
}

#[test]
fn section_11_is_refused() {
    let (d, _io, _) = a50x();
    let gate = &d.port.gate;
    let refused = |hex: &str| {
        let r = h(hex);
        assert!(gate.check(&r).is_err(), "{hex} went out");
    };
    // Lookups of the forbidden features: firmware update, the unknown ones,
    // the device name, crash data, Bluetooth hosts, the checksum, the feature
    // list (not used).
    for id in [
        "01 0A", "01 02", "01 01", "01 03", "03 05", "03 03", "08 05", "08 06", "08 07", "00 04",
        "00 01",
    ] {
        refused(&format!("02 0C 05 00 00 09 {id}"));
    }
    // Index 0x14 holds 0x0806 on this A50 X: never the noise gate there.
    refused("02 0C 04 00 14 29 04");
    refused("02 0C 03 00 14 19");
    // The stream-port mixer's other functions, its whole-mix write.
    refused("02 0C 03 00 0C 09");
    refused("02 0C 03 00 0C 59");
    refused("02 0C 08 00 0C 69 00 20 00 01 00 20 00");
    // The dock feature, every function.
    refused("02 0C 03 00 13 09");
    refused("02 0C 03 00 13 69");
    // Equaliser writes: slots 0 to 2, and slot 3 (left out, question 3).
    for slot in 0..=3 {
        let mut r = h(&format!("02 0C 38 00 0D 29 01 {slot:02X} 00"));
        r[9..59].copy_from_slice(&bands(HEADPHONE_HZ, 0x16, GAMING));
        assert!(gate.check(&r).is_err(), "equaliser write to slot {slot}");
    }
    // Other equaliser functions.
    refused("02 0C 03 00 0D 49");
    refused("02 0C 03 00 0D 69");
    // A one-byte sleep timer write; minutes G HUB doesn't offer.
    refused("02 0C 04 00 07 19 1E");
    refused("02 0C 05 00 07 19 3C 2D");
    // Volume set, mute, mix set.
    refused("02 0C 05 00 08 19 FF 0A");
    refused("02 0C 05 00 08 19 00 0A");
    refused("02 0C 04 00 08 29 01");
    refused("02 0C 04 00 0A 19 06");
    // Sidetone with another middle byte, or out of range.
    refused("02 0C 06 00 09 19 01 01 03");
    refused("02 0C 06 00 09 19 01 FF 09");
    // Device information other than read 1 with 0x00 (the serial number).
    refused("02 0C 03 00 04 29");
    refused("02 0C 03 00 04 09");
    // Another software id, another report, a wrong length, stray bytes after.
    refused("02 0C 03 00 06 0C");
    refused("50 0C 03 00 06 09");
    refused("02 23 03 00 06 09");
    refused("02 0C 04 00 06 09");
    refused("02 0C 03 01 06 09");
    let mut r = h("02 0C 03 00 06 09");
    r[40] = 1;
    assert!(gate.check(&r).is_err());
    assert!(gate.check(&h("02 0C 03 00 06 09")[..20]).is_err());
}

#[test]
fn a_refused_request_is_never_written() {
    let (mut d, io, _) = a50x();
    let r = d.port.ask(0x02, 0, &[]);
    assert!(matches!(r, Err(Fail::Refused(_))), "{r:?}");
    let r = d.port.ask(ROOT, 0, &[0x01, 0x0A]);
    assert!(matches!(r, Err(Fail::Refused(_))), "{r:?}");
    let r = d.port.ask(0x0D, 2, &[0x01, 0x03, 0x00]);
    assert!(matches!(r, Err(Fail::Refused(_))), "{r:?}");
    assert!(io.writes().is_empty());
}

#[test]
fn nothing_goes_out_before_the_lookup() {
    // A fresh gate knows no index: every feature request is refused.
    let gate = Gate::new(true);
    for index in 1..=0x17 {
        for f in 0..=7 {
            assert!(gate.check(&protocol::request(index, f, &[])).is_err());
        }
    }
    // The 5th generation never looks up the stream-port mixer.
    let gate = Gate::new(false);
    assert!(gate.check(&h("02 0C 05 00 00 09 08 00")).is_err());
    assert!(Gate::new(true).check(&h("02 0C 05 00 00 09 08 00")).is_ok());
}

// ---------------------------------------------------------------------------
// The interface (section 2)

/// The A50 X's published report descriptor (section 2), 39 bytes.
const A50X_DESCRIPTOR: [u8; 39] = [
    0x06, 0x32, 0xFF, 0x09, 0x74, 0xA1, 0x01, 0xA1, 0x03, 0x85, 0x02, 0x75, 0x08, 0x15, 0x00,
    0x26, 0xFF, 0x00, 0x95, 0x3F, 0x09, 0x75, 0x81, 0x02, 0x75, 0x08, 0x15, 0x00, 0x26, 0xFF,
    0x00, 0x95, 0x3F, 0x09, 0x76, 0x91, 0x02, 0xC0, 0xC0,
];

#[test]
fn only_the_vendor_collection_is_opened() {
    let fits = |d: &[u8]| protocol::collection_fits(&descriptor::parse(d).unwrap());
    assert!(fits(&A50X_DESCRIPTOR));
    // Another usage page, another usage, another report id, another size.
    let mut d = A50X_DESCRIPTOR;
    d[1] = 0xA0;
    assert!(!fits(&d));
    let mut d = A50X_DESCRIPTOR;
    d[4] = 0x01;
    assert!(!fits(&d));
    let mut d = A50X_DESCRIPTOR;
    d[10] = 0x51;
    assert!(!fits(&d));
    let mut d = A50X_DESCRIPTOR;
    d[19] = 0x13;
    d[32] = 0x13;
    assert!(!fits(&d));
    // A feature report in the collection.
    let mut d = A50X_DESCRIPTOR.to_vec();
    d.splice(37..37, [0x95, 0x3F, 0x09, 0x77, 0xB1, 0x02]);
    assert!(!fits(&d));
    // Input only.
    let mut d = A50X_DESCRIPTOR.to_vec();
    d.drain(24..37);
    assert!(!fits(&d));
}

#[test]
fn only_the_two_base_stations_are_opened() {
    for (m, e) in MODELS.iter().zip(SUPPORTED) {
        assert_eq!(model_of(VID, m.pid, e).unwrap().pid, m.pid);
        assert!(e.experimental);
        assert_eq!(e.interface, Some(8));
        assert_eq!(e.usage_page, Some(0xFF32));
        assert_eq!(e.usage, Some(0x0074));
    }
    // The 4th generation, another Logitech id, or a rule opening another id as
    // one of these: nothing.
    assert!(model_of(0x9886, 0x002C, &SUPPORTED[0]).is_err());
    assert!(model_of(VID, 0x0B18, &SUPPORTED[0]).is_err());
    assert!(model_of(VID, 0x0B0B, &SUPPORTED[0]).is_err());
}
