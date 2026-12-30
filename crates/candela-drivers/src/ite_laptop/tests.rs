//! Tests from `docs/protocols/ite-laptop-keyboards.md`: the golden packets of
//! section 13 (G1 to G12), the allow-list against section 11, the identity of
//! section 2.1 and the sequences of section 7.

use super::gate::{Gate, Out};
use super::keys::{self, Wiring};
use super::light_bar::{self, LightBar};
use super::messages::{
    COLUMNS_8291, bar_colour, bar_show, choose_row, firmware_read, key_brightness, key_colour,
    key_id, per_key_mode, row,
};
use super::per_key::{Ite829x, Ite8291, MAX_FPS_829X, MAX_FPS_8291};
use super::*;
use crate::hid_util::MockIo;
use crate::laptop_usb::tests::{descriptor, packet};
use crate::rules::DeviceRule;
use crate::{Interface, Matcher, gigabyte_rgb_fusion2, hid_lamparray, lenovo_legion};
use candela_core::sleep::SleepShow;
use candela_core::{Resend, Rgb, StillWear, ZoneLayout};
use serde_json::json;
use std::collections::HashSet;

const RED: Rgb = Rgb::new(0xFF, 0, 0);
const GREEN: Rgb = Rgb::new(0, 0xFF, 0);
const BLUE: Rgb = Rgb::new(0, 0, 0xFF);
const WHITE: Rgb = Rgb::new(0xFF, 0xFF, 0xFF);
const ORANGE: Rgb = Rgb::new(0xFF, 0x80, 0);
const BLACK: Rgb = Rgb::BLACK;

/// A control message: `00` and its 8 data bytes as the description lists them.
fn c(hex: &str) -> Vec<u8> {
    packet(&format!("00 {hex}"), CONTROL_LEN)
}

/// An 829x message.
fn k(hex: &str) -> Vec<u8> {
    packet(hex, KEY_LEN)
}

fn info(v: Variant) -> DeviceInfo {
    let meta = Meta {
        id: format!("{DRIVER}:test"),
        location: "/dev/hidraw7".into(),
        serial: None,
    };
    device_info(meta, v)
}

/// An 8291 that answered the firmware read as golden packet 6, started, with
/// nothing recorded yet.
fn ite8291() -> (Ite8291<MockIo>, MockIo) {
    let io = MockIo::new();
    io.push_feature_reply(c("80 01 02 00 00"));
    let mut dev = Ite8291::connect(io.clone(), info(Variant::Ite8291)).unwrap();
    // G6: the read, and nothing else before the start.
    assert_eq!(io.features(), [c("80 00 00 00 00 00 00 00")]);
    assert_eq!(dev.info().firmware.as_deref(), Some("1.2.0.0"));
    io.clear();
    dev.start().unwrap();
    (dev, io)
}

fn ite829x() -> (Ite829x<MockIo>, MockIo) {
    let io = MockIo::new();
    let mut dev = Ite829x::new(io.clone(), info(Variant::Ite829x));
    dev.start().unwrap();
    assert!(io.sequence().is_empty(), "nothing at the start");
    (dev, io)
}

fn bar() -> (LightBar<MockIo>, MockIo) {
    let io = MockIo::new();
    let mut dev = LightBar::new(io.clone(), info(Variant::LightBar));
    dev.start().unwrap();
    assert!(io.sequence().is_empty(), "nothing at the start");
    (dev, io)
}

/// The LED of the key named `name`.
fn led(dev: &dyn Device, name: &str) -> usize {
    dev.zones()[0]
        .led_names
        .iter()
        .position(|n| n == name)
        .unwrap_or_else(|| panic!("no key {name}"))
}

/// A frame of `dev` with these keys lit and every other black.
fn frame(dev: &dyn Device, lit: &[(&str, Rgb)]) -> Vec<Rgb> {
    let mut colors = vec![BLACK; dev.total_leds()];
    for &(name, c) in lit {
        colors[led(dev, name)] = c;
    }
    colors
}

// --- The golden packets (section 13) ----------------------------------------------

#[test]
fn the_8291s_golden_packets() {
    // G1, G2, G5's neighbour G6.
    assert_eq!(per_key_mode(0x32).to_vec(), c("08 02 33 00 32 00 00 00"));
    assert_eq!(choose_row(5).to_vec(), c("16 00 05 00 00 00 00 00"));
    assert_eq!(firmware_read().to_vec(), c("80 00 00 00 00 00 00 00"));
    // G3: a row all red, 65 bytes in hidapi's buffer: 00 00, 42 × 00, 21 × FF.
    let red = row(&[RED; COLUMNS_8291 as usize]);
    let mut want = vec![0u8; 2 + 42];
    want.extend([0xFF; 21]);
    assert_eq!(red.to_vec(), want);
    // G4: column 0 blue and column 20 green: data bytes 1 and 42, one more in the
    // buffer.
    let mut colours = [BLACK; COLUMNS_8291 as usize];
    colours[0] = BLUE;
    colours[20] = GREEN;
    let mut want = vec![0u8; ROW_LEN];
    want[1 + 1] = 0xFF;
    want[1 + 42] = 0xFF;
    assert_eq!(row(&colours).to_vec(), want);
    // G6: the version in the answer.
    assert_eq!(
        messages::firmware_version(&c("80 01 02 00 00")).as_deref(),
        Some("1.2.0.0")
    );
}

#[test]
fn the_829xs_and_the_light_bars_golden_packets() {
    assert_eq!(key_colour(0x00, RED).to_vec(), k("CC 01 00 FF 00 00")); // G7
    assert_eq!(key_colour(key_id(2, 6), WHITE).to_vec(), k("CC 01 46 FF FF FF")); // G8
    assert_eq!(key_colour(key_id(5, 19), BLUE).to_vec(), k("CC 01 B3 00 00 FF")); // G9
    assert_eq!(key_colour(key_id(3, 4), GREEN).to_vec(), k("CC 01 64 00 FF 00")); // G10
    assert_eq!(key_brightness(0x0A).to_vec(), k("CC 09 0A 02 00 00")); // G11
    // G12.
    assert_eq!(bar_colour(ORANGE).to_vec(), c("14 00 01 FF 80 00 00 00"));
    assert_eq!(bar_show(0x64).to_vec(), c("08 22 01 01 64 01 00 00"));
    // Each passes its controller's gate; G9's key isn't on the map, its id is.
    let mut keys = Gate::new(Variant::Ite829x);
    keys.open();
    for p in [
        "CC 01 00 FF 00 00",
        "CC 01 46 FF FF FF",
        "CC 01 B3 00 00 FF",
        "CC 01 64 00 FF 00",
        "CC 09 0A 02 00 00",
    ] {
        assert!(keys.check(&Out::Feature(&k(p))).is_ok(), "{p}");
    }
    let mut lights = Gate::new(Variant::LightBar);
    lights.open();
    for p in ["14 00 01 FF 80 00 00 00", "08 22 01 01 64 01 00 00"] {
        assert!(lights.check(&Out::Feature(&c(p))).is_ok(), "{p}");
    }
}

// --- The 8291 (section 7.1) ------------------------------------------------------

#[test]
fn an_8291_frame_is_the_mode_then_six_rows() {
    let (mut dev, io) = ite8291();
    // Esc is row 5 (the top), column 0; Left Ctrl row 0, column 0.
    let colors = frame(&dev, &[("Esc", BLUE), ("Left Ctrl", RED)]);
    dev.write_frame(&colors).unwrap();
    let mut want = vec![(true, c("08 02 33 00 32 00 00 00"))]; // G1
    for r in 0..6u8 {
        want.push((true, choose_row(r).to_vec()));
        let mut data = vec![0u8; ROW_LEN];
        match r {
            0 => data[2 + 42] = 0xFF, // red of column 0
            5 => data[2] = 0xFF,      // blue of column 0
            _ => {}
        }
        want.push((false, data));
    }
    assert_eq!(io.sequence(), want);
    // The last row chosen is G2.
    assert_eq!(io.features().last().unwrap(), &c("16 00 05 00 00 00 00 00"));
}

#[test]
fn an_8291_sends_a_frame_once_and_again_when_asked() {
    let (mut dev, io) = ite8291();
    let colors = frame(&dev, &[("Space", WHITE)]);
    dev.write_frame(&colors).unwrap();
    assert_eq!(io.sequence().len(), 13, "one mode message, six rows chosen, six rows");
    io.clear();
    dev.write_frame(&colors).unwrap();
    assert!(io.sequence().is_empty(), "an unchanged frame isn't sent");
    assert_eq!(dev.resend(), Resend::DEFAULT);
    dev.forget_shown();
    dev.write_frame(&colors).unwrap();
    assert_eq!(io.sequence().len(), 13);
    // After a failed row, the whole of the next frame goes out.
    io.clear();
    io.fail_writes(1);
    let other = frame(&dev, &[("Space", RED)]);
    assert!(dev.write_frame(&other).is_err());
    io.clear();
    dev.write_frame(&other).unwrap();
    assert_eq!(io.sequence().len(), 13);
    // A frame of the wrong length is refused before anything goes out.
    io.clear();
    assert!(dev.write_frame(&[RED; 3]).is_err());
    assert!(io.sequence().is_empty());
}

#[test]
fn an_8291_that_doesnt_answer_the_firmware_read_gets_nothing_else() {
    for reply in [None, Some(vec![0u8, 0x80, 1, 2])] {
        let io = MockIo::new();
        if let Some(r) = &reply {
            io.push_feature_reply(r.clone());
        }
        assert!(Ite8291::connect(io.clone(), info(Variant::Ite8291)).is_err(), "{reply:?}");
        assert_eq!(io.features(), [c("80")]);
        assert!(io.writes().is_empty());
    }
}

#[test]
fn an_8291_sends_nothing_while_stopped() {
    let (mut dev, io) = ite8291();
    let colors = frame(&dev, &[("Esc", RED)]);
    dev.stop().unwrap();
    assert!(io.sequence().is_empty(), "nothing at the stop");
    assert!(dev.write_frame(&colors).is_err());
    assert!(io.sequence().is_empty());
}

#[test]
fn the_wiring_is_the_users_choice() {
    let (mut dev, io) = ite8291();
    let option = &dev.options()[0];
    assert_eq!(option.key, keys::OPTION_WIRING);
    let names = |dev: &Ite8291<MockIo>| dev.zones()[0].led_names.clone();
    let usual = names(&dev);
    assert!(dev.set_option(keys::OPTION_WIRING, &json!("Other")).is_ok());
    assert_ne!(names(&dev), usual);
    assert!(names(&dev).contains(&"Enter 2".to_string()));
    assert!(dev.set_option(keys::OPTION_WIRING, &json!("Somewhere")).is_err());
    assert!(dev.set_option("speed", &json!(3)).is_err());
    assert!(io.sequence().is_empty(), "choosing sends nothing");
    // The next frame has the new keys.
    let colors = frame(&dev, &[("Enter 2", RED)]);
    dev.write_frame(&colors).unwrap();
    let rows = io.writes();
    assert_eq!(rows[3][2 + 42 + 14], 0xFF, "row 3, column 14, red");
}

// --- The 829x (section 7.2) ------------------------------------------------------

#[test]
fn an_829x_sends_the_brightness_then_the_keys_that_changed() {
    let (mut dev, io) = ite829x();
    let colors = frame(&dev, &[("Esc", RED), ("T", WHITE), ("D", GREEN)]);
    dev.write_frame(&colors).unwrap();
    let sent = io.features();
    assert_eq!(sent[0], k("CC 09 0A 02 00 00")); // G11
    assert_eq!(sent.len(), 1 + dev.total_leds());
    for p in ["CC 01 00 FF 00 00", "CC 01 46 FF FF FF", "CC 01 64 00 FF 00"] {
        assert!(sent.contains(&k(p)), "{p}"); // G7, G8, G10
    }
    assert!(sent.contains(&k("CC 01 01 00 00 00")), "F1 black");
    io.clear();
    dev.write_frame(&colors).unwrap();
    assert!(io.features().is_empty(), "nothing changed");
    let mut next = colors.clone();
    next[led(&dev, "T")] = BLUE;
    dev.write_frame(&next).unwrap();
    assert_eq!(io.features(), [k("CC 09 0A 02 00 00"), k("CC 01 46 00 00 FF")]);
    io.clear();
    dev.forget_shown();
    dev.write_frame(&next).unwrap();
    assert_eq!(io.features().len(), 1 + dev.total_leds());
    assert!(io.writes().is_empty(), "no output reports");
    dev.stop().unwrap();
    io.clear();
    assert!(dev.write_frame(&colors).is_err());
    assert!(io.features().is_empty());
}

#[test]
fn the_keyboards_are_live() {
    let (a, _) = ite8291();
    let (b, _) = ite829x();
    assert_eq!(a.capabilities().output.max_fps(), Some(MAX_FPS_8291));
    assert_eq!(b.capabilities().output.max_fps(), Some(MAX_FPS_829X));
}

// --- The light bar (section 7.3) -------------------------------------------------

#[test]
fn the_light_bar_gets_still_colours_only() {
    let (mut dev, io) = bar();
    let caps = dev.capabilities();
    assert_eq!(caps.output.still(), Some(light_bar::EVERY));
    // Each change is two messages that may be stored: two writes of the budget.
    assert_eq!(dev.still_wear(), StillWear::MAY_STORE.costing(2));
    assert_eq!((dev.still_wear().stores, dev.still_wear().writes), (false, 2));
    assert_eq!(dev.resend(), Resend::NEVER);
    assert!(!dev.sleep_lighting().any());
    let show = SleepShow::Off;
    assert!(dev.show_sleep(&show).is_err());
    assert!(io.sequence().is_empty());
    // G12, then nothing for the same colour.
    dev.write_frame(&[ORANGE]).unwrap();
    assert_eq!(io.features(), [c("14 00 01 FF 80 00 00 00"), c("08 22 01 01 64 01 00 00")]);
    io.clear();
    dev.write_frame(&[ORANGE]).unwrap();
    assert!(io.sequence().is_empty());
    // Black is colour 00 00 00, never an off message.
    dev.write_frame(&[BLACK]).unwrap();
    assert_eq!(io.features(), [c("14 00 01 00 00 00 00 00"), c("08 22 01 01 64 01 00 00")]);
    io.clear();
    assert!(dev.write_frame(&[RED, RED]).is_err());
    dev.stop().unwrap();
    assert!(dev.write_frame(&[RED]).is_err());
    assert!(io.sequence().is_empty());
}

// --- The allow-list (section 11) -------------------------------------------------

/// Every message here is refused by an open gate of `v`.
fn all_refused(v: Variant, outs: &[Out<'_>]) {
    let mut gate = Gate::new(v);
    gate.open();
    for out in outs {
        assert!(gate.check(out).is_err(), "{v:?} let {out:?} through");
    }
}

#[test]
fn nothing_forbidden_passes_the_8291s_gate() {
    let forbidden = [
        // The mode message with save set.
        c("08 02 33 00 32 00 00 01"),
        // Built-in effects, and the "freeze" speed.
        c("08 02 02 05 32 01 00 00"),
        c("08 02 03 05 32 08 01 00"),
        c("08 02 11 0A 32 00 00 00"),
        c("08 02 03 0B 32 00 00 00"),
        c("08 02 33 0B 32 00 00 00"),
        // Per-key mode with an effect colour, direction or speed.
        c("08 02 33 01 32 00 00 00"),
        c("08 02 33 00 32 01 00 00"),
        c("08 02 33 00 32 00 01 00"),
        // Brightness above 50.
        c("08 02 33 00 33 00 00 00"),
        // Off, which Candela doesn't use (G5), and power bytes other than on.
        c("08 01 00 00 00 00 00 00"),
        c("08 03 33 00 32 00 00 00"),
        // The palette, "brightness only", "announce chunks".
        c("14 00 01 FF 00 00 00 00"),
        c("09 02 32 00 00 00 00 00"),
        c("12 00 00 08 00 00 00 00"),
        // The effect read, which Candela doesn't use.
        c("88 00 00 00 00 00 00 00"),
        // A row that isn't there, a read with stray bytes.
        c("16 00 06 00 00 00 00 00"),
        c("16 01 00 00 00 00 00 00"),
        c("80 00 00 00 00 00 00 01"),
        // The command in the report id's place (OR's form on Linux), or without
        // the 00.
        packet("08 08 02 33 00 32 00 00 00", CONTROL_LEN),
        packet("08 02 33 00 32 00 00 00", 8),
        packet("00 08 02 33 00 32 00 00 00 00", 10),
    ];
    let outs: Vec<Out<'_>> = forbidden.iter().map(|r| Out::Feature(r)).collect();
    all_refused(Variant::Ite8291, &outs);
    // A row report without a row chosen first, and one of the wrong length.
    let row = row(&[RED; COLUMNS_8291 as usize]);
    all_refused(Variant::Ite8291, &[Out::Output(&row)]);
    let mut gate = Gate::new(Variant::Ite8291);
    gate.open();
    let chosen = choose_row(2);
    gate.check(&Out::Feature(&chosen)).unwrap();
    gate.after(&Out::Feature(&chosen), true);
    assert!(gate.check(&Out::Output(&row[..64])).is_err());
    let mut odd = row;
    odd[1] = 1;
    assert!(gate.check(&Out::Output(&odd)).is_err(), "the row's own byte is 00");
    // After a chosen row, its report and nothing else.
    assert!(gate.check(&Out::Feature(&per_key_mode(0x32))).is_err());
    assert!(gate.check(&Out::Feature(&chosen)).is_err());
    assert!(gate.check(&Out::Output(&row)).is_ok());
    gate.after(&Out::Output(&row), true);
    assert!(gate.check(&Out::Output(&row)).is_err(), "exactly one row report");
    // A row chosen that failed leaves nothing to follow.
    gate.after(&Out::Feature(&chosen), false);
    assert!(gate.check(&Out::Output(&row)).is_err());
    // While stopped only the firmware read passes.
    let closed = Gate::new(Variant::Ite8291);
    assert!(closed.check(&Out::Feature(&firmware_read())).is_ok());
    for r in [per_key_mode(0x32), choose_row(0)] {
        assert!(closed.check(&Out::Feature(&r)).is_err());
    }
}

#[test]
fn nothing_forbidden_passes_the_829xs_gate() {
    let forbidden = [
        // Save to BIOS and its clearing.
        k("CC 20 01 00 00 00"),
        k("CC 20 00 00 00 00"),
        // Animations, "stop animation" (question 2) and effect colours.
        k("CC 00 03 00 00 00"),
        k("CC 00 01 00 00 00"),
        k("CC 00 09 00 00 00"),
        k("CC 0A 01 FF 00 00"),
        k("CC 0B 01 00 00 00"),
        k("CC 15 01 FF 00 00"),
        k("CC 16 01 FF 00 00"),
        k("CC 17 01 FF 00 00"),
        k("CC 18 01 FF 00 00"),
        // Brightness above 10, and with OR's byte 3 or anything after it.
        k("CC 09 0B 02 00 00"),
        k("CC 09 0A 00 00 00"),
        k("CC 09 0A 02 01 00"),
        // A column past 19, a row past 5.
        k("CC 01 14 FF 00 00"),
        k("CC 01 1F FF 00 00"),
        k("CC 01 C0 FF 00 00"),
        // Another report id or length.
        k("00 01 00 FF 00 00"),
        packet("CC 01 00 FF 00 00 00", 7),
        packet("CC 01 00 FF 00", 5),
        packet("CC 01 00 FF 00 00", 64),
        // The 8291's and the light bar's messages.
        c("08 02 33 00 32 00 00 00"),
        c("14 00 01 FF 80 00 00 00"),
    ];
    let mut outs: Vec<Out<'_>> = forbidden.iter().map(|r| Out::Feature(r)).collect();
    let as_output = k("CC 01 00 FF 00 00");
    outs.push(Out::Output(&as_output));
    all_refused(Variant::Ite829x, &outs);
    let closed = Gate::new(Variant::Ite829x);
    assert!(closed.check(&Out::Feature(&key_brightness(0x0A))).is_err());
}

#[test]
fn nothing_forbidden_passes_the_light_bars_gate() {
    let forbidden = [
        // The off and on sequences the sources disagree on.
        c("12 00 00 00 00 00 00 00"),
        c("1A 00 00 00 00 00 00 00"),
        c("08 05 00 00 00 00 00 00"),
        c("08 01 00 00 00 00 00 00"),
        // Brightness above 100, other effects, slots, speeds.
        c("08 22 01 01 65 01 00 00"),
        c("08 22 02 01 64 01 00 00"),
        c("08 22 01 02 64 01 00 00"),
        c("08 22 01 01 64 02 00 00"),
        c("14 00 02 FF 80 00 00 00"),
        c("14 00 01 FF 80 00 01 00"),
        // The 8291's messages and the firmware read.
        c("08 02 33 00 32 00 00 00"),
        c("16 00 00 00 00 00 00 00"),
        c("80 00 00 00 00 00 00 00"),
        k("CC 01 00 FF 00 00"),
    ];
    let mut outs: Vec<Out<'_>> = forbidden.iter().map(|r| Out::Feature(r)).collect();
    let as_output = bar_colour(RED);
    outs.push(Out::Output(&as_output));
    all_refused(Variant::LightBar, &outs);
    let closed = Gate::new(Variant::LightBar);
    assert!(closed.check(&Out::Feature(&bar_colour(RED))).is_err());
}

/// A gate that refuses keeps the message from the controller: `Port::send` is the
/// only write.
#[test]
fn only_the_port_writes() {
    let io = MockIo::new();
    let mut port = Port::new(io.clone(), Gate::new(Variant::Ite8291));
    assert!(port.send(Out::Feature(&per_key_mode(0x32))).is_err());
    port.gate.open();
    assert!(port.send(Out::Feature(&c("08 02 33 00 32 00 00 01"))).is_err());
    assert!(port.send(Out::Output(&row(&[RED; 21]))).is_err());
    assert!(io.sequence().is_empty());
}

// --- Which devices (section 2) ---------------------------------------------------

#[test]
fn each_product_is_opened_on_its_id_and_collection_only() {
    assert_eq!(SUPPORTED.len(), 3);
    for (e, v) in SUPPORTED.iter().zip(Variant::ALL) {
        let (page, usage) = v.collection();
        assert_eq!((e.vid, e.pid), (0x048D, Some(v.pid())));
        assert_eq!((e.usage_page, e.usage), (Some(page), Some(usage)));
        assert!(e.experimental && e.driver == DRIVER);
        let number = v.interface().unwrap_or(-1);
        assert_eq!(admit(0x048D, v.pid(), number, page, usage), Ok(v));
    }
    let wrong = [
        // Each one's collection on the others' ids (8910's is the Legion and
        // Gigabyte drivers' too).
        (0x600B, 1, 0xFF89, 0x00CC),
        (0x600B, 1, 0xFF03, 0x0002),
        (0x7001, -1, 0xFF03, 0x0001),
        (0x7001, -1, 0xFF89, 0x00CC),
        (0x8910, -1, 0xFF03, 0x0001),
        (0x8910, -1, 0xFF03, 0x0002),
        (0x8910, -1, 0xFF89, 0x0007),
        // The 8291 on another interface, or where the platform doesn't tell.
        (0x600B, 0, 0xFF03, 0x0001),
        (0x600B, -1, 0xFF03, 0x0001),
        // Its LampArray collection.
        (0x600B, 1, 0x0059, 0x0001),
        // The products section 2 names only.
        (0x6004, 1, 0xFF03, 0x0001),
        (0x6006, 1, 0xFF03, 0x0001),
        (0x600A, 1, 0xFF03, 0x0001),
        (0xCE00, 1, 0xFF03, 0x0001),
        (0x6010, -1, 0xFF03, 0x0002),
        (0x7000, -1, 0xFF03, 0x0002),
        (0x8297, -1, 0xFF89, 0x00CC),
        // Ids one off.
        (0x8911, -1, 0xFF89, 0x00CC),
        (0x600C, 1, 0xFF03, 0x0001),
        (0x7002, -1, 0xFF03, 0x0002),
    ];
    for (pid, number, page, usage) in wrong {
        assert!(
            admit(0x048D, pid, number, page, usage).is_err(),
            "{pid:04x} {page:04x}:{usage:04x}"
        );
    }
    assert!(admit(0x048C, 0x8910, -1, 0xFF89, 0x00CC).is_err());
}

/// Section 2.1: a made-up list of ITE devices, each with Candela's three drivers
/// for ITE's vendor id: every interface goes to its own driver or none, and each
/// of the three refuses the others' devices.
#[test]
fn the_three_ite_drivers_keep_to_their_own_devices() {
    let listed = [
        // (pid, interface, page, usage), and the driver it is for.
        ((0x8910, 0, 0xFF89, 0x00CC), Some(DRIVER)),
        ((0x600B, 1, 0xFF03, 0x0001), Some(DRIVER)),
        ((0x7001, 0, 0xFF03, 0x0002), Some(DRIVER)),
        ((0xC955, 0, 0xFF89, 0x00CC), Some(lenovo_legion::DRIVER)),
        ((0xC977, 0, 0xFF89, 0x0007), Some(lenovo_legion::DRIVER)),
        ((0x8297, 0, 0xFF89, 0x00CC), Some(gigabyte_rgb_fusion2::DRIVER)),
        ((0x5711, 1, 0xFF89, 0x00CC), Some(gigabyte_rgb_fusion2::DRIVER)),
        ((0x8910, 0, 0xFF89, 0x0007), None),
        ((0x8910, 0, 0xFF03, 0x0001), None),
        ((0x600B, 0, 0xFF03, 0x0001), None),
        ((0x600B, 1, 0xFF03, 0x0002), None),
        ((0x7001, 0, 0xFF03, 0x0001), None),
        ((0x6004, 1, 0xFF03, 0x0001), None),
        ((0x6010, 0, 0xFF03, 0x0002), None),
        ((0x8911, 0, 0xFF89, 0x00CC), None),
    ];
    let matcher = Matcher::new(&[]);
    for ((pid, number, page, usage), want) in listed {
        let iface = Interface::new(0x048D, pid, number, page, usage, "/dev/hidraw4");
        let got = matcher.find(&iface).map(|m| m.entry.driver);
        assert_eq!(got, want, "{pid:04x} {page:04x}:{usage:04x}");
        // This driver refuses every device that isn't its own, also when it is
        // handed one.
        if want != Some(DRIVER) {
            assert!(admit(0x048D, pid, number, page, usage).is_err(), "{pid:04x}");
        }
    }
    // The other two drivers list none of these ids (their own tests check that
    // they refuse them when handed one).
    for e in crate::supported_devices() {
        if e.driver == lenovo_legion::DRIVER || e.driver == gigabyte_rgb_fusion2::DRIVER {
            assert!(!SUPPORTED.iter().any(|s| (s.vid, s.pid) == (e.vid, e.pid)), "{e:?}");
        }
    }
    // A keyboard with a LampArray collection is the LampArray driver's.
    let lamps = Interface::new(0x048D, 0x600B, 1, 0x59, 0x01, "/dev/hidraw5");
    assert_eq!(
        matcher.find(&lamps).map(|m| m.entry.driver),
        Some(hid_lamparray::DRIVER)
    );
    assert!(laptop_usb::LEAVE_LAMP_ARRAYS.contains(&DRIVER));
}

/// Section 2.1 and question 4: a device rule can't hand these ids to another
/// driver, as they are supported; one that hands this driver another id passes the
/// rule's checks, and the driver refuses it by its real ids.
#[test]
fn a_device_rule_cant_move_these_ids() {
    let rule = |usb: &str, like: &str| {
        DeviceRule::parse(
            &json!({
                "id": "test.ite", "name": "Test",
                "usb": { "vid": "048d", "pid": usb }, "like": { "vid": "048d", "pid": like }
            })
            .to_string(),
        )
    };
    for (usb, like) in [
        ("8910", "c955"),
        ("8910", "8297"),
        ("600b", "c955"),
        ("7001", "8297"),
        ("c955", "8910"),
        ("8297", "8910"),
    ] {
        let e = rule(usb, like).unwrap_err();
        assert!(e.contains("already supports"), "{usb} like {like}: {e}");
    }
    let r = rule("8912", "8910").unwrap();
    let entry = r.entry().unwrap();
    assert_eq!(entry.driver, DRIVER);
    assert!(admit(0x048D, 0x8912, -1, 0xFF89, 0x00CC).is_err());
}

#[test]
fn the_8291_is_opened_with_revision_003_only() {
    assert_eq!(wrong_revision(0x0003), None);
    for r in [0x0002, 0x0001, 0x0100, 0x0103, 0x0000] {
        assert!(wrong_revision(r).is_some(), "{r:04x}");
    }
}

#[test]
fn the_829x_is_left_alone_on_the_sirius_1601_and_1602() {
    assert!(refused_sku(Some("SIRIUS1601")).is_some());
    assert!(refused_sku(Some(" sirius1602\n")).is_some());
    for sku in [Some("SIRIUS1603"), Some("STELLARIS1XA05"), Some(""), None] {
        assert_eq!(refused_sku(sku), None, "{sku:?}");
    }
}

#[test]
fn the_report_descriptor_must_have_what_is_sent() {
    let both = |feature: Option<u8>, f: u16, out: u16| {
        let mut d = descriptor(Kind::Feature, feature, f);
        d.extend(descriptor(Kind::Output, None, out));
        d
    };
    assert!(check_reports(Variant::Ite8291, &both(None, 8, 64)).is_ok());
    assert!(check_reports(Variant::Ite8291, &descriptor(Kind::Feature, None, 8)).is_err());
    assert!(check_reports(Variant::Ite8291, &both(None, 9, 64)).is_err());
    assert!(check_reports(Variant::Ite8291, &both(None, 8, 32)).is_err());
    assert!(check_reports(Variant::Ite8291, &both(Some(0x08), 8, 64)).is_err());
    assert!(check_reports(Variant::LightBar, &descriptor(Kind::Feature, None, 8)).is_ok());
    assert!(check_reports(Variant::LightBar, &descriptor(Kind::Feature, Some(0x14), 8)).is_err());
    assert!(check_reports(Variant::LightBar, &descriptor(Kind::Output, None, 8)).is_err());
    for n in [5, 32, 63] {
        assert!(check_reports(Variant::Ite829x, &descriptor(Kind::Feature, Some(0xCC), n)).is_ok());
    }
    assert!(check_reports(Variant::Ite829x, &descriptor(Kind::Feature, Some(0xCC), 4)).is_err());
    assert!(check_reports(Variant::Ite829x, &descriptor(Kind::Feature, None, 5)).is_err());
}

// --- The keys (section 9) --------------------------------------------------------

/// Each key once, each LED once in its grid, every LED on the controller's grid.
fn check_layout(keys: &[keys::Key], bottom_first: bool, columns: u8) {
    let names: HashSet<&str> = keys.iter().map(|k| k.name).collect();
    assert_eq!(names.len(), keys.len(), "a key twice");
    let cells: HashSet<(u8, u8)> = keys.iter().map(|k| (k.row, k.col)).collect();
    assert_eq!(cells.len(), keys.len(), "an LED twice");
    assert!(keys.iter().all(|k| k.row < 6 && k.col < columns));
    let zone = keys::zone(keys, bottom_first);
    assert_eq!(zone.led_count, keys.len());
    let ZoneLayout::Matrix { width, height, map } = &zone.layout else {
        panic!("not a grid");
    };
    assert_eq!((*width, *height), (u16::from(columns), 6));
    let mut seen: Vec<u16> = map.iter().flatten().copied().collect();
    seen.sort_unstable();
    assert_eq!(seen, (0..keys.len() as u16).collect::<Vec<_>>());
    // The top row of the grid is the function keys' row.
    let esc = keys.iter().position(|k| k.name == "Esc").unwrap() as u16;
    assert_eq!(map[0], Some(esc));
}

#[test]
fn the_keys_are_the_descriptions() {
    for wiring in [Wiring::Usual, Wiring::Other, Wiring::Stellaris] {
        check_layout(&keys::ite8291(wiring), true, 21);
    }
    check_layout(&keys::ite829x(), false, 20);
    let find = |keys: &[keys::Key], name: &str| {
        keys.iter()
            .find(|k| k.name == name)
            .map(|k| (k.row, k.col))
    };
    // 9.1, the two wirings and the Stellaris's top row.
    let usual = keys::ite8291(Wiring::Usual);
    assert_eq!(find(&usual, "\\ (ISO)"), Some((3, 14)));
    assert_eq!(find(&usual, "Enter"), Some((2, 14)));
    assert_eq!(find(&usual, "Left Shift"), Some((1, 0)));
    assert_eq!(find(&usual, "Enter 2"), None);
    assert_eq!(find(&usual, "End"), Some((5, 19)));
    assert_eq!(find(&usual, "Space"), Some((0, 7)));
    assert_eq!(find(&usual, "KP +"), Some((3, 18)));
    let other = keys::ite8291(Wiring::Other);
    assert_eq!(find(&other, "Enter 2"), Some((3, 14)));
    assert_eq!(find(&other, "Enter"), Some((2, 14)));
    assert_eq!(find(&other, "Left Shift"), Some((1, 1)));
    assert_eq!(find(&other, "\\ (ISO)"), Some((1, 2)));
    assert_eq!(find(&other, "PgUp"), Some((5, 17)));
    let stellaris = keys::ite8291(Wiring::Stellaris);
    assert_eq!(find(&stellaris, "Left Shift"), Some((1, 1)));
    for (name, col) in [("Home", 16), ("End", 17), ("PgUp", 18), ("PgDn", 19)] {
        assert_eq!(find(&stellaris, name), Some((5, col)), "{name}");
    }
    // 9.2: G8's T and G10's D; the ids section 9.2 lists.
    let keys = keys::ite829x();
    let id = |name| find(&keys, name).map(|(r, c)| key_id(r, c));
    assert_eq!(id("T"), Some(0x46));
    assert_eq!(id("D"), Some(0x64));
    for (name, want) in [
        ("Esc", 0x00),
        ("PgDn", 0x13),
        ("=", 0x2D),
        ("Backspace", 0x2E),
        ("\\", 0x4E),
        ("KP +", 0x53),
        ("Enter", 0x6E),
        ("/", 0x8C),
        ("Up", 0x8F),
        ("KP Enter", 0x93),
        ("Menu", 0xAB),
        ("KP .", 0xB2),
    ] {
        assert_eq!(id(name), Some(want), "{name}");
    }
}
