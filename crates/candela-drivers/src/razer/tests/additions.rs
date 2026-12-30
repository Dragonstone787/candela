//! Section 16 of `docs/protocols/razer.md`: the golden packets of 16.11 and 16.12,
//! the key maps of 16.3 to 16.5 and 16.8, the LED orders of 16.6 and 16.7, and what
//! the devices without a frame, the white ones and the fan pad may be sent.

use super::*;

/// A packet of section 16 as a hidapi buffer: its first bytes, 00 up to byte 87 of
/// the message, the checksum. The report id 00 goes in front.
fn packet(first: &[u8], checksum: u8) -> Vec<u8> {
    let mut r = vec![0u8; REPORT_LEN];
    r[1..1 + first.len()].copy_from_slice(first);
    r[89] = checksum;
    r
}

fn map(pid: u16, keys: KeyStandard) -> Map {
    let m = models::find(pid).unwrap_or_else(|| panic!("no product 1532:{pid:04x}"));
    layout::build(m.layout, keys, false, &[0; ARGB_CHANNELS])
}

fn frame_rows(sent: &[Vec<u8>]) -> Vec<&Vec<u8>> {
    sent.iter()
        .filter(|r| matches!(cmd_of(r), Cmd::FRAME_ROW | Cmd::ONE_ROW))
        .collect()
}

#[test]
fn golden_16_11_basilisk_v4_pro_in_red() {
    let mut rig = connect(0x00E2, echo).unwrap();
    assert_eq!(rig.dev.info().name, "Razer Basilisk V4 Pro (wired)");
    assert_eq!(rig.zone_names(), ["Logo", "Scroll wheel", "Light strip"]);
    rig.dev.start().unwrap();
    rig.clear();
    rig.dev.write_frame(&[RED; 7]).unwrap();
    let mut first = vec![
        0x00, 0x1F, 0x00, 0x00, 0x00, 0x1A, 0x0F, 0x03, 0x00, 0x00, 0x00, 0x00, 0x06,
    ];
    for _ in 0..7 {
        first.extend([0xFF, 0x00, 0x00]);
    }
    assert_eq!(rig.sent(), [packet(&first, 0xEF), golden(G2)]);
}

/// The DeathAdder Chroma, whose wheel showed effect 04 in 11 22 33 and whose logo
/// effect 00 in 44 55 66.
fn deathadder(s: &[u8]) -> Vec<Vec<u8>> {
    let args: &[u8] = match (cmd_of(s), s[10]) {
        (Cmd::READ_LED_EFFECT, 0x01) => &[0x01, 0x01, 0x04],
        (Cmd::READ_LED_EFFECT, _) => &[0x01, 0x04, 0x00],
        (Cmd::READ_LED_COLOUR, 0x01) => &[0x01, 0x01, 0x11, 0x22, 0x33],
        (Cmd::READ_LED_COLOUR, _) => &[0x01, 0x04, 0x44, 0x55, 0x66],
        _ => &[],
    };
    vec![reply(s, status::OK, args)]
}

#[test]
fn golden_16_12_deathadder_chroma_led_by_led() {
    let mut rig = connect(0x0043, deathadder).unwrap();
    assert_eq!(rig.zone_names(), ["Scroll wheel", "Logo"]);
    rig.clear();
    rig.dev.start().unwrap();
    // Each LED: its effect and colour read, then static mode, `00 id 00`.
    assert_eq!(
        rig.sent(),
        [
            raw(TID_1F, Cmd::READ_LED_EFFECT, 3, &[0x01, 0x01]),
            raw(TID_1F, Cmd::READ_LED_COLOUR, 5, &[0x01, 0x01]),
            raw(TID_1F, Cmd::LED_EFFECT, 3, &[0x00, 0x01, 0x00]),
            raw(TID_1F, Cmd::READ_LED_EFFECT, 3, &[0x01, 0x04]),
            raw(TID_1F, Cmd::READ_LED_COLOUR, 5, &[0x01, 0x04]),
            raw(TID_1F, Cmd::LED_EFFECT, 3, &[0x00, 0x04, 0x00]),
        ]
    );
    rig.clear();
    rig.dev.write_frame(&[RED, BLUE]).unwrap();
    let wheel = packet(
        &[
            0x00, 0x1F, 0x00, 0x00, 0x00, 0x05, 0x03, 0x01, 0x00, 0x01, 0xFF, 0x00, 0x00,
        ],
        0xF9,
    );
    let logo = raw(TID_1F, Cmd::LED_COLOUR, 5, &[0x00, 0x04, 0x00, 0x00, 0xFF]);
    assert_eq!(rig.sent(), [wheel, logo], "no show-frame command");
    rig.clear();
    rig.dev.stop().unwrap();
    assert_eq!(
        rig.sent(),
        [
            raw(TID_1F, Cmd::LED_COLOUR, 5, &[0x00, 0x01, 0x11, 0x22, 0x33]),
            raw(TID_1F, Cmd::LED_EFFECT, 3, &[0x00, 0x01, 0x04]),
            raw(TID_1F, Cmd::LED_COLOUR, 5, &[0x00, 0x04, 0x44, 0x55, 0x66]),
            raw(TID_1F, Cmd::LED_EFFECT, 3, &[0x00, 0x04, 0x00]),
        ]
    );
}

#[test]
fn leds_read_without_an_echo_are_not_put_back() {
    let mut rig = connect(0x0208, |s: &[u8]| match cmd_of(s) {
        Cmd::READ_LED_COLOUR => vec![reply(s, status::OK, &[0x00, 0x00, 0xFF])],
        _ => echo(s),
    })
    .unwrap();
    rig.dev.start().unwrap();
    rig.dev.write_frame(&[RED]).unwrap();
    rig.clear();
    rig.dev.stop().unwrap();
    assert!(rig.sent().is_empty());
}

#[test]
fn a_silent_1f_is_followed_by_ff_on_the_per_led_devices() {
    let mut rig = connect(
        0x003E,
        |s: &[u8]| if s[2] == TID_FF { echo(s) } else { Vec::new() },
    )
    .unwrap();
    rig.dev.start().unwrap();
    rig.clear();
    rig.dev.write_frame(&[RED, RED]).unwrap();
    assert!(rig.sent().iter().all(|r| r[2] == TID_FF));
}

#[test]
fn one_leds_colour_and_effect_go_only_to_their_devices_and_leds_unsaved() {
    let own: &[(u16, &[u8])] = &[
        (0x0043, &[0x01, 0x04]),
        (0x003E, &[0x01, 0x05]),
        (0x0208, &[0x05]),
    ];
    for pid in MODELS.iter().map(|m| m.pid).chain([0x0244, 0x003F, 0x0048]) {
        let p = Permits::for_pid(pid);
        let leds = own.iter().find(|o| o.0 == pid).map_or(&[][..], |o| o.1);
        for led in 0..=0x22 {
            let ok = leds.contains(&led);
            for r in [
                protocol::led_colour(TID_1F, led, RED),
                protocol::led_effect(TID_1F, led, 0),
                protocol::read_led_colour(TID_1F, led),
                protocol::read_led_effect(TID_1F, led),
            ] {
                assert_eq!(allowed(&r.report(), p).is_ok(), ok, "1532:{pid:04x} {led}");
            }
            // First argument 01 (or any other) saves.
            for save in 1..=5 {
                let colour = raw(TID_1F, Cmd::LED_COLOUR, 5, &[save, led, 0xFF, 0, 0]);
                let effect = raw(TID_1F, Cmd::LED_EFFECT, 3, &[save, led, 0]);
                assert!(allowed(&colour, p).is_err() && allowed(&effect, p).is_err());
            }
        }
    }
}

#[test]
fn the_cooling_pad_gets_lighting_frames_and_no_other_write() {
    let mut rig = connect(0x0F43, echo).unwrap();
    rig.dev.start().unwrap();
    rig.dev.write_frame(&rig.blank()).unwrap();
    rig.dev.keepalive().unwrap();
    rig.dev.stop().unwrap();
    let writes: Vec<Vec<u8>> = rig
        .sent()
        .into_iter()
        .filter(|r| !cmd_of(r).is_read())
        .collect();
    assert_eq!(
        cmds(&writes),
        [Cmd::FRAME_ROW, Cmd::EFFECT, Cmd::FRAME_ROW, Cmd::EFFECT]
    );
    assert_eq!(writes[1], golden(G2));
    let p = Permits::for_pid(0x0F43);
    let effect = Effect {
        led: 0,
        effect: 3,
        param: 0,
        speed: 0,
        colors: Vec::new(),
    };
    assert!(allowed(&protocol::set_brightness(TID_1F, 0, 0xFF).report(), p).is_err());
    assert!(allowed(&protocol::put_back(TID_1F, &effect).report(), p).is_err());
    // No write outside the lighting class for any device: every class the fans of
    // the laptops use (0D) and all others.
    for class in (0..=0xFFu8).filter(|&c| c != 0x0F) {
        for id in 0..0x80 {
            for (size, args) in [(2, &[0x05, 0x00][..]), (3, &[0x00, 0x05, 0x20])] {
                let cmd = Cmd::new(class, id);
                assert!(allowed(&raw(TID_1F, cmd, size, args), p).is_err(), "{cmd}");
            }
        }
    }
}

#[test]
fn white_leds_get_equal_parts() {
    for pid in [0x0277, 0x027B, 0x0071] {
        let mut rig = connect(pid, echo).unwrap();
        rig.dev.start().unwrap();
        rig.clear();
        let colors = vec![Rgb::new(0x10, 0x80, 0x40); rig.dev.total_leds()];
        rig.dev.write_frame(&colors).unwrap();
        let sent = rig.sent();
        assert_eq!(frame_rows(&sent)[0][14..17], [0x80; 3], "1532:{pid:04x}");
    }
    let white: Vec<u16> = MODELS.iter().filter(|m| m.white).map(|m| m.pid).collect();
    assert_eq!(white, [0x0277, 0x027B, 0x0071]);
}

#[test]
fn the_old_one_row_devices_use_03_0c_and_no_device_mode() {
    for (pid, last) in [
        (0x0204, 11),
        (0x0046, 15),
        (0x0053, 2),
        (0x0044, 14),
        (0x0045, 14),
        (0x0C00, 14),
    ] {
        let mut rig = connect(pid, echo).unwrap();
        rig.clear();
        rig.dev.start().unwrap();
        assert!(rig.sent().is_empty(), "nothing is read or changed at start");
        rig.dev.write_frame(&rig.blank()).unwrap();
        rig.dev.stop().unwrap();
        let sent = rig.sent();
        assert_eq!(cmds(&sent), [Cmd::ONE_ROW, Cmd::STANDARD_SHOW]);
        assert_eq!((sent[0][2], sent[0][6]), (TID_3F, 0x32));
        assert_eq!(sent[0][9..11], [0, last], "1532:{pid:04x}");
    }
}

#[test]
fn the_blade_16s_second_id_proves_its_frames_first() {
    let refused = connect(0x02B7, |s: &[u8]| match cmd_of(s) {
        Cmd::STANDARD_ROW => vec![reply(s, status::FAILED, &[])],
        _ => echo(s),
    });
    assert!(matches!(refused.err(), Some(DeviceError::Unsupported(_))));
}

#[test]
fn led_counts_follow_section_16() {
    let counts: &[(u16, usize)] = &[
        (0x02D0, 89),
        (0x02D8, 89),
        (0x02D1, 61),
        (0x02E4, 69),
        (0x02E6, 86),
        (0x02E5, 87),
        (0x02B1, 87),
        // The section's 122 with the seven keys only other versions have.
        (0x02CC, 115),
        (0x02C9, 115),
        (0x02F0, 101),
        (0x02E3, 68),
        (0x02EB, 27),
        (0x022B, 21),
        (0x0269, 66),
        (0x0A23, 87),
        (0x0227, 104),
        (0x0207, 20),
        (0x00E3, 7),
        (0x00EB, 1),
        (0x00DA, 4),
        (0x00D6, 12),
        (0x00D0, 14),
        (0x00C7, 18),
        (0x00D3, 2),
        (0x00A1, 1),
        (0x0059, 16),
        (0x0060, 16),
        (0x0070, 16),
        (0x0073, 2),
        (0x005C, 2),
        (0x0065, 1),
        (0x0093, 3),
        (0x0050, 3),
        (0x0046, 16),
        (0x0053, 3),
        (0x0044, 15),
        (0x0068, 14),
        (0x0C00, 15),
        (0x0F27, 48),
        (0x0F43, 18),
        (0x0F59, 28),
        (0x0F5A, 18),
    ];
    for &(pid, leds) in counts {
        let lit = map(pid, KeyStandard::Ansi).cells.iter().flatten().count();
        assert_eq!(lit, leds, "1532:{pid:04x}");
    }
    // The matrices of 16.2, 16.4, 16.6 and 16.8.
    for (pid, size) in [
        (0x02D0, (6, 22)),
        (0x02D1, (5, 15)),
        (0x02E4, (5, 16)),
        (0x02E6, (6, 22)),
        (0x02E5, (6, 22)),
        (0x02B1, (6, 18)),
        (0x02CC, (7, 22)),
        (0x02F0, (7, 18)),
        (0x02E3, (5, 16)),
        (0x02EB, (5, 6)),
        (0x022B, (4, 6)),
        (0x0269, (5, 15)),
        (0x0A23, (6, 18)),
        (0x022C, (7, 23)),
        (0x021A, (6, 22)),
        (0x02B7, (6, 16)),
        (0x00D6, (1, 13)),
        (0x0068, (1, 17)),
        (0x026B, (6, 17)),
        (0x026C, (6, 22)),
        (0x02EA, (6, 18)),
        (0x025A, (6, 22)),
        (0x02B9, (5, 16)),
        (0x02B3, (6, 18)),
        (0x02D7, (6, 18)),
        (0x0295, (6, 22)),
        (0x0298, (6, 17)),
        (0x02A5, (7, 18)),
        (0x02A7, (6, 22)),
    ] {
        let m = map(pid, KeyStandard::Ansi);
        assert_eq!((m.rows, m.cols), size, "1532:{pid:04x}");
    }
}

/// Keys and their cells on one version of a board.
type Cells = &'static [(&'static str, &'static [(u8, u8)])];

#[test]
fn key_maps_follow_section_16_3() {
    use KeyStandard::{Ansi, Iso, Japanese};
    let boards: &[(u16, KeyStandard, Cells)] = &[
        // a
        (
            0x02D0,
            Ansi,
            &[
                ("Esc", &[(0, 1)]),
                ("F12", &[(0, 14)]),
                ("\\", &[(2, 14)]),
                ("Media 1", &[(0, 15), (0, 16), (0, 17)]),
                ("Media 2", &[(0, 18), (0, 19)]),
            ],
        ),
        (0x02A7, Iso, &[("#", &[(3, 13)]), ("\\ (ISO)", &[(4, 2)])]),
        (
            0x02D8,
            Japanese,
            &[
                ("Yen", &[(3, 16)]),
                ("Ro", &[(4, 13)]),
                ("Muhenkan", &[(5, 4)]),
                ("Henkan", &[(5, 9)]),
                ("Kana", &[(5, 10)]),
            ],
        ),
        // b
        (
            0x02D1,
            Ansi,
            &[
                ("Backspace", &[(0, 14)]),
                ("P", &[(1, 10)]),
                ("\\", &[(1, 14)]),
                ("L", &[(2, 9)]),
                ("Enter", &[(2, 14)]),
                ("M", &[(3, 8)]),
                ("Right Shift", &[(3, 13)]),
                ("Left Alt", &[(4, 3)]),
                ("Space", &[(4, 6)]),
                ("Fn", &[(4, 10)]),
                ("Right Alt", &[(4, 12)]),
                ("Menu", &[(4, 13)]),
                ("Right Ctrl", &[(4, 14)]),
            ],
        ),
        (
            0x02D1,
            Japanese,
            &[
                ("Yen", &[(0, 13)]),
                ("Ro", &[(3, 12)]),
                ("Muhenkan", &[(4, 3)]),
                ("Right Alt", &[(4, 10)]),
                ("Fn", &[(4, 12)]),
            ],
        ),
        // c
        (
            0x02E4,
            Ansi,
            &[
                ("Insert", &[(0, 15)]),
                ("\\", &[(1, 13)]),
                ("Enter", &[(2, 13)]),
                ("Space", &[(4, 6), (4, 7)]),
                ("Up", &[(3, 14)]),
                ("Right", &[(4, 15)]),
            ],
        ),
        // d, e
        (
            0x02E6,
            Iso,
            &[
                ("Media 1", &[(0, 16)]),
                ("F9", &[(0, 11)]),
                ("#", &[(3, 12)]),
                ("\\ (ISO)", &[(4, 1)]),
                ("Right Alt", &[(5, 10)]),
                ("Right Ctrl", &[(5, 14)]),
                ("Right", &[(5, 17)]),
            ],
        ),
        (
            0x02E5,
            Iso,
            &[
                ("Pause", &[(0, 17)]),
                ("Right Alt", &[(5, 9)]),
                ("\\", &[(2, 13)]),
            ],
        ),
        // f
        (
            0x02B1,
            Ansi,
            &[
                ("A", &[(3, 2)]),
                ("'", &[(3, 12)]),
                ("Enter", &[(3, 14)]),
                ("Menu", &[(5, 12)]),
                ("Right Ctrl", &[(5, 13)]),
                ("Right", &[(5, 16)]),
            ],
        ),
        // g
        (
            0x02CC,
            Japanese,
            &[
                ("Esc", &[(1, 1)]),
                ("F1", &[(1, 2)]),
                ("Yen", &[(2, 13)]),
                ("KP -", &[(2, 21)]),
                ("Enter", &[(4, 14)]),
                ("KP Enter", &[(5, 21)]),
                ("Kana", &[(6, 9)]),
                ("KP .", &[(6, 20)]),
            ],
        ),
        // h
        (
            0x02F0,
            Ansi,
            &[
                ("F12", &[(0, 12)]),
                ("Delete", &[(1, 15)]),
                ("Page Up", &[(2, 14)]),
                ("Insert", &[(4, 15)]),
                ("Space", &[(5, 4)]),
                ("Fn", &[(5, 8)]),
                ("Right", &[(5, 13)]),
            ],
        ),
        // i, and the BlackWidow V4 Mini
        (
            0x02E3,
            Iso,
            &[
                ("A", &[(2, 2)]),
                ("#", &[(2, 13)]),
                ("Space", &[(4, 6), (4, 7)]),
                ("Right", &[(4, 15)]),
            ],
        ),
        (
            0x02B9,
            Ansi,
            &[
                ("Delete", &[(0, 15)]),
                ("Page Up", &[(1, 15)]),
                ("Page Down", &[(2, 15)]),
                ("Insert", &[(3, 15)]),
                ("Enter", &[(2, 14)]),
            ],
        ),
        // j, k, l
        (
            0x02EB,
            Ansi,
            &[
                ("`", &[(0, 0)]),
                ("T", &[(1, 5)]),
                ("V", &[(3, 4)]),
                ("Space", &[(4, 3)]),
            ],
        ),
        (
            0x022B,
            Ansi,
            &[("5", &[(0, 4)]), ("C", &[(3, 3)]), ("Space", &[(3, 5)])],
        ),
        (
            0x0269,
            Japanese,
            &[
                ("=", &[(0, 13)]),
                ("#", &[(2, 13)]),
                ("Ro", &[(3, 13)]),
                ("Fn", &[(4, 12)]),
            ],
        ),
    ];
    for &(pid, keys, cells) in boards {
        let m = map(pid, keys);
        for &(name, at) in cells {
            assert_eq!(key(&m, name), at, "1532:{pid:04x} {keys:?} {name}");
        }
    }
    // ISO boards without a key where the ANSI ones have backslash.
    for pid in [0x02D0, 0x02D1, 0x02B1, 0x02E3] {
        assert!(!has_key(&map(pid, Iso), "\\"), "1532:{pid:04x}");
    }
    assert!(!has_key(&map(0x02D1, Japanese), "Menu"));
    assert_eq!(strips(&map(0x02F0, Ansi)), [("Underglow", 18)]);
}

#[test]
fn older_boards_follow_sections_16_4_and_16_5() {
    use KeyStandard::{Ansi, Iso, Japanese};
    assert_eq!(key(&map(0x021E, Ansi), "M5"), [(5, 0)]);
    assert_eq!(key(&map(0x021E, Japanese), "Yen"), [(0, 21)]);
    assert_eq!(key(&map(0x0241, Ansi), "Logo"), [(5, 11)]);
    assert_eq!(key(&map(0x0203, Ansi), "Logo"), [(0, 20)]);
    let te = map(0x0209, Ansi);
    assert_eq!(
        (key(&te, "Space"), key(&te, "Logo")),
        (vec![(5, 6)], vec![(0, 20)])
    );
    assert!(!has_key(&te, "KP 7") && !has_key(&map(0x021A, Ansi), "Logo"));
    // The X Chroma's Japanese board: Yen pushes the row on; the last key would
    // leave the matrix.
    let x = map(0x0216, Japanese);
    assert_eq!(key(&x, "Yen"), [(1, 14)]);
    assert_eq!(key(&x, "Backspace"), [(1, 15)]);
    assert_eq!(key(&x, "KP *"), [(1, 21)]);
    assert!(!has_key(&x, "KP -"));
    assert_eq!(key(&map(0x0216, Ansi), "Backspace"), [(1, 14)]);
    assert_eq!(
        strips(&map(0x022C, Ansi)),
        [
            ("Left underglow", 5),
            ("Front underglow", 12),
            ("Right underglow", 5)
        ]
    );
    for pid in [0x0227, 0x0211] {
        assert_eq!(key(&map(pid, Iso), "#"), [(3, 13)]);
        assert_eq!(key(&map(pid, Japanese), "Ro"), [(4, 13)]);
    }
    let orbweaver = map(0x0207, Ansi);
    for (name, cell) in [
        ("Key 1", (1, 1)),
        ("Key 15", (3, 5)),
        ("Key 16", (4, 1)),
        ("Key 20", (4, 6)),
    ] {
        assert_eq!(key(&orbweaver, name), [cell]);
    }
    let blade = map(0x02B7, Ansi);
    for (name, cell) in [
        ("Delete", (0, 14)),
        ("Space", (5, 6)),
        ("Enter", (3, 15)),
        ("Down", (5, 15)),
    ] {
        assert_eq!(key(&blade, name), [cell]);
    }
    assert_eq!(key(&map(0x02B7, Iso), "Enter"), [(2, 14)]);
}

#[test]
fn settled_boards_follow_section_16_8() {
    use KeyStandard::{Ansi, Iso};
    let v2 = map(0x026C, Ansi);
    assert_eq!(key(&v2, "Esc"), [(0, 0)]);
    assert_eq!(key(&v2, "Media"), [(0, 17), (0, 18), (0, 19)]);
    assert_eq!(key(&v2, "Volume dial"), [(0, 20)]);
    assert_eq!(key(&map(0x026B, Ansi), "Right"), [(5, 16)]);
    let he = map(0x02EA, Ansi);
    assert_eq!(key(&he, "`"), [(1, 0)]);
    assert_eq!(key(&he, "="), [(1, 12)]);
    assert_eq!(key(&he, "Backspace"), [(1, 14)]);
    assert_eq!(key(&he, "Tab"), [(2, 1)]);
    for pid in [0x025A, 0x025C] {
        let pro = map(pid, Ansi);
        assert_eq!(key(&pro, "Logo"), [(3, 14)]);
        assert_eq!(key(&pro, "Previous"), [(0, 17)]);
        assert_eq!(key(&pro, "Mute"), [(0, 20)]);
    }
    let receiver = SUPPORTED.iter().find(|e| e.pid == Some(0x025C)).unwrap();
    assert_eq!(receiver.interface, Some(2));
    for pid in [0x02D7, 0x02D5, 0x02D4, 0x02D2] {
        let tkl = map(pid, Ansi);
        for (name, cell) in [
            ("Esc", (0, 0)),
            ("F1", (0, 2)),
            ("F9", (0, 11)),
            ("F12", (0, 14)),
            ("Insert", (1, 15)),
            ("Page Up", (1, 17)),
            ("Delete", (2, 15)),
            ("Caps Lock", (3, 0)),
            ("A", (3, 2)),
            ("'", (3, 12)),
            ("Up", (4, 16)),
            ("Right Alt", (5, 11)),
            ("Fn", (5, 12)),
            ("Menu", (5, 13)),
            ("Right Ctrl", (5, 14)),
            ("Left", (5, 15)),
            ("Right", (5, 17)),
        ] {
            assert_eq!(key(&tkl, name), [cell], "{name}");
        }
        let iso = map(pid, Iso);
        assert_eq!(key(&iso, "Enter")[0], (2, 13));
        assert_eq!(key(&iso, "#"), [(3, 13)]);
        assert_eq!(key(&iso, "\\ (ISO)"), [(4, 1)]);
    }
    for pid in [0x0295, 0x0292] {
        let ds = map(pid, Ansi);
        for (name, cell) in [
            ("Esc", (0, 0)),
            ("=", (1, 12)),
            ("Backspace", (1, 14)),
            ("Insert", (1, 15)),
            ("KP -", (1, 21)),
            ("KP +", (2, 20)),
            ("Media 1", (0, 18)),
            ("Media 2", (0, 20)),
        ] {
            assert_eq!(key(&ds, name), [cell], "{name}");
        }
    }
}

#[test]
fn rows_and_lines_follow_sections_16_6_to_16_8() {
    let zones = |pid| {
        map(pid, KeyStandard::Unknown)
            .zones
            .iter()
            .map(|z| (z.name.clone(), z.led_count))
            .collect::<Vec<_>>()
    };
    let named = |z: &[(&str, usize)]| {
        z.iter()
            .map(|&(n, c)| (n.to_string(), c))
            .collect::<Vec<_>>()
    };
    let orders: &[(u16, &[(&str, usize)])] = &[
        (0x00D6, &[("Scroll wheel", 1), ("Underglow", 11)]),
        (
            0x0059,
            &[
                ("Scroll wheel", 1),
                ("Logo", 1),
                ("Left strip", 7),
                ("Right strip", 7),
            ],
        ),
        (
            0x0046,
            &[
                ("Left strip", 7),
                ("Right strip", 7),
                ("Logo", 1),
                ("Scroll wheel", 1),
            ],
        ),
        (0x005C, &[("Logo", 1), ("Scroll wheel", 1)]),
        (0x0064, &[("Scroll wheel", 1), ("Logo", 1)]),
        (
            0x0093,
            &[("Logo", 1), ("Scroll wheel", 1), ("Side keypad", 1)],
        ),
        (
            0x0067,
            &[("Scroll wheel", 1), ("Logo", 1), ("Side keypad", 1)],
        ),
        (0x0068, &[("Scroll wheel", 1), ("Logo", 1), ("Edge", 12)]),
        (
            0x0C00,
            &[("Right edge", 5), ("Front edge", 6), ("Left edge", 4)],
        ),
        (
            0x00AA,
            &[("Logo", 1), ("Scroll wheel", 1), ("Underglow", 11)],
        ),
        (
            0x00CB,
            &[("Logo", 1), ("Scroll wheel", 1), ("Underglow", 9)],
        ),
        (0x00A7, &[("Logo", 1), ("Side keypad", 1)]),
    ];
    for &(pid, order) in orders {
        assert_eq!(zones(pid), named(order), "1532:{pid:04x}");
    }
    // A dark column is still sent, black.
    let mut rig = connect(0x00D6, echo).unwrap();
    rig.dev.start().unwrap();
    rig.clear();
    rig.dev.write_frame(&[WHITE; 12]).unwrap();
    let sent = rig.sent();
    assert_eq!(sent[0][13], 12);
    assert_eq!(sent[0][14 + 33..14 + 39], [0xFF, 0xFF, 0xFF, 0, 0, 0]);
    // The monitor stand's line starts at its right end, row 0: the first LED shown,
    // at the left, is the last cell.
    let stand = map(0x0F59, KeyStandard::Unknown);
    assert_eq!(stand.cells[0], [(1, 13)]);
    assert_eq!(stand.cells[27], [(0, 0)]);
}

#[test]
fn what_section_16_holds_back_is_not_listed() {
    // Guesses, products without described frames, without light, or unclear.
    for pid in [
        0x02F4, 0x02F5, 0x021F, 0x0214, 0x028E, 0x0F2C, 0x003F, 0x0048, 0x005B, 0x004C, 0x0069,
        0x00A5, 0x00C0, 0x00CF, 0x00B3, 0x0A4C, 0x0A57, 0x0A45, 0x0A5A,
    ] {
        assert!(models::find(pid).is_none(), "1532:{pid:04x}");
        assert!(SUPPORTED.iter().all(|e| e.pid != Some(pid)));
    }
}
