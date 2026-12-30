//! Tests of the DeepCool driver against its description: the golden packets of
//! section 13 byte for byte (from the builders and through the driver), the gate
//! (section 11 and every other form refused, nothing but the gate's forms going
//! out), detection and the variant decision (2.1, 2.2, 2.4, 7.1), the dot layout
//! (4.9), what the computer decides (4.11), the limits and pacing of section 8,
//! stopping (7.5) and failed writes (7.6). Nothing is read from these displays, so
//! there are no replies to match: a test checks that nothing is ever read.

use super::dots::{self, Dots, Line, SIZE};
use super::gate::Gate;
use super::messages::{self, Digits, Page, TempUnit, Values, mode};
use super::models::{
    self, CH510, CH510_PRODUCT, DEEPCOOL, FMD, Form, MODELS, NEVER_OPENED, TEXT_MAX, Variant,
};
use super::slots::{Layout, TURN};
use super::*;
use crate::transport::mock::{Event, Fail, MockBus};
use serde_json::json;

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

/// A 64-byte message: `head` from offset 0, then `more` pieces at their offsets,
/// zeros elsewhere (how section 13 writes its lines).
fn msg(head: &[u8], more: &[(usize, &[u8])]) -> Vec<u8> {
    let mut m = vec![0u8; 64];
    m[..head.len()].copy_from_slice(head);
    for (at, bytes) in more {
        m[*at..*at + bytes.len()].copy_from_slice(bytes);
    }
    m
}

/// An A-SE message through hidapi: 00, then the 64 bytes on the wire.
fn se_msg(wire: &[u8]) -> Vec<u8> {
    let mut m = vec![0u8; 65];
    m[1..1 + wire.len()].copy_from_slice(wire);
    m
}

/// A CH510 message through hidapi: 00, the text, zeros up to `len`.
fn text_msg(text: &[u8], len: usize) -> Vec<u8> {
    let mut m = vec![0u8; 1 + len];
    m[1..1 + text.len()].copy_from_slice(text);
    m
}

/// The form of a DeepCool id as section 2.1 gives it (A for the variant-A ids).
fn form(pid: u16) -> Form {
    let m = models::find(DEEPCOOL, pid).expect("a display of section 2.1");
    Form {
        vid: m.vid,
        pid: m.pid,
        variant: m.variant,
        kind: m.kind,
        watts: m.watts,
        text_len: 0,
    }
}

/// The A-SE form of a variant-A id.
fn se(pid: u16) -> Form {
    Form {
        variant: Variant::ASe,
        ..form(pid)
    }
}

/// The CH510's form with an output report of `len` bytes.
fn ch510(len: usize) -> Form {
    Form {
        vid: FMD,
        pid: CH510,
        variant: Variant::T,
        kind: 0,
        watts: false,
        text_len: len,
    }
}

/// Every form a unit can take: each row of 2.1, and A-SE on the variant-A ids.
fn all_forms() -> Vec<Form> {
    let mut out = Vec::new();
    for m in MODELS {
        match m.variant {
            Variant::T => out.push(ch510(64)),
            Variant::A => {
                out.push(form(m.pid));
                out.push(se(m.pid));
            }
            _ => out.push(form(m.pid)),
        }
    }
    out
}

fn test_info() -> LcdInfo {
    LcdInfo {
        id: "deepcool_digital:test".into(),
        name: "Test display".into(),
        vendor: VENDOR.into(),
        driver: DRIVER.into(),
        location: "mock".into(),
        serial: None,
        firmware: None,
        width: 3,
        height: 1,
        shape: LcdShape::Rectangle,
    }
}

fn display(form: Form, bus: &MockBus) -> DeepcoolDigital {
    DeepcoolDigital::new(test_info(), form, Box::new(bus.hid()), bus.clock())
}

fn hw(layout: &str) -> LcdMode {
    LcdMode::HardwareMonitor {
        layout: layout.into(),
        theme: THEME,
    }
}

fn slots_of(values: &[&str]) -> Vec<HwSlot> {
    values
        .iter()
        .enumerate()
        .map(|(i, v)| HwSlot::new(format!("slot {i}"), *v))
        .collect()
}

/// The first message a display sends for `values` in `layout`, with `options` set.
fn first_message(
    form: Form,
    layout: &str,
    values: &[&str],
    options: &[(&str, serde_json::Value)],
) -> Vec<u8> {
    let bus = MockBus::new();
    let mut d = display(form, &bus);
    for (k, v) in options {
        d.set_option(k, v).unwrap();
    }
    d.start().unwrap();
    d.set_hw_monitor_slots(&slots_of(values)).unwrap();
    assert!(
        bus.hid_writes().is_empty(),
        "nothing before the hardware monitor is on"
    );
    d.set_mode(&hw(layout)).unwrap();
    let writes = bus.hid_writes();
    assert_eq!(writes.len(), 1, "one message");
    writes[0].clone()
}

fn fahrenheit() -> (&'static str, serde_json::Value) {
    ("temperature_unit", json!("°F"))
}

/// A picture with the dots at `(column, row)` lit, counted from 0 at the top left.
fn picture(lit: &[(usize, usize)]) -> Dots {
    let mut d = [[false; SIZE]; SIZE];
    for &(x, y) in lit {
        d[y][x] = true;
    }
    d
}

// ---------------------------------------------------------------------------
// Section 13: the golden packets, byte for byte
// ---------------------------------------------------------------------------

fn digits(mode: u8, value: u32, bar: u8) -> Digits {
    Digits { mode, value, bar }
}

fn values(power: u16, temp: u16, load: u8, clock: u16, fan: u16) -> Values {
    Values {
        power,
        temp,
        load,
        clock,
        fan,
        power2: 0,
    }
}

/// Golden packets 1 to 29 as section 13 gives them, each with the form it is for.
fn goldens() -> Vec<(u32, Form, Vec<u8>)> {
    let text28: &[u8] = &[
        0x48, 0x4C, 0x58, 0x44, 0x41, 0x54, 0x41, 0x28, 0x37, 0x2C, 0x35, 0x32, 0x2C, 0x30, 0x2C,
        0x30, 0x2C, 0x43, 0x29, 0x0D, 0x0A,
    ];
    let text29: &[u8] = &[
        0x48, 0x4C, 0x58, 0x44, 0x41, 0x54, 0x41, 0x28, 0x31, 0x30, 0x30, 0x2C, 0x31, 0x34, 0x30,
        0x2C, 0x30, 0x2C, 0x30, 0x2C, 0x46, 0x29, 0x0D, 0x0A,
    ];
    let all_dots = {
        let mut m = msg(
            &[0x10, 0x68, 0x01, 0x05, 0x1D, 0x01],
            &[(34, &[0x90, 0x16])],
        );
        m[6..34].fill(0xF7);
        m
    };
    vec![
        (
            1,
            form(0x0004),
            msg(&[0x10, 0x13, 0x01, 0x00, 0x03, 0x09, 0x00], &[]),
        ),
        (
            2,
            form(0x0004),
            msg(&[0x10, 0x23, 0x01, 0x01, 0x00, 0x07, 0x00], &[]),
        ),
        (
            3,
            form(0x0004),
            msg(&[0x10, 0x4C, 0x01, 0x00, 0x00, 0x01, 0x00], &[]),
        ),
        (
            4,
            form(0x0002),
            msg(&[0x10, 0x13, 0x06, 0x00, 0x09, 0x01, 0x01], &[]),
        ),
        (
            5,
            form(0x0006),
            msg(&[0x10, 0x4C, 0x04, 0x01, 0x03, 0x05, 0x00], &[]),
        ),
        (6, se(0x0001), se_msg(&[0x4C, 0x02, 0x00, 0x02, 0x01, 0x00])),
        (7, se(0x0001), se_msg(&[0x13, 0x01, 0x00, 0x03, 0x08, 0x00])),
        (
            8,
            form(0x0008),
            msg(&[0x10, 0x13, 0x00, 0x04, 0x05, 0x00], &[]),
        ),
        (
            9,
            form(0x0008),
            msg(&[0x10, 0x4C, 0x00, 0x09, 0x09, 0x00], &[]),
        ),
        (
            10,
            form(0x0008),
            msg(&[0x10, 0x13, 0x00, 0x09, 0x03, 0x01], &[]),
        ),
        (
            11,
            form(0x0015),
            msg(
                &[
                    0x10, 0x13, 0x03, 0x00, 0x05, 0x02, 0x13, 0x09, 0x00, 0x06, 0x01,
                ],
                &[],
            ),
        ),
        (
            12,
            form(0x0015),
            msg(
                &[
                    0x10, 0x4C, 0x01, 0x00, 0x00, 0x07, 0x23, 0x02, 0x01, 0x04, 0x00,
                ],
                &[],
            ),
        ),
        (
            13,
            form(0x000A),
            msg(
                &[
                    0x10, 0x68, 0x01, 0x01, 0x0B, 0x01, 0x02, 0x05, 0x00, 0x00, 0x00, 0x00, 0x00,
                    0x00, 0x00, 0x28,
                ],
                &[(16, &[0xA5, 0x16])],
            ),
        ),
        (
            14,
            form(0x000A),
            msg(
                &[
                    0x10, 0x68, 0x01, 0x01, 0x0B, 0x01, 0x02, 0x05, 0x00, 0x41, 0x00, 0x42, 0x40,
                    0x00, 0x00, 0x0C,
                ],
                &[(16, &[0x4C, 0x16])],
            ),
        ),
        (
            15,
            form(0x0010),
            msg(
                &[
                    0x10, 0x68, 0x01, 0x02, 0x0B, 0x01, 0x02, 0x05, 0x00, 0x1E, 0x01, 0x42, 0xD0,
                    0x00, 0x00, 0x05,
                ],
                &[(16, &[0xB4, 0x16])],
            ),
        ),
        (
            16,
            form(0x0012),
            msg(
                &[
                    0x10, 0x68, 0x01, 0x04, 0x0D, 0x01, 0x02, 0x08, 0x00, 0x25, 0x00, 0x42, 0x28,
                    0x00, 0x00, 0x03,
                ],
                &[(16, &[0x12, 0x75, 0x9E, 0x16])],
            ),
        ),
        (
            17,
            form(0x0011),
            msg(
                &[
                    0x10, 0x68, 0x01, 0x04, 0x0D, 0x01, 0x02, 0x08, 0x00, 0x78, 0x00, 0x42, 0x8E,
                    0x00, 0x00, 0x40,
                ],
                &[(16, &[0x14, 0x50, 0x71, 0x16])],
            ),
        ),
        (
            18,
            form(0x000D),
            msg(
                &[
                    0x10, 0x68, 0x01, 0x08, 0x0C, 0x01, 0x02, 0x00, 0x21, 0x00, 0x42, 0x24, 0x00,
                    0x00, 0x03, 0x13,
                ],
                &[(16, &[0x7A, 0x97, 0x16])],
            ),
        ),
        (
            19,
            form(0x000D),
            msg(
                &[
                    0x10, 0x68, 0x01, 0x08, 0x0C, 0x01, 0x02, 0x00, 0x3F, 0x00, 0x42, 0x40, 0x00,
                    0x00, 0x0A, 0x15,
                ],
                &[(16, &[0xEE, 0x4E, 0x16])],
            ),
        ),
        (
            20,
            form(0x002B),
            msg(
                &[
                    0x10, 0x68, 0x01, 0x08, 0x0C, 0x01, 0x02, 0x00, 0x58, 0x01, 0x43, 0x1E, 0x00,
                    0x00, 0x64, 0x11,
                ],
                &[(16, &[0x30, 0xDF, 0x16])],
            ),
        ),
        (
            21,
            form(0x0013),
            msg(
                &[
                    0x10, 0x68, 0x01, 0x06, 0x23, 0x01, 0x02, 0x00, 0x1D, 0x00, 0x42, 0x50, 0x00,
                    0x00, 0x05, 0x13,
                ],
                &[
                    (
                        16,
                        &[
                            0x18, 0x03, 0xD6, 0x00, 0x00, 0x42, 0x1C, 0x00, 0x00, 0x0F, 0x00, 0xD2,
                        ],
                    ),
                    (40, &[0x8C, 0x16]),
                ],
            ),
        ),
        (
            22,
            form(0x0013),
            msg(
                &[
                    0x10, 0x68, 0x01, 0x06, 0x23, 0x01, 0x03, 0x00, 0x38, 0x00, 0x42, 0x44, 0x00,
                    0x00, 0x05, 0x12,
                ],
                &[
                    (
                        16,
                        &[
                            0xB4, 0x03, 0xDF, 0x00, 0x00, 0x42, 0x2C, 0x00, 0x00, 0x00, 0x00, 0xD2,
                        ],
                    ),
                    (40, &[0x41, 0x16]),
                ],
            ),
        ),
        (
            23,
            form(0x0013),
            msg(
                &[
                    0x10, 0x68, 0x01, 0x06, 0x23, 0x01, 0x04, 0x00, 0x23, 0x00, 0x42, 0x4C, 0x00,
                    0x00, 0x06, 0x13,
                ],
                &[
                    (
                        16,
                        &[
                            0x19, 0x03, 0x93, 0x00, 0x00, 0x42, 0xA6, 0x00, 0x00, 0x64, 0x05, 0xCD,
                        ],
                    ),
                    (40, &[0x2E, 0x16]),
                ],
            ),
        ),
        (
            24,
            form(0x000C),
            msg(
                &[0x10, 0x68, 0x01, 0x05, 0x1D, 0x01, 0x10],
                &[(34, &[0x9C, 0x16])],
            ),
        ),
        (
            25,
            form(0x000C),
            msg(
                &[0x10, 0x68, 0x01, 0x05, 0x1D, 0x01, 0x10],
                &[(19, &[0x10, 0x04]), (33, &[0x04, 0xB4, 0x16])],
            ),
        ),
        (26, form(0x000C), all_dots),
        (
            27,
            form(0x000C),
            msg(
                &[
                    0x10, 0x68, 0x01, 0x05, 0x1D, 0x01, 0x10, 0x00, 0x20, 0x00, 0x40, 0x00, 0x80,
                    0x00, 0x01, 0x00,
                ],
                &[
                    (
                        16,
                        &[
                            0x02, 0x00, 0x04, 0x00, 0x04, 0x00, 0x02, 0x00, 0x01, 0x00, 0x80, 0x00,
                            0x40, 0x00, 0x20, 0x00,
                        ],
                    ),
                    (32, &[0x10, 0x00, 0x7A, 0x16]),
                ],
            ),
        ),
        (28, ch510(64), text_msg(text28, 64)),
        (29, ch510(64), text_msg(text29, 64)),
    ]
}

fn golden(n: u32) -> Vec<u8> {
    goldens().into_iter().find(|(k, _, _)| *k == n).unwrap().2
}

#[test]
fn builders_make_the_golden_packets_byte_for_byte() {
    use TempUnit::{Celsius as C, Fahrenheit as F};
    let built: Vec<(u32, Vec<u8>)> = vec![
        (1, messages::a(digits(mode::CELSIUS, 39, 1), false)),
        (2, messages::a(digits(mode::FAHRENHEIT, 107, 1), false)),
        (3, messages::a(digits(mode::LOAD, 1, 1), false)),
        (4, messages::a(digits(mode::CELSIUS, 91, 6), true)),
        (5, messages::a(digits(mode::LOAD, 135, 4), false)),
        (6, messages::a_se(digits(mode::LOAD, 21, 2), false)),
        (7, messages::a_se(digits(mode::CELSIUS, 38, 1), false)),
        (8, messages::g(mode::CELSIUS, 45, false)),
        (9, messages::g(mode::LOAD, 100, false)),
        (10, messages::g(mode::CELSIUS, 93, true)),
        (
            11,
            messages::c(digits(mode::CELSIUS, 52, 3), digits(mode::CELSIUS, 61, 9)),
        ),
        (
            12,
            messages::c(digits(mode::LOAD, 7, 1), digits(mode::FAHRENHEIT, 140, 2)),
        ),
        (13, messages::l(0x01, C, values(0, 0, 40, 0, 0))),
        (14, messages::l(0x01, C, values(65, 48, 12, 0, 0))),
        (15, messages::l(0x02, F, values(30, 104, 5, 0, 0))),
        (16, messages::p(C, values(37, 42, 3, 4725, 0))),
        (17, messages::p(C, values(120, 71, 64, 5200, 0))),
        (18, messages::q(C, values(33, 41, 3, 4986, 0))),
        (19, messages::q(C, values(63, 48, 10, 5614, 0))),
        (20, messages::q(F, values(88, 158, 100, 4400, 0))),
        (
            21,
            messages::h(
                Page::CpuClock,
                C,
                values(29, 52, 5, 4888, 982),
                values(0, 39, 15, 210, 0),
                Values::default(),
            ),
        ),
        (
            22,
            messages::h(
                Page::CpuFan,
                C,
                values(56, 49, 5, 4788, 991),
                values(0, 43, 0, 210, 0),
                Values::default(),
            ),
        ),
        (
            23,
            messages::h(
                Page::Gpu,
                C,
                values(35, 51, 6, 4889, 915),
                values(0, 83, 100, 1485, 0),
                Values::default(),
            ),
        ),
        (24, messages::m(&dots::pack(&picture(&[(0, 0)])))),
        (
            25,
            messages::m(&dots::pack(&picture(&[(0, 0), (13, 0), (0, 13), (13, 13)]))),
        ),
        (26, {
            let every: Vec<(usize, usize)> = (0..SIZE)
                .flat_map(|y| (0..SIZE).map(move |x| (x, y)))
                .collect();
            messages::m(&dots::pack(&picture(&every)))
        }),
        (27, {
            let diagonal: Vec<(usize, usize)> = (0..SIZE).map(|i| (i, i)).collect();
            messages::m(&dots::pack(&picture(&diagonal)))
        }),
        (28, messages::t(7, 52, C, 64)),
        (29, messages::t(100, 140, F, 64)),
    ];
    assert_eq!(built.len(), 29);
    for (n, bytes) in built {
        assert_eq!(bytes, golden(n), "golden packet {n}");
    }
    // Section 5's worked example.
    let g16 = golden(16);
    assert_eq!(messages::checksum(&g16[1..18]), 0x9E);
    // The texts as text.
    assert_eq!(messages::text(7, 52, C), "HLXDATA(7,52,0,0,C)\r\n");
    assert_eq!(messages::text(100, 140, F).len(), 24);
}

/// A golden packet sent through the driver: the packet, the form, the layout,
/// the slot values and the options.
type Case = (
    u32,
    Form,
    &'static str,
    Vec<&'static str>,
    Vec<(&'static str, serde_json::Value)>,
);

#[test]
fn the_driver_sends_the_golden_packets_from_its_slots() {
    let f = fahrenheit();
    let cases: Vec<Case> = vec![
        (
            1,
            form(0x0004),
            "digits",
            vec!["39 °C", "", "1 %", "39 °C"],
            vec![],
        ),
        (
            2,
            form(0x0004),
            "digits",
            vec!["41.5 °C", "", "2 %", "41.5 °C"],
            vec![f.clone()],
        ),
        (
            3,
            form(0x0004),
            "digits",
            vec!["1 %", "", "1 %", "40 °C"],
            vec![],
        ),
        (
            4,
            form(0x0002),
            "digits",
            vec!["91 °C", "", "57 %", "91 °C"],
            vec![],
        ),
        (
            5,
            form(0x0006),
            "digits",
            vec!["135 W", "", "42 %", "60 °C"],
            vec![],
        ),
        (
            6,
            se(0x0001),
            "digits",
            vec!["21 %", "", "21 %", "40 °C"],
            vec![],
        ),
        (
            7,
            se(0x0001),
            "digits",
            vec!["38 °C", "", "3 %", "38 °C"],
            vec![],
        ),
        (
            8,
            form(0x0008),
            "digits",
            vec!["45 °C", "", "45 °C"],
            vec![],
        ),
        (
            9,
            form(0x0008),
            "digits",
            vec!["100 %", "", "45 °C"],
            vec![],
        ),
        (
            10,
            form(0x0008),
            "digits",
            vec!["93 °C", "", "93 °C"],
            vec![],
        ),
        (
            11,
            form(0x0015),
            "two_displays",
            vec!["52 °C", "", "34 %", "61 °C", "", "88 %"],
            vec![],
        ),
        (
            12,
            form(0x0015),
            "two_displays",
            vec!["7 %", "", "7 %", "60 °C", "", "15 %"],
            vec![f.clone()],
        ),
        (
            13,
            form(0x000A),
            "values",
            vec!["0 °C", "0 W", "40 %"],
            vec![],
        ),
        (
            14,
            form(0x000A),
            "values",
            vec!["48 °C", "65 W", "12 %"],
            vec![],
        ),
        (
            15,
            form(0x0010),
            "values",
            vec!["40 °C", "30 W", "5 %"],
            vec![f.clone()],
        ),
        (
            16,
            form(0x0012),
            "values",
            vec!["42 °C", "37 W", "3 %", "4725 MHz"],
            vec![],
        ),
        (
            17,
            form(0x0011),
            "values",
            vec!["71 °C", "120 W", "64 %", "5200 MHz"],
            vec![],
        ),
        (
            18,
            form(0x000D),
            "values",
            vec!["41 °C", "33 W", "3 %", "4986 MHz"],
            vec![],
        ),
        (
            19,
            form(0x000D),
            "values",
            vec!["48 °C", "63 W", "10 %", "5614 MHz"],
            vec![],
        ),
        (
            20,
            form(0x002B),
            "values",
            vec!["70 °C", "88 W", "100 %", "4400 MHz"],
            vec![f.clone()],
        ),
        (28, ch510(64), "text", vec!["7 %", "52 °C"], vec![]),
        (
            29,
            ch510(64),
            "text",
            vec!["100 %", "60 °C"],
            vec![f.clone()],
        ),
    ];
    for (n, form, layout, slot_values, options) in cases {
        assert_eq!(
            first_message(form, layout, &slot_values, &options),
            golden(n),
            "golden packet {n}"
        );
    }
    // The case's pages carry only their own part's values; the rest is zero.
    let cpu = first_message(
        form(0x0013),
        "cpu",
        &["52 °C", "29 W", "5 %", "4888 MHz", ""],
        &[],
    );
    let expected = messages::h(
        Page::CpuClock,
        TempUnit::Celsius,
        values(29, 52, 5, 4888, 0),
        Values::default(),
        Values::default(),
    );
    assert_eq!(cpu, expected);
    // Golden 21 without its fan and GPU fields: the CPU's bytes are the same.
    assert_eq!(cpu[..17], golden(21)[..17]);
    let gpu = first_message(
        form(0x0016),
        "gpu",
        &["83 °C", "0 W", "100 %", "1485 MHz"],
        &[],
    );
    assert_eq!(
        gpu[19..28],
        golden(23)[19..28],
        "the GPU's bytes of golden 23"
    );
    assert_eq!(gpu[6], 0x04);
}

// ---------------------------------------------------------------------------
// The gate (section 11 and the forms of section 6)
// ---------------------------------------------------------------------------

/// Whether two forms are the same message form: the same variant and kind (the
/// LS SE's 4C means watts, but its messages look like every A display's).
fn same_form(a: &Form, b: &Form) -> bool {
    a.variant == b.variant && a.kind == b.kind
}

#[test]
fn every_golden_packet_passes_only_on_its_own_form() {
    let forms = all_forms();
    for (n, own, bytes) in goldens() {
        assert_eq!(
            Gate::new(own).check(&bytes),
            Ok(()),
            "golden {n} on its own form"
        );
        for f in &forms {
            let ok = Gate::new(*f).check(&bytes).is_ok();
            assert_eq!(
                ok,
                same_form(f, &own),
                "golden {n} on {:04x}:{:04x} {:?}",
                f.vid,
                f.pid,
                f.variant
            );
        }
    }
}

#[test]
fn nothing_of_section_11_can_go_out() {
    let a_forms: Vec<Form> = [0x0001, 0x0002, 0x0003, 0x0004, 0x0006, 0x003B, 0x003F]
        .into_iter()
        .map(form)
        .collect();
    let refuse = |f: Form, m: &[u8], what: &str| {
        assert!(
            Gate::new(f).check(m).is_err(),
            "{what} passed on {:04x}:{:04x}",
            f.vid,
            f.pid
        );
    };
    // The start animation (A and C), as the projects and DeepCool's apps send it.
    for f in a_forms
        .iter()
        .copied()
        .chain([form(0x0008), form(0x0005), form(0x0007), form(0x0015)])
    {
        refuse(f, &msg(&[0x10, 0xAA], &[]), "10 AA");
        refuse(f, &msg(&[0x10, 0xAA, 0x01, 0, 0, 0, 0], &[]), "10 AA 01");
        refuse(
            f,
            &msg(&[0x10, 0xAA, 0x01, 0, 0, 0, 0xAA, 0x01, 0, 0, 0], &[]),
            "10 AA 01 … AA 01",
        );
        // All segments lit.
        refuse(f, &msg(&[0x10, 0xFF], &[]), "10 FF");
    }
    for pid in [0x0001, 0x0002, 0x0003, 0x0004, 0x0006, 0x003B, 0x003F] {
        refuse(se(pid), &se_msg(&[0xAA]), "AA on A-SE");
        refuse(se(pid), &se_msg(&[0xFF]), "FF on A-SE");
    }
    // The AG's start: a temperature message with zeros.
    refuse(
        form(0x0008),
        &msg(&[0x10, 0x13, 0, 0, 0, 0], &[]),
        "the AG's start",
    );
    // The LD's start and leading-zero messages, to every display of variant L.
    let ld_start = msg(&[0x10, 0x68, 0x01, 0x01, 0x02, 0x03, 0x01, 0x70, 0x16], &[]);
    let zeros_off = msg(&[0x10, 0x68, 0x01, 0x01, 0x02, 0x02, 0x00, 0x6E, 0x16], &[]);
    let zeros_on = msg(&[0x10, 0x68, 0x01, 0x01, 0x02, 0x02, 0x01, 0x6F, 0x16], &[]);
    for f in all_forms() {
        refuse(f, &ld_start, "the LD's start message");
        refuse(f, &zeros_off, "leading zeros off");
        refuse(f, &zeros_on, "leading zeros on");
    }
    // The G2 coolers' fan command and variant Q's display-off page, with right
    // checksums.
    for (at, value) in [(5, 0x02), (5, 0x00), (6, 0x00), (6, 0x01)] {
        let mut m = golden(20);
        m[at] = value;
        m[17] = messages::checksum(&m[1..17]);
        for f in all_forms() {
            refuse(f, &m, "a fan command or the display off");
        }
    }
    // A case's pages 00 and 01 (and any other page), with right checksums.
    let page = |p: u8| {
        let mut m = golden(21);
        m[6] = p;
        m[40] = messages::checksum(&m[1..40]);
        m
    };
    for f in [form(0x0013), form(0x0016), form(0x001B)] {
        assert_eq!(Gate::new(f).check(&page(0x02)), Ok(()));
        for p in [0x00, 0x01, 0x07, 0x08, 0xFF] {
            refuse(f, &page(p), "a forbidden page");
        }
    }
    // The CH510's text with S, and texts that aren't 4.10's.
    for text in [
        "HLXDATA(0,0,0,0,S)\r\n",
        "_HLXDATA(7,52,0,0,C)",
        "HLXDATA(7,52,0,0,C)",
        "HLXDATA(07,52,0,0,C)\r\n",
        "HLXDATA(7,052,0,0,C)\r\n",
        "HLXDATA(101,52,0,0,C)\r\n",
        "HLXDATA(7,1000,0,0,C)\r\n",
        "HLXDATA(7,52,1,0,C)\r\n",
        "HLXDATA(7,52,0,0,0,C)\r\n",
        "HLXDATA(-7,52,0,0,C)\r\n",
        "HLXDATA(,52,0,0,C)\r\n",
        "HLXDATA(7,52,0,0,c)\r\n",
        "hlxdata(7,52,0,0,C)\r\n",
    ] {
        refuse(ch510(64), &text_msg(text.as_bytes(), 64), text);
    }
    // Reports 2 to 5 of the descriptor, to every display.
    for f in all_forms() {
        for id in 2..=5u8 {
            for len in [64, 65] {
                let mut m = vec![0u8; len];
                m[0] = id;
                refuse(f, &m, "reports 2 to 5");
                let mut valid_tail = golden(1);
                valid_tail[0] = id;
                refuse(f, &valid_tail, "reports 2 to 5 with a message");
            }
        }
    }
    // The picture screens, the SPARTACUS controller and 2E3C:4382 get nothing,
    // even with a form made up for them.
    for &(vid, pid, _) in NEVER_OPENED {
        for (_, own, bytes) in goldens() {
            let made_up = Form { vid, pid, ..own };
            refuse(made_up, &bytes, "a never-opened id");
        }
    }
    // Ids that section 2.1 doesn't list.
    for pid in [0x000B, 0x000E, 0x0014, 0x0017, 0x0030] {
        for (_, own, bytes) in goldens() {
            refuse(Form { pid, ..own }, &bytes, "an unknown DeepCool id");
        }
    }
    // Forms that don't match the row: A-SE on a G id, a wrong kind, watts elsewhere.
    refuse(
        Form {
            variant: Variant::ASe,
            ..form(0x0008)
        },
        &golden(6),
        "A-SE on the AG",
    );
    refuse(
        Form {
            kind: 0x01,
            ..form(0x0010)
        },
        &golden(13),
        "the LD's kind on the AK400 Pro",
    );
    refuse(
        Form {
            kind: 0x07,
            ..form(0x000F)
        },
        &golden(18),
        "kind 07",
    );
    refuse(
        Form {
            watts: true,
            ..form(0x0004)
        },
        &golden(5),
        "watts on an AK",
    );
    let spartacus = Form {
        vid: DEEPCOOL,
        pid: 0x002D,
        variant: Variant::H,
        kind: 0x06,
        watts: false,
        text_len: 0,
    };
    refuse(spartacus, &golden(21), "the SPARTACUS controller");
}

#[test]
fn any_change_to_a_framed_packet_is_refused() {
    // Every byte of a framed message is covered by its frame, its checksum, its
    // end marker or the zeros after it: no single change passes.
    for (n, f, bytes) in goldens() {
        if f.variant.length().is_none() {
            continue;
        }
        for at in 0..bytes.len() {
            for delta in [1u8, 0x08, 0x80] {
                let mut m = bytes.clone();
                m[at] = m[at].wrapping_add(delta);
                assert!(
                    Gate::new(f).check(&m).is_err(),
                    "golden {n} with byte {at} + {delta:02X}"
                );
            }
        }
    }
}

#[test]
fn digit_packets_keep_their_fields_within_section_4() {
    let ok = |f: Form, m: &[u8]| Gate::new(f).check(m).is_ok();
    // A: every mode but 13, 23 and 4C; bars 0 and above 10; digits above 9;
    // alarms above 1; anything after the alarm.
    let base = golden(4);
    for v in 0..=255u8 {
        let with = |at: usize| {
            let mut m = base.clone();
            m[at] = v;
            m
        };
        assert_eq!(
            ok(form(0x0002), &with(1)),
            [0x13, 0x23, 0x4C].contains(&v),
            "mode {v:02X}"
        );
        assert_eq!(ok(form(0x0002), &with(2)), (1..=10).contains(&v), "bar {v}");
        for at in 3..=5 {
            assert_eq!(ok(form(0x0002), &with(at)), v <= 9, "digit {v} at {at}");
        }
        assert_eq!(ok(form(0x0002), &with(6)), v <= 1, "alarm {v}");
        for at in 7..64 {
            assert_eq!(ok(form(0x0002), &with(at)), v == 0, "byte {at} = {v}");
        }
    }
    // G: no °F, the unused byte stays 00.
    let g = golden(8);
    let mut f_mode = g.clone();
    f_mode[1] = mode::FAHRENHEIT;
    assert!(!ok(form(0x0008), &f_mode));
    let mut unused = g.clone();
    unused[2] = 1;
    assert!(!ok(form(0x0008), &unused));
    // C: no alarm byte, so nothing after the second display.
    let mut c = golden(11);
    c[11] = 1;
    assert!(!ok(form(0x0015), &c));
    // Lengths: one byte less or more, for every packet.
    for (n, f, bytes) in goldens() {
        let mut longer = bytes.clone();
        longer.push(0);
        assert!(!ok(f, &longer), "golden {n} one byte longer");
        assert!(
            !ok(f, &bytes[..bytes.len() - 1]),
            "golden {n} one byte shorter"
        );
        assert!(!ok(f, &[]), "nothing");
    }
}

#[test]
fn the_only_write_is_behind_the_gate() {
    let sources = [
        ("mod.rs", include_str!("mod.rs")),
        ("models.rs", include_str!("models.rs")),
        ("messages.rs", include_str!("messages.rs")),
        ("gate.rs", include_str!("gate.rs")),
        ("slots.rs", include_str!("slots.rs")),
        ("dots.rs", include_str!("dots.rs")),
    ];
    let mut writes = 0;
    for (name, src) in sources {
        for other in ["feature_report", ".read(", "read_timeout", "write_all"] {
            assert!(!src.contains(other), "{name} uses {other}");
        }
        writes += src.matches(".write(").count();
    }
    assert_eq!(writes, 1, "one write in the driver");
    let module = include_str!("mod.rs");
    let send = &module[module
        .find("fn send(&mut self, msg: &[u8]) -> Result<(), Failure>")
        .unwrap()..];
    let checked = send.find("self.gate.check(msg)").unwrap();
    let written = send.find("self.io.write(msg)").unwrap();
    assert!(
        checked < written && written - checked < 80,
        "checked right before the write"
    );
    // A refused message never reaches the device.
    let bus = MockBus::new();
    let mut port = Port {
        io: Box::new(bus.hid()),
        gate: Gate::new(form(0x0004)),
    };
    assert!(matches!(
        port.send(&msg(&[0x10, 0xAA], &[])),
        Err(Failure::Refused(_))
    ));
    assert!(bus.hid_writes().is_empty());
    assert!(port.send(&golden(1)).is_ok());
    assert_eq!(bus.hid_writes(), vec![golden(1)]);
}

#[test]
fn nothing_but_the_gates_forms_ever_goes_out() {
    // Every kind of value a slot may hold, odd ones included.
    let values = [
        "",
        "--",
        "-- °C",
        "-- %",
        "0 °C",
        "45.6 °C",
        "-12 °C",
        "120 °F",
        "5000 °C",
        "0 %",
        "57 %",
        "100 %",
        "250 %",
        "-3 %",
        "0 W",
        "135 W",
        "99999 W",
        "4725 MHz",
        "982 RPM",
        "70000 rpm",
        "12",
        "abc",
        "1.2 GHz",
        "nan °C",
        "1e9 W",
    ];
    for f in all_forms() {
        for layout in Layout::all(f.variant) {
            for (unit, alarm) in [("°C", true), ("°F", false), ("°F", true)] {
                let bus = MockBus::new();
                let clock = bus.clock();
                let mut d = display(f, &bus);
                if d.has_fahrenheit() {
                    d.set_option("temperature_unit", &json!(unit)).unwrap();
                }
                if d.has_alarm() {
                    d.set_option("alarm", &json!(alarm)).unwrap();
                    d.set_option("alarm_at", &json!(55)).unwrap();
                }
                d.start().unwrap();
                d.set_mode(&hw(layout.id())).unwrap();
                let slots = layout.defaults(&f).len();
                for step in 0..values.len() * 3 {
                    let picked: Vec<&str> = (0..slots)
                        .map(|j| values[(step + j * 7) % values.len()])
                        .collect();
                    d.set_hw_monitor_slots(&slots_of(&picked)).unwrap();
                    clock.sleep(Duration::from_secs(1));
                }
                let writes = bus.hid_writes();
                assert!(
                    writes.len() > values.len(),
                    "{:?} {layout:?}: {}",
                    f.variant,
                    writes.len()
                );
                for w in writes {
                    assert_eq!(Gate::new(f).check(&w), Ok(()), "{:?} {layout:?}", f.variant);
                }
                // Nothing was read, and nothing but writes and the test's sleeps
                // happened on the bus.
                assert!(
                    bus.events()
                        .iter()
                        .all(|e| matches!(e, Event::HidWrite(_) | Event::Sleep(_)))
                );
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Detection: sections 2.1, 2.3, 2.4 and 7.1
// ---------------------------------------------------------------------------

#[test]
fn the_table_is_section_2_1() {
    assert_eq!(SUPPORTED.len(), 27);
    let mut ids = std::collections::HashSet::new();
    for (e, m) in SUPPORTED.iter().zip(MODELS) {
        assert!(
            ids.insert((e.vid, e.pid)),
            "duplicate {:04x}:{:04x}",
            e.vid,
            e.pid
        );
        assert_eq!((e.vid, e.pid, e.name), (m.vid, m.pid, m.name));
        assert_eq!((e.driver, e.vendor), (DRIVER, VENDOR));
        assert!(e.experimental && !e.usb_bulk);
        let interface = if e.vid == DEEPCOOL { Some(0) } else { None };
        assert_eq!(e.hid_interface, interface);
        assert!(crate::drivers::supported_lcds().contains(&e));
    }
    let pids = |v: Variant| -> Vec<u16> {
        MODELS
            .iter()
            .filter(|m| m.variant == v && m.vid == DEEPCOOL)
            .map(|m| m.pid)
            .collect()
    };
    assert_eq!(pids(Variant::A), [0x0001, 0x0002, 0x0003, 0x0004, 0x0006, 0x003B, 0x003F]);
    assert_eq!(pids(Variant::G), [0x0008]);
    assert_eq!(pids(Variant::C), [0x0005, 0x0007, 0x0015]);
    assert_eq!(pids(Variant::L), [0x000A, 0x0010]);
    assert_eq!(pids(Variant::P), [0x0011, 0x0012]);
    assert_eq!(
        pids(Variant::Q),
        [0x000D, 0x000F, 0x001F, 0x0029, 0x002A, 0x002B, 0x002C]
    );
    assert_eq!(pids(Variant::H), [0x0013, 0x0016, 0x001B]);
    assert_eq!(pids(Variant::M), [0x000C]);
    let kinds: Vec<(u16, u8)> = MODELS
        .iter()
        .filter(|m| m.variant.length().is_some())
        .map(|m| (m.pid, m.kind))
        .collect();
    for (pid, kind) in kinds {
        let want = match pid {
            0x000A => 0x01,
            0x0010 => 0x02,
            0x0011 | 0x0012 => 0x04,
            0x000C => 0x05,
            0x0013 | 0x0016 | 0x001B => 0x06,
            _ => 0x08,
        };
        assert_eq!(kind, want, "kind of {pid:04x}");
    }
    assert!(MODELS.iter().filter(|m| m.watts).all(|m| m.pid == 0x0006));
    // No lighting entry: these displays drive no LEDs over USB (section 9).
    assert!(
        !crate::drivers::supported_lighting()
            .iter()
            .any(|l| l.vid == DEEPCOOL || l.vid == FMD)
    );
}

#[test]
fn the_spartacus_controller_is_never_matched() {
    // It looks like a framed display on the wire (report 10, ending in 16) but
    // drives a pump, fans and LEDs.
    assert!(models::admit(DEEPCOOL, 0x002D, 0xFF00, 0x0001, Some("SPARTACUS Linker")).is_err());
    assert!(models::admit(DEEPCOOL, 0x002D, 0, 0, None).is_err());
    assert_eq!(models::find(DEEPCOOL, 0x002D), None);
    assert!(
        !crate::drivers::supported_lcds()
            .iter()
            .any(|e| (e.vid, e.pid) == (DEEPCOOL, 0x002D))
    );
    assert!(models::never_opened(DEEPCOOL, 0x002D).is_some());
}

#[test]
fn ids_kept_closed_are_never_matched() {
    for &(vid, pid, why) in NEVER_OPENED {
        assert!(!why.is_empty());
        assert!(models::admit(vid, pid, 0xFF00, 0x0001, Some(CH510_PRODUCT)).is_err());
        assert_eq!(models::find(vid, pid), None);
        // Two of the picture screens have a driver of their own, on raw USB.
        assert!(
            !crate::drivers::supported_lcds()
                .iter()
                .any(|e| (e.vid, e.pid) == (vid, pid)
                    && e.driver != crate::drivers::deepcool_lcd::DRIVER)
        );
    }
    for pid in [0x0009, 0x0026, 0x0027, 0x002D] {
        assert!(models::never_opened(DEEPCOOL, pid).is_some());
    }
    assert!(models::never_opened(0x2E3C, 0x4382).is_some());
    // DeepCool ids missing from every list.
    for pid in [0x0000, 0x000B, 0x000E, 0x0014, 0x0017, 0x0028, 0xFFFF] {
        assert!(models::admit(DEEPCOOL, pid, 0xFF00, 0x0001, None).is_err());
    }
}

#[test]
fn collections_and_product_strings_decide_what_is_opened() {
    // Every display of 2.1 on its collection, or where the system can't tell.
    for m in MODELS.iter().filter(|m| m.vid == DEEPCOOL) {
        assert_eq!(models::admit(m.vid, m.pid, 0xFF00, 0x0001, None), Ok(m));
        assert_eq!(models::admit(m.vid, m.pid, 0, 0, Some("anything")), Ok(m));
        assert_eq!(models::admit(m.vid, m.pid, 0x00FF, 0x0001, None), Ok(m));
        // Another collection of the same device: not the display's.
        assert!(models::admit(m.vid, m.pid, 0x0001, 0x0006, None).is_err());
        assert!(models::admit(m.vid, m.pid, 0xFF00, 0x0002, None).is_err());
        assert!(models::admit(m.vid, m.pid, 0xFF01, 0x0001, None).is_err());
    }
    // 34D3:1100 only with the product string, exactly.
    let ch = models::admit(FMD, CH510, 0, 0, Some("FMD FT072 IAP")).unwrap();
    assert_eq!(ch.variant, Variant::T);
    for product in [
        None,
        Some(""),
        Some("FMD FT072 IAP "),
        Some(" FMD FT072 IAP"),
        Some("fmd ft072 iap"),
        Some("FMD FT072"),
        Some("FMD FT072 IAP2"),
    ] {
        assert!(
            models::admit(FMD, CH510, 0, 0, product).is_err(),
            "{product:?}"
        );
    }
    // Its usage page isn't published: any collection with the right string.
    assert!(models::admit(FMD, CH510, 0xFF00, 0x0001, Some(CH510_PRODUCT)).is_ok());
    assert!(models::admit(FMD, CH510, 0x0001, 0x0000, Some(CH510_PRODUCT)).is_ok());
}

// ---------------------------------------------------------------------------
// Section 2.2: A or A-SE by the report descriptor; the CH510's report length
// ---------------------------------------------------------------------------

/// The published descriptor of an A400-DIGITAL unit that takes variant A (2.2).
const PUBLISHED: [u8; 126] = [
    0x06, 0xFF, 0x00, 0x09, 0x01, 0xA1, 0x01, 0x85, 0x02, 0x09, 0x02, 0x15, 0x00, 0x25, 0x01, 0x75,
    0x08, 0x95, 0x3F, 0xB1, 0x82, 0x85, 0x02, 0x09, 0x02, 0x91, 0x82, 0x85, 0x03, 0x09, 0x03, 0x15,
    0x00, 0x25, 0x01, 0x75, 0x08, 0x95, 0x3F, 0xB1, 0x82, 0x85, 0x03, 0x09, 0x03, 0x91, 0x82, 0x85,
    0x04, 0x09, 0x04, 0x15, 0x00, 0x25, 0x01, 0x75, 0x08, 0x95, 0x3F, 0xB1, 0x82, 0x85, 0x04, 0x09,
    0x04, 0x91, 0x82, 0x85, 0x05, 0x09, 0x05, 0x15, 0x00, 0x25, 0x01, 0x75, 0x01, 0x81, 0x82, 0x09,
    0x05, 0x75, 0x01, 0xB1, 0x82, 0x75, 0x07, 0x81, 0x83, 0x85, 0x05, 0x75, 0x07, 0xB1, 0x83, 0x85,
    0x10, 0x09, 0x06, 0x15, 0x00, 0x26, 0x00, 0xFF, 0x75, 0x08, 0x95, 0x3F, 0x91, 0x02, 0x85, 0x10,
    0x09, 0x07, 0x15, 0x00, 0x26, 0x00, 0xFF, 0x75, 0x08, 0x95, 0x3F, 0x81, 0x82, 0xC0,
];

/// A descriptor without report ids: one vendor collection with a 64-byte output
/// and input report (made up for the tests; no A-SE descriptor was published).
const NO_IDS: [u8; 27] = [
    0x06, 0x00, 0xFF, 0x09, 0x01, 0xA1, 0x01, // usage page FF00, usage 01, application
    0x09, 0x02, 0x15, 0x00, 0x26, 0xFF, 0x00, 0x75, 0x08, 0x95, 0x40, 0x91,
    0x02, // output, 64 bytes
    0x09, 0x03, 0x95, 0x40, 0x81, 0x02, // input, 64 bytes
    0xC0,
];

#[test]
fn the_published_descriptor_takes_variant_a() {
    assert_eq!(models::digits_variant(&PUBLISHED), Ok(Variant::A));
    // Its collection: `06 FF 00` is usage page 00FF (items are little-endian),
    // which section 2.2 calls FF00. The unit is opened either way.
    let (fields, _) =
        candela_drivers::hid_lamparray::descriptor::parse_with_ids(&PUBLISHED).unwrap();
    assert_eq!(fields[0].collections[0].usage, 0x00FF_0001);
    for page in [0x00FF, 0xFF00] {
        assert!(models::admit(DEEPCOOL, 0x0001, page, 0x0001, Some("A400-DIGITAL")).is_ok());
    }
    // Read as items, it declares reports 2 to 5 and 10, as 2.2 says.
    let (fields, ids) =
        candela_drivers::hid_lamparray::descriptor::parse_with_ids(&PUBLISHED).unwrap();
    let mut seen = ids.clone();
    seen.sort_unstable();
    seen.dedup();
    assert_eq!(seen, [0x02, 0x03, 0x04, 0x05, 0x10]);
    let out10: u32 = fields
        .iter()
        .filter(|f| {
            f.report == 0x10 && f.kind == candela_drivers::hid_lamparray::descriptor::Kind::Output
        })
        .map(|f| f.end())
        .sum();
    assert_eq!(out10, 63 * 8, "a 63-byte output report after the id");
    for pid in [0x0001, 0x0002, 0x0003, 0x0004, 0x0006, 0x003B, 0x003F] {
        let f = Form::new(models::find(DEEPCOOL, pid).unwrap(), &PUBLISHED).unwrap();
        assert_eq!(f.variant, Variant::A, "{pid:04x}");
    }
}

#[test]
fn a_descriptor_without_report_ids_takes_variant_a_se() {
    assert_eq!(models::digits_variant(&NO_IDS), Ok(Variant::ASe));
    // On every variant-A id, the LS SE keeping its watts.
    for pid in [0x0001, 0x0002, 0x0003, 0x0004, 0x0006, 0x003B, 0x003F] {
        let f = Form::new(models::find(DEEPCOOL, pid).unwrap(), &NO_IDS).unwrap();
        assert_eq!(f.variant, Variant::ASe, "{pid:04x}");
        assert_eq!(f.watts, pid == 0x0006);
    }
    // The pair 85 10 inside another item's data is no Report ID item: a usage of
    // 0x1085 and a logical maximum of 0x1085 still leave the descriptor without
    // report ids. Searching the raw bytes would have said A.
    let tricky: Vec<u8> = [
        &NO_IDS[..7],
        &[0x0A, 0x85, 0x10, 0x15, 0x00, 0x26, 0x85, 0x10],
        &NO_IDS[14..],
    ]
    .concat();
    assert!(tricky.windows(2).any(|w| w == [0x85, 0x10]));
    assert_eq!(models::digits_variant(&tricky), Ok(Variant::ASe));
}

#[test]
fn other_descriptors_leave_the_unit_closed() {
    // Report ids, but not 10: the published descriptor with its report 10 renamed.
    let mut renamed = PUBLISHED;
    renamed[96] = 0x11;
    renamed[111] = 0x11;
    assert!(models::digits_variant(&renamed).is_err());
    assert!(Form::new(models::find(DEEPCOOL, 0x0001).unwrap(), &renamed).is_err());
    // Descriptors that can't be read.
    assert!(
        models::digits_variant(&PUBLISHED[..125]).is_err(),
        "never closed"
    );
    assert!(
        models::digits_variant(&PUBLISHED[..120]).is_err(),
        "cut off"
    );
    assert!(
        models::digits_variant(&[0x85, 0x00]).is_err(),
        "report id 0"
    );
    // Nothing to write to: no descriptor at all, or report 10 without an output.
    assert!(models::digits_variant(&[]).is_err());
    let input_only = [
        0x06, 0x00, 0xFF, 0x09, 0x01, 0xA1, 0x01, 0x85, 0x10, 0x09, 0x02, 0x75, 0x08, 0x95, 0x3F,
        0x81, 0x02, 0xC0,
    ];
    assert!(models::digits_variant(&input_only).is_err());
    // The other ids don't depend on their descriptor.
    for m in MODELS
        .iter()
        .filter(|m| !matches!(m.variant, Variant::A | Variant::T))
    {
        assert!(!Form::needs_descriptor(m));
        assert_eq!(Form::new(m, &renamed).unwrap().variant, m.variant);
    }
}

#[test]
fn the_ch510_text_fills_its_output_report() {
    assert_eq!(models::text_report_len(&NO_IDS), Ok(64));
    let ch = models::find(FMD, CH510).unwrap();
    assert!(Form::needs_descriptor(ch));
    assert_eq!(Form::new(ch, &NO_IDS).unwrap(), ch510(64));
    // With report ids, or too short for the longest text: left closed.
    assert!(models::text_report_len(&PUBLISHED).is_err());
    let mut short = NO_IDS;
    short[17] = 16;
    assert_eq!(models::text_report_len(&short).map_err(|_| ()), Err(()));
    short[17] = TEXT_MAX as u8;
    assert_eq!(models::text_report_len(&short), Ok(TEXT_MAX));
    assert!(models::text_report_len(&[]).is_err());
    // The text goes in that report: 00, the text, zeros to its length.
    let m = first_message(
        ch510(TEXT_MAX),
        "text",
        &["100 %", "999 °C"],
        &[fahrenheit()],
    );
    assert_eq!(m.len(), 1 + TEXT_MAX);
    assert_eq!(&m[1..], b"HLXDATA(100,999,0,0,F)\r\n");
    let m = first_message(ch510(64), "text", &["7 %", "52 °C"], &[]);
    assert_eq!(m.len(), 65);
}

// ---------------------------------------------------------------------------
// Section 4.9: the dot layout
// ---------------------------------------------------------------------------

#[test]
fn every_dot_has_its_own_bit() {
    let mut seen = std::collections::HashSet::new();
    for y in 0..SIZE {
        for x in 0..SIZE {
            let bytes = dots::pack(&picture(&[(x, y)]));
            let lit: Vec<(usize, u8)> = bytes
                .iter()
                .enumerate()
                .filter(|(_, b)| **b != 0)
                .map(|(i, b)| (i, *b))
                .collect();
            assert_eq!(lit.len(), 1, "one byte for ({x}, {y})");
            let (at, bit) = lit[0];
            assert_eq!(bit.count_ones(), 1);
            assert_eq!(bit & 0x08, 0, "bit 08 is never used");
            assert!(seen.insert((at, bit)));
            // Section 4.9's rule, counted from 1: column c of an odd row at
            // offset 5 + c, of an even row at offset 34 − c.
            let (c, r) = (x + 1, y + 1);
            let offset = if r % 2 == 1 { 5 + c } else { 34 - c };
            assert_eq!(6 + at, offset, "({x}, {y})");
        }
    }
    assert_eq!(seen.len(), SIZE * SIZE);
}

#[test]
fn numbers_are_drawn_in_candelas_own_digits() {
    let rows = |d: &Dots| -> Vec<String> {
        d.iter()
            .map(|row| row.iter().map(|&on| if on { '#' } else { '.' }).collect())
            .collect()
    };
    let d = dots::two_lines(Line::Number(45), Line::Number(7));
    assert_eq!(
        rows(&d),
        [
            "..............",
            ".....#..#.####",
            ".....#..#.#...",
            ".....####.####",
            "........#....#",
            "........#.####",
            "..............",
            "..............",
            "..........####",
            ".............#",
            ".............#",
            ".............#",
            ".............#",
            "..............",
        ]
    );
    let dashes = dots::two_lines(Line::Dashes, Line::Dark);
    assert_eq!(rows(&dashes)[3], "####.####.####");
    assert!(rows(&dashes)[8..].iter().all(|r| !r.contains('#')));
    // Values above 999 show as 999.
    assert_eq!(
        dots::two_lines(Line::Number(5000), Line::Dark),
        dots::two_lines(Line::Number(999), Line::Dark)
    );
    // Through the driver: missing readings as dashes, empty slots dark.
    let m = first_message(form(0x000C), "dots", &["-- °C", ""], &[]);
    assert_eq!(m, messages::m(&dots::pack(&dashes)));
    let m = first_message(form(0x000C), "dots", &["45.4 °C", "7 %"], &[]);
    assert_eq!(m, messages::m(&dots::pack(&d)));
}

// ---------------------------------------------------------------------------
// Section 4.11: what the computer decides; section 8: limits
// ---------------------------------------------------------------------------

/// The digits, bar and alarm an A display sends for these slots.
fn a_fields(values: &[&str], options: &[(&str, serde_json::Value)]) -> (u8, u32, u8, u8) {
    let m = first_message(form(0x0002), "digits", values, options);
    let value = u32::from(m[3]) * 100 + u32::from(m[4]) * 10 + u32::from(m[5]);
    (m[1], value, m[2], m[6])
}

#[test]
fn the_bar_follows_the_load_rounded_half_up() {
    for (load, bar) in [
        ("0 %", 1),
        ("3 %", 1),
        ("5 %", 1),
        ("14 %", 1),
        ("15 %", 2),
        ("21 %", 2),
        ("57 %", 6),
        ("94.9 %", 9),
        ("95 %", 10),
        ("100 %", 10),
        ("150 %", 10),
        ("-- %", 1),
        ("", 1),
        ("4725 MHz", 1),
        // A temperature as the bar's level, in °C.
        ("62 °C", 6),
        ("194 °F", 9),
    ] {
        assert_eq!(
            a_fields(&["40 °C", "", load, "40 °C"], &[]).2,
            bar,
            "{load}"
        );
    }
}

/// The golden packets of section 2.5, on both of its ids.
#[test]
fn the_two_new_ak400_ids_take_variant_a() {
    for pid in [0x003B, 0x003F] {
        let f = form(pid);
        let values = ["95 °C", "", "37 %", "95 °C"];
        assert_eq!(
            first_message(f, "digits", &values, &[]),
            msg(&[0x10, 0x13, 0x04, 0x00, 0x09, 0x05, 0x01], &[])
        );
        let values = ["37 %", "", "37 %", "95 °C"];
        assert_eq!(
            first_message(f, "digits", &values, &[]),
            msg(&[0x10, 0x4C, 0x04, 0x00, 0x03, 0x07, 0x01], &[])
        );
        assert_eq!(se(pid).variant, Variant::ASe, "without report ids");
    }
}

#[test]
fn the_alarm_comes_on_at_90_c_or_194_f() {
    let alarm = |t: &str, options: &[(&str, serde_json::Value)]| {
        a_fields(&["40 °C", "", "10 %", t], options).3
    };
    assert_eq!(alarm("89 °C", &[]), 0);
    assert_eq!(alarm("89.4 °C", &[]), 0);
    assert_eq!(alarm("89.5 °C", &[]), 1, "as shown: 90");
    assert_eq!(alarm("90 °C", &[]), 1);
    assert_eq!(alarm("105 °C", &[]), 1);
    assert_eq!(alarm("-- °C", &[]), 0);
    assert_eq!(alarm("95 %", &[]), 0, "not a temperature");
    // In °F, from 194 °F.
    let f = [fahrenheit()];
    assert_eq!(alarm("89.4 °C", &f), 0, "193 °F");
    assert_eq!(alarm("90 °C", &f), 1, "194 °F");
    assert_eq!(alarm("194 °F", &f), 1);
    assert_eq!(alarm("193 °F", &f), 0);
    // The user's alarm temperature, and the alarm off.
    assert_eq!(alarm("80 °C", &[("alarm_at", json!(80))]), 1);
    assert_eq!(alarm("79 °C", &[("alarm_at", json!(80))]), 0);
    assert_eq!(alarm("95 °C", &[("alarm", json!(false))]), 0);
    // The AG always compares in °C, and flags with 01.
    let g = first_message(form(0x0008), "digits", &["93 °C", "", "93 °C"], &[]);
    assert_eq!(g[5], 1);
    let g = first_message(form(0x0008), "digits", &["93 °C", "", "89 °C"], &[]);
    assert_eq!(g[5], 0);
}

#[test]
fn units_are_converted_and_digits_kept_within_range() {
    let f = [fahrenheit()];
    assert_eq!(a_fields(&["40 °C", "", "", ""], &f).0, mode::FAHRENHEIT);
    assert_eq!(a_fields(&["40 °C", "", "", ""], &f).1, 104);
    assert_eq!(a_fields(&["104 °F", "", "", ""], &[]).1, 40, "back to °C");
    assert_eq!(
        a_fields(&["40", "", "", ""], &f).1,
        104,
        "a bare number is °C"
    );
    assert_eq!(a_fields(&["1234 °C", "", "", ""], &[]).1, 999);
    assert_eq!(a_fields(&["-5 °C", "", "", ""], &[]).1, 0);
    assert_eq!(a_fields(&["45.5 °C", "", "", ""], &[]).1, 46);
    assert_eq!(a_fields(&["100 %", "", "", ""], &[]).0, mode::LOAD);
    assert_eq!(a_fields(&["100 %", "", "", ""], &[]).1, 100);
    // Nothing it can show: a temperature of 0.
    assert_eq!(a_fields(&["135 W", "", "", ""], &[]).0, mode::CELSIUS);
    assert_eq!(a_fields(&["4725 MHz", "", "", ""], &[]).1, 0);
    // The LS SE shows watts in place of a load, and no load.
    let ls = first_message(form(0x0006), "digits", &["2000 W", "", "", ""], &[]);
    assert_eq!(&ls[1..6], &[mode::LOAD, 1, 9, 9, 9]);
    let ls = first_message(form(0x0006), "digits", &["50 %", "", "", ""], &[]);
    assert_eq!(ls[1], mode::CELSIUS);
    // G: two digits, °C only (no unit option), 99 at most.
    let g = first_message(form(0x0008), "digits", &["150 °C", "", ""], &[]);
    assert_eq!(&g[1..5], &[mode::CELSIUS, 0, 9, 9]);
    let bus = MockBus::new();
    let mut d = display(form(0x0008), &bus);
    assert!(d.set_option("temperature_unit", &json!("°F")).is_err());
    // Framed: power, clock and fan 0 to 65535, load 0 to 100, whole degrees 0 to 999.
    let p = first_message(
        form(0x0012),
        "values",
        &["1500 °C", "70000 W", "150 %", "99999 MHz"],
        &[],
    );
    assert_eq!(&p[8..10], &[0xFF, 0xFF]);
    assert_eq!(&p[11..15], &999f32.to_be_bytes());
    assert_eq!(p[15], 100);
    assert_eq!(&p[16..18], &[0xFF, 0xFF]);
    let q = first_message(
        form(0x000D),
        "values",
        &["-20 °C", "-5 W", "-3 %", "--"],
        &[],
    );
    assert_eq!(&q[7..17], &[0; 10]);
    let l = first_message(
        form(0x000A),
        "values",
        &["45.6 °C", "65.4 W", "12.5 %"],
        &[],
    );
    assert_eq!(&l[8..16], &[0x00, 0x41, 0x00, 0x42, 0x38, 0x00, 0x00, 0x0D]);
    // Values in another measure don't go into a field: a load slot with °C.
    let p = first_message(
        form(0x0011),
        "values",
        &["50 %", "50 °C", "50 °C", "4 GHz"],
        &[],
    );
    assert_eq!(&p[8..18], &[0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    // T: load 0 to 100, temperature 0 to 999.
    let t = first_message(ch510(64), "text", &["250 %", "1500 °C"], &[]);
    assert_eq!(&t[1..25], b"HLXDATA(100,999,0,0,C)\r\n");
    let t = first_message(ch510(64), "text", &["", "-- °C"], &[]);
    assert_eq!(&t[1..21], b"HLXDATA(0,0,0,0,C)\r\n");
}

#[test]
fn the_ag_never_gets_its_start_message() {
    // A temperature of 0 without the alarm would be the AG's start (section 11):
    // nothing goes out for it.
    let bus = MockBus::new();
    let clock = bus.clock();
    let mut d = display(form(0x0008), &bus);
    d.set_hw_monitor_slots(&slots_of(&["-- °C", "", ""]))
        .unwrap();
    d.set_mode(&hw("digits")).unwrap();
    assert!(bus.hid_writes().is_empty());
    clock.sleep(Duration::from_secs(1));
    d.set_hw_monitor_slots(&slots_of(&["0 °C", "", ""]))
        .unwrap();
    assert!(bus.hid_writes().is_empty());
    clock.sleep(Duration::from_secs(1));
    d.set_hw_monitor_slots(&slots_of(&["0 %", "", ""])).unwrap();
    assert_eq!(bus.hid_writes(), vec![msg(&[0x10, 0x4C, 0, 0, 0, 0], &[])]);
}

#[test]
fn values_and_pages_take_turns() {
    let bus = MockBus::new();
    let clock = bus.clock();
    let mut d = display(form(0x0002), &bus);
    let slots = slots_of(&["52 °C", "34 %", "34 %", "52 °C"]);
    d.set_hw_monitor_slots(&slots).unwrap();
    d.set_mode(&hw("digits")).unwrap();
    let mut shown = vec![bus.hid_writes()[0][1]];
    for _ in 0..11 {
        clock.sleep(Duration::from_secs(1));
        d.set_hw_monitor_slots(&slots).unwrap();
        shown.push(bus.hid_writes().last().unwrap()[1]);
    }
    let (t, l) = (mode::CELSIUS, mode::LOAD);
    assert_eq!(shown, [t, t, t, t, t, l, l, l, l, l, t, t], "{TURN:?} each");
    // A case: pages 02 and 03 in turn when both their slots have values.
    let pages = |values: &[&str]| -> Vec<u8> {
        let bus = MockBus::new();
        let clock = bus.clock();
        let mut d = display(form(0x001B), &bus);
        d.set_hw_monitor_slots(&slots_of(values)).unwrap();
        d.set_mode(&hw("cpu")).unwrap();
        let mut out = vec![bus.hid_writes()[0][6]];
        for _ in 0..10 {
            clock.sleep(Duration::from_secs(1));
            d.set_hw_monitor_slots(&slots_of(values)).unwrap();
            out.push(bus.hid_writes().last().unwrap()[6]);
        }
        out.dedup();
        out
    };
    assert_eq!(
        pages(&["50 °C", "30 W", "5 %", "4800 MHz", "980 RPM"]),
        [2, 3, 2]
    );
    assert_eq!(pages(&["50 °C", "30 W", "5 %", "4800 MHz", ""]), [2]);
    assert_eq!(pages(&["50 °C", "30 W", "5 %", "", "980 RPM"]), [3]);
    // The power supply's pages 05 and 06; the GPU's page 04.
    let bus = MockBus::new();
    let mut d = display(form(0x0016), &bus);
    d.set_mode(&hw("power_supply")).unwrap();
    assert_eq!(bus.hid_writes()[0][6], 0x05);
    let bus = MockBus::new();
    let mut d = display(form(0x0016), &bus);
    d.set_hw_monitor_slots(&slots_of(&["", "", "", "", "300 W"]))
        .unwrap();
    d.set_mode(&hw("power_supply")).unwrap();
    let w = bus.hid_writes();
    assert_eq!(w[0][6], 0x06);
    assert_eq!(&w[0][35..37], &[0x01, 0x2C], "the second power value");
}

// ---------------------------------------------------------------------------
// Sections 7 and 8: start, pacing, stop, failed writes
// ---------------------------------------------------------------------------

#[test]
fn start_sends_nothing_and_nothing_is_ever_read() {
    let bus = MockBus::new();
    // Echoes the device may send stay unread (section 3).
    bus.push_hid(golden(1));
    let mut d = display(form(0x0004), &bus);
    d.start().unwrap();
    assert!(bus.events().is_empty());
    d.set_hw_monitor_slots(&slots_of(&["39 °C", "", "1 %", "39 °C"]))
        .unwrap();
    assert!(
        bus.events().is_empty(),
        "no message before the hardware monitor is on"
    );
    d.set_mode(&hw("digits")).unwrap();
    d.stop().unwrap();
    assert_eq!(bus.events(), vec![Event::HidWrite(golden(1))]);
    assert_eq!(bus.pending_hid(), 1, "the echo was left unread");
}

#[test]
fn messages_go_out_about_once_a_second_and_never_closer_than_the_gap() {
    let bus = MockBus::new();
    let clock = bus.clock();
    let mut d = display(form(0x000D), &bus);
    let slots = slots_of(&["41 °C", "33 W", "3 %", "4986 MHz"]);
    d.set_hw_monitor_slots(&slots).unwrap();
    d.set_mode(&hw("values")).unwrap();
    let mut at = vec![clock.now()];
    // A caller that calls too often: every 200 ms for 10 s.
    for _ in 0..50 {
        clock.sleep(Duration::from_millis(200));
        let before = bus.hid_writes().len();
        d.set_hw_monitor_slots(&slots).unwrap();
        if bus.hid_writes().len() > before {
            at.push(clock.now());
        }
    }
    for pair in at.windows(2) {
        assert!(pair[1] - pair[0] >= MIN_GAP);
    }
    assert_eq!(bus.hid_writes().len(), 17, "one every 600 ms");
    // At the service's pace (once a second), every call sends: also when nothing
    // changed (7.4).
    let before = bus.hid_writes().len();
    for _ in 0..60 {
        clock.sleep(Duration::from_secs(1));
        d.set_hw_monitor_slots(&slots).unwrap();
    }
    assert_eq!(bus.hid_writes().len(), before + 60);
    assert!(bus.hid_writes().iter().all(|w| *w == golden(18)));
}

#[test]
fn stop_sends_nothing_and_closes() {
    let bus = MockBus::new();
    let clock = bus.clock();
    let mut d = display(form(0x0008), &bus);
    d.set_mode(&hw("digits")).unwrap();
    d.set_hw_monitor_slots(&slots_of(&["45 °C", "", "45 °C"]))
        .unwrap();
    let before = bus.hid_writes().len();
    d.stop().unwrap();
    assert_eq!(bus.hid_writes().len(), before, "nothing at stop");
    assert!(d.port.is_none(), "the handle is closed");
    assert_eq!(d.mode(), None);
    clock.sleep(Duration::from_secs(1));
    assert!(matches!(
        d.set_hw_monitor_slots(&slots_of(&["45 °C", "", "45 °C"])),
        Ok(())
    ));
    assert!(matches!(
        d.set_mode(&hw("digits")),
        Err(DeviceError::Disconnected)
    ));
    assert!(matches!(d.start(), Err(DeviceError::Disconnected)));
    assert_eq!(bus.hid_writes().len(), before);
}

#[test]
fn a_failed_write_closes_the_handle_and_reports_it() {
    for fail in [Fail::Timeout, Fail::Disconnected, Fail::Stall] {
        let bus = MockBus::new();
        let clock = bus.clock();
        let mut d = display(form(0x0015), &bus);
        d.set_mode(&hw("two_displays")).unwrap();
        assert_eq!(bus.hid_writes().len(), 1);
        bus.fail_hid_writes(1, fail);
        clock.sleep(Duration::from_secs(1));
        let slots = slots_of(&["52 °C", "", "34 %", "61 °C", "", "88 %"]);
        assert!(
            matches!(
                d.set_hw_monitor_slots(&slots),
                Err(DeviceError::Disconnected)
            ),
            "{fail:?}"
        );
        assert!(d.port.is_none());
        // Nothing more goes out; the service opens the display again (7.6).
        clock.sleep(Duration::from_secs(1));
        assert!(matches!(
            d.set_hw_monitor_slots(&slots),
            Err(DeviceError::Disconnected)
        ));
        assert_eq!(
            bus.hid_writes().len(),
            2,
            "the failed attempt, then nothing"
        );
    }
}

#[test]
fn only_the_hardware_monitor_is_offered() {
    let bus = MockBus::new();
    let mut d = display(form(0x0004), &bus);
    for mode in [
        LcdMode::Off,
        LcdMode::Device,
        LcdMode::Live,
        LcdMode::BuiltinWallpaper { index: 0 },
        LcdMode::BuiltinAnimation { index: 0 },
        LcdMode::FlashImage { slot: 0 },
    ] {
        assert!(
            matches!(d.set_mode(&mode), Err(DeviceError::Unsupported(_))),
            "{mode:?}"
        );
    }
    assert!(
        d.set_mode(&hw("cpu")).is_err(),
        "a layout of another variant"
    );
    assert!(
        d.set_mode(&LcdMode::HardwareMonitor {
            layout: "digits".into(),
            theme: 2
        })
        .is_err()
    );
    assert!(d.set_brightness(50).is_err());
    assert!(bus.hid_writes().is_empty());
    d.set_mode(&hw("digits")).unwrap();
    assert_eq!(d.mode(), Some(hw("digits")));
    assert!(d.readings().is_empty());
}

#[test]
fn capabilities_match_each_variant() {
    for f in all_forms() {
        let bus = MockBus::new();
        let d = display(f, &bus);
        let caps = d.capabilities();
        assert!(caps.live.is_none() && caps.flash_images.is_none());
        assert!(!caps.can_turn_off && !caps.has_device_mode && !caps.brightness);
        assert_eq!(caps.keepalive_ms, None);
        let hw = caps.hw_monitor.unwrap();
        assert_eq!(hw.max_update_hz, 1.0);
        assert_eq!(hw.themes, [THEME]);
        let ids: Vec<&str> = hw.layouts.iter().map(|l| l.id.as_str()).collect();
        let want: Vec<&str> = Layout::all(f.variant).iter().map(|l| l.id()).collect();
        assert_eq!(ids, want);
        for l in &hw.layouts {
            assert_eq!(usize::from(l.slots), l.default_slots.len());
            assert!(usize::from(l.slots) <= 8, "the service keeps up to 8 slots");
            assert!(l.default_slots.iter().all(|s| !s.label.is_empty()));
        }
        let start_note = caps.notes.iter().any(|n| n.contains("no start message"));
        assert_eq!(
            start_note,
            matches!(
                f.variant,
                Variant::A | Variant::ASe | Variant::C | Variant::L
            )
        );
        // Options: the unit everywhere but on G, the alarm on A, A-SE and G.
        let keys: Vec<String> = d.options().into_iter().map(|o| o.key).collect();
        assert_eq!(
            keys.contains(&"temperature_unit".to_string()),
            f.variant != Variant::G
        );
        assert_eq!(
            keys.contains(&"alarm".to_string()),
            matches!(f.variant, Variant::A | Variant::ASe | Variant::G)
        );
    }
    // The layouts' slots, per variant.
    let count = |f: Form| -> Vec<u8> { slots::layouts(&f).iter().map(|l| l.slots).collect() };
    assert_eq!(count(form(0x0001)), [4]);
    assert_eq!(count(form(0x0008)), [3]);
    assert_eq!(count(form(0x0005)), [6]);
    assert_eq!(count(form(0x000A)), [3]);
    assert_eq!(count(form(0x0011)), [4]);
    assert_eq!(count(form(0x000F)), [4]);
    assert_eq!(count(form(0x0013)), [5, 4, 5]);
    assert_eq!(count(form(0x000C)), [2]);
    assert_eq!(count(ch510(64)), [2]);
}

#[test]
fn options_are_checked() {
    let bus = MockBus::new();
    let mut d = display(form(0x0004), &bus);
    assert!(d.set_option("nonsense", &json!(1)).is_err());
    assert!(d.set_option("temperature_unit", &json!("K")).is_err());
    assert!(d.set_option("alarm", &json!("yes")).is_err());
    d.set_option("alarm_at", &json!(150)).unwrap();
    assert_eq!(d.settings.alarm_at, 100);
    d.set_option("alarm_at", &json!(20.4)).unwrap();
    assert_eq!(d.settings.alarm_at, 50);
    d.set_option("temperature_unit", &json!("°F")).unwrap();
    assert_eq!(d.settings.unit, TempUnit::Fahrenheit);
    // Options send nothing themselves.
    assert!(bus.hid_writes().is_empty());
    let mut c = display(form(0x0005), &bus);
    assert!(
        c.set_option("alarm", &json!(true)).is_err(),
        "no alarm byte on C"
    );
}

#[test]
fn sizes_and_versions() {
    assert_eq!(nominal_size(Variant::M), (14, 14));
    assert_eq!(nominal_size(Variant::G), (2, 1));
    assert_eq!(release(0x0101).as_deref(), Some("1.01"));
    assert_eq!(release(0x0103).as_deref(), Some("1.03"));
    assert_eq!(release(0x0210).as_deref(), Some("2.10"));
    assert_eq!(release(0), None);
}
