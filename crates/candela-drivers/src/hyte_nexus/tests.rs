//! Against the golden packets of the description's section 13 (numbered as there),
//! on a simulated hub that keeps its own clock: software mode ends 5 s after the
//! last status request, as section 7.7 says.

use super::wire::*;
use super::*;
use crate::serial_port::mock::MockSerial;
use std::sync::{Arc, Mutex};

/// `"FF CC 01 00"`, with zeros up to `len`.
fn hex(text: &str, len: usize) -> Vec<u8> {
    let mut v: Vec<u8> = text
        .split_whitespace()
        .map(|b| u8::from_str_radix(b, 16).unwrap())
        .collect();
    if v.len() < len {
        v.resize(len, 0);
    }
    v
}

const NP50_STATUS: &str = "FF CC 00 00 00 00 00 20 46 01 19 00 02 00 00 01 FF FF FF 64";
const PORT_1: &str = "FF CC 01 03 01 00 22 32 0A 00 00 00 00 00 02 01 01 14 00 00 00 00 00 01";
const Q60_STATUS: &str = "FF CC 00 00 00 20 28 20 0A 00 3C 02 02 00 01 01 FF FF FF 64";
const EMPTY: &str = "FF CC 01 00";
const DUO: &str = "FF CC 01 04 06 00 22 32 05 00 00 01";

/// A port duty message whose first blocks are `first`, the others with the first
/// one's duty for every fan they could have.
fn duties(port: u8, first: &[[u8; 9]]) -> Vec<u8> {
    let mut m = vec![0xFF, 0xCC, 0x02, port];
    let d = first.first().map_or(0, |b| b[2]);
    for n in 1..=18u8 {
        let block = first
            .iter()
            .copied()
            .find(|b| b[0] == n)
            .unwrap_or([n, 0, d, 0, 0, 0, d, d, 0]);
        m.extend(block);
    }
    m
}

struct Hub {
    status: Vec<u8>,
    ports: Vec<Vec<u8>>,
    /// Doesn't go back to its own mode.
    stuck: bool,
    silent: bool,
    /// Leaves software mode after every status.
    slips: bool,
    asked: Option<Instant>,
}

struct Rig {
    hub: Arc<Mutex<Hub>>,
    io: MockSerial,
    d: Nexus,
}

fn rig(model: Model, status: &str, ports: &[&str]) -> Rig {
    let own = hex(status, 0);
    let hub = Arc::new(Mutex::new(Hub {
        status: own.clone(),
        ports: ports.iter().map(|p| hex(p, 240)).collect(),
        stuck: false,
        silent: false,
        slips: false,
        asked: None,
    }));
    let (h, own_mode) = (hub.clone(), own[12]);
    let io = MockSerial::new(move |m, now| {
        let mut h = h.lock().unwrap();
        if h.silent {
            return vec![];
        }
        if !h.stuck && h.asked.is_some_and(|t| now - t >= Duration::from_secs(5)) {
            h.status[12] = own_mode;
        }
        if *m == STATUS {
            h.asked = Some(now);
        }
        match m {
            [0xFF, 0xDD, 0x02, ..] => vec![hex("FF DD 02 02 00 05 01", 0)],
            [0xFF, 0xCC, 0x01, 0] => {
                let r = h.status.clone();
                if h.slips {
                    h.status[12] = own_mode;
                }
                // In two pieces, as a port may deliver it.
                vec![r[..6].to_vec(), r[6..].to_vec()]
            }
            [0xFF, 0xCC, 0x01, p] => vec![h.ports[usize::from(*p) - 1].clone()],
            [0xFF, 0xCC, 0x02, 0, 1, ..] => {
                h.status[12] = 1;
                vec![]
            }
            _ => vec![],
        }
    });
    let d = Nexus::new(
        Box::new(io.clone()),
        model,
        "hyte_nexus:test".into(),
        "COM5".into(),
        None,
    )
    .unwrap();
    Rig { hub, io, d }
}

fn np50() -> Rig {
    rig(Model::Np50, NP50_STATUS, &[PORT_1, EMPTY, EMPTY])
}

fn q60() -> Rig {
    rig(Model::Q60, Q60_STATUS, &[EMPTY, DUO])
}

impl Rig {
    /// Time passes as in the service: the driver is called every 0.7 s.
    fn run(&mut self, secs: f32) -> Vec<Vec<u8>> {
        let mut all = Vec::new();
        for _ in 0..(secs / 0.7).round() as u32 {
            self.io.advance(Duration::from_millis(700));
            self.d.keepalive().unwrap();
            all.extend(self.io.take());
        }
        all
    }

    fn cooling(&self) -> Cooling {
        self.d.cooling
    }

    fn mode(&self) -> u8 {
        self.hub.lock().unwrap().status[12]
    }
}

fn cooling_messages(sent: &[Vec<u8>]) -> Vec<Vec<u8>> {
    sent.iter()
        .filter(|m| m[..3] == [0xFF, 0xCC, 0x02])
        .cloned()
        .collect()
}

#[test]
fn opening_only_reads_and_the_layout_is_what_the_hub_lists() {
    let r = np50();
    // Packets 5, 1 and 3, then the other ports.
    assert_eq!(
        r.io.take(),
        [
            hex("FF DD 02 00 00 00 00", 0),
            hex("FF CC 01 00", 0),
            hex("FF CC 01 01", 0),
            hex("FF CC 01 02", 0),
            hex("FF CC 01 03", 0),
        ]
    );
    assert_eq!(r.d.info.firmware.as_deref(), Some("2.0.5.1"));
    let zones: Vec<_> =
        r.d.zones
            .iter()
            .map(|z| (&z.name[..], z.led_count))
            .collect();
    assert_eq!(zones, [("Logo", 6), ("Port 1: LS10 (2)", 20)]);
    let channels: Vec<_> = r.d.fan_channels().into_iter().map(|c| c.id).collect();
    assert_eq!(channels, ["port1", "header"]);

    let q = q60();
    let zones: Vec<_> =
        q.d.zones
            .iter()
            .map(|z| (&z.name[..], z.led_count))
            .collect();
    assert_eq!(zones, [("Display", 42), ("Logo", 4)]);
    let channels = q.d.fan_channels();
    assert_eq!(channels[0].floor, Some(50.0));
    assert_eq!((&channels[1].id[..], channels[1].fans), ("port2", 2));
}

#[test]
fn readings_follow_the_descriptions_examples() {
    let mut r = np50();
    let fans = r.d.fan_readings();
    assert_eq!(fans[0], FanReading::new("port1", Some(1500), None));
    assert_eq!(fans[1], FanReading::new("header", Some(1200), None));
    let near = |v: f64, want: f64| (v - want).abs() < 0.6;
    let t = r.d.sensor_readings();
    assert_eq!(t[0].id, "hyte_nexus:test/probe");
    assert!(near(t[0].value, 32.0), "{t:?}");
    assert!(
        t[1].label == "Port 1 fan 1" && near(t[1].value, 32.0),
        "{t:?}"
    );

    let mut q = q60();
    assert_eq!(q.d.fan_readings()[0].rpm, Some(2500));
    let t = q.d.sensor_readings();
    assert!(near(t[0].value, 33.0) && near(t[1].value, 34.0), "{t:?}");

    // Duo: 1500 / 5; fan 2 at 1500 / 6. Trio (10.3's example): fan 2 at 1500.
    let slot = |text: &str| match parse_port(&hex(text, 240)) {
        Some(PortReply::Devices(d)) => d[0],
        other => panic!("{other:?}"),
    };
    assert_eq!(slot(DUO).speeds(), [300, 250]);
    let trio = slot("FF CC 01 05 01 32 22 32 01 64 0B 0A");
    assert_eq!(trio.speeds(), [2000, 1500, 1100]);
    // No probe, and outside the chart.
    assert_eq!(celsius(&FAN_CHART, [0, 1]), None);
    assert_eq!(celsius(&PUMP_CHART, [0, 0]), None);
    assert_eq!(celsius(&PUMP_CHART, [40, 90]), None);
    assert_eq!(rpm([0, 0]), 0);
}

#[test]
fn port_replies_end_at_the_first_slot_without_a_type() {
    // Empty slots may keep a device number (section 4.3).
    let mut r = hex(PORT_1, 240);
    r[26] = 3;
    let Some(PortReply::Devices(d)) = parse_port(&r) else {
        panic!()
    };
    assert_eq!(d.len(), 2);
    // A short reply counts when the list's end is in it; 00 00 is no list yet.
    assert_eq!(parse_port(&r[..30]), Some(PortReply::Cut));
    let Some(PortReply::Devices(d)) = parse_port(&r[..36]) else {
        panic!()
    };
    assert_eq!(d.len(), 2);
    // As many as a port can have need no end.
    let mut full = hex(&"00 00 01 03 01 00 22 32 0A 00 00 00 ".repeat(18), 0);
    full[..2].copy_from_slice(&[0xFF, 0xCC]);
    assert!(matches!(parse_port(&full), Some(PortReply::Devices(d)) if d.len() == 18));
    assert_eq!(parse_port(&full[..204]), Some(PortReply::Cut));
    assert_eq!(parse_port(&[0; 240]), Some(PortReply::NotYet));
    // Neither reply is taken for the other.
    assert_eq!(parse_port(&hex(NP50_STATUS, 0)), None);
    assert_eq!(Status::parse(&hex("FF CC 00", 240)), None);
    // A kit that reports no LEDs.
    let Some(PortReply::Devices(d)) = parse_port(&hex("FF CC 01 06", 240)) else {
        panic!()
    };
    assert_eq!(d[0].leds, 40);
}

#[test]
fn colours_go_out_as_one_frame_for_each_of_four_channels() {
    let mut r = np50();
    r.d.start().unwrap();
    r.io.take();
    r.d.write_frame(&[Rgb::new(255, 0, 0); 26]).unwrap();
    let sent = r.io.take();
    let frames: Vec<_> = sent.iter().filter(|m| m[1] == 0xEE).collect();
    // Packet 10: channel 1, 26 red LEDs, padded; packet 11: the empty channel 4.
    let mut red = hex("FF EE 01 01 01 68 00", 0);
    for _ in 0..26 {
        red.extend([0x00, 0xFF, 0x00]);
    }
    red.resize(90, 0);
    assert_eq!(*frames[0], red);
    assert_eq!(*frames[3], hex("FF EE 01 04 01 68 00", 90));
    assert_eq!(frames.len(), 4);
    // The NP50 never gets the coolers' lighting switch, not even at stop.
    r.d.stop().unwrap();
    assert!(r.io.take().is_empty());

    // An unchanged picture isn't sent again at once, but within a second.
    r.d.start().unwrap();
    r.d.write_frame(&[Rgb::BLACK; 26]).unwrap();
    r.io.take();
    r.d.write_frame(&[Rgb::BLACK; 26]).unwrap();
    assert!(r.io.take().is_empty());
    assert_eq!(r.run(0.7).iter().filter(|m| m[1] == 0xEE).count(), 4);
}

#[test]
fn a_coolers_lighting_is_taken_first_and_given_back() {
    let mut r = q60();
    r.d.start().unwrap();
    r.io.take();
    let mut frame = vec![Rgb::new(0, 255, 0); 42];
    frame.extend([Rgb::new(0x80, 0x80, 0x80); 4]);
    r.d.write_frame(&frame).unwrap();
    let sent: Vec<_> = r.io.take().into_iter().filter(|m| m[1] != 0xCC).collect();
    // Packet 15, then 18 (133 bytes) and 17.
    assert_eq!(sent[0], hex("FF DD 03 00", 0));
    assert_eq!(sent[1], hex("FF EE 01 01 01 68 00", 90));
    let mut green = hex("FF EE 01 03 01 68 00", 0);
    for _ in 0..42 {
        green.extend([0xFF, 0x00, 0x00]);
    }
    assert_eq!(sent[3], green);
    assert_eq!(green.len(), 133);
    let mut grey = hex("FF EE 01 04 01 68 00", 0);
    grey.extend([0x80; 12]);
    grey.resize(90, 0);
    assert_eq!(sent[4], grey);
    assert_eq!(sent.len(), 5);
    r.d.stop().unwrap();
    assert_eq!(r.io.take(), [hex("FF DD 03 01", 0)]);
}

#[test]
fn an_np50_is_taken_over_only_once_every_fan_has_a_mode() {
    let mut r = np50();
    r.d.start().unwrap();
    r.io.take();
    r.d.set_fan("port1", FanSet::Duty(50.0)).unwrap();
    assert!(cooling_messages(&r.io.take()).is_empty());
    assert_eq!(r.cooling(), Cooling::Hub);
    let w = r.d.warning().unwrap();
    assert!(w.contains("4-pin header") && !w.contains("Port 1"), "{w}");

    r.d.set_fan("header", FanSet::Duty(60.0)).unwrap();
    // Packets 1, 6 and 8, with port 1's duties between: the FP12 at 50 %, as the
    // slots without a fan, which the hub ignores.
    assert_eq!(
        r.io.take(),
        [
            hex("FF CC 01 00", 0),
            hex("FF CC 02 00 01 3C 00 00 00 01 01 FF FF FF 64", 0),
            duties(1, &[[1, 0, 50, 0, 0, 0, 0, 0, 0]]),
            hex("FF CC 02 00 00 3C 00 00 00 00 00 00", 0),
        ]
    );
    assert_eq!(r.d.warning(), None);
    assert_eq!(
        r.d.fan_readings()[0],
        FanReading::new("port1", Some(1500), Some(50.0))
    );
    // The same duties say nothing; every 3 s they go out again, without the mode.
    r.d.set_fan("port1", FanSet::Duty(50.0)).unwrap();
    assert!(r.io.take().is_empty());
    let again = cooling_messages(&r.run(3.5));
    assert_eq!(again.len(), 2);
    assert!(again.iter().all(|m| m[3] != 0 || m[4] == 0), "{again:02x?}");
}

#[test]
fn golden_messages_of_the_old_firmware_and_two_fans() {
    // Packet 7: 14-byte firmware gets the 12-byte form.
    let old = Status::parse(&hex(NP50_STATUS, 0)[..14]).unwrap();
    assert_eq!(
        control(Model::Np50, SOFTWARE, 0, &old),
        hex("FF CC 02 00 01 00 00 00 00 00 00 00", 0)
    );
    // Packet 9: devices 1 and 2 at 50 %. Its other blocks are 0 there, and ignored.
    let two = hex("FF CC 01 03 00 00 00 00 00 00 00 00 00 00 02 03", 240);
    let Some(PortReply::Devices(d)) = parse_port(&two) else {
        panic!()
    };
    let want = duties(
        1,
        &[[1, 0, 50, 0, 0, 0, 0, 0, 0], [2, 0, 50, 0, 0, 0, 0, 0, 0]],
    );
    assert_eq!(want.len(), 166);
    assert_eq!(port_duties(1, &d, 50), want);
    // All-zero animation bytes: brightness 100 (section 4.4).
    let mut blank = hex(NP50_STATUS, 0);
    blank[15..].fill(0);
    let m = control(Model::Np50, SOFTWARE, 60, &Status::parse(&blank).unwrap());
    assert_eq!(m, hex("FF CC 02 00 01 3C 00 00 00 01 00 00 00 00 64", 0));
}

/// Question 29: on the NP50 a brightness of 0 goes out as 100, whatever the type and
/// colour are; a cooler gets the five bytes as its status gave them, zeros too. Until
/// the third check both went by all five bytes being zero.
#[test]
fn the_brightness_byte_is_as_ns_has_it_on_each_device() {
    let with = |status: &str, animation: [u8; 5]| {
        let mut s = hex(status, 0);
        s[15..].copy_from_slice(&animation);
        Status::parse(&s).unwrap()
    };
    // An NP50 that reports an animation with brightness 0.
    let np50 = with(NP50_STATUS, [1, 0xFF, 0, 0, 0]);
    let m = control(Model::Np50, SOFTWARE, 60, &np50);
    assert_eq!(m, hex("FF CC 02 00 01 3C 00 00 00 01 01 FF 00 00 64", 0));
    let np50 = with(NP50_STATUS, [1, 0xFF, 0, 0, 40]);
    assert_eq!(control(Model::Np50, SOFTWARE, 60, &np50)[14], 40);
    // A cooler that reports five zeros, and one with an animation at brightness 0.
    for animation in [[0; 5], [1, 0xFF, 0xFF, 0xFF, 0]] {
        let q60 = with(Q60_STATUS, animation);
        for mode in [KEEP, SOFTWARE] {
            let m = control(Model::Q60, mode, 0x2D, &q60);
            assert_eq!(m[10..], animation, "{animation:02x?}");
            assert!(allowed(Model::Q60, false, &m));
        }
    }
}

/// Question 28: the NP50 gets the firmware request with four zeros, a cooler the bare
/// three bytes, and neither the other's.
#[test]
fn a_cooler_asks_for_its_firmware_in_three_bytes() {
    let q = q60();
    assert_eq!(q.io.take()[0], hex("FF DD 02", 0));
    assert_eq!(q.d.info.firmware.as_deref(), Some("2.0.5.1"));
    let long = hex("FF DD 02 00 00 00 00", 0);
    let short = hex("FF DD 02", 0);
    assert!(allowed(Model::Np50, false, &long) && !allowed(Model::Np50, false, &short));
    assert!(allowed(Model::Q60, true, &short) && !allowed(Model::Q60, true, &long));
    for other in ["FF DD 02 00", "FF DD 02 00 00 00 00 00", "FF DD 02 01 00 00 00"] {
        for model in [Model::Np50, Model::Q60] {
            assert!(!allowed(model, true, &hex(other, 0)), "{other}");
        }
    }
}

/// Question 26: the THICC Q80 is named and not opened, and the allow-list lets nothing
/// go to it, not even what the Q60 may get.
#[test]
fn the_thicc_q80_is_not_opened() {
    assert_eq!(not_driven(Model::Q80), Some("no public driver was tried on it"));
    assert_eq!(not_driven(Model::Np50), None);
    assert_eq!(not_driven(Model::Q60), None);
    assert!(SUPPORTED.iter().any(|e| e.pid == Some(0x0403)));
    let status = Status::parse(&hex(Q60_STATUS, 0)).unwrap();
    let mut q60: Vec<Vec<u8>> = vec![
        STATUS.to_vec(),
        port_list(1).to_vec(),
        port_list(2).to_vec(),
        firmware(Model::Q60).to_vec(),
        firmware(Model::Np50).to_vec(),
        SECOND_PUMP.to_vec(),
        LIGHTS_TAKE.to_vec(),
        LIGHTS_GIVE.to_vec(),
        control(Model::Q60, SOFTWARE, 45, &status),
        control(Model::Q60, KEEP, 100, &status),
        port_duties(1, &[], 50),
        colours(1, &[Rgb::new(1, 2, 3); 10]),
    ];
    assert!(q60[..4].iter().chain(&q60[5..]).all(|m| allowed(Model::Q60, true, m)));
    q60.push(hex("FF CC 02 00 01 3C 00 00 00 00 00 00", 0));
    for m in &q60 {
        assert!(!allowed(Model::Q80, true, m), "{m:02x?}");
        assert!(!allowed(Model::Q80, false, m), "{m:02x?}");
    }
}

#[test]
fn a_cooler_gets_the_mode_once_then_the_pump_and_both_radiator_fans() {
    let mut r = q60();
    r.d.start().unwrap();
    r.io.take();
    r.d.set_fan("pump", FanSet::Duty(60.0)).unwrap();
    r.d.set_fan("port2", FanSet::Duty(55.0)).unwrap();
    // Packets 14 (value 45, turbo and animation copied) and 16.
    let duo = duties(2, &[[1, 0, 0x37, 0, 0, 0, 0x37, 0, 0]]);
    assert_eq!(
        cooling_messages(&r.io.take()),
        [
            hex("FF CC 02 00 01 2D 00 00 00 01 01 FF FF FF 64", 0),
            hex("FF CC 02 00 00 2D 00 00 00 01 01 FF FF FF 64", 0),
            duo,
        ]
    );
    // While the status shows software mode, mode 01 (which resets the pump) isn't
    // sent again.
    let later = cooling_messages(&r.run(12.0));
    assert!(later.len() >= 4);
    assert!(later.iter().all(|m| m[3] != 0 || m[4] == KEEP));
}

#[test]
fn the_pump_never_gets_less_than_its_floor() {
    let mut r = q60();
    r.d.start().unwrap();
    r.d.set_fan("port2", FanSet::Duty(0.0)).unwrap();
    for (duty, value) in [
        (0.0, 35),
        (-5.0, 35),
        (50.0, 35),
        // Turbo is off: the app's limits, but full speed is full speed.
        (90.0, 55),
        (100.0, 100),
        (f32::NAN, 100),
    ] {
        r.io.take();
        r.d.wanted.remove("pump");
        r.d.set_fan("pump", FanSet::Duty(duty)).unwrap();
        for m in cooling_messages(&r.io.take()) {
            if m[3] == 0 {
                assert_eq!(m[5], value, "{duty}");
            } else {
                assert_eq!((m[6], m[10]), (20, 20));
            }
        }
        assert_eq!(r.d.main_value(), value);
    }
    r.d.set_fan("port2", FanSet::Duty(95.0)).unwrap();
    assert_eq!(r.d.port_duty(2), 70);
    r.d.set_fan("port2", FanSet::Duty(100.0)).unwrap();
    assert_eq!(r.d.port_duty(2), 100);
    // What is shown is what goes out, and why.
    r.d.set_fan("port2", FanSet::Duty(90.0)).unwrap();
    r.d.set_fan("pump", FanSet::Duty(90.0)).unwrap();
    let shown = |r: &mut Rig, ch: &str| r.d.fan_readings().into_iter().find(|f| f.channel == ch).and_then(|f| f.duty);
    assert_eq!(shown(&mut r, "port2"), Some(70.0));
    let pump = shown(&mut r, "pump").unwrap();
    assert!(pump < 90.0 && pump_value(pump as u8) <= 55, "{pump}");
    assert!(r.d.capabilities().notes.iter().any(|n| n == NOTE_TURBO_OFF));
    // With turbo on, nothing is capped.
    r.d.status.as_mut().unwrap().extra.as_mut().unwrap().turbo = 0;
    r.d.set_fan("pump", FanSet::Duty(90.0)).unwrap();
    assert_eq!(r.d.main_value(), 81);
    assert_eq!(shown(&mut r, "pump"), Some(90.0));
    assert!(!r.d.capabilities().notes.iter().any(|n| n == NOTE_TURBO_OFF));
    assert!((0..=255).all(|d| pump_value(d) >= PUMP_VALUE_MIN));
}

#[test]
fn handing_back_is_a_silence_after_which_the_hub_runs_itself() {
    let mut r = q60();
    r.d.start().unwrap();
    r.d.write_frame(&[Rgb::WHITE; 46]).unwrap();
    r.d.set_fan("pump", FanSet::Duty(60.0)).unwrap();
    r.d.set_fan("port2", FanSet::Duty(55.0)).unwrap();
    r.run(2.0);
    assert_eq!(r.mode(), 1);

    r.d.set_fan("pump", FanSet::Release).unwrap();
    assert_eq!(r.cooling(), Cooling::Hub);
    // Nothing at all for more than 5 s, new pictures included.
    assert!(r.run(4.2).is_empty());
    r.d.write_frame(&[Rgb::BLACK; 46]).unwrap();
    assert!(r.run(0.7).is_empty());
    let after = r.run(2.0);
    assert_eq!(after[0], STATUS);
    assert!(cooling_messages(&after).is_empty());
    assert!(after.contains(&LIGHTS_TAKE.to_vec()));
    assert_eq!(r.mode(), 2);
    // The other channel is still set every second: the hub keeps its cooling.
    r.d.set_fan("port2", FanSet::Duty(55.0)).unwrap();
    assert!(r.d.warning().unwrap().contains("Pump"));
    // A mode for the pump again takes it over again.
    r.d.set_fan("pump", FanSet::Duty(70.0)).unwrap();
    assert_eq!(r.cooling(), Cooling::Candela);
    assert_eq!(r.mode(), 1);
}

#[test]
fn a_hub_that_stays_in_software_mode_runs_at_full_speed() {
    let mut r = q60();
    r.d.start().unwrap();
    r.d.set_fan("pump", FanSet::Duty(50.0)).unwrap();
    r.d.set_fan("port2", FanSet::Duty(30.0)).unwrap();
    r.hub.lock().unwrap().stuck = true;
    r.io.take();
    r.d.set_fan("pump", FanSet::Hardware).unwrap();
    r.d.set_fan("port2", FanSet::Hardware).unwrap();
    let sent = cooling_messages(&r.run(9.0));
    assert_eq!(
        sent[0],
        hex("FF CC 02 00 00 64 00 00 00 01 01 FF FF FF 64", 0)
    );
    assert_eq!((sent[1][6], sent[1][10]), (100, 100));
    assert!(r.d.warning().unwrap().contains("full speed"));
    // Asked every second to hand back what it doesn't drive: no new silence.
    r.d.set_fan("pump", FanSet::Hardware).unwrap();
    assert!(!r.run(1.5).is_empty());
}

#[test]
fn a_hub_found_in_software_mode_is_let_go_first() {
    // Its duties may be a crashed program's: no status request keeps them alive.
    let mut r = q60();
    r.hub.lock().unwrap().status[12] = 1;
    r.d.start().unwrap();
    r.io.take();
    r.d.write_frame(&[Rgb::WHITE; 46]).unwrap();
    assert!(r.io.take().is_empty());
    r.run(6.3);
    assert_eq!(r.mode(), 2);
    assert_eq!(r.cooling(), Cooling::Hub);
    // Also when it shows only later.
    r.hub.lock().unwrap().status[12] = 1;
    let sent = r.run(5.6);
    assert_eq!(sent.iter().filter(|m| **m == STATUS).count(), 1);
    r.run(1.4);
    assert_eq!((r.mode(), r.cooling()), (2, Cooling::Hub));
    // Duties for everything end the silence at once.
    r.hub.lock().unwrap().status[12] = 1;
    r.d.start().unwrap();
    r.d.set_fan("pump", FanSet::Duty(60.0)).unwrap();
    r.io.take();
    r.d.set_fan("port2", FanSet::Duty(55.0)).unwrap();
    let sent = cooling_messages(&r.io.take());
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[0][4], KEEP);
}

#[test]
fn stopping_says_nothing_more_so_the_hub_falls_back() {
    let mut r = q60();
    r.d.start().unwrap();
    r.d.write_frame(&[Rgb::WHITE; 46]).unwrap();
    r.d.set_fan("pump", FanSet::Duty(60.0)).unwrap();
    r.d.set_fan("port2", FanSet::Duty(55.0)).unwrap();
    r.io.take();
    // As the service lets go: the exit setting and a release per channel, then stop.
    r.d.set_fan("pump", FanSet::Release).unwrap();
    r.d.set_fan("port2", FanSet::Release).unwrap();
    r.d.stop().unwrap();
    assert_eq!(r.io.take(), [LIGHTS_GIVE.to_vec()]);
    r.d.set_fan("pump", FanSet::Duty(60.0)).unwrap();
    assert!(r.run(8.0).is_empty());
    // After a wake everything goes out again.
    r.d.start().unwrap();
    r.d.write_frame(&[Rgb::WHITE; 46]).unwrap();
    assert!(r.io.take().contains(&LIGHTS_TAKE.to_vec()));
}

#[test]
fn duties_that_did_not_go_out_come_before_the_next_status_request() {
    let mut r = np50();
    r.d.start().unwrap();
    r.d.set_fan("port1", FanSet::Duty(50.0)).unwrap();
    r.d.set_fan("header", FanSet::Duty(50.0)).unwrap();
    r.io.take();
    r.io.fail_writes(1);
    assert!(r.d.set_fan("port1", FanSet::Duty(100.0)).is_err());
    r.io.advance(Duration::from_millis(1500));
    r.d.keepalive().unwrap();
    let sent = r.io.take();
    assert_eq!((sent[0][3], sent[0][6]), (1, 100));
    assert!(sent.contains(&STATUS.to_vec()));
    // Writes that keep failing end in an error that reopens the device.
    r.io.fail_writes(10);
    let mut last = Ok(());
    for _ in 0..5 {
        r.io.advance(Duration::from_secs(4));
        last = r.d.keepalive();
    }
    assert!(matches!(last, Err(DeviceError::Disconnected)), "{last:?}");
}

#[test]
fn a_hub_that_leaves_software_mode_is_taken_over_again() {
    let mut r = np50();
    r.d.start().unwrap();
    r.hub.lock().unwrap().slips = true;
    let takes = |sent: &[Vec<u8>]| {
        let mode = |m: &&Vec<u8>| m[2] == 0x02 && m[3] == 0 && m[4] == SOFTWARE;
        cooling_messages(sent).iter().filter(mode).count()
    };
    r.d.set_fan("port1", FanSet::Duty(50.0)).unwrap();
    r.d.set_fan("header", FanSet::Duty(50.0)).unwrap();
    r.io.take();
    let sent = r.run(20.0);
    assert!(takes(&sent) >= 5, "{sent:02x?}");
    assert!(r.d.warning().unwrap().contains("keeps leaving"));
    r.hub.lock().unwrap().slips = false;
    r.run(15.0);
    assert_eq!(r.d.warning(), None);
}

#[test]
fn a_silent_hub_is_opened_afresh_and_late_replies_do_not_count() {
    let mut r = np50();
    r.d.start().unwrap();
    r.hub.lock().unwrap().silent = true;
    let mut result = Ok(());
    let mut tries = 0;
    while result.is_ok() && tries < 20 {
        r.io.advance(Duration::from_millis(700));
        result = r.d.keepalive();
        tries += 1;
    }
    assert!(matches!(result, Err(DeviceError::Disconnected)));
    assert!(tries <= 6, "{tries}");
    assert!(r.d.lost_because().is_some());

    // A late status isn't taken for a port's list, nor the other way round.
    let mut r = np50();
    r.io.push(&hex(NP50_STATUS, 0));
    r.d.link.unsettled = true;
    r.hub.lock().unwrap().silent = true;
    assert_eq!(r.d.link.port(1).unwrap(), None);
    assert!(r.d.link.unsettled);
}

#[test]
fn a_changed_list_counts_once_it_was_read_twice() {
    // A strip more: the device is opened again with the new lights.
    let mut r = np50();
    r.d.start().unwrap();
    r.d.keepalive().unwrap();
    r.hub.lock().unwrap().ports[1] = hex("FF CC 01 02 01 3E", 240);
    r.io.advance(Duration::from_millis(1100));
    r.d.keepalive().unwrap();
    r.io.advance(Duration::from_millis(1100));
    assert!(matches!(r.d.keepalive(), Err(DeviceError::Disconnected)));
    assert!(r.d.lost_because().unwrap().contains("lights"));

    // A fan on a port without a mode: the hub gets its cooling back.
    let mut r = np50();
    r.d.start().unwrap();
    r.d.set_fan("port1", FanSet::Duty(50.0)).unwrap();
    r.d.set_fan("header", FanSet::Duty(50.0)).unwrap();
    r.hub.lock().unwrap().ports[2] = hex("FF CC 01 03 01 00 22 32 0A 00", 240);
    r.run(3.0);
    assert_eq!(r.cooling(), Cooling::Hub);
    assert!(r.d.warning().unwrap().contains("Port 3"));

    // One list that differs once changes nothing.
    let mut r = np50();
    r.d.start().unwrap();
    r.d.keepalive().unwrap();
    r.hub.lock().unwrap().ports[0] = hex(EMPTY, 240);
    r.io.advance(Duration::from_millis(1100));
    r.d.keepalive().unwrap();
    r.hub.lock().unwrap().ports[0] = hex(PORT_1, 240);
    r.run(3.0);
    assert_eq!(r.d.fan_channels().len(), 2);
}

#[test]
fn something_else_on_the_port_is_left_alone() {
    for reply in ["", "FF CC 05 01", "4F 4B 0D 0A"] {
        let bytes = hex(reply, 0);
        let io = MockSerial::new(move |_, _| vec![bytes.clone()]);
        let r = Nexus::new(
            Box::new(io.clone()),
            Model::Np50,
            "x".into(),
            "COM5".into(),
            None,
        );
        assert!(r.is_err());
        // Only the questions of section 7.1 went out.
        assert!(io.take().iter().all(|m| m == firmware(Model::Np50) || *m == STATUS));
    }
}

#[test]
fn nothing_forbidden_can_be_sent() {
    let status = Status::parse(&hex(Q60_STATUS, 0)).unwrap();
    // Section 11, row by row, and pump values below 31.
    let mut forbidden: Vec<Vec<u8>> = [
        "FF CC 03 00 02 1E 00 00 00 00 00 00 00 00 00 00 00 01",
        "FF CC 03 00 50 01",
        "FF CC 04 00",
        "FF CC 05 00",
        "FF CC 05 01",
        "FF CC 06",
        "FF CC 06 01",
        "FF CC 07 00",
        "FF CC 0A 00",
        "FF CC 0C 01 FF FF FF 64 01",
        "FF CC 0D",
        "FF CC 02 00 02 3C 00 00 00 00 00 00",
        "FF CC 02 00 03 3C 00 00 00 00 00 00",
        "FF CC 02 00 04 3C 00 00 00 00 00 00",
        "FF CC 02 00 01 3C 01 05 DC 00 00 00",
        "FF DC 06 09 01 00 DD",
        "FF DC 07 00 00",
        "FF DC 02",
        "FF DC 05 01",
        "FF AA 09 08 07 06 05",
        "FF AA BB 02",
        "FF CC 01 04",
        "FF EE 02 01 00 32 00",
        "FF EE 03 01 00 32 00",
        "00",
        "",
    ]
    .iter()
    .map(|t| hex(t, 0))
    .collect();
    forbidden.push(duties(1, &[[1, 0, 50, 1, 5, 0xDC, 0, 0, 0]]));
    forbidden.push(duties(1, &[[1, 0, 10, 0, 0, 0, 0, 0, 0]]));
    forbidden.push(duties(4, &[]));
    for model in [Model::Np50, Model::Q60, Model::Q80] {
        for m in &forbidden {
            assert!(!allowed(model, true, m), "{model:?} {m:02x?}");
        }
    }
    for value in 0..PUMP_VALUE_MIN {
        for mode in [KEEP, SOFTWARE] {
            assert!(!allowed(
                Model::Q60,
                true,
                &control(Model::Q60, mode, value, &status)
            ));
        }
    }
    // Per device: the lighting switch and the second pump.
    assert!(!allowed(Model::Np50, true, &LIGHTS_TAKE));
    assert!(!allowed(Model::Np50, true, &LIGHTS_GIVE));
    assert!(!allowed(Model::Np50, true, &SECOND_PUMP));
    assert!(!allowed(Model::Q60, false, &SECOND_PUMP));
    assert!(allowed(Model::Q60, true, &SECOND_PUMP));
    assert!(!allowed(Model::Q80, true, &SECOND_PUMP));
    // Every first three bytes but those of section 6 are refused, whatever follows.
    let families = [
        [0xFF, 0xCC, 0x01],
        [0xFF, 0xCC, 0x02],
        [0xFF, 0xCC, 0x09],
        [0xFF, 0xDD, 0x02],
        [0xFF, 0xDD, 0x03],
        [0xFF, 0xEE, 0x01],
    ];
    for family in 0..=255u8 {
        for op in 0..=255u8 {
            if families.contains(&[0xFF, family, op]) {
                continue;
            }
            for len in [3, 4, 7, 12, 15, 18, 90, 166] {
                let mut m = vec![0; len];
                m[..3].copy_from_slice(&[0xFF, family, op]);
                assert!(!allowed(Model::Q60, true, &m), "{m:02x?}");
            }
        }
    }
}

#[test]
fn the_ids_are_the_descriptions_and_no_others() {
    let pids: Vec<_> = SUPPORTED.iter().map(|e| e.pid.unwrap()).collect();
    assert_eq!(pids, [0x0901, 0x0400, 0x0403]);
    assert!(SUPPORTED.iter().all(|e| e.vid == 0x3402 && e.experimental));
    for pid in [0x0904, 0x0900, 0x0A00, 0x0600, 0x0300, 0x0B00, 0x0C00] {
        assert_eq!(Model::of(pid), None);
    }
}

/// A fan that isn't on the list, or of a type nobody knows, isn't stopped.
#[test]
fn no_slot_of_a_port_gets_0() {
    let m = port_duties(1, &[], 40);
    assert!(m[4..].chunks(9).all(|b| [b[2], b[6], b[7]] == [40; 3]));
    assert!(allowed(Model::Np50, false, &m));
    let mut stopped = m;
    stopped[4 + 5 * 9 + 2] = 0;
    assert!(!allowed(Model::Np50, false, &stopped));
}

#[test]
fn a_device_of_an_unknown_type_needs_a_mode_too() {
    let mut r = rig(Model::Np50, NP50_STATUS, &[PORT_1, "FF CC 01 09", EMPTY]);
    r.d.start().unwrap();
    r.d.set_fan("port1", FanSet::Duty(50.0)).unwrap();
    r.d.set_fan("header", FanSet::Duty(50.0)).unwrap();
    assert_eq!(r.cooling(), Cooling::Hub);
    assert!(r.d.warning().unwrap().contains("Port 2"));
    r.io.take();
    r.d.set_fan("port2", FanSet::Duty(60.0)).unwrap();
    assert_eq!(r.cooling(), Cooling::Candela);
    let sent = cooling_messages(&r.io.take());
    assert!(sent.contains(&duties(2, &[[1, 0, 60, 0, 0, 0, 60, 60, 0]])));
    let port2 = &r.d.fan_channels()[1];
    assert_eq!((&port2.id[..], port2.fans), ("port2", 0));
}

#[test]
fn a_list_that_was_cut_off_does_not_count() {
    let mut r = np50();
    r.d.start().unwrap();
    r.d.set_fan("port1", FanSet::Duty(50.0)).unwrap();
    r.d.set_fan("header", FanSet::Duty(50.0)).unwrap();
    {
        let mut h = r.hub.lock().unwrap();
        h.ports[0].truncate(24);
        h.ports[0][3] = 0x02;
        h.ports[2] = hex("FF CC 01 03 01 00 22 32 0A 00", 240);
    }
    r.run(4.0);
    // The list from before stays, and the ports after it are still read.
    assert_eq!(r.d.chains[0].devices().len(), 2);
    assert_eq!(r.d.chains[0].fans(), 1);
    assert!(r.d.warning().unwrap().contains("Port 3"));

    // At the opening: what hangs on the port isn't known, so nothing is taken over.
    let short = hex(PORT_1, 0);
    let status = hex(NP50_STATUS, 0);
    let io = MockSerial::new(move |m, _| match m {
        [0xFF, 0xDD, ..] => vec![hex("FF DD 02 02 00 05 01", 0)],
        [0xFF, 0xCC, 0x01, 0] => vec![status.clone()],
        [0xFF, 0xCC, 0x01, 1] => vec![short.clone()],
        [0xFF, 0xCC, 0x01, _] => vec![hex(EMPTY, 240)],
        _ => vec![],
    });
    let mut d = Nexus::new(
        Box::new(io.clone()),
        Model::Np50,
        "x".into(),
        "COM5".into(),
        None,
    )
    .unwrap();
    d.start().unwrap();
    d.set_fan("header", FanSet::Duty(50.0)).unwrap();
    assert_eq!(d.cooling, Cooling::Hub);
    assert!(d.warning().unwrap().contains("hasn't listed"));
    assert!(cooling_messages(&io.take()).is_empty());
}
