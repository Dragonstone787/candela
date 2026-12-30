//! Tests from known packets: the report layouts of SDL
//! (<https://github.com/libsdl-org/SDL>, commit
//! b08d543fe2fc7995e51dceb481cbc71fc7ad609c, zlib licence, see the module docs of
//! [`super`]): `src/joystick/hidapi/SDL_hidapi_ps4.c` and `SDL_hidapi_ps5.c`, with
//! CRCs worked out apart from this code (zlib's `crc32` over the hidp header and
//! the report).

use super::gate::Gate;
use super::protocol::{
    self, CrcCount, DS5_CONNECTION_DONE, Family, HIDP_IN, HIDP_OUT, Heard, Lights, Link, crc_of,
    crc32, ds4_battery, ds4_heard, ds5_battery, ds5_heard, sealed,
};
use super::*;
use crate::hid_util::MockIo;
use candela_core::OptionKind;
use serde_json::json;

const DS4: u16 = 0x05C4;
const DS4_V2: u16 = 0x09CC;
const ADAPTER: u16 = 0x0BA0;
const DUALSENSE: u16 = 0x0CE6;
const EDGE: u16 = 0x0DF2;

const RED: Rgb = Rgb::new(0xFF, 0, 0);
const ORANGE: Rgb = Rgb::new(0xFF, 0x80, 0x00);
const TEAL: Rgb = Rgb::new(0x12, 0x34, 0x56);

/// A report from bytes written as hex, with `..` filling zeros up to `len`.
fn bytes(len: usize, head: &[u8], tail: &[u8]) -> Vec<u8> {
    let mut r = vec![0; len];
    r[..head.len()].copy_from_slice(head);
    r[len - tail.len()..].copy_from_slice(tail);
    r
}

/// A pad of `pid` on `link`, opened with `first` waiting in its input queue.
fn open_with(pid: u16, link: Link, first: &[Vec<u8>]) -> (Pad, MockIo) {
    let io = MockIo::new();
    for r in first {
        io.push_reply(r.clone());
    }
    let meta = Meta {
        id: format!("{DRIVER}:054c:{pid:04x}:test"),
        location: "test".into(),
        serial: None,
    };
    let pad = Pad::new(Box::new(io.clone()), meta, model_of(pid).unwrap(), link).unwrap();
    (pad, io)
}

/// The user chooses Candela's colours, then the service starts the pad.
fn light(pad: &mut Pad) {
    pad.set_option(OPT_MODE, &json!(MODE_CANDELA)).unwrap();
    pad.start().unwrap();
}

fn simple() -> Vec<u8> {
    bytes(10, &[0x01], &[])
}

fn ds4_usb_state(battery: u8) -> Vec<u8> {
    let mut r = vec![0; 64];
    r[0] = 0x01;
    r[30] = battery;
    r
}

fn adapter_without_pad() -> Vec<u8> {
    let mut r = ds4_usb_state(0);
    r[31] = 0x04;
    r
}

fn sealed_in(mut r: Vec<u8>) -> Vec<u8> {
    let crc = crc_of(&r, HIDP_IN);
    let end = r.len() - 4;
    r[end..].copy_from_slice(&crc.to_le_bytes());
    r
}

fn ds4_bt_state(battery: u8) -> Vec<u8> {
    let mut r = vec![0; 78];
    r[0] = 0x11;
    r[1] = 0xC0;
    r[32] = battery;
    sealed_in(r)
}

fn ds5_usb_state(battery: u8, clock: u32) -> Vec<u8> {
    let mut r = vec![0; 64];
    r[0] = 0x01;
    r[28..32].copy_from_slice(&clock.to_le_bytes());
    r[53] = battery;
    r
}

fn ds5_bt_state(battery: u8, clock: u32) -> Vec<u8> {
    let mut r = vec![0; 78];
    r[0] = 0x31;
    r[29..33].copy_from_slice(&clock.to_le_bytes());
    r[54] = battery;
    sealed_in(r)
}

// --- CRC ------------------------------------------------------------------------

#[test]
fn the_crc_is_sdls_which_is_zlibs() {
    // The CRC-32 check value, and the same with a hidp header in front.
    assert_eq!(crc32(0, b"123456789"), 0xCBF4_3926);
    assert_eq!(crc32(crc32(0, b"1234"), b"56789"), 0xCBF4_3926);
    // Input reports: zlib's crc32 of 0xA1 and the first 74 bytes.
    let ds5 = ds5_bt_state(0x13, DS5_CONNECTION_DONE);
    assert_eq!(&ds5[29..33], &[0xC0, 0xA3, 0x9B, 0x00]);
    assert_eq!(&ds5[74..], &0x3271_1750u32.to_le_bytes());
    assert_eq!(&ds4_bt_state(0x15)[74..], &0xBEFC_9178u32.to_le_bytes());
    assert!(sealed(&ds5, HIDP_IN));
    assert!(!sealed(&ds5, HIDP_OUT));
}

// --- What Candela sends: golden packets -------------------------------------------

#[test]
fn golden_dualshock_4_light_report_on_a_cable() {
    let expected = bytes(
        32,
        &[0x05, 0x02, 0x00, 0x00, 0x00, 0x00, 0xFF, 0x80, 0x00],
        &[],
    );
    assert_eq!(
        protocol::ds4_lights(Link::Usb, [0xFF, 0x80, 0x00]),
        expected
    );
}

#[test]
fn golden_dualshock_4_bluetooth_reports() {
    // 0x11, 0xC0 with SDL's 4 ms, the mask, the colour after the two rumble
    // bytes, and the CRC of 0xA2 and the first 74 bytes.
    let lights = bytes(
        78,
        &[
            0x11, 0xC4, 0x00, 0x02, 0x00, 0x00, 0x00, 0x00, 0xFF, 0x80, 0x00,
        ],
        &[0xF3, 0xAC, 0xE6, 0xD1],
    );
    assert_eq!(
        protocol::ds4_lights(Link::Bluetooth, [0xFF, 0x80, 0x00]),
        lights
    );
    // SDL's switch: an empty mask.
    let switch = bytes(78, &[0x11, 0xC4, 0x00, 0x00], &0x53C7_57DFu32.to_le_bytes());
    assert_eq!(protocol::ds4_switch(), switch);
}

#[test]
fn golden_dualsense_light_report_on_a_cable() {
    let lights = Lights {
        colour: [0x12, 0x34, 0x56],
        players: Some(0x04 | 0x20),
        mute: Some(1),
    };
    let mut expected = vec![0; 48];
    expected[0] = 0x02;
    expected[2] = 0x04 | 0x10 | 0x01; // enable bits 2: colour, player lights, mute light
    expected[9] = 1; // the mute light, on
    expected[44] = 0x24; // player 1, at once
    expected[45..48].copy_from_slice(&[0x12, 0x34, 0x56]);
    assert_eq!(protocol::ds5_lights(Link::Usb, lights), expected);
    // The colour alone.
    let colour = Lights {
        colour: [0x12, 0x34, 0x56],
        ..Lights::default()
    };
    assert_eq!(
        protocol::ds5_lights(Link::Usb, colour),
        bytes(48, &[0x02, 0x00, 0x04], &[0x12, 0x34, 0x56])
    );
}

#[test]
fn golden_dualsense_bluetooth_reports() {
    let lights = Lights {
        colour: [0x12, 0x34, 0x56],
        players: Some(0x04 | 0x20),
        mute: Some(1),
    };
    let mut expected = vec![0; 78];
    expected[..5].copy_from_slice(&[0x31, 0x00, 0x10, 0x00, 0x15]);
    expected[3 + 8] = 1;
    expected[3 + 43..3 + 47].copy_from_slice(&[0x24, 0x12, 0x34, 0x56]);
    expected[74..].copy_from_slice(&0x36EB_46BDu32.to_le_bytes());
    assert_eq!(protocol::ds5_lights(Link::Bluetooth, lights), expected);

    let colour = Lights {
        colour: [0x12, 0x34, 0x56],
        ..Lights::default()
    };
    let mut expected = bytes(
        78,
        &[0x31, 0x00, 0x10, 0x00, 0x04],
        &0x9962_D6A9u32.to_le_bytes(),
    );
    expected[3 + 44..3 + 47].copy_from_slice(&[0x12, 0x34, 0x56]);
    assert_eq!(protocol::ds5_lights(Link::Bluetooth, colour), expected);

    // The reset of the light state: enable bit 0x08 alone.
    let reset = bytes(
        78,
        &[0x31, 0x00, 0x10, 0x00, 0x08],
        &0x85B7_C82Eu32.to_le_bytes(),
    );
    assert_eq!(protocol::ds5_reset(), reset);
    // The switch: no enable bits.
    let switch = bytes(78, &[0x31, 0x00, 0x10], &0x2315_01B5u32.to_le_bytes());
    assert_eq!(protocol::ds5_switch(), switch);
}

// --- What the pads send -----------------------------------------------------------

#[test]
fn battery_levels_as_sdl_reads_them() {
    let on = |percent| {
        Some(Battery {
            percent,
            charging: false,
        })
    };
    let charging = |percent| {
        Some(Battery {
            percent,
            charging: true,
        })
    };
    // DualShock 4: tenths in the low bits, 0x10 with the cable in, 11 charged.
    assert_eq!(ds4_battery(0x05), on(55));
    assert_eq!(ds4_battery(0x0A), on(100));
    assert_eq!(ds4_battery(0x0F), on(100));
    assert_eq!(ds4_battery(0x15), charging(55));
    assert_eq!(ds4_battery(0x1A), charging(100));
    assert_eq!(ds4_battery(0x1B), on(100));
    assert_eq!(ds4_battery(0x1C), None);
    // DualSense: the state in the high bits.
    assert_eq!(ds5_battery(0x03), on(35));
    assert_eq!(ds5_battery(0x13), charging(35));
    assert_eq!(ds5_battery(0x2A), on(100));
    assert_eq!(ds5_battery(0x3F), None);
    assert_eq!(ds5_battery(0x0A), on(100));
}

#[test]
fn dualshock_4_reports_are_read_as_sdl_reads_them() {
    let mut crc = CrcCount::default();
    let full = |b| {
        Some(Heard::Full {
            battery: ds4_battery(b),
            clock: None,
        })
    };
    assert_eq!(
        ds4_heard(&simple(), Link::Bluetooth, &mut crc),
        Some(Heard::Simple)
    );
    assert_eq!(
        ds4_heard(&ds4_usb_state(0x15), Link::Usb, &mut crc),
        full(0x15)
    );
    assert_eq!(
        ds4_heard(&adapter_without_pad(), Link::Usb, &mut crc),
        Some(Heard::NoPad)
    );
    // A long report 0x01 over Bluetooth isn't the full mode.
    assert_eq!(
        ds4_heard(&ds4_usb_state(0x15), Link::Bluetooth, &mut crc),
        Some(Heard::Simple)
    );
    // Too short to be either.
    assert_eq!(
        ds4_heard(&bytes(20, &[0x01], &[]), Link::Usb, &mut crc),
        None
    );
    assert_eq!(
        ds4_heard(&ds4_bt_state(0x08), Link::Bluetooth, &mut crc),
        full(0x08)
    );
    // Without its "HID data" bit, no state follows.
    let mut empty = ds4_bt_state(0x08);
    empty[1] = 0x40;
    assert_eq!(
        ds4_heard(&sealed_in(empty), Link::Bluetooth, &mut crc),
        None
    );
    assert_eq!(ds4_heard(&[0x05, 0, 0], Link::Usb, &mut crc), None);
    assert_eq!(ds4_heard(&[], Link::Usb, &mut crc), None);
}

#[test]
fn a_bad_crc_is_let_through_until_good_ones_come() {
    let mut bad = ds4_bt_state(0x08);
    bad[74] ^= 0xFF;
    // SDL lets reports without a good CRC through while it hasn't seen three good ones.
    let mut crc = CrcCount::default();
    assert!(ds4_heard(&bad, Link::Bluetooth, &mut crc).is_some());
    for _ in 0..4 {
        assert!(ds4_heard(&ds4_bt_state(0x08), Link::Bluetooth, &mut crc).is_some());
    }
    assert_eq!(ds4_heard(&bad, Link::Bluetooth, &mut crc), None);
}

#[test]
fn dualsense_reports_are_read_as_sdl_reads_them() {
    let full = |b, t| {
        Some(Heard::Full {
            battery: ds5_battery(b),
            clock: Some(t),
        })
    };
    assert_eq!(ds5_heard(&simple()), Some(Heard::Simple));
    // Windows pads the short report to 78 bytes.
    assert_eq!(ds5_heard(&bytes(78, &[0x01], &[])), Some(Heard::Simple));
    assert_eq!(ds5_heard(&ds5_usb_state(0x13, 1234)), full(0x13, 1234));
    assert_eq!(ds5_heard(&ds5_bt_state(0x22, 99)), full(0x22, 99));
    let mut bad = ds5_bt_state(0x22, 99);
    bad[40] ^= 1;
    assert_eq!(ds5_heard(&bad), None);
    assert_eq!(ds5_heard(&[0x31, 0x00]), None);
}

// --- The pad ----------------------------------------------------------------------

#[test]
fn nothing_is_sent_until_the_user_chooses_candelas_colours() {
    for (pid, link) in [
        (DS4, Link::Usb),
        (DS4_V2, Link::Bluetooth),
        (ADAPTER, Link::Usb),
        (DUALSENSE, Link::Usb),
        (EDGE, Link::Bluetooth),
    ] {
        let (mut pad, io) = open_with(pid, link, &[simple()]);
        let mode = &pad.options()[0];
        assert_eq!(
            (mode.key.as_str(), mode.value.as_str()),
            (OPT_MODE, Some(MODE_OWN))
        );
        assert_eq!(mode.default, json!(MODE_OWN));
        pad.start().unwrap();
        for c in [RED, ORANGE, TEAL, Rgb::BLACK] {
            pad.write_frame(&[c]).unwrap();
            pad.forget_shown();
        }
        pad.refresh().unwrap();
        if pad.family == Family::DualSense {
            pad.set_option(OPT_PLAYERS, &json!("Player 3")).unwrap();
            pad.set_option(OPT_MUTE, &json!("On")).unwrap();
            pad.write_frame(&[RED]).unwrap();
        }
        pad.stop().unwrap();
        assert!(io.sequence().is_empty(), "{pid:04x}: {:?}", io.sequence());
        // And the allow-list is shut.
        assert!(
            pad.port
                .send(&protocol::ds4_lights(Link::Usb, [1, 2, 3]))
                .is_err()
        );
    }
}

#[test]
fn candelas_colours_light_the_bar_and_only_changes_go_out() {
    let (mut pad, io) = open_with(DS4, Link::Usb, &[ds4_usb_state(0x05)]);
    light(&mut pad);
    pad.write_frame(&[ORANGE]).unwrap();
    pad.write_frame(&[ORANGE]).unwrap();
    assert_eq!(
        io.writes(),
        [protocol::ds4_lights(Link::Usb, [0xFF, 0x80, 0x00])]
    );
    // A resend forgets what was shown.
    pad.forget_shown();
    pad.write_frame(&[ORANGE]).unwrap();
    pad.write_frame(&[RED]).unwrap();
    assert_eq!(io.writes().len(), 3);
    assert_eq!(
        io.writes()[2],
        protocol::ds4_lights(Link::Usb, [0xFF, 0, 0])
    );
    // No feature report, and no reads on a cable once open.
    assert!(io.features().is_empty());
    assert_eq!(pad.resend(), Resend::DEFAULT);
}

#[test]
fn back_to_games_and_steam_stops_every_write() {
    let (mut pad, io) = open_with(DUALSENSE, Link::Usb, &[ds5_usb_state(0x05, 0)]);
    light(&mut pad);
    pad.write_frame(&[RED]).unwrap();
    assert_eq!(io.writes().len(), 1);
    pad.set_option(OPT_MODE, &json!(MODE_OWN)).unwrap();
    for c in [TEAL, ORANGE] {
        pad.write_frame(&[c]).unwrap();
        pad.forget_shown();
    }
    pad.stop().unwrap();
    assert_eq!(io.writes().len(), 1);
    let refused = pad
        .port
        .send(&protocol::ds5_lights(Link::Usb, Lights::default()));
    assert!(matches!(refused, Err(DeviceError::Protocol(_))));
    // Chosen again, the colour goes out again.
    pad.set_option(OPT_MODE, &json!(MODE_CANDELA)).unwrap();
    pad.start().unwrap();
    pad.write_frame(&[TEAL]).unwrap();
    assert_eq!(io.writes().len(), 2);
}

#[test]
fn stop_sends_nothing_as_sdl_closes_a_pad() {
    let (mut pad, io) = open_with(EDGE, Link::Usb, &[ds5_usb_state(0x05, 0)]);
    light(&mut pad);
    pad.write_frame(&[RED]).unwrap();
    pad.stop().unwrap();
    assert_eq!(io.writes().len(), 1);
}

#[test]
fn a_dualshock_4_on_bluetooth_is_switched_first_as_sdl_does() {
    let (mut pad, io) = open_with(DS4, Link::Bluetooth, &[simple()]);
    assert_eq!(pad.battery(), None, "the short report has no battery");
    light(&mut pad);
    pad.write_frame(&[ORANGE]).unwrap();
    assert_eq!(
        io.writes(),
        [
            protocol::ds4_switch(),
            protocol::ds4_lights(Link::Bluetooth, [0xFF, 0x80, 0x00])
        ]
    );
    // Switched: the pad sends full reports, and the next colour goes out alone.
    io.push_reply(ds4_bt_state(0x15));
    pad.write_frame(&[RED]).unwrap();
    assert_eq!(io.writes().len(), 3);
    assert_eq!(
        io.writes()[2],
        protocol::ds4_lights(Link::Bluetooth, [0xFF, 0, 0])
    );
    pad.refresh().unwrap();
    assert_eq!(pad.battery(), ds4_battery(0x15));
    // A new session: the pad is known to be switched, so no switch again.
    pad.stop().unwrap();
    pad.start().unwrap();
    pad.write_frame(&[TEAL]).unwrap();
    assert_eq!(io.writes().len(), 4);
    assert_eq!(
        io.writes()[3],
        protocol::ds4_lights(Link::Bluetooth, [0x12, 0x34, 0x56])
    );
}

#[test]
fn a_dualshock_4_already_switched_gets_its_colour_alone() {
    let (mut pad, io) = open_with(DS4_V2, Link::Bluetooth, &[ds4_bt_state(0x03)]);
    assert_eq!(pad.battery(), ds4_battery(0x03));
    light(&mut pad);
    pad.write_frame(&[RED]).unwrap();
    assert_eq!(
        io.writes(),
        [protocol::ds4_lights(Link::Bluetooth, [0xFF, 0, 0])]
    );
}

#[test]
fn a_dualsense_on_bluetooth_waits_for_its_connection_animation() {
    let (mut pad, io) = open_with(DUALSENSE, Link::Bluetooth, &[ds5_bt_state(0x05, 3_000_000)]);
    light(&mut pad);
    pad.write_frame(&[RED]).unwrap();
    assert!(io.writes().is_empty(), "the animation plays");
    assert_eq!(pad.resend(), RESEND_SOON);
    // Still playing a moment later.
    io.push_reply(ds5_bt_state(0x05, DS5_CONNECTION_DONE - 1));
    pad.forget_shown();
    pad.write_frame(&[RED]).unwrap();
    assert!(io.writes().is_empty());
    // Over: the reset, then the lights.
    io.push_reply(ds5_bt_state(0x05, DS5_CONNECTION_DONE));
    pad.forget_shown();
    pad.write_frame(&[RED]).unwrap();
    let red = Lights {
        colour: [0xFF, 0, 0],
        ..Lights::default()
    };
    assert_eq!(
        io.writes(),
        [
            protocol::ds5_reset(),
            protocol::ds5_lights(Link::Bluetooth, red)
        ]
    );
    assert_eq!(pad.resend(), Resend::DEFAULT);
    // Once a session.
    pad.write_frame(&[TEAL]).unwrap();
    assert_eq!(io.writes().len(), 3);
}

#[test]
fn a_dualsense_switched_by_candela_gets_its_lights_at_once_then_the_reset() {
    let (mut pad, io) = open_with(EDGE, Link::Bluetooth, &[simple()]);
    light(&mut pad);
    pad.write_frame(&[RED]).unwrap();
    let lights = |c: [u8; 3]| {
        protocol::ds5_lights(
            Link::Bluetooth,
            Lights {
                colour: c,
                ..Lights::default()
            },
        )
    };
    // As SDL: no full report heard yet, so nothing waits for the animation.
    assert_eq!(io.writes(), [protocol::ds5_switch(), lights([0xFF, 0, 0])]);
    // Full reports come; the pad connected long ago: the reset goes out before
    // the next lights.
    io.push_reply(ds5_bt_state(0x05, 900_000_000));
    pad.write_frame(&[TEAL]).unwrap();
    assert_eq!(
        io.writes()[2..],
        [protocol::ds5_reset(), lights([0x12, 0x34, 0x56])]
    );
}

#[test]
fn a_dualsense_on_a_cable_needs_no_switch_or_reset() {
    let (mut pad, io) = open_with(DUALSENSE, Link::Usb, &[ds5_usb_state(0x12, 5)]);
    assert_eq!(pad.battery(), ds5_battery(0x12));
    light(&mut pad);
    pad.write_frame(&[TEAL]).unwrap();
    assert_eq!(
        io.writes(),
        [protocol::ds5_lights(
            Link::Usb,
            Lights {
                colour: [0x12, 0x34, 0x56],
                ..Lights::default()
            }
        )]
    );
}

#[test]
fn player_and_mute_lights_go_out_with_the_colour_only_when_chosen() {
    let (mut pad, io) = open_with(DUALSENSE, Link::Usb, &[ds5_usb_state(0x05, 0)]);
    light(&mut pad);
    let sent = |io: &MockIo| io.writes().last().cloned().unwrap();
    pad.write_frame(&[RED]).unwrap();
    // As they are: only the colour's enable bit.
    assert_eq!((sent(&io)[2], sent(&io)[9], sent(&io)[44]), (0x04, 0, 0));
    for (choice, byte) in [
        ("Off", 0x00),
        ("Player 1", 0x24),
        ("Player 2", 0x2A),
        ("Player 3", 0x35),
        ("Player 4", 0x3B),
        ("Player 5", 0x3F),
        ("Player 6", 0x31),
        ("Player 7", 0x2E),
    ] {
        pad.set_option(OPT_PLAYERS, &json!(choice)).unwrap();
        pad.write_frame(&[RED]).unwrap();
        assert_eq!((sent(&io)[2], sent(&io)[44]), (0x14, byte), "{choice}");
    }
    pad.set_option(OPT_PLAYERS, &json!(PLAYERS_AS_THEY_ARE))
        .unwrap();
    for (choice, mode) in [("Off", 0), ("On", 1), ("Pulsing", 2)] {
        pad.set_option(OPT_MUTE, &json!(choice)).unwrap();
        pad.write_frame(&[RED]).unwrap();
        assert_eq!((sent(&io)[2], sent(&io)[9]), (0x05, mode), "{choice}");
    }
    assert!(pad.set_option(OPT_PLAYERS, &json!("Player 8")).is_err());
    assert!(pad.set_option(OPT_MUTE, &json!("Blinking")).is_err());
    // A change of choice alone goes out with the next frame, nothing before.
    let n = io.writes().len();
    pad.set_option(OPT_MUTE, &json!(MUTE_AS_IT_IS)).unwrap();
    assert_eq!(io.writes().len(), n);
}

#[test]
fn options_fit_the_websites_lighting_menu() {
    let (pad, _) = open_with(DUALSENSE, Link::Usb, &[]);
    let options = pad.options();
    let keys: Vec<&str> = options.iter().map(|o| o.key.as_str()).collect();
    assert_eq!(keys, [OPT_MODE, OPT_PLAYERS, OPT_MUTE]);
    // The switch between Candela's colours and the device's own: a choice in the
    // lighting group with one "Candela" choice and no "Off".
    let mode = &options[0];
    assert_eq!(mode.group.as_deref(), Some(OPTION_GROUP_LIGHTING));
    let OptionKind::Choice { options: choices } = &mode.kind else {
        panic!("{mode:?}")
    };
    assert_eq!(
        choices
            .iter()
            .filter(|c| c.to_lowercase().contains("candela"))
            .count(),
        1
    );
    assert!(!choices.iter().any(|c| c.trim().eq_ignore_ascii_case("off")));
    // The rest only matters while Candela sends the colours.
    for o in &options[1..] {
        assert_eq!(o.group.as_deref(), Some(OPTION_GROUP_OUTPUT), "{}", o.key);
        assert!(!o.on_device);
    }
    let (ds4, _) = open_with(DS4, Link::Usb, &[]);
    assert_eq!(ds4.options().len(), 1);
    let mut ds4 = ds4;
    assert!(ds4.set_option(OPT_PLAYERS, &json!("Player 1")).is_err());
    assert!(ds4.set_option(OPT_MODE, &json!("Rainbow")).is_err());
}

#[test]
fn the_adapter_lights_only_a_pad_connected_to_it() {
    let (mut pad, io) = open_with(ADAPTER, Link::Usb, &[adapter_without_pad()]);
    assert_eq!(pad.battery(), None);
    light(&mut pad);
    pad.write_frame(&[RED]).unwrap();
    assert!(io.writes().is_empty());
    assert_eq!(pad.resend(), RESEND_NO_PAD);
    // A pad connects: the waiting frame goes out at the next try.
    io.push_reply(ds4_usb_state(0x14));
    pad.write_frame(&[RED]).unwrap();
    assert_eq!(io.writes(), [protocol::ds4_lights(Link::Usb, [0xFF, 0, 0])]);
    assert_eq!(pad.battery(), ds4_battery(0x14));
    assert_eq!(pad.resend(), Resend::DEFAULT);
    // It goes away again.
    io.push_reply(adapter_without_pad());
    pad.write_frame(&[TEAL]).unwrap();
    assert_eq!(io.writes().len(), 1);
    assert_eq!(pad.battery(), None);
}

#[test]
fn the_battery_follows_the_reports() {
    let (mut pad, io) = open_with(DS4, Link::Usb, &[ds4_usb_state(0x05)]);
    assert_eq!(pad.battery(), ds4_battery(0x05));
    io.push_reply(ds4_usb_state(0x02));
    io.push_reply(ds4_usb_state(0x1B));
    pad.refresh().unwrap();
    assert_eq!(
        pad.battery(),
        Some(Battery {
            percent: 100,
            charging: false
        })
    );
    // Reading writes nothing.
    assert!(io.sequence().is_empty());
}

#[test]
fn only_sonys_pads_open() {
    assert_eq!(sony_model(SONY, DUALSENSE).unwrap().name, "DualSense");
    assert_eq!(sony_model(SONY, EDGE).unwrap().family, Family::DualSense);
    assert!(sony_model(SONY, ADAPTER).unwrap().adapter);
    // Other makers' pads, also through a device rule naming one of Sony's.
    assert!(sony_model(0x0F0D, DS4).is_err());
    // Sony's ids SDL drives otherwise (the DualShock 3), or that weren't asked
    // for (the Access controller).
    for pid in [0x0268, 0x0E5F] {
        assert!(sony_model(SONY, pid).is_err(), "{pid:04x}");
    }
}

#[test]
fn supported_entries_and_models_agree() {
    assert_eq!(SUPPORTED.len(), MODELS.len());
    for (e, m) in SUPPORTED.iter().zip(MODELS) {
        assert_eq!(
            (e.vid, e.pid, e.name, e.driver),
            (SONY, Some(m.pid), m.name, DRIVER)
        );
        assert!(e.experimental);
        assert_eq!(
            (e.interface, e.usage_page, e.usage, e.collection),
            (None, None, None, None)
        );
    }
    let families: Vec<Family> = MODELS.iter().map(|m| m.family).collect();
    assert_eq!(
        families.iter().filter(|&&f| f == Family::DualSense).count(),
        2
    );
    assert_eq!(
        MODELS
            .iter()
            .filter(|m| m.adapter)
            .map(|m| m.pid)
            .collect::<Vec<_>>(),
        [ADAPTER]
    );
}

#[test]
fn the_pad_is_a_controller_with_one_light_bar() {
    let (pad, _) = open_with(DS4, Link::Bluetooth, &[]);
    assert_eq!(pad.info().kind, DeviceKind::Controller);
    assert_eq!(pad.info().vendor, "Sony");
    assert_eq!(pad.total_leds(), 1);
    let caps = pad.capabilities();
    assert_eq!(caps.output.max_fps(), Some(MAX_FPS_BLUETOOTH));
    assert!(caps.notes.iter().any(|n| n == NOTE_BLUETOOTH));
    assert!(!caps.notes.iter().any(|n| n == NOTE_RUMBLE));
    let (dualsense, _) = open_with(DUALSENSE, Link::Usb, &[]);
    let caps = dualsense.capabilities();
    assert_eq!(caps.output.max_fps(), Some(MAX_FPS_USB));
    assert!(!caps.notes.iter().any(|n| n == NOTE_BLUETOOTH));
    assert!(caps.notes.iter().any(|n| n == NOTE_RUMBLE));
}

#[test]
fn a_pad_that_is_gone_says_so() {
    struct Gone;
    impl HidIo for Gone {
        fn write(&mut self, _: &[u8]) -> DeviceResult<usize> {
            Err(DeviceError::Io("No such device (os error 19)".into()))
        }
        fn read_timeout(&mut self, _: &mut [u8], _: i32) -> DeviceResult<usize> {
            Err(DeviceError::Io("No such device (os error 19)".into()))
        }
        fn send_feature_report(&mut self, _: &[u8]) -> DeviceResult<()> {
            unreachable!()
        }
        fn get_feature_report(&mut self, _: &mut [u8]) -> DeviceResult<usize> {
            unreachable!()
        }
    }
    let meta = || Meta {
        id: "test".into(),
        location: "test".into(),
        serial: None,
    };
    let opened = Pad::new(Box::new(Gone), meta(), model_of(DS4).unwrap(), Link::Usb);
    if cfg!(windows) {
        assert!(opened.is_err());
    } else {
        assert!(matches!(opened, Err(DeviceError::Disconnected)));
    }
}

// --- The allow-list ---------------------------------------------------------------

fn armed(family: Family, link: Link) -> Gate {
    let mut gate = Gate::new(family, link);
    gate.arm();
    gate
}

/// Sets `at` to `value` in `report` and puts a correct CRC back on Bluetooth
/// reports, so that only the change is checked.
fn with(report: &[u8], at: usize, value: u8) -> Vec<u8> {
    let mut r = report.to_vec();
    r[at] = value;
    if r.len() == 78 {
        let crc = crc_of(&r, HIDP_OUT);
        r[74..].copy_from_slice(&crc.to_le_bytes());
    }
    r
}

#[test]
fn everything_the_driver_builds_passes_the_gate() {
    let colours = [[0, 0, 0], [0xFF, 0xFF, 0xFF], [0x12, 0x34, 0x56]];
    for link in [Link::Usb, Link::Bluetooth] {
        let ds4 = armed(Family::DualShock4, link);
        for c in colours {
            ds4.check(&protocol::ds4_lights(link, c)).unwrap();
        }
        let ds5 = armed(Family::DualSense, link);
        for c in colours {
            for players in [None, Some(0)]
                .into_iter()
                .chain(protocol::DS5_PLAYERS.map(|p| Some(p | protocol::DS5_INSTANT)))
            {
                for mute in [None, Some(0), Some(1), Some(2)] {
                    let lights = Lights {
                        colour: c,
                        players,
                        mute,
                    };
                    ds5.check(&protocol::ds5_lights(link, lights)).unwrap();
                }
            }
        }
    }
    let bt = Link::Bluetooth;
    armed(Family::DualShock4, bt)
        .check(&protocol::ds4_switch())
        .unwrap();
    armed(Family::DualSense, bt)
        .check(&protocol::ds5_switch())
        .unwrap();
    armed(Family::DualSense, bt)
        .check(&protocol::ds5_reset())
        .unwrap();
}

#[test]
fn the_gate_refuses_everything_but_lights() {
    let ds4_usb = armed(Family::DualShock4, Link::Usb);
    let ds4_bt = armed(Family::DualShock4, Link::Bluetooth);
    let ds5_usb = armed(Family::DualSense, Link::Usb);
    let ds5_bt = armed(Family::DualSense, Link::Bluetooth);
    let refused = |gate: &Gate, r: &[u8], what: &str| {
        let e = gate.check(r).expect_err(what);
        assert!(e.starts_with("not on the allow-list"), "{e}");
    };

    // Shut: not even a light report.
    let usb_lights = protocol::ds4_lights(Link::Usb, [1, 2, 3]);
    refused(
        &Gate::new(Family::DualShock4, Link::Usb),
        &usb_lights,
        "shut",
    );
    let mut gate = armed(Family::DualShock4, Link::Usb);
    gate.disarm();
    refused(&gate, &usb_lights, "shut again");

    // DualShock 4 on a cable: rumble, its mask, blink, volumes, other masks.
    for (at, value, what) in [
        (1, 0x01, "rumble mask"),
        (1, 0x03, "rumble and colour"),
        (1, 0x06, "blink"),
        (1, 0x00, "empty mask on a cable"),
        (2, 0x01, "header byte"),
        (4, 0x80, "right rumble"),
        (5, 0x80, "left rumble"),
        (9, 0x10, "blink on time"),
        (10, 0x10, "blink off time"),
        (19, 0x40, "headset volume"),
        (22, 0x40, "speaker volume"),
        (31, 0x01, "past the volumes"),
    ] {
        refused(&ds4_usb, &with(&usb_lights, at, value), what);
    }
    refused(&ds4_usb, &usb_lights[..31], "short");
    refused(&ds4_usb, &[usb_lights.clone(), vec![0]].concat(), "long");
    refused(&ds4_usb, &with(&usb_lights, 0, 0x11), "another report");
    refused(
        &ds4_usb,
        &protocol::ds4_switch(),
        "a Bluetooth report on a cable",
    );

    // DualShock 4 over Bluetooth.
    let bt_lights = protocol::ds4_lights(Link::Bluetooth, [1, 2, 3]);
    for (at, value, what) in [
        (1, 0xC0, "another report interval"),
        (1, 0xC1, "a 1 ms report interval"),
        (2, 0x01, "byte 2"),
        (3, 0x01, "rumble mask"),
        (3, 0x03, "rumble and colour"),
        (3, 0x06, "blink"),
        (4, 0x01, "byte 4"),
        (6, 0x80, "right rumble"),
        (7, 0x80, "left rumble"),
        (11, 0x10, "blink on time"),
        (21, 0x40, "headset volume"),
        (73, 0x01, "the last byte before the CRC"),
    ] {
        refused(&ds4_bt, &with(&bt_lights, at, value), what);
    }
    let mut crc = bt_lights.clone();
    crc[77] ^= 1;
    refused(&ds4_bt, &crc, "wrong CRC");
    refused(
        &ds4_bt,
        &with(&protocol::ds4_switch(), 8, 0xFF),
        "a colour without its mask",
    );
    refused(&ds4_bt, &usb_lights, "a cable's report over Bluetooth");

    // DualSense: its effects start at byte 1 on a cable, 3 over Bluetooth.
    let ds5 = |link| {
        protocol::ds5_lights(
            link,
            Lights {
                colour: [1, 2, 3],
                players: Some(0x24),
                mute: Some(1),
            },
        )
    };
    for (gate, report, e) in [
        (&ds5_usb, ds5(Link::Usb), 1),
        (&ds5_bt, ds5(Link::Bluetooth), 3),
    ] {
        for (at, value, what) in [
            (0, 0x01, "rumble emulation"),
            (0, 0x02, "audio haptics off"),
            (1, 0x15 | 0x02, "enable bits 2: 0x02"),
            (1, 0x15 | 0x20, "enable bits 2: 0x20"),
            (1, 0x15 | 0x40, "enable bits 2: 0x40"),
            (1, 0x15 | 0x80, "enable bits 2: 0x80"),
            (1, 0x15 | 0x08, "a reset with the lights"),
            (1, 0x11, "no colour bit"),
            (2, 0x40, "right rumble"),
            (3, 0x40, "left rumble"),
            (4, 0x40, "headphone volume"),
            (5, 0x40, "speaker volume"),
            (6, 0x40, "microphone volume"),
            (7, 0x01, "audio switches"),
            (8, 3, "a mute light mode SDL doesn't name"),
            (9, 0x01, "audio mute"),
            (10, 0x01, "right trigger effect"),
            (20, 0xFF, "right trigger effect, last byte"),
            (21, 0x02, "left trigger effect"),
            (32, 0x01, "unknown bytes"),
            (38, 0x04, "improved rumble"),
            (39, 0x01, "unknown bytes"),
            (41, 0x01, "light animation"),
            (42, 0x01, "light brightness"),
            (43, 0x1F, "a pattern that fades"),
            (43, 0x27, "a pattern SDL doesn't show"),
            (43, 0x80, "a player lights bit SDL doesn't name"),
        ] {
            refused(gate, &with(&report, e + at, value), what);
        }
        // The mute light and player lights need their enable bits.
        refused(
            gate,
            &with(&with(&report, e + 1, 0x14), e + 8, 1),
            "mute mode without its bit",
        );
        refused(
            gate,
            &with(&with(&report, e + 1, 0x05), e + 43, 0x24),
            "players without their bit",
        );
        refused(gate, &with(&report, 0, 0x05), "another report");
    }
    let bt = ds5(Link::Bluetooth);
    for (at, value, what) in [
        (1, 0x01, "a tag"),
        (2, 0x00, "no magic value"),
        (50, 0x01, "past the effects"),
        (73, 0x01, "the last byte before the CRC"),
    ] {
        refused(&ds5_bt, &with(&bt, at, value), what);
    }
    let mut crc = bt.clone();
    crc[74] ^= 1;
    refused(&ds5_bt, &crc, "wrong CRC");
    refused(
        &ds5_bt,
        &with(&protocol::ds5_reset(), 3 + 44, 0xFF),
        "a colour with the reset",
    );
    refused(
        &ds5_bt,
        &with(&protocol::ds5_switch(), 3 + 2, 0x80),
        "rumble with the switch",
    );
    refused(&ds5_bt, &ds5(Link::Usb), "a cable's report over Bluetooth");
    // The reset and the switch are for Bluetooth: on a cable there is no USB form.
    let mut usb_reset = vec![0; 48];
    usb_reset[0] = 0x02;
    usb_reset[2] = 0x08;
    refused(&ds5_usb, &usb_reset, "a reset on a cable");
    usb_reset[2] = 0x00;
    refused(&ds5_usb, &usb_reset, "a switch on a cable");
    refused(&ds5_usb, &bt, "a Bluetooth report on a cable");
    // The other family's reports.
    refused(&ds5_usb, &usb_lights, "a DualShock 4 report to a DualSense");
    refused(
        &ds4_usb,
        &ds5(Link::Usb),
        "a DualSense report to a DualShock 4",
    );
}

#[test]
fn only_the_port_writes_and_the_gate_comes_first() {
    let sources = [
        ("mod.rs", include_str!("mod.rs")),
        ("gate.rs", include_str!("gate.rs")),
        ("protocol.rs", include_str!("protocol.rs")),
    ];
    let count =
        |needle: &str| -> usize { sources.iter().map(|(_, s)| s.matches(needle).count()).sum() };
    // One write in the whole driver, and no other way out: no feature reports,
    // sent or asked for, and no input reports asked for.
    assert_eq!(count(".write("), 1);
    for other in [
        "send_feature_report",
        "get_feature_report",
        "get_input_report",
        "send_output_report",
    ] {
        assert_eq!(count(other), 0, "{other}");
    }
    // It is in `Port::send`, right after the gate's check.
    let src = sources[0].1;
    let send = src.find("    fn send(&mut self, report: &[u8])").unwrap();
    let body = &src[send..send + src[send..].find("\n    }\n").unwrap()];
    let check = body.find("self.gate.check(report)").unwrap();
    let write = body.find("self.io.write(report)").unwrap();
    assert!(check < write);
    assert_eq!(
        body[check..write].matches(';').count(),
        1,
        "nothing in between"
    );
    // The handle is touched in `Port` only: its write and its reads.
    assert_eq!(count(".io."), 2);
    assert_eq!(count("self.io.read_timeout("), 1);
}
