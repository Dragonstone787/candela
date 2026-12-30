//! Tests: what is matched and opened (section 2), the golden packets of section
//! 13 byte for byte, the allow-list against section 11, the colour encoding of
//! section 5, change-only sending and the hand-back (section 7).

use super::gate::SHORT_LEN;
use super::layout::{Firmware, GRIP_ZONE, GROUP_ON_BOARD};
use super::*;
use crate::hid_util::MockIo;
use crate::{Interface, Matcher, hid_lamparray};
use serde_json::json;
use std::sync::{Arc, Mutex};

const OLDER: Firmware = Firmware::Older;
const NEWER: Firmware = Firmware::Newer;

/// A 38-byte report from a golden packet's hex.
fn packet(hex: &str) -> Vec<u8> {
    let out: Vec<u8> = hex
        .split_whitespace()
        .map(|t| u8::from_str_radix(t, 16).unwrap())
        .collect();
    assert_eq!(out.len(), LEN, "{hex}");
    out
}

/// `02 <group> 00 00 00`, slots from `slots` (slot 1 first), the rest zero, `F0`.
fn shaped(group: u8, slots: &[u8]) -> Vec<u8> {
    let mut r = vec![0; LEN];
    r[0] = 0x02;
    r[1] = group;
    r[5..5 + slots.len()].copy_from_slice(slots);
    r[37] = 0xF0;
    r
}

// Section 13's golden packets.
const G1: &str = "02 65 00 00 00 83 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 F0";
const G2: &str = "02 65 00 00 00 80 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 F0";
const G3: &str = "02 65 00 00 00 87 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 F0";
const G4: &str = "02 66 00 00 00 8C 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 F0";
const G5: &str = "02 66 00 00 00 83 8C B0 BF 8F 80 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 F0";
const G6: &str = "02 66 00 00 00 00 00 00 00 00 00 00 8C 8C 8C 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 F0";
const G7: &str = "02 66 00 00 00 00 00 00 00 00 00 00 00 00 00 00 8B 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 F0";
const G8: &str = "02 67 00 00 00 00 00 00 00 00 00 00 8C 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 F0";
const G9: &str = "02 68 00 00 00 A8 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 F0";
const G10: &str = "02 64 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 F0";

const BLACK: Rgb = Rgb::BLACK;
const RED: Rgb = Rgb::new(0xFF, 0, 0);
const GREEN: Rgb = Rgb::new(0, 0xFF, 0);
const BLUE: Rgb = Rgb::new(0, 0, 0xFF);
const WHITE: Rgb = Rgb::WHITE;
const YELLOW: Rgb = Rgb::new(0xFF, 0xFF, 0);
const ORANGE: Rgb = Rgb::new(0xFF, 0x40, 0);
const AMBER: Rgb = Rgb::new(0xFF, 0x80, 0);
const HALF_CYAN: Rgb = Rgb::new(0, 0x80, 0x80);

fn meta(product: &str, pid: u16) -> Meta {
    Meta {
        id: format!("{DRIVER}:3344:test"),
        location: "/dev/hidraw-test".into(),
        pid,
        manufacturer: "VIRPIL Controls 20260105".into(),
        product: product.into(),
        serial: Some("FF00TEST".into()),
    }
}

/// A device named `product` with product id `pid`, opened and started, and its mock.
fn device(product: &str, pid: u16) -> (Vpc<MockIo>, MockIo) {
    let io = MockIo::new();
    let mut dev = Vpc::new(io.clone(), meta(product, pid), Timing::ZERO).unwrap();
    dev.start().unwrap();
    (dev, io)
}

fn stick() -> (Vpc<MockIo>, MockIo) {
    device("R-VPC Stick WarBRD", 0x40CC)
}

fn throttle() -> (Vpc<MockIo>, MockIo) {
    device("VPC Throttle MT-50CM3", 0x0194)
}

/// Every report the mock got passes a gate that knows every group (with the grip's),
/// and the driver sent nothing but feature reports.
fn all_on_the_list(io: &MockIo) {
    let wide = Gate::new(&[0x65, 0x66, 0x67, 0x68], true, NEWER);
    for r in io.features() {
        wide.check(&r).unwrap();
    }
    assert!(io.writes().is_empty() && io.control_outputs().is_empty());
}

// --- Matching (section 2) -----------------------------------------------------------

fn found(vid: u16, pid: u16, page: u16, usage: u16) -> Option<&'static str> {
    Matcher::new(&[])
        .find(&Interface::new(vid, pid, 1, page, usage, ""))
        .map(|m| m.entry.driver)
}

#[test]
fn any_product_id_on_the_led_collection_only() {
    for pid in [0x40CC, 0x0194, 0x825B, 0x1234, 0xC0CB] {
        assert_eq!(found(0x3344, pid, 0xFF00, 0x01), Some(DRIVER), "{pid:04x}");
        // The joystick collection, another vendor collection, Atmel's old id.
        assert_eq!(found(0x3344, pid, 0x0001, 0x04), None);
        assert_eq!(found(0x3344, pid, 0xFF00, 0x04), None);
    }
    assert_ne!(found(0x03EB, 0x2055, 0xFF00, 0x01), Some(DRIVER));
    // VIRPIL's devices are its: the LampArray driver leaves them alone.
    assert!(crate::claimed(0x3344, 0x1234, &[]));
    assert_ne!(found(0x3344, 0x1234, 0x59, 0x01), Some(hid_lamparray::DRIVER));
    assert!(SUPPORTED.iter().all(|e| e.experimental && e.pid.is_none()));
    assert!(admit(0x3344, 0xFF00, 0x01).is_ok());
    assert!(admit(0x03EB, 0xFF00, 0x01).is_err());
    assert!(admit(0x3344, 0x0001, 0x04).is_err());
}

#[test]
fn model_hand_and_firmware_date_come_from_the_strings() {
    let cases: [(&str, u16, Model); 12] = [
        ("R-VPC Stick WarBRD", 0x40CC, Model::Stick),
        ("L-VPC Constellation Alpha-L", 0x812C, Model::Stick),
        ("L-VPC Stick MT-50CM3", 0x838F, Model::Stick),
        ("VPC Constellation ALPHA Prime [R]", 0x40D4, Model::GripLeds),
        ("VPC Throttle MT-50CM3", 0x0194, Model::Throttle),
        ("VPC MongoosT-50CM3", 0x0197, Model::Throttle),
        ("LEFT VPC Panel #1", 0x8259, Model::PanelOne),
        ("R-VPC Panel #2", 0x425A, Model::PanelTwo),
        ("VPC SharKa-50 Panel", 0x025D, Model::SharKa),
        // A renamed device: its id; else unknown.
        ("My stuff", 0x825B, Model::PanelTwo),
        ("My stuff", 0x1234, Model::OnBoard),
        ("VIRPIL Controls 20260105 R-VPC CDT-AEROMAX", 0x44C4, Model::GripLeds),
    ];
    for (product, pid, want) in cases {
        let dev = Vpc::new(MockIo::new(), meta(product, pid), Timing::ZERO).unwrap();
        assert_eq!(dev.model, want, "{product}");
    }
    assert_eq!(
        layout::recognise("VPC Control Panel 3", 0, OLDER),
        layout::Recognised::Lit(Model::OnBoard, Certainty::Guessed(layout::PANEL_3_NOTE))
    );
    assert_eq!(
        layout::recognise("L-VPC VMAX Prime Throttle", 0x8196, NEWER),
        layout::Recognised::Lit(Model::Throttle, Certainty::Guessed(layout::VMAX_NOTE))
    );
    // A throttle that isn't a CM2 or CM3 only gets their map as a guess.
    for (product, pid) in [("VPC MongoosT-50CM4", 0x0194), ("BRD Impulse Throttle", 0x1234)] {
        assert_eq!(
            layout::recognise(product, pid, NEWER),
            layout::Recognised::Lit(Model::Throttle, Certainty::Guessed(layout::THROTTLE_NOTE))
        );
    }
    for (product, pid) in [("VPC MongoosT-50CM3", 0x1234), ("My throttle", 0x8193)] {
        assert_eq!(
            layout::recognise(product, pid, OLDER),
            layout::Recognised::Lit(Model::Throttle, Certainty::Known)
        );
    }
    // Pedals have no LEDs and aren't opened.
    assert!(Vpc::new(MockIo::new(), meta("VPC ACE Flight Pedals", 0x01F8), Timing::ZERO).is_err());
    assert!(Vpc::new(MockIo::new(), meta("Renamed", 0x01F8), Timing::ZERO).is_err());

    assert_eq!(layout::hand("L-VPC Constellation Alpha-L"), Some(Hand::Left));
    assert_eq!(layout::hand("LEFT VPC Panel #1"), Some(Hand::Left));
    assert_eq!(layout::hand("R-VPC Stick WarBRD"), Some(Hand::Right));
    assert_eq!(layout::hand("VPC Panel #2"), None);

    assert_eq!(
        layout::firmware_date(&["VIRPIL Controls 20260105", "R-VPC CDT-AEROMAX"]).as_deref(),
        Some("20260105")
    );
    assert_eq!(
        layout::firmware_date(&["ATMEL/VIRPIL/200325", "VPC Throttle MT-50 CM2"]).as_deref(),
        Some("20200325")
    );
    assert_eq!(layout::firmware_date(&["VIRPIL Controls", "VPC Panel #2"]), None);
    assert_eq!(
        layout::product_name("VIRPIL Controls 20260105 R-VPC CDT-AEROMAX"),
        "R-VPC CDT-AEROMAX"
    );
    let (dev, io) = stick();
    assert_eq!(dev.info().name, "VIRPIL R-VPC Stick WarBRD");
    assert_eq!(dev.info().firmware.as_deref(), Some("20260105"));
    assert_eq!(dev.info().kind, DeviceKind::Controller);
    // Opening and starting send nothing (section 7).
    assert!(io.features().is_empty());
}

/// A stick base on firmware with the given manufacturer string, started.
fn stick_on(manufacturer: &str, product: &str) -> (Vpc<MockIo>, MockIo) {
    let io = MockIo::new();
    let mut m = meta(product, 0x4123);
    m.manufacturer = manufacturer.into();
    let mut dev = Vpc::new(io.clone(), m, Timing::ZERO).unwrap();
    dev.start().unwrap();
    (dev, io)
}

#[test]
fn a_stick_on_newer_firmware_gets_the_grip_of_several_leds_in_group_67() {
    assert_eq!(Firmware::of(Some("20261027")), NEWER);
    assert_eq!(Firmware::of(Some("20261201")), NEWER);
    assert_eq!(Firmware::of(Some("20261026")), OLDER);
    assert_eq!(Firmware::of(Some("20200325")), OLDER);
    assert_eq!(Firmware::of(None), Firmware::Unknown);
    // The owner's two bases, on firmware from the boundary on.
    for product in ["R-VPC Stick WarBRD-D", "L-VPC Stick WarBRD-D"] {
        let (mut dev, io) = stick_on("VIRPIL Controls 20261027", product);
        assert_eq!(dev.model, Model::GripLeds, "{product}");
        assert_eq!(dev.zones().len(), 1);
        assert_eq!(dev.zones()[0].name, GRIP_ZONE);
        assert_eq!(dev.total_leds(), 20);
        assert_eq!(dev.zones()[0].led_names[19], "Slot 20");
        let mut frame = vec![BLACK; 20];
        frame[2] = RED;
        dev.write_frame(&frame).unwrap();
        let mut want = vec![0x80; 20];
        want[2] = 0x83;
        assert_eq!(io.features(), [shaped(0x67, &want)]);
        // Never the all-LEDs report: the gate refuses 0x65 for this layout.
        assert!(dev.send(&led_report(0x65, &[0x83])).is_err());
        assert_eq!(io.features().len(), 1);
        let notes = dev.capabilities().notes;
        let note = |s: &str| notes.iter().any(|n| n.contains(s));
        assert!(note("Firmware 2026-10-27 (from its USB name)"), "{notes:?}");
        assert!(note("67 and 68 for slave boards 1 and 2"));
        assert!(note("1. Close the VPC Configuration Tool"));
        assert!(note("If nothing lights in group 67, try group 68."));
        // Group 68 on newer firmware: slave board 2, 20 slots.
        io.clear();
        dev.set_option(OPTION_GRIP_GROUP, &json!(GRIP_GROUPS[1].1)).unwrap();
        assert_eq!(dev.total_leds(), 20);
        dev.write_frame(&[RED; 20]).unwrap();
        assert_eq!(io.features(), [packet(G10), shaped(0x68, &[0x83; 20])]);
        let options = dev.options();
        let group = options.iter().find(|o| o.key == OPTION_GRIP_GROUP).unwrap();
        assert_eq!(group.default, json!(GRIP_GROUPS[0].1));
        all_on_the_list(&io);
    }
    // Older or unknown firmware: the one-LED grip, with notes that say how to switch.
    for manufacturer in ["VIRPIL Controls 20260723", "VIRPIL Controls"] {
        let (mut dev, io) = stick_on(manufacturer, "R-VPC Stick WarBRD-D");
        assert_eq!(dev.model, Model::Stick, "{manufacturer}");
        dev.write_frame(&[RED]).unwrap();
        assert_eq!(io.features(), [packet(G1)]);
        let notes = dev.capabilities().notes;
        assert!(notes.iter().any(|n| n.contains("they all show one colour")));
        assert!(notes.iter().any(|n| n.contains("Stick with a grip of several LEDs")));
    }
    let (dev, _) = stick_on("VIRPIL Controls 20260723", "R-VPC Stick WarBRD-D");
    assert!(dev.capabilities().notes.iter().any(|n| n.starts_with("Firmware 2026-07-23")));
    let (dev, _) = stick_on("VIRPIL Controls", "R-VPC Stick WarBRD-D");
    assert!(dev.capabilities().notes.iter().any(|n| n.starts_with("No firmware date")));
    // The Alpha Prime starts in its extended group only on firmware known to be
    // older; the AeroMax always on slave board 1.
    let first = |manufacturer: &str, product: &str| {
        let mut m = meta(product, 0x1234);
        m.manufacturer = manufacturer.into();
        let dev = Vpc::new(MockIo::new(), m, Timing::ZERO).unwrap();
        (dev.model, dev.lanes[0].group, dev.total_leds())
    };
    let prime = "VPC Constellation ALPHA Prime [R]";
    assert_eq!(first("VIRPIL Controls 20260105", prime), (Model::GripLeds, 0x68, 10));
    assert_eq!(first("VIRPIL Controls 20261027", prime), (Model::GripLeds, 0x67, 20));
    assert_eq!(first("VIRPIL Controls", prime), (Model::GripLeds, 0x67, 20));
    assert_eq!(first("VIRPIL Controls 20260105", "R-VPC CDT-AEROMAX"), (Model::GripLeds, 0x67, 20));
}

#[test]
fn saved_choices_of_the_alpha_prime_layout_still_count() {
    let (mut dev, _io) = stick_on("VIRPIL Controls 20260105", "R-VPC Stick WarBRD");
    assert_eq!(dev.model, Model::Stick);
    dev.set_option(OPTION_LAYOUT, &json!(layout::OLD_PRIME_LABEL)).unwrap();
    assert_eq!(dev.model, Model::GripLeds);
    // The old group names, either way round.
    dev.set_option(OPTION_GRIP_GROUP, &json!(OLD_GRIP_GROUPS[0].1)).unwrap();
    assert_eq!(dev.lanes[0].group, 0x68);
    assert_eq!(dev.total_leds(), 10);
    dev.set_option(OPTION_GRIP_GROUP, &json!(OLD_GRIP_GROUPS[1].1)).unwrap();
    assert_eq!(dev.lanes[0].group, 0x67);
    assert_eq!(dev.total_leds(), 20);
    assert!(dev.set_option(OPTION_GRIP_GROUP, &json!("Group 69")).is_err());
    assert!(dev.set_option(OPTION_LAYOUT, &json!("Stick with a grip")).is_err());
    // What the options show is the new name.
    let layout = dev.options().into_iter().find(|o| o.key == OPTION_LAYOUT).unwrap();
    assert_eq!(layout.value, json!(Model::GripLeds.label()));
}

// --- Colours (section 5) --------------------------------------------------------------

#[test]
fn colours_go_to_the_nearest_of_four_levels_per_channel() {
    assert_eq!(encode(BLACK), 0x80);
    assert_eq!(encode(RED), 0x83);
    assert_eq!(encode(GREEN), 0x8C);
    assert_eq!(encode(BLUE), 0xB0);
    assert_eq!(encode(WHITE), 0xBF);
    assert_eq!(encode(Rgb::new(0x40, 0x40, 0x40)), 0x95, "dim white");
    assert_eq!(encode(Rgb::new(0x80, 0x80, 0x80)), 0xAA, "half white");
    assert_eq!(encode(ORANGE), 0x87);
    assert_eq!(encode(AMBER), 0x8B);
    assert_eq!(encode(HALF_CYAN), 0xA8);
    let edges = [
        (0, 0),
        (31, 0),
        (32, 1),
        (64, 1),
        (95, 1),
        (96, 2),
        (128, 2),
        (191, 2),
        (192, 3),
        (255, 3),
    ];
    for (v, want) in edges {
        assert_eq!(level(v), want, "{v}");
    }
    // Every colour has bit 7 set and bit 6 clear; 64 of them.
    let mut seen = std::collections::HashSet::new();
    for r in 0..=255u8 {
        for g in [0u8, 50, 100, 200] {
            for b in [0u8, 50, 100, 200] {
                let c = encode(Rgb::new(r, g, b));
                assert_eq!(c & 0xC0, 0x80);
                seen.insert(c);
            }
        }
    }
    assert_eq!(seen.len(), 64);
}

// --- Golden packets (section 13) --------------------------------------------------------

#[test]
fn golden_1_to_3_the_grip_led() {
    let (mut dev, io) = stick();
    assert_eq!(dev.total_leds(), 1);
    dev.write_frame(&[RED]).unwrap();
    dev.write_frame(&[BLACK]).unwrap();
    dev.write_frame(&[ORANGE]).unwrap();
    assert_eq!(io.features(), [packet(G1), packet(G2), packet(G3)]);
    all_on_the_list(&io);
}

#[test]
fn golden_4_and_5_the_throttle() {
    let (mut dev, io) = throttle();
    assert_eq!(
        dev.zones()[0].led_names,
        ["B1", "B2", "B3", "B4", "B5", "B6"]
    );
    dev.write_frame(&[RED, GREEN, BLUE, WHITE, YELLOW, BLACK]).unwrap();
    assert_eq!(io.features(), [packet(G5)]);
    io.clear();
    // B1 to green, the others unchanged: only slot 1.
    dev.write_frame(&[GREEN, GREEN, BLUE, WHITE, YELLOW, BLACK]).unwrap();
    assert_eq!(io.features(), [packet(G4)]);
    all_on_the_list(&io);
}

#[test]
fn golden_6_panel_2_gear_lights() {
    let (mut dev, io) = device("VPC Panel #2", 0x025B);
    assert_eq!(dev.total_leds(), 17);
    assert_eq!(dev.zones()[0].led_names[7..10], ["Gear left", "Gear nose", "Gear right"]);
    let mut frame = vec![BLACK; 17];
    dev.write_frame(&frame).unwrap();
    assert_eq!(io.features(), [shaped(0x66, &[0x80; 17])]);
    io.clear();
    frame[7..10].fill(GREEN);
    dev.write_frame(&frame).unwrap();
    assert_eq!(io.features(), [packet(G6)]);
}

#[test]
fn golden_7_panel_1_b1_amber() {
    let (mut dev, io) = device("VPC Panel #1", 0x0259);
    assert_eq!(dev.zones()[0].led_names[11], "B1");
    let mut frame = vec![BLACK; 12];
    dev.write_frame(&frame).unwrap();
    io.clear();
    frame[11] = AMBER;
    dev.write_frame(&frame).unwrap();
    assert_eq!(io.features(), [packet(G7)]);
}

#[test]
fn golden_8_a_panel_chained_behind_a_throttle() {
    let (mut dev, io) = throttle();
    dev.set_option(OPTION_CHAINED, &json!("Control Panel #2")).unwrap();
    assert_eq!(dev.zones().len(), 2);
    assert_eq!(dev.total_leds(), 6 + 17);
    let mut frame = vec![BLACK; 23];
    dev.write_frame(&frame).unwrap();
    // Changing the layout while running gave the device its colours back first.
    assert_eq!(
        io.features(),
        [packet(G10), shaped(0x66, &[0x80; 6]), shaped(0x67, &[0x80; 17])]
    );
    io.clear();
    frame[6 + 7] = GREEN;
    dev.write_frame(&frame).unwrap();
    assert_eq!(io.features(), [packet(G8)]);
}

#[test]
fn golden_9_alpha_prime_slot_1() {
    let (mut dev, io) = device("VPC Constellation ALPHA Prime [R]", 0x40D4);
    assert_eq!(dev.zones()[0].name, GRIP_ZONE);
    assert_eq!(dev.total_leds(), 10);
    let mut frame = vec![BLACK; 10];
    dev.write_frame(&frame).unwrap();
    assert_eq!(io.features(), [shaped(0x68, &[0x80; 10])]);
    io.clear();
    frame[0] = HALF_CYAN;
    dev.write_frame(&frame).unwrap();
    assert_eq!(io.features(), [packet(G9)]);
    // Its LED order is unconfirmed, and the UI says so.
    assert!(
        dev.capabilities()
            .notes
            .iter()
            .any(|n| n.contains("nobody has published which slot"))
    );
    // The other group, slave board 1 on newer firmware: its 20 slots.
    io.clear();
    dev.set_option(OPTION_GRIP_GROUP, &json!(GRIP_GROUPS[0].1)).unwrap();
    assert_eq!(dev.total_leds(), 20);
    let mut frame = vec![BLACK; 20];
    frame[0] = HALF_CYAN;
    dev.write_frame(&frame).unwrap();
    let mut want = vec![0x80; 20];
    want[0] = 0xA8;
    assert_eq!(io.features(), [packet(G10), shaped(0x67, &want)]);
    all_on_the_list(&io);
}

#[test]
fn golden_10_stop_hands_back_once() {
    let (mut dev, io) = stick();
    dev.write_frame(&[RED]).unwrap();
    io.clear();
    dev.stop().unwrap();
    assert_eq!(io.features(), [packet(G10)]);
    dev.stop().unwrap();
    assert_eq!(io.features().len(), 1, "once");
    // A device that was never started gets nothing.
    let io = MockIo::new();
    let mut idle = Vpc::new(io.clone(), meta("VPC Panel #2", 0x025B), Timing::ZERO).unwrap();
    idle.stop().unwrap();
    drop(idle);
    assert!(io.features().is_empty());
}

#[test]
fn dropping_a_running_device_hands_it_back() {
    let (mut dev, io) = throttle();
    dev.write_frame(&[RED; 6]).unwrap();
    drop(dev);
    assert_eq!(io.features().last().unwrap(), &packet(G10));
    // After a stop, the drop sends nothing more.
    let (mut dev, io) = throttle();
    dev.stop().unwrap();
    drop(dev);
    assert_eq!(io.features(), [packet(G10)]);
}

// --- Change-only sending and pacing (sections 7 and 8) --------------------------------------

#[test]
fn only_changed_colours_go_out() {
    let (mut dev, io) = throttle();
    dev.write_frame(&[RED; 6]).unwrap();
    assert_eq!(io.features().len(), 1);
    // The same frame, and one that rounds to the same levels: nothing.
    dev.write_frame(&[RED; 6]).unwrap();
    dev.write_frame(&[Rgb::new(0xF0, 0x10, 0x05); 6]).unwrap();
    assert_eq!(io.features().len(), 1);
    // A fade within one level sends nothing until it crosses into the next.
    for v in (0x60..0xC0).step_by(8) {
        dev.write_frame(&[Rgb::new(0xFF, v, 0); 6]).unwrap();
    }
    assert_eq!(io.features().len(), 2);
    assert_eq!(io.features()[1], shaped(0x66, &[0x8B; 6]));
    // A resend after forgetting what is shown sends it all once more.
    dev.forget_shown();
    dev.write_frame(&[Rgb::new(0xFF, 0x80, 0); 6]).unwrap();
    assert_eq!(io.features()[2], shaped(0x66, &[0x8B; 6]));
    // Every start sends the whole state again with the first frame.
    dev.stop().unwrap();
    dev.start().unwrap();
    io.clear();
    dev.write_frame(&[Rgb::new(0xFF, 0x80, 0); 6]).unwrap();
    assert_eq!(io.features(), [shaped(0x66, &[0x8B; 6])]);
    assert_eq!(dev.resend().every, None);
}

#[test]
fn a_group_gets_at_most_one_report_per_40_ms() {
    let clock = FakeClock::new();
    let (mut dev, io) = paced(&clock, "VPC Throttle MT-50CM3", 0x0194, Duration::ZERO);
    let t0 = clock.now();
    dev.write_frame(&[RED; 6]).unwrap();
    // Too soon: the frame waits out the 40 ms and goes, with its own colours.
    dev.write_frame(&[GREEN; 6]).unwrap();
    let sent = io.sent();
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[0], (Duration::ZERO, shaped(0x66, &[0x83; 6])));
    assert_eq!(sent[1], (MIN_GAP, shaped(0x66, &[0x8C; 6])));
    assert_eq!(clock.now() - t0, MIN_GAP);
    // The rate is the user's: 25 a second by default, and at most that.
    let rate = |dev: &Vpc<Slow>| dev.capabilities().output.max_fps().unwrap();
    assert_eq!(rate(&dev), 25.0);
    dev.set_option(OPTION_RATE, &json!(100)).unwrap();
    assert_eq!(rate(&dev), 25.0);
    dev.set_option(OPTION_RATE, &json!(10)).unwrap();
    assert_eq!(rate(&dev), 10.0);
}

/// A clock that moves only when told to, or when the driver naps.
#[derive(Clone)]
struct FakeClock {
    now: Arc<Mutex<Instant>>,
}

impl FakeClock {
    fn new() -> Self {
        Self {
            now: Arc::new(Mutex::new(Instant::now())),
        }
    }
    /// Moves on to `at`, if it isn't past it already.
    fn reach(&self, at: Instant) {
        let mut now = self.now.lock().unwrap();
        *now = (*now).max(at);
    }
}

impl Clock for FakeClock {
    fn now(&self) -> Instant {
        *self.now.lock().unwrap()
    }
    fn sleep(&self, d: Duration) {
        *self.now.lock().unwrap() += d;
    }
}

/// A report and when its write started.
type Sent = (Duration, Vec<u8>);

/// A handle whose writes take `took` on the fake clock, and that keeps when each
/// report started to go out.
#[derive(Clone)]
struct Slow {
    clock: FakeClock,
    took: Duration,
    start: Instant,
    log: Arc<Mutex<Vec<Sent>>>,
}

impl Slow {
    /// Each report with when its write started, from the handle's creation.
    fn sent(&self) -> Vec<Sent> {
        self.log.lock().unwrap().clone()
    }
}

impl HidIo for Slow {
    fn write(&mut self, _: &[u8]) -> DeviceResult<usize> {
        unreachable!("the driver writes feature reports only")
    }
    fn read_timeout(&mut self, _: &mut [u8], _: i32) -> DeviceResult<usize> {
        unreachable!("the driver reads nothing")
    }
    fn send_feature_report(&mut self, data: &[u8]) -> DeviceResult<()> {
        let at = self.clock.now() - self.start;
        self.log.lock().unwrap().push((at, data.to_vec()));
        self.clock.sleep(self.took);
        Ok(())
    }
    fn get_feature_report(&mut self, _: &mut [u8]) -> DeviceResult<usize> {
        unreachable!("the driver reads nothing")
    }
}

/// A started device with the real waits of section 8 on a fake clock, whose
/// writes take `took`.
fn paced(clock: &FakeClock, product: &str, pid: u16, took: Duration) -> (Vpc<Slow>, Slow) {
    let io = Slow {
        clock: clock.clone(),
        took,
        start: clock.now(),
        log: Arc::default(),
    };
    let mut dev =
        Vpc::with_clock(io.clone(), meta(product, pid), Timing::REAL, Arc::new(clock.clone()))
            .unwrap();
    dev.start().unwrap();
    (dev, io)
}

/// Frames that change every time, offered as the service paces them at 25 a
/// second: an interval apart start to start, every other one 2 ms early (its
/// slack), and at once when a write ran late. Each group of a throttle with a
/// chained panel gets 25 reports a second, each with that frame's colours, and
/// the newest frame is never held back.
#[test]
fn a_steady_stream_at_25_a_second_gives_every_group_25_reports_a_second() {
    for took in [Duration::ZERO, Duration::from_millis(3), Duration::from_millis(15)] {
        let clock = FakeClock::new();
        let (mut dev, io) = paced(&clock, "VPC Throttle MT-50CM3", 0x0194, took);
        dev.set_option(OPTION_CHAINED, &json!("Control Panel #2")).unwrap();
        let rate = dev.capabilities().output.max_fps().unwrap();
        assert_eq!(rate, 25.0);
        let interval = Duration::from_secs_f32(1.0 / rate);
        let t0 = clock.now();
        let palette = [RED, GREEN, BLUE, WHITE, YELLOW];
        let frames = 100; // four seconds
        let mut last_start: Option<Instant> = None;
        for k in 0..frames {
            let slack = if k % 2 == 1 { Duration::from_millis(2) } else { Duration::ZERO };
            let due = t0 + interval * k - slack;
            let spaced = last_start.map_or(t0, |l| l + interval - Duration::from_millis(2));
            clock.reach(due.max(spaced));
            last_start = Some(clock.now());
            let c = palette[k as usize % palette.len()];
            dev.write_frame(&[c; 6 + 17]).unwrap();
            // This frame's colours went out, in both groups, now.
            let sent = io.sent();
            let (throttle, panel) = (&sent[sent.len() - 2].1, &sent[sent.len() - 1].1);
            // All 23 at full white or yellow are over the power limit: level 1, 2.
            let shown = if c == WHITE {
                0x95
            } else if c == YELLOW {
                0x8A
            } else {
                encode(c)
            };
            assert_eq!(throttle, &shaped(0x66, &[shown; 6]), "frame {k}, {took:?}");
            assert_eq!(panel, &shaped(0x67, &[shown; 17]), "frame {k}, {took:?}");
        }
        let sent = io.sent();
        let elapsed = clock.now() - t0;
        for group in [0x66, 0x67] {
            let starts: Vec<Duration> =
                sent.iter().filter(|(_, r)| r[1] == group).map(|(at, _)| *at).collect();
            assert_eq!(starts.len(), frames as usize, "{group:02X}, {took:?}");
            // Never two reports of a group less than 40 ms apart.
            assert!(starts.windows(2).all(|w| w[1] - w[0] >= MIN_GAP), "{group:02X}");
            let per_second = starts.len() as f64 / elapsed.as_secs_f64();
            assert!((24.5..=25.5).contains(&per_second), "{group:02X} {per_second} {took:?}");
        }
    }
}

/// The colours of a frame that comes early go out with that frame, after the
/// rest of the 40 ms, never later; the end of a motion doesn't wait for the
/// service's resend.
#[test]
fn early_frames_wait_out_the_gap_and_the_newest_colours_go() {
    let clock = FakeClock::new();
    let (mut dev, io) = paced(&clock, "VPC Throttle MT-50CM3", 0x0194, Duration::from_millis(5));
    dev.write_frame(&[RED; 6]).unwrap();
    clock.sleep(Duration::from_millis(10));
    dev.write_frame(&[GREEN; 6]).unwrap();
    // Unchanged: nothing, and no wait.
    let before = clock.now();
    dev.write_frame(&[GREEN; 6]).unwrap();
    assert_eq!(clock.now(), before);
    clock.sleep(Duration::from_millis(1));
    dev.write_frame(&[BLUE; 6]).unwrap();
    let sent = io.sent();
    let want = [
        (Duration::ZERO, shaped(0x66, &[0x83; 6])),
        (MIN_GAP, shaped(0x66, &[0x8C; 6])),
        (MIN_GAP * 2, shaped(0x66, &[0xB0; 6])),
    ];
    assert_eq!(sent, want);
}

#[test]
fn the_log_line_counts_the_reports_that_went_out() {
    let start = Instant::now();
    let mut stats = Stats::new(start);
    for _ in 0..250 {
        stats.wrote(Duration::from_millis(2));
    }
    stats.wrote(Duration::from_millis(8));
    // 260 frames: 251 sent something, 9 didn't; 520 ms waiting for the gap.
    for k in 0..260 {
        stats.frame(k < 251, Duration::from_millis(2));
    }
    assert_eq!(stats.due(start + Duration::from_secs(9), 1), None);
    let line = stats.due(start + Duration::from_secs(10), 1).unwrap();
    assert!(line.starts_with("25.1 reports a second over 10 s (25.1 per group, 1 groups)"), "{line}");
    assert!(line.contains("writes 2.0 ms on average, 8.0 ms at most"), "{line}");
    assert!(line.contains("260 frames came, 9 of them unchanged on the device"), "{line}");
    assert!(line.contains("520 ms waiting for the 40 ms gap (2.0 ms a frame)"), "{line}");
    // A fresh count after each line.
    assert_eq!(stats.due(start + Duration::from_secs(15), 1), None);
}

/// The frames a device is offered, those that send nothing and the waits for the
/// gap are counted by the frame loop itself.
#[test]
fn frames_offered_unchanged_and_waiting_are_counted() {
    let clock = FakeClock::new();
    let (mut dev, _io) = paced(&clock, "VPC Throttle MT-50CM3", 0x0194, Duration::ZERO);
    dev.write_frame(&[RED; 6]).unwrap();
    // Rounds to what is shown: nothing goes out.
    dev.write_frame(&[Rgb::new(0xF0, 0, 0); 6]).unwrap();
    clock.sleep(Duration::from_millis(10));
    // Waits the 30 ms left of the gap.
    dev.write_frame(&[GREEN; 6]).unwrap();
    assert_eq!(dev.stats.frames, 3);
    assert_eq!(dev.stats.unchanged, 1);
    assert_eq!(dev.stats.waiting, Duration::from_millis(30));
}

/// A handle whose writes fail while `failing` is set.
#[derive(Clone)]
struct Flaky {
    inner: MockIo,
    failing: Arc<Mutex<bool>>,
}

impl HidIo for Flaky {
    fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
        self.inner.write(data)
    }
    fn read_timeout(&mut self, buf: &mut [u8], timeout_ms: i32) -> DeviceResult<usize> {
        self.inner.read_timeout(buf, timeout_ms)
    }
    fn send_feature_report(&mut self, data: &[u8]) -> DeviceResult<()> {
        if *self.failing.lock().unwrap() {
            return Err(DeviceError::Io("Broken pipe (os error 32)".into()));
        }
        self.inner.send_feature_report(data)
    }
    fn get_feature_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
        self.inner.get_feature_report(buf)
    }
}

#[test]
fn failed_writes_wait_and_three_in_a_row_give_the_device_up() {
    let inner = MockIo::new();
    let failing = Arc::new(Mutex::new(true));
    let io = Flaky {
        inner: inner.clone(),
        failing: failing.clone(),
    };
    let timing = Timing {
        min_gap: Duration::ZERO,
        retry_after: Duration::from_millis(30),
    };
    let mut dev = Vpc::new(io, meta("VPC Throttle MT-50CM3", 0x0194), timing).unwrap();
    dev.start().unwrap();
    assert!(dev.write_frame(&[RED; 6]).is_err());
    // Within the wait nothing is tried, and the change stays pending.
    *failing.lock().unwrap() = false;
    dev.write_frame(&[RED; 6]).unwrap();
    assert!(inner.features().is_empty());
    std::thread::sleep(Duration::from_millis(35));
    dev.write_frame(&[RED; 6]).unwrap();
    assert_eq!(inner.features(), [shaped(0x66, &[0x83; 6])]);
    // Three failures in a row: given up, nothing more goes out, not even at stop.
    *failing.lock().unwrap() = true;
    for k in 0..3 {
        std::thread::sleep(Duration::from_millis(35));
        let e = dev.write_frame(&[GREEN; 6]).unwrap_err();
        assert_eq!(matches!(e, DeviceError::NotAnswering(_)), k == 2, "{e}");
    }
    *failing.lock().unwrap() = false;
    std::thread::sleep(Duration::from_millis(35));
    assert!(matches!(dev.write_frame(&[GREEN; 6]), Err(DeviceError::NotAnswering(_))));
    dev.stop().unwrap();
    assert_eq!(inner.features().len(), 1);
}

// --- Layout options ----------------------------------------------------------------------

#[test]
fn the_layout_can_be_picked_and_the_grip_turned_off() {
    let (mut dev, io) = device("Renamed", 0x1234);
    assert_eq!(dev.model, Model::OnBoard);
    assert_eq!(dev.total_leds(), 20);
    assert!(dev.capabilities().notes.iter().any(|n| n.contains("doesn't know this model")));
    dev.set_option(OPTION_LAYOUT, &json!(Model::Stick.label())).unwrap();
    assert_eq!(dev.total_leds(), 1);
    dev.write_frame(&[RED]).unwrap();
    assert_eq!(io.features(), [packet(G10), packet(G1)]);
    io.clear();
    // A stick with a chained panel and its grip turned off: the panel only.
    dev.set_option(OPTION_CHAINED, &json!("SharKa-50 panel")).unwrap();
    dev.set_option(OPTION_GRIP, &json!(false)).unwrap();
    assert_eq!(dev.zones().len(), 1);
    assert_eq!(dev.zones()[0].led_names[0], "RST");
    let mut frame = vec![BLACK; 10];
    frame[7] = RED; // B1, slot 8
    dev.write_frame(&frame).unwrap();
    let mut want = vec![0x80; 10];
    want[7] = 0x83;
    assert_eq!(io.features().last().unwrap(), &shaped(0x67, &want));
    // Options set before start send nothing; unknown values are refused.
    let io = MockIo::new();
    let mut fresh = Vpc::new(io.clone(), meta("VPC Panel #2", 0x025B), Timing::ZERO).unwrap();
    fresh.set_option(OPTION_LAYOUT, &json!(Model::Throttle.label())).unwrap();
    fresh.set_option(OPTION_CHAINED, &json!("Control Panel #1")).unwrap();
    assert!(io.features().is_empty());
    assert!(fresh.set_option(OPTION_LAYOUT, &json!("Pedals")).is_err());
    assert!(fresh.set_option("save_colours", &json!(true)).is_err());
    let keys: Vec<String> = fresh.options().into_iter().map(|o| o.key).collect();
    assert_eq!(
        keys,
        [OPTION_LAYOUT, OPTION_CHAINED, OPTION_RATE, OPTION_REPORT_LENGTH, OPTION_RATE_TEST]
    );
}

#[test]
fn a_chained_panel_never_shares_group_67_with_the_alpha_prime() {
    let (mut dev, _io) = device("VPC Constellation ALPHA Prime [R]", 0x40D4);
    dev.set_option(OPTION_CHAINED, &json!("Control Panel #2")).unwrap();
    assert_eq!(dev.zones().len(), 2);
    dev.set_option(OPTION_GRIP_GROUP, &json!(GRIP_GROUPS[0].1)).unwrap();
    assert_eq!(dev.zones().len(), 1);
    assert!(dev.capabilities().notes.iter().any(|n| n.contains("isn't lit")));
}

// --- The allow-list (section 11) ----------------------------------------------------------

/// Section 13's "must never pass" list, against every layout's gate and one that
/// knows every group.
#[test]
fn section_13s_never_pass_list_never_passes() {
    let gates = [
        Gate::new(&[0x65, 0x66, 0x67, 0x68], true, OLDER),
        Gate::new(&[0x65], true, OLDER),
        Gate::new(&[0x66, 0x67], false, OLDER),
        Gate::new(&[0x68], false, OLDER),
        Gate::new(&[0x65, 0x66, 0x67, 0x68], true, NEWER),
        Gate::new(&[0x67, 0x68], false, NEWER),
    ];
    let mut never: Vec<Vec<u8>> = Vec::new();
    // Enter save mode: 02 65 00 00 00 01, zeros (and with F0 too).
    let mut save_mode = vec![0; LEN];
    save_mode[..6].copy_from_slice(&[0x02, 0x65, 0, 0, 0, 0x01]);
    never.push(save_mode.clone());
    save_mode[37] = 0xF0;
    never.push(save_mode);
    // The settings channel, in its own shapes and in the LED report's.
    for cmd in [0x01, 0x02, 0x03, 0x04, 0x0D, 0x0E] {
        let mut r = vec![0; LEN];
        r[0] = 0x02;
        r[1] = cmd;
        never.push(r.clone());
        never.push(shaped(cmd, &[0x83]));
        never.push(shaped(cmd, &[]));
    }
    let mut commit = vec![0xFF; LEN];
    commit[..5].copy_from_slice(&[0x02, 0x03, 0xC0, 0x03, 0x20]);
    never.push(commit);
    never.push(vec![0x02, 0x0D]);
    // Other reports: calibration pages, sensor status, shift state.
    for id in [0xFF, 0x03, 0x04] {
        let mut r = shaped(0x66, &[0x83]);
        r[0] = id;
        never.push(r);
    }
    never.push(vec![0xFF, 0x52, 0x02]);
    never.push(vec![0xFF, 0x57, 0x02]);
    // 02 65 with a second slot set.
    never.push(shaped(0x65, &[0x83, 0x83]));
    never.push(shaped(0x65, &[0x00, 0x83]));
    // 02 66 with a slot byte 01..7F or C0..FF.
    for b in (0x01..=0x7F).chain(0xC0..=0xFF) {
        never.push(shaped(0x66, &[b]));
    }
    // Slave boards 3 and 4.
    never.push(shaped(0x69, &[0x83]));
    never.push(shaped(0x6A, &[0x83]));
    // The same, cut to the 37 bytes of the test form; and the gates of that form.
    let cut: Vec<Vec<u8>> = never
        .iter()
        .filter(|r| r.len() >= SHORT_LEN)
        .map(|r| r[..SHORT_LEN].to_vec())
        .collect();
    never.extend(cut);
    let shorts: Vec<Gate> = gates.iter().map(|g| g.clone().without_end()).collect();
    for gate in gates.iter().chain(&shorts) {
        for r in &never {
            assert!(gate.check(r).is_err(), "{gate:?} let {r:02X?} pass");
        }
    }
}

#[test]
fn only_the_two_messages_of_section_6_pass() {
    let all = Gate::new(&[0x65, 0x66, 0x67, 0x68], true, OLDER);
    // Every byte-1 value: only the hand-back and the four groups, each in its shape.
    for group in 0..=0xFFu8 {
        let colour = shaped(group, &[0x83]);
        let bare = shaped(group, &[]);
        let want = matches!(group, 0x65..=0x68);
        assert_eq!(all.check(&colour).is_ok(), want, "{group:02X}");
        assert_eq!(all.check(&bare).is_ok(), group == 0x64, "{group:02X}");
    }
    // The hand-back carries no colour, not even the newer tool's ignored one.
    assert!(all.check(&shaped(0x64, &[0xA0])).is_err());
    // Wrong length, id, end marker, bytes 2 to 4.
    let good = shaped(0x66, &[0x83]);
    assert!(all.check(&good[..37]).is_err());
    let mut long = good.clone();
    long.push(0);
    assert!(all.check(&long).is_err());
    for (at, value) in [(0, 0x00), (2, 0x06), (3, 0x01), (4, 0x01), (37, 0x00)] {
        let mut r = good.clone();
        r[at] = value;
        assert!(all.check(&r).is_err(), "byte {at} = {value:02X}");
    }
    // The vendor tool's old byte-2 numbering isn't sent either (section 13).
    let mut old = shaped(0x66, &[0, 0x83]);
    old[2] = 0x06;
    assert!(all.check(&old).is_err());
    // Slots past each group's last.
    assert!(all.check(&shaped(0x66, &[0x80; 20])).is_ok());
    assert!(all.check(&shaped(0x66, &[0x80; 21])).is_err());
    assert!(all.check(&shaped(0x67, &[0x80; 21])).is_err());
    assert!(all.check(&shaped(0x68, &[0x80; 10])).is_ok());
    assert!(all.check(&shaped(0x68, &[0x80; 11])).is_err());
    // On newer firmware 0x68 is slave board 2, with 20 slots.
    let newer = Gate::new(&[0x67, 0x68], false, NEWER);
    assert!(newer.check(&shaped(0x68, &[0x80; 20])).is_ok());
    assert!(newer.check(&shaped(0x68, &[0x80; 21])).is_err());
    assert!(newer.check(&packet(G1)).is_err(), "no grip group without a one-LED grip");
    // Only the groups of the device's layout; the grip group only on a stick base.
    let throttle = Gate::new(&[GROUP_ON_BOARD], false, OLDER);
    assert!(throttle.check(&shaped(0x66, &[0x83])).is_ok());
    for group in [0x65, 0x67, 0x68] {
        assert!(throttle.check(&shaped(group, &[0x83])).is_err());
    }
    assert!(Gate::new(&[0x65, 0x66], false, OLDER).check(&packet(G1)).is_err());
    assert!(throttle.check(&packet(G10)).is_ok());
}

#[test]
fn the_driver_cant_build_a_report_the_gate_refuses_to_pass_through() {
    // The gate stands in `Port::send`: a refused report never reaches the handle.
    let (mut dev, io) = throttle();
    let refused = led_report(0x02, &[0x83]);
    assert!(matches!(dev.send(&refused), Err(DeviceError::Protocol(_))));
    let grip = led_report(0x65, &[0x83]);
    assert!(dev.send(&grip).is_err(), "not a stick base");
    assert!(io.features().is_empty());
    // Refusals aren't the device's failures.
    assert_eq!(dev.failures, 0);
}

#[test]
fn only_the_port_writes_and_the_gate_comes_first() {
    let sources = [
        ("mod.rs", include_str!("mod.rs")),
        ("gate.rs", include_str!("gate.rs")),
        ("layout.rs", include_str!("layout.rs")),
        ("rate_test.rs", include_str!("rate_test.rs")),
    ];
    let count =
        |needle: &str| -> usize { sources.iter().map(|(_, s)| s.matches(needle).count()).sum() };
    // One write in the whole driver, and no other way out or in.
    assert_eq!(count("send_feature_report("), 1);
    for other in [
        ".write(",
        "send_output_report",
        "get_input_report",
        "get_feature_report",
        "read_timeout",
    ] {
        assert_eq!(count(other), 0, "{other}");
    }
    let src = sources[0].1;
    // The report is cut to the gate's length first, so the gate checks exactly
    // the bytes that go out.
    let send = src
        .find(
            "    fn send(&mut self, report: &Report) -> DeviceResult<()> {\n        \
             let report = &report[..self.gate.length()];\n        self.gate",
        )
        .unwrap();
    let body = &src[send..send + src[send..].find("\n    }\n").unwrap()];
    let check = body.find("self.gate.check(report)").unwrap();
    let write = body.find("self.io.send_feature_report(report)").unwrap();
    assert!(check < write);
    assert_eq!(body[check..write].matches(';').count(), 1, "nothing in between");
    assert_eq!(body.matches("let report").count(), 1);
    // The handle is touched in `Port::send` only.
    assert_eq!(count(".io."), 1);
}

// --- Tests on the hardware (questions 5, 6 and 17) -------------------------------------------

fn option(dev: &Vpc<impl HidIo + 'static>, key: &str) -> DeviceOption {
    dev.options().into_iter().find(|o| o.key == key).unwrap()
}

#[test]
fn the_grip_led_command_can_be_group_67_slot_1() {
    let (mut dev, io) = stick();
    let command = option(&dev, OPTION_GRIP_COMMAND);
    assert_eq!(command.default, json!(GRIP_COMMANDS[0].1));
    assert_eq!(command.value, json!(GRIP_COMMANDS[0].1));
    assert_eq!(command.group.as_deref(), Some(OPTION_GROUP_LAYOUT));
    dev.write_frame(&[RED]).unwrap();
    assert_eq!(io.features(), [packet(G1)]);
    io.clear();
    dev.set_option(OPTION_GRIP_COMMAND, &json!(GRIP_COMMANDS[1].1)).unwrap();
    assert_eq!(dev.total_leds(), 1);
    dev.write_frame(&[RED]).unwrap();
    // The layout changed while running: the hand-back first, then 02 67 00 00 00 83 … F0.
    assert_eq!(io.features(), [packet(G10), shaped(0x67, &[0x83])]);
    // G1's form no longer passes: the gate knows group 67 only now.
    assert!(dev.send(&led_report(0x65, &[0x83])).is_err());
    let notes = dev.capabilities().notes;
    assert!(notes.iter().any(|n| n.contains("group 67, slot 1")), "{notes:?}");
    assert!(notes.iter().any(|n| n.contains("the grip command of 2026 firmware (a test)")));
    // A chained panel shares group 67: it is left out while the grip uses it.
    dev.set_option(OPTION_CHAINED, &json!("Control Panel #2")).unwrap();
    assert_eq!(dev.zones().len(), 1);
    assert!(dev.capabilities().notes.iter().any(|n| n.contains("isn't lit")));
    // With the grip off, or with group 65 again, the panel is lit.
    dev.set_option(OPTION_GRIP, &json!(false)).unwrap();
    assert_eq!(dev.total_leds(), 17);
    dev.set_option(OPTION_GRIP, &json!(true)).unwrap();
    dev.set_option(OPTION_GRIP_COMMAND, &json!(GRIP_COMMANDS[0].1)).unwrap();
    assert_eq!(dev.total_leds(), 1 + 17);
    assert!(dev.set_option(OPTION_GRIP_COMMAND, &json!("Group 66, slot 1")).is_err());
    all_on_the_list(&io);
    // Only a one-LED grip has the choice; set before the start, nothing goes out.
    let (dev, _) = throttle();
    assert!(dev.options().iter().all(|o| o.key != OPTION_GRIP_COMMAND));
    let io = MockIo::new();
    let mut fresh = Vpc::new(io.clone(), meta("R-VPC Stick WarBRD", 0x40CC), Timing::ZERO).unwrap();
    fresh.set_option(OPTION_GRIP_COMMAND, &json!(GRIP_COMMANDS[1].1)).unwrap();
    assert!(io.features().is_empty());
    assert_eq!(fresh.lanes[0].group, 0x67);
}

#[test]
fn reports_can_go_out_as_37_bytes_without_the_end_marker() {
    let (mut dev, io) = stick();
    let length = option(&dev, OPTION_REPORT_LENGTH);
    assert_eq!(length.default, json!(REPORT_LENGTHS[0]));
    assert_eq!(length.group.as_deref(), Some(OPTION_GROUP_OUTPUT));
    dev.set_option(OPTION_REPORT_LENGTH, &json!(REPORT_LENGTHS[1])).unwrap();
    assert!(io.features().is_empty(), "the change itself sends nothing");
    assert!(dev.capabilities().notes.iter().any(|n| n.contains("37 bytes")));
    dev.write_frame(&[RED]).unwrap();
    dev.stop().unwrap();
    // G1 and G10 without their last byte.
    let short_g1 = packet(G1)[..SHORT_LEN].to_vec();
    let short_g10 = packet(G10)[..SHORT_LEN].to_vec();
    assert_eq!(io.features(), [short_g1, short_g10]);
    // That gate lets no 38-byte report out, and the usual one no 37-byte report.
    let short = Gate::new(&[0x65], true, OLDER).without_end();
    assert!(short.check(&packet(G1)[..SHORT_LEN]).is_ok());
    assert!(short.check(&packet(G1)).is_err());
    assert!(Gate::new(&[0x65], true, OLDER).check(&packet(G1)[..SHORT_LEN]).is_err());
    // Back to 38 bytes.
    dev.start().unwrap();
    io.clear();
    dev.set_option(OPTION_REPORT_LENGTH, &json!(REPORT_LENGTHS[0])).unwrap();
    dev.write_frame(&[RED]).unwrap();
    assert_eq!(io.features(), [packet(G1)]);
    assert!(dev.set_option(OPTION_REPORT_LENGTH, &json!("39 bytes")).is_err());
}

#[test]
fn the_rate_can_be_capped_at_the_test_rates() {
    let (mut dev, _) = stick();
    let rate = option(&dev, OPTION_RATE);
    let want = candela_core::OptionKind::Number {
        min: 1.0,
        max: 25.0,
        step: 0.1,
        unit: String::new(),
    };
    assert_eq!(rate.kind, want);
    for want in [10.0, 12.5, 16.7, 20.0] {
        dev.set_option(OPTION_RATE, &json!(want)).unwrap();
        assert_eq!(dev.capabilities().output.max_fps(), Some(want as f32));
    }
}

/// Starts the rate test and waits until it is over by itself.
fn run_rate_test<I: HidIo + 'static>(dev: &mut Vpc<I>) {
    dev.set_option(OPTION_RATE_TEST, &json!(RATE_TESTS[1])).unwrap();
    assert_eq!(option(dev, OPTION_RATE_TEST).value, json!(RATE_TESTS[1]));
    let test = dev.test.take().expect("the test runs");
    let lane = test.lane;
    let ended = test.wait();
    dev.test_ended(lane, ended);
}

/// Section 8's gap between any two reports, the test's own included.
fn never_closer_than_40_ms(sent: &[Sent]) {
    assert!(sent.windows(2).all(|w| w[1].0 - w[0].0 >= MIN_GAP));
}

#[test]
fn the_rate_test_blinks_the_grip_at_each_rate_and_puts_its_colour_back() {
    let clock = FakeClock::new();
    let took = Duration::from_millis(15);
    let (mut dev, io) = paced(&clock, "R-VPC Stick WarBRD", 0x40CC, took);
    dev.write_frame(&[ORANGE]).unwrap();
    run_rate_test(&mut dev);
    let sent = io.sent();
    // Orange, the test, orange again (G3).
    assert_eq!(sent[0], (Duration::ZERO, packet(G3)));
    let back = sent.last().unwrap();
    assert_eq!(back.1, packet(G3));
    // Six steps of three seconds, from the end of the first write.
    assert_eq!(back.0, took + rate_test::STEP_LENGTH * 6);
    let mut blinks = &sent[1..sent.len() - 1];
    let counts = [15, 30, 38, 50, 60, 75]; // 5, 10, 12.5, 16.7, 20 and 25 a second
    assert_eq!(blinks.len(), counts.iter().sum::<usize>());
    for (period, count) in rate_test::STEPS.into_iter().zip(counts) {
        let (step, rest) = blinks.split_at(count);
        for (i, (_, r)) in step.iter().enumerate() {
            let colour = if i % 2 == 0 {
                rate_test::WHITE
            } else {
                rate_test::OFF
            };
            assert_eq!(r, &shaped(0x65, &[colour]), "{period:?} report {i}");
        }
        assert!(step.windows(2).all(|w| w[1].0 - w[0].0 == period), "{period:?}");
        blinks = rest;
    }
    never_closer_than_40_ms(&sent);
    let wide = Gate::new(&[0x65, 0x66, 0x67, 0x68], true, NEWER);
    assert!(sent.iter().all(|(_, r)| wide.check(r).is_ok()));
    // Over: the option says so, and the driver knows the grip shows orange again.
    assert_eq!(option(&dev, OPTION_RATE_TEST).value, json!("Off"));
    dev.write_frame(&[ORANGE]).unwrap();
    assert_eq!(io.sent().len(), sent.len());
    dev.write_frame(&[RED]).unwrap();
    assert_eq!(io.sent().last().unwrap().1, packet(G1));
    never_closer_than_40_ms(&io.sent());
}

#[test]
fn a_held_rate_blinks_until_another_is_picked() {
    let clock = FakeClock::new();
    let (mut dev, io) = paced(&clock, "R-VPC Stick WarBRD", 0x40CC, Duration::from_millis(15));
    dev.write_frame(&[ORANGE]).unwrap();
    let wait_for = |count: usize| {
        while io.sent().len() < count {
            std::thread::yield_now();
        }
    };
    // 10 a second, then 25 a second, then off: each change puts orange back first.
    dev.set_option(OPTION_RATE_TEST, &json!(RATE_TESTS[3])).unwrap();
    assert_eq!(option(&dev, OPTION_RATE_TEST).value, json!(RATE_TESTS[3]));
    wait_for(20);
    dev.set_option(OPTION_RATE_TEST, &json!(RATE_TESTS[7])).unwrap();
    assert_eq!(option(&dev, OPTION_RATE_TEST).value, json!(RATE_TESTS[7]));
    wait_for(io.sent().len() + 20);
    dev.set_option(OPTION_RATE_TEST, &json!(RATE_TESTS[0])).unwrap();
    assert!(dev.test.is_none());
    assert_eq!(option(&dev, OPTION_RATE_TEST).value, json!("Off"));
    let sent = io.sent();
    never_closer_than_40_ms(&sent);
    let orange = packet(G3);
    let held: Vec<&[Sent]> = sent[1..].split(|(_, r)| *r == orange).collect();
    assert_eq!(held.len(), 3, "orange after each held rate");
    assert!(held[2].is_empty(), "nothing after the last put-back");
    for (step, period) in [(held[0], 100), (held[1], 40)] {
        assert!(step.len() >= 19);
        assert!(step.iter().all(|(_, r)| r[1] == 0x65));
        let gaps = step.windows(2).map(|w| w[1].0 - w[0].0);
        assert!(gaps.into_iter().all(|g| g == Duration::from_millis(period)), "{period} ms");
    }
    drop(dev);
}

#[test]
fn slow_writes_slow_the_rate_test_down_and_never_bunch_it_up() {
    let clock = FakeClock::new();
    let took = Duration::from_millis(70);
    let (mut dev, io) = paced(&clock, "R-VPC Stick WarBRD", 0x40CC, took);
    dev.set_option(OPTION_GRIP_COMMAND, &json!(GRIP_COMMANDS[1].1)).unwrap();
    dev.write_frame(&[BLUE]).unwrap();
    run_rate_test(&mut dev);
    let sent = io.sent();
    never_closer_than_40_ms(&sent);
    // Writes of 70 ms: the 50 and 40 ms steps get one report every 70 ms.
    let test: Vec<&Sent> = sent[1..sent.len() - 1].iter().collect();
    assert!(test.iter().all(|(_, r)| r[1] == 0x67));
    let tail = &test[test.len() - 30..];
    assert!(tail.windows(2).all(|w| w[1].0 - w[0].0 == took));
    assert_eq!(sent.last().unwrap().1, shaped(0x67, &[0xB0]));
}

#[test]
fn the_rate_test_runs_only_while_the_device_runs_and_blinks_the_whole_group() {
    // Set before the start, as a saved option is: nothing happens.
    let io = MockIo::new();
    let mut dev = Vpc::new(io.clone(), meta("R-VPC Stick WarBRD", 0x40CC), Timing::ZERO).unwrap();
    dev.set_option(OPTION_RATE_TEST, &json!(true)).unwrap();
    assert!(dev.test.is_none());
    assert_eq!(option(&dev, OPTION_RATE_TEST).value, json!("Off"));
    assert!(io.features().is_empty());
    // Group 65 with a chained panel would light every LED full white on newer
    // firmware (section 8's power limit): refused.
    dev.start().unwrap();
    dev.set_option(OPTION_CHAINED, &json!("Control Panel #2")).unwrap();
    assert!(dev.set_option(OPTION_RATE_TEST, &json!(true)).is_err());
    assert!(dev.test.is_none());
    // No LED to blink.
    dev.set_option(OPTION_CHAINED, &json!("None")).unwrap();
    dev.set_option(OPTION_GRIP, &json!(false)).unwrap();
    assert!(dev.set_option(OPTION_RATE_TEST, &json!(true)).is_err());
    assert!(io.features().iter().all(|r| r[1] == 0x64), "only hand-backs so far");
    // Several slots (a panel, or a grip of several LEDs whose lit slot isn't
    // known): every slot of the group, quarter white for section 8's power limit.
    let clock = FakeClock::new();
    let (mut dev, io) = paced(&clock, "VPC Panel #2", 0x025B, Duration::ZERO);
    dev.write_frame(&[GREEN; 17]).unwrap();
    run_rate_test(&mut dev);
    let sent = io.sent();
    let blinks = &sent[1..sent.len() - 1];
    // Each step starts lit, then off and lit in turn.
    let lit = shaped(0x66, &[rate_test::QUARTER; 17]);
    let dark = shaped(0x66, &[rate_test::OFF; 17]);
    assert_eq!((&blinks[0].1, &blinks[1].1), (&lit, &dark));
    assert!(blinks.iter().all(|(_, r)| *r == lit || *r == dark));
    assert_eq!(sent.last().unwrap().1, shaped(0x66, &[0x8C; 17]));
}

#[test]
fn stopping_the_device_ends_the_rate_test_before_the_hand_back() {
    let clock = FakeClock::new();
    let (mut dev, io) = paced(&clock, "R-VPC Stick WarBRD", 0x40CC, Duration::from_millis(5));
    dev.write_frame(&[RED]).unwrap();
    dev.set_option(OPTION_RATE_TEST, &json!(true)).unwrap();
    dev.stop().unwrap();
    assert!(dev.test.is_none());
    let sent = io.sent();
    // Whenever the test stopped, the grip got red back and then the hand-back.
    assert_eq!(sent[sent.len() - 2].1, packet(G1));
    assert_eq!(sent.last().unwrap().1, packet(G10));
    // Section 8's 40 ms are per group: the grip's reports keep them.
    let grip: Vec<Sent> = sent.iter().filter(|(_, r)| r[1] == 0x65).cloned().collect();
    never_closer_than_40_ms(&grip);
    drop(dev);
    assert_eq!(io.sent().len(), sent.len(), "nothing after the stop");
}

#[test]
fn putting_back_sends_every_slot_as_the_lighting_wants_it() {
    let plan = rate_test::Plan {
        name: "test".into(),
        lane: 0,
        group: 0x67,
        before: vec![Some(0x83), Some(0x80), None],
        last_sent: None,
        min_gap: MIN_GAP,
        steps: rate_test::STEPS.to_vec(),
        hold: false,
    };
    let (report, shown, handed_back) =
        rate_test::put_back(&plan, &[Some(0x83), Some(0x80), Some(0xB0)]);
    assert_eq!(report.to_vec(), shaped(0x67, &[0x83, 0x80, 0xB0]));
    assert_eq!(shown, [Some(0x83), Some(0x80), Some(0xB0)]);
    assert!(!handed_back);
    // A slot's colour never known: the device's own colours back.
    let (report, shown, handed_back) =
        rate_test::put_back(&plan, &[Some(0x83), Some(0x80), None]);
    assert_eq!(report.to_vec(), packet(G10));
    assert_eq!(shown, [None, None, None]);
    assert!(handed_back);
}

/// Group 0x65 lights a chained panel's LEDs too on newer firmware: the grip's white
/// goes out at the level all 17 of them took, and the panel's own colours again
/// after it.
#[test]
fn a_grip_colour_that_paints_a_chained_panel_stays_within_the_power_limit() {
    let (mut dev, io) = stick();
    dev.set_option(OPTION_CHAINED, &json!("Control Panel #2")).unwrap();
    let mut frame = vec![RED; 18];
    frame[0] = BLACK;
    dev.write_frame(&frame).unwrap();
    io.clear();
    frame[0] = WHITE;
    dev.write_frame(&frame).unwrap();
    assert_eq!(io.features(), [shaped(0x65, &[0xAA]), shaped(0x67, &[0x83; 17])]);
    // Unchanged: nothing more.
    io.clear();
    dev.write_frame(&frame).unwrap();
    assert!(io.features().is_empty());
    // Without a panel the grip is as bright as ever.
    let (mut dev, io) = stick();
    dev.write_frame(&[WHITE]).unwrap();
    assert_eq!(io.features(), [shaped(0x65, &[0xBF])]);
}

/// Section 8's power limit: a Control Panel #2 restarted with 13 to 14 of its 17
/// LEDs at full white and took all 17 at level 2, so a report asking for more
/// light than that goes out dimmed as a whole; one within it is left alone.
#[test]
fn a_report_of_many_full_leds_is_dimmed_to_the_power_limit() {
    let white = Rgb::new(255, 255, 255);
    let (mut dev, io) = device("VPC Panel #2", 0x025B);
    dev.write_frame(&[white; 17]).unwrap();
    assert_eq!(io.features(), [shaped(0x66, &[0xAA; 17])], "all 17 at level 2");
    // Eight full-white LEDs are within the limit.
    io.clear();
    let mut frame = vec![BLACK; 17];
    frame[..8].fill(white);
    dev.write_frame(&frame).unwrap();
    let mut slots = [0x80; 17];
    slots[..8].fill(0xBF);
    assert_eq!(io.features(), [shaped(0x66, &slots)]);
    // Fourteen are not, whatever the rest shows: every LED is dimmed alike.
    io.clear();
    frame[..14].fill(white);
    frame[14..].fill(RED);
    dev.write_frame(&frame).unwrap();
    let mut slots = [0xAA; 17];
    slots[14..].fill(0x82);
    assert_eq!(io.features(), [shaped(0x66, &slots)]);
    // No report of any frame is over the limit.
    for n in 0..=17 {
        for c in [white, Rgb::new(255, 255, 0), Rgb::new(200, 100, 255), Rgb::new(120, 120, 120)] {
            let mut frame = vec![Rgb::new(40, 40, 40); 17];
            frame[..n].fill(c);
            let sum: u32 = encode_within_budget(&frame).iter().map(|&b| power(b)).sum();
            assert!(sum <= POWER_BUDGET, "{n} LEDs of {c:?}: {sum}");
        }
    }
}
