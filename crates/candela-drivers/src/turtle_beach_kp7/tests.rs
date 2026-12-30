//! The KP7 against section 13's golden packets.

use super::*;
use crate::hid_lamparray::descriptor;
use crate::hid_util::MockIo;
use crate::logitech_interface::fixtures::collection;
use std::collections::BTreeSet;

const RED: Rgb = Rgb::new(255, 0, 0);
const GREEN: Rgb = Rgb::new(0, 255, 0);

fn info() -> DeviceInfo {
    DeviceInfo {
        id: "turtle_beach_kp7:test".into(),
        name: SUPPORTED[0].name.into(),
        vendor: SUPPORTED[0].vendor.into(),
        kind: DeviceKind::Keyboard,
        driver: DRIVER.into(),
        location: String::new(),
        serial: None,
        firmware: None,
        product: None,
    }
}

fn keypad() -> (MockIo, Kp7<MockIo>) {
    let io = MockIo::new();
    let port = Port {
        colours: io.clone(),
        switch: None,
    };
    (io, Kp7::new(port, info()))
}

/// `head`, then each part repeated.
fn packet(head: &[u8], parts: &[(&[u8], usize)]) -> Vec<u8> {
    let mut out = head.to_vec();
    for (part, times) in parts {
        out.extend(part.repeat(*times));
    }
    assert_eq!(out.len(), 64);
    out
}

#[test]
fn golden_packets() {
    let (io, mut d) = keypad();
    d.start().unwrap();
    // 1: the switch, once.
    assert_eq!(io.features(), [vec![0x0E, 0x00, 0x01, 0x00, 0x00]]);
    assert!(io.writes().is_empty());
    // 2 and 3: everything red.
    d.write_frame(&[RED; SLOTS]).unwrap();
    assert_eq!(
        io.writes(),
        [
            packet(&[0xEF, 0x00], &[(&[0xFF, 0, 0], 20), (&[0xFF, 0], 1)]),
            packet(&[0xEF, 0x01, 0x00], &[(&[0xFF, 0, 0], 12), (&[0], 25)]),
        ]
    );
    io.clear();
    // 4: only Space, green.
    let mut colors = [Rgb::BLACK; SLOTS];
    colors[KEYS.iter().position(|k| k.0 == "Space").unwrap()] = GREEN;
    d.write_frame(&colors).unwrap();
    assert_eq!(
        io.writes(),
        [
            packet(&[0xEF, 0x00], &[(&[0], 62)]),
            packet(&[0xEF, 0x01], &[(&[0], 17), (&[0xFF], 1), (&[0], 44)]),
        ]
    );
    assert!(io.features().is_empty(), "no second switch");
}

#[test]
fn a_still_frame_goes_out_again_and_a_pause_brings_the_switch_back() {
    let (io, mut d) = keypad();
    d.start().unwrap();
    d.keepalive().unwrap();
    assert!(io.writes().is_empty(), "no frame yet, nothing to repeat");
    d.write_frame(&[RED; SLOTS]).unwrap();
    let frame = io.writes();
    io.clear();
    d.keepalive().unwrap();
    assert_eq!(io.writes(), frame);
    assert!(io.features().is_empty());
    // The keypad may be back at its own lighting: the switch, then the frame.
    d.sent = Instant::now().checked_sub(GAP * 2);
    io.clear();
    d.keepalive().unwrap();
    let order: Vec<bool> = io.sequence().iter().map(|s| s.0).collect();
    assert_eq!(order, [true, false, false]);
    // Stopping says nothing; a start begins afresh.
    io.clear();
    d.stop().unwrap();
    d.keepalive().unwrap();
    assert!(io.sequence().is_empty());
    d.start().unwrap();
    assert_eq!(io.features().len(), 1);
    let caps = d.capabilities();
    assert_eq!(caps.keepalive_ms, Some(50));
    assert!(!d.sleep_lighting().any());
    assert!(d.write_frame(&[RED; 5]).is_err());
}

#[test]
fn the_switch_goes_to_its_own_collection_where_it_has_one() {
    let (colours, switch) = (MockIo::new(), MockIo::new());
    let port = Port {
        colours: colours.clone(),
        switch: Some(switch.clone()),
    };
    let mut d = Kp7::new(port, info());
    d.start().unwrap();
    d.write_frame(&[RED; SLOTS]).unwrap();
    assert_eq!((switch.features().len(), switch.writes().len()), (1, 0));
    assert_eq!((colours.features().len(), colours.writes().len()), (0, 2));
}

/// Section 11: nothing but the three messages.
#[test]
fn nothing_else_can_go_out() {
    let mut port = Port {
        colours: MockIo::new(),
        switch: None,
    };
    for id in 0..=255u8 {
        for len in [1, 5, 8, 26, 64, 65] {
            let mut r = vec![0u8; len];
            r[0] = id;
            assert!(port.send(Out::Feature(&r)).is_err(), "feature {id:02X}");
            let page = id == 0xEF && len == 64;
            assert_eq!(
                port.send(Out::Output(&r)).is_ok(),
                page,
                "output {id:02X} {len}"
            );
        }
    }
    // The switch in any other form, the ROCCAT boards' too.
    for r in [[0x0E, 5, 1, 0, 0], [0x0E, 0, 0, 0, 0], [0x0E, 0, 1, 0, 1]] {
        assert!(port.send(Out::Feature(&r)).is_err());
    }
    assert!(port.send(Out::Output(&wire::SWITCH)).is_err());
    // Another page, and colours past the last slot.
    let mut r = [0u8; 64];
    r[0] = 0xEF;
    r[1] = 2;
    assert!(port.send(Out::Output(&r)).is_err());
    r[1] = 1;
    r[39] = 1;
    assert!(port.send(Out::Output(&r)).is_err());
    r[39] = 0;
    r[38] = 1;
    assert!(port.send(Out::Output(&r)).is_ok());
}

#[test]
fn every_slot_has_one_light() {
    let all: BTreeSet<u8> = slots().collect();
    assert_eq!(slots().count(), SLOTS);
    assert_eq!(all, (0..SLOTS as u8).collect());
    let cells: BTreeSet<_> = KEYS.iter().map(|k| (k.1, k.2)).collect();
    assert_eq!(cells.len(), KEYS.len());
    let zones = zones();
    assert_eq!(zones.iter().map(|z| z.led_count).sum::<usize>(), SLOTS);
    assert!(zones.iter().all(|z| z.led_names.len() == z.led_count));
}

#[test]
fn collections_are_told_apart_by_their_reports() {
    let colours = collection(0xFF00, 1, &[(0xEF, 0, 63)]);
    assert_eq!(
        takes(&descriptor::parse(&colours).unwrap()),
        Takes {
            colours: true,
            switch: false
        }
    );
    // An output report 0E isn't the switch, and a short EF isn't the colours.
    let other = collection(0xFF00, 1, &[(0x0E, 0, 4), (0xEF, 0, 20)]);
    assert_eq!(
        takes(&descriptor::parse(&other).unwrap()),
        Takes {
            colours: false,
            switch: false
        }
    );
    // A feature report 0E of four bytes.
    let switch = [
        0x06, 0x01, 0xFF, 0x09, 0x01, 0xA1, 0x01, 0x85, 0x0E, 0x75, 0x08, 0x95, 0x04, 0x09, 0x01,
        0xB1, 0x02, 0xC0,
    ];
    assert_eq!(
        takes(&descriptor::parse(&switch).unwrap()),
        Takes {
            colours: false,
            switch: true
        }
    );
}

#[test]
fn only_the_keypad_is_listed() {
    let [e] = SUPPORTED else {
        panic!("one entry");
    };
    assert_eq!((e.vid, e.pid, e.interface), (0x10F5, Some(0x503A), Some(4)));
    assert!(e.experimental);
}

/// A port whose writes fail.
struct Broken;

impl HidIo for Broken {
    fn write(&mut self, _: &[u8]) -> DeviceResult<usize> {
        Err(DeviceError::Io("refused".into()))
    }
    fn read_timeout(&mut self, _: &mut [u8], _: i32) -> DeviceResult<usize> {
        unreachable!("nothing is read")
    }
    fn send_feature_report(&mut self, _: &[u8]) -> DeviceResult<()> {
        Ok(())
    }
    fn get_feature_report(&mut self, _: &mut [u8]) -> DeviceResult<usize> {
        unreachable!("nothing is read")
    }
}

#[test]
fn a_failed_write_closes_the_keypad() {
    let port = Port {
        colours: Broken,
        switch: None,
    };
    let mut d = Kp7::new(port, info());
    d.start().unwrap();
    let e = d.write_frame(&[RED; SLOTS]).unwrap_err();
    assert!(matches!(e, DeviceError::Disconnected));
    assert!(d.lost_because().unwrap().contains("refused"));
}
