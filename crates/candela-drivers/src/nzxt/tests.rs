//! First that nothing outside section 2.1 is ever opened or written to; then the
//! golden packets of section 13 byte for byte, every row of section 11 against the
//! gate, the limits of section 8, the LED layouts of section 9, reply matching, and
//! the stop, sleep and wake sequences of section 7. Part 2's tests
//! (`docs/protocols/nzxt-2.md`) follow part 1's, in the same order. Everything runs
//! on [`MockIo`]: no device is opened.

use super::cooling::{Pacer, Sent, Want};
use super::gate::{Gate, KRAKEN_FAN};
use super::models::{BOOTLOADER, Found, Lighting, MODELS, Model, NZXT, Variant};
use super::*;
use crate::Interface;
use crate::hid_util::{MockIo, pulled};
use serde_json::json;

// ---- Golden packets of section 13, as the description prints them ----

const G1: &str = "00: 10 01 00 00 00 00 00 00 00 00 00 00 00 00 00 00
16–63: 00";
const G2: &str = "00: 11 01 00 00 00 00 00 00 00 00 00 00 00 00 00 00
16: 00 01 04 02 00 00 00 00 00 00 00 00 00 00 00 00
32–63: 00";
const G3: &str = "00: 70 02 01 B8 01 00 00 00 00 00 00 00 00 00 00 00
16–63: 00";
const G4: &str = "00: 70 01 00 00 00 00 00 00 00 00 00 00 00 00 00 00
16–63: 00";
const G5: &str = "00: 74 01 00 00 00 00 00 00 00 00 00 00 00 00 00 00
16–63: 00";
const G6: &str = "00: 75 01 00 00 00 00 00 00 00 00 00 00 00 00 00 1F
16: 06 30 07 37 00 00 00 C0 03 28 00 00 00 00 00 00
32–63: 00";
const G7: &str = "00: 75 02 00 00 00 00 00 00 00 00 00 00 00 00 00 FF
16: FF AA 0A 64 00 00 00 00 00 00 00 00 00 00 00 00
32–63: 00";
const G8: &str = "00: 72 01 01 00 32 32 32 32 32 32 32 32 32 32 32 32
16: 32 32 32 32 32 32 32 32 32 32 32 32 32 32 32 32
32: 32 32 32 32 32 32 32 32 32 32 32 64 00 00 00 00
48: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00";
const G9: &str = "00: 72 02 01 01 19 19 19 19 19 19 19 19 19 19 28 28
16: 28 28 28 28 28 28 28 28 41 41 41 41 41 41 41 41
32: 41 41 55 55 55 55 55 55 55 55 55 64 00 00 00 00
48: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00";
const G10: &str = "00: 72 01 00 00 32 32 32 32 32 32 32 32 32 32 32 32
16: 32 32 32 46 46 46 46 46 46 46 46 46 46 55 55 55
32: 55 55 55 55 55 55 55 64 64 64 64 64 00 00 00 00
48: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00";
const G11: &str = "00: 21 03 00 00 00 00 00 00 00 00 00 00 00 00 03 0B
16: 0B 00 00 00 00 10 00 00 00 00 00 11 00 00 00 00
32–63: 00";
const G12_COLOURS: &str = "00: 22 10 02 00 10 40 80 14 50 70 18 60 60 20 70 50
16: 24 80 40 28 90 30 30 99 20 36 99 10 00 00 00 00
32–63: 00";
const G12_APPLY: &str = "00: 22 A0 02 00 01 00 00 28 00 00 80 00 32 00 00 01
16–63: 00";
const G13: &str = "00: 21 03 00 00 00 00 00 00 00 00 00 00 00 00 04 04
16: 04 00 00 00 00 00 00 00 00 00 00 13 13 00 00 00
32: 00 0C 0B 00 00 00 00 00 00 00 00 00 00 00 00 00
48: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00";
const G14_FIRST: &str = "00: 22 10 04 00 05 90 20 08 88 24 10 80 28 14 78 30
16: 18 70 34 20 68 38 24 60 40 28 58 44 30 50 48 34
32: 48 50 38 40 54 40 38 58 44 30 60 48 28 64 50 20
48: 68 54 18 70 58 10 74 60 08 78 64 05 80 68 03 84";
const G14_SECOND: &str = "00: 22 11 04 00 70 02 88 74 01 90 78 00 94 80 00 99
16–63: 00";
const G14_APPLY: &str = "00: 22 A0 04 00 01 00 00 28 00 00 80 00 32 00 00 01
16–63: 00";
const G15: &str = "00: 60 02 01 E8 03 01 E8 03 00 00 00 00 00 00 00 00
16–63: 00";
const G16: &str = "00: 60 03 00 00 00 00 00 00 00 00 00 00 00 00 00 00
16–63: 00";
const G17: &str = "00: 61 03 00 00 00 00 00 00 00 00 00 00 00 00 00 00
16: 02 01 00 00 00 00 00 00 00 00 00 00 00 00 00 00
32–63: 00";
const G18: &str = "00: 62 01 02 00 28 00 00 00 00 00 00 00 00 00 00 00
16–63: 00";
const G19: &str = "00: 67 02 00 00 00 00 00 00 00 00 00 00 00 00 00 00
16: 02 01 00 00 00 00 00 00 50 04 14 03 00 00 00 00
32: 00 00 00 00 00 00 00 00 32 28 28 00 00 00 00 00
48: 32 28 28 00 00 00 00 00 22 00 00 00 00 00 00 00";
const G20: &str = "00: 75 02 00 00 00 00 00 00 00 00 00 00 00 00 00 00
16: 00 34 08 00 00 02 02 84 03 23 00 00 4C 04 32 00
32–63: 00";
const G21_DETECT: &str = "00: 01 5C";
const G21_REPORTS: &str = "00: 01 5D";
const G22: &str = "00: 02 4D 02 00 46 00 00 00 00 00 00 00 00 00 00 00
16–64: 00";
const G23_FIRST: &str = "00: 02 4B 00 00 02 01 61 94 02 62 93 03 63 92 04 64
16: 91 05 65 90 06 66 89 07 67 88 08 68 87 09 69 86
32: 10 70 85 11 71 84 12 72 83 13 73 82 14 74 81 15
48: 75 80 16 76 79 17 77 78 18 78 77 19 79 76 00 00
64: 00";
const G23_SECOND: &str = "00: 03 20 80 75 21 81 74 22 82 73 23 83 72 24 84 71
16: 25 85 70 26 86 69 27 87 68 28 88 67 29 89 66 30
32: 90 65 00 00 00 00 00 00 00 00 00 00 00 00 00 00
48: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
64: 00";
const G24: &str = "00: 04 24 00 04 B0 00 00 0C 05 00 0D 01 00 00 07 12
16: 08 03 00 00 00";
const G25: &str = "00: 02 4C 00 00 02 80 10 40 90 10 00 80 20 10 70 30
16: 20 60 40 30 50 50 40 40 60 50 30 70 60 20 80 70
32–64: 00";
const G26_FIRST: &str = "00: 02 4D C0 14 3C 00 00 00 00 00 00 00 00 00 00 00
16–64: 00";
const G26_31ST: &str = "00: 02 4D DE 32 3C 00 00 00 00 00 00 00 00 00 00 00
16–64: 00";
const G26_LAST: &str = "00: 02 4D E3 3C 64 00 00 00 00 00 00 00 00 00 00 00
16–64: 00";
const G27: &str = "00: 04 1E 05 03 52 0A 8C 00 00 00 00 06 00 00 02 00
16: 00";
const G28_REQUEST: &str = "00: 30 01 00 00 00 00 00 00 00 00 00 00 00 00 00 00
16–63: 00";
const G28_REPLY: &str = "00: 31 01 00 00 00 00 00 00 00 00 00 00 00 00 00 00
16: 00 00 00 00 40 01 40 01 46 00 01 00 00 00 00 00
32–63: 00";

// ---- Helpers ----

/// A dump as the description prints it: "offset: bytes" lines, and "a–b: 00" for
/// a run of zero bytes.
fn golden(dump: &str) -> Vec<u8> {
    let mut out = Vec::new();
    for line in dump.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let (at, bytes) = line.split_once(':').expect("an offset");
        if let Some((from, to)) = at.split_once('–') {
            assert_eq!(from.parse::<usize>().unwrap(), out.len(), "{line}");
            assert_eq!(bytes.trim(), "00", "{line}");
            out.resize(to.parse::<usize>().unwrap() + 1, 0);
        } else {
            assert_eq!(at.parse::<usize>().unwrap(), out.len(), "{line}");
            out.extend(
                bytes
                    .split_whitespace()
                    .map(|b| u8::from_str_radix(b, 16).unwrap()),
            );
        }
    }
    out
}

/// Colours stored green, red, blue.
fn grb(bytes: &[u8]) -> Vec<Rgb> {
    bytes
        .chunks(3)
        .map(|c| Rgb::new(c[1], c[0], c[2]))
        .collect()
}

/// Colours stored red, green, blue.
fn rgb(bytes: &[u8]) -> Vec<Rgb> {
    bytes
        .chunks(3)
        .map(|c| Rgb::new(c[0], c[1], c[2]))
        .collect()
}

fn model(pid: u16) -> &'static Model {
    models::find(pid).unwrap()
}

/// A device of its own: tests run side by side, and a 2024 Kraken's lighting waits
/// for the frame data of the screen of its unit ([`frame_lock`]).
fn meta() -> Meta {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    Meta {
        id: "nzxt:1e71:test".into(),
        location: "mock".into(),
        serial: None,
        unit: format!("nzxt test unit {n}"),
    }
}

/// Opens `pid` on a mock that answers with `replies`, in order, with the report
/// sizes of Linux (part 2, section 3; [`open_on_windows`] for Windows').
fn open_with(pid: u16, replies: &[Vec<u8>]) -> (Nzxt<MockIo>, MockIo) {
    let io = MockIo::new();
    for r in replies {
        io.push_reply(r.clone());
    }
    let device = connect_on(io.clone(), model(pid), meta(), false).unwrap();
    (device, io)
}

/// Opens `pid` as [`open`] does, with the report sizes of Windows.
fn open_on_windows(pid: u16) -> (Nzxt<MockIo>, MockIo) {
    let io = MockIo::new();
    for r in usual_replies(pid) {
        io.push_reply(r);
    }
    let device = connect_on(io.clone(), model(pid), meta(), true).unwrap();
    (device, io)
}

/// Opens `pid` with the replies a device of its kind gives at open.
fn open(pid: u16) -> (Nzxt<MockIo>, MockIo) {
    open_with(pid, &usual_replies(pid))
}

fn usual_replies(pid: u16) -> Vec<Vec<u8>> {
    let m = model(pid);
    let mut out = Vec::new();
    match m.variant {
        Variant::A => out.push(a_status([6, 0, 0, 2])),
        Variant::C => {
            if m.lighting == Lighting::Chain {
                out.push(c_status(0, 2, 0x00, 2));
            }
        }
        // Golden packet 12's firmware and accessories.
        Variant::H => {
            out.push(hub_firmware_reply());
            out.push(hub_accessories_reply());
        }
        _ => {
            out.push(firmware_reply([1, 2, 3]));
            match m.lighting {
                Lighting::KrakenX => out.push(golden(G11)),
                Lighting::Channels(_) => out.push(accessories_reply(&[&[0x13, 0x13], &[0x04]])),
                // The ring and an F360 RGB Core; the 2024 Plus's fans.
                Lighting::Paced(_) => out.push(accessories_reply(&[&[0x1E], &[0x1D]])),
                Lighting::Live(_) => out.push(accessories_reply(&[&[0x2A]])),
                _ => {}
            }
            if let Some(side) = m.screen {
                out.push(screen_reply(side));
            }
        }
    }
    out
}

/// The messages written to a B, D, E or H device with Linux's report sizes: 64
/// bytes each, the command first, nothing in front of it (sections 3 and 6), and a
/// `26 14` the 512-byte report (part 2, question 32).
fn messages(io: &MockIo) -> Vec<Vec<u8>> {
    let writes = io.writes();
    for w in &writes {
        let live = w[..2] == variant_live::COMMAND && w.len() == 512;
        assert!(
            w.len() == 64 || live,
            "a 64-byte message: {:02X?} ({} bytes)",
            &w[..w.len().min(4)],
            w.len()
        );
        assert_ne!(w[0], 0x00, "the command first");
    }
    writes
}

/// `msg` filled with zeros to `len` bytes.
fn padded(msg: &[u8], len: usize) -> Vec<u8> {
    let mut m = msg.to_vec();
    m.resize(len, 0);
    m
}

/// A 64-byte message starting with `head`.
fn msg64(head: &[u8]) -> Vec<u8> {
    let mut m = vec![0u8; 64];
    m[..head.len()].copy_from_slice(head);
    m
}

/// A numbered report of 65 bytes starting with `head`.
fn report65(head: &[u8]) -> Vec<u8> {
    let mut r = vec![0u8; 65];
    r[..head.len()].copy_from_slice(head);
    r
}

fn firmware_reply(v: [u8; 3]) -> Vec<u8> {
    let mut m = msg64(&[0x11, 0x01]);
    m[17..20].copy_from_slice(&v);
    m
}

fn accessories_reply(channels: &[&[u8]]) -> Vec<u8> {
    let mut m = msg64(&[0x21, 0x03]);
    m[14] = channels.len() as u8;
    for (c, ids) in channels.iter().enumerate() {
        for (s, &id) in ids.iter().enumerate() {
            m[15 + 6 * c + s] = id;
        }
    }
    m
}

fn screen_reply(side: u16) -> Vec<u8> {
    let mut m = golden(G28_REPLY);
    m[20..22].copy_from_slice(&side.to_le_bytes());
    m[22..24].copy_from_slice(&side.to_le_bytes());
    m
}

/// Golden packet 12 (part 2): a hub's firmware reply, 1.0.5.
fn hub_firmware_reply() -> Vec<u8> {
    let mut m = msg64(&[0x11, 0x02]);
    m[14..20].copy_from_slice(&[0x22, 0x20, 0x01, 0x01, 0x00, 0x05]);
    m[21..44].fill(0x30);
    m[44..46].copy_from_slice(&[0x05, 0x03]);
    m
}

/// Golden packet 12 (part 2): a hub's accessories, an F360 RGB Core on channel 4
/// and an F120 RGB on channel 5.
fn hub_accessories_reply() -> Vec<u8> {
    let mut m = msg64(&[0x21, 0x03]);
    m[14] = 0x05;
    m[33] = 0x1D;
    m[39] = 0x13;
    m
}

/// Golden packet 12 (part 2): a hub's status as CAM's capture has it (`67 01`).
fn hub_status() -> Vec<u8> {
    let mut m = msg64(&[0x67, 0x01]);
    m[14..21].copy_from_slice(&[0x05, 0xFF, 0x00, 0x00, 0x00, 0x01, 0x02]);
    m[30..34].copy_from_slice(&[0x35, 0x05, 0x6F, 0x02]);
    m[40..45].fill(0x1E);
    m[48..53].copy_from_slice(&[0x19, 0x19, 0x19, 0x1E, 0x1E]);
    m
}

/// An acknowledgement or refusal (part 2, section 3): `FF <kind>`, the request's
/// first two bytes at 14 and 15.
fn ff_reply(kind: u8, request: [u8; 2]) -> Vec<u8> {
    let mut m = msg64(&[0xFF, kind]);
    m[14..16].copy_from_slice(&request);
    m
}

fn detection_reply(types: &[u8]) -> Vec<u8> {
    let mut m = msg64(&[0x61, 0x03]);
    m[16..16 + types.len()].copy_from_slice(types);
    m
}

/// A B status: liquid (whole, tenths), pump (rpm, duty), fan (rpm, duty).
fn b_status(liquid: (u8, u8), pump: (u16, u8), fan: (u16, u8)) -> Vec<u8> {
    let mut m = msg64(&[0x75, 0x01]);
    m[15] = liquid.0;
    m[16] = liquid.1;
    m[17..19].copy_from_slice(&pump.0.to_le_bytes());
    m[19] = pump.1;
    m[23..25].copy_from_slice(&fan.0.to_le_bytes());
    m[25] = fan.1;
    m
}

/// A's status (golden packet 27) with firmware `fw`.
fn a_status(fw: [u8; 4]) -> Vec<u8> {
    let mut r = golden(G27);
    r[11..15].copy_from_slice(&fw);
    r
}

/// C's status (golden packet 24) about `channel`, with `mode`, the accessory byte
/// and their count.
fn c_status(channel: u8, mode: u8, strand: u8, count: u8) -> Vec<u8> {
    let mut r = golden(G24);
    r[15] = (channel << 4) | mode;
    r[16] = strand;
    r[17] = count;
    r
}

/// A gate for `pid` that lets everything through that depends on state: tables
/// allowed (A), every fan allowed to stop.
fn open_gate(pid: u16) -> Gate {
    let mut g = Gate::on(*model(pid), false);
    g.allow_tables();
    for n in 0..8 {
        g.let_stop(n, true);
    }
    g
}

/// Whether the device's lighting starts a start or detection message.
fn starts_or_detects(w: &[u8]) -> bool {
    w == [0x01, 0x5C]
        || w == [0x01, 0x5D]
        || (w.len() == 64
            && matches!(
                w[..2],
                [0x70, 0x02] | [0x70, 0x01] | [0x60, 0x02] | [0x60, 0x03]
            ))
}

/// The ids of section 2.1 of both parts, as the descriptions list them.
const SECTION_2_1: &[u16] = &[
    0x170E, 0x1715, 0x2007, 0x2014, 0x3008, 0x300E, 0x300C, 0x3012, 0x3014, 0x1714, 0x1711, 0x2001,
    0x2002, 0x2006, 0x200D, 0x200F, 0x2009, 0x200E, 0x2010, 0x2011, 0x2019, 0x201F, 0x2020, 0x2012,
    0x2021, 0x2015, // Part 2: the Control Hub. Its third check left the Control Hub Lite
    // and the Kraken Plus 360 RGB out (questions 28 and 29): they are in [`NEVER`] now.
    0x2022, // Part 2, section 2.5: the N7 motherboards' controllers.
    0x2005, 0x200B, 0x201B,
];

/// Section 2.4 of both parts by name, and NZXT ids next to those of section 2.1. The
/// motherboards' 2005, 200B and 201B were here until part 2's section 2.5 described
/// them; the N7 Z890's 2023 has no source and stays.
const NEVER: &[(u16, u16)] = &[
    (0x1E71, 0x3011),
    (0x1E71, 0x3015),
    // Part 2, questions 28 and 29: no public driver.
    (0x1E71, 0x3016),
    (0x1E71, 0x2029),
    (0x1E71, 0x2023),
    (0x2433, 0xB200),
    (0x7793, 0x5911),
    (0x7793, 0x5912),
    (0x7793, 0x2500),
];
const OTHER_NZXT: &[u16] = &[
    0x0000, 0x0001, 0x1710, 0x1712, 0x1713, 0x1716, 0x170D, 0x170F, 0x2000, 0x2003, 0x2004, 0x2008,
    0x200A, 0x200C, 0x2013, 0x2016, 0x2017, 0x2018, 0x201A, 0x201C, 0x201D, 0x201E, 0x2023, 0x2024,
    0x2028, 0x202A, 0x3000, 0x3009, 0x300D, 0x300F, 0x3010, 0x3013, 0x3015, 0x5911, 0xB200, 0xFFFF,
];

fn never_ids() -> Vec<(u16, u16)> {
    let mut ids = NEVER.to_vec();
    ids.extend(OTHER_NZXT.iter().map(|&p| (NZXT, p)));
    ids
}

// ---- Never opened (section 2.4): first ----

#[test]
fn the_bootloader_is_never_opened_and_no_message_reaches_it() {
    // Part 2, section 2.3: 1E71:3011. Detection: no entry of this driver matches
    // it, on any interface.
    for number in [-1, 0, 1, 2] {
        for (page, usage) in [(0xFF00, 0x01), (0xFF00, 0x02), (0xFF01, 0x01), (0, 0)] {
            let iface = Interface::new(NZXT, BOOTLOADER, number, page, usage, "mock");
            assert!(SUPPORTED.iter().all(|e| !e.matches_interface(&iface)));
            let found = crate::Matcher::new(&[]).find(&iface);
            assert!(found.is_none_or(|m| m.open_as.driver != DRIVER));
        }
    }
    // Handed over by a device rule as any of the devices it might be: refused.
    let found = Found {
        vid: NZXT,
        pid: BOOTLOADER,
        usage_page: 0xFF00,
        usage: 0x01,
    };
    for entry in SUPPORTED {
        let why = models::admit(&found, entry).unwrap_err();
        assert!(why.contains("never opens 1e71:3011"), "{why}");
        assert!(why.contains("update mode"), "{why}");
    }
    // A model made up for it, of every model's kind: every message is refused on
    // either system's sizes, and opening it writes nothing.
    for like in MODELS {
        for windows in [false, true] {
            let mut gate = Gate::on(
                Model {
                    pid: BOOTLOADER,
                    ..*like
                },
                windows,
            );
            gate.allow_tables();
            for n in 0..8 {
                gate.let_stop(n, true);
            }
            for m in d_messages().into_iter().chain(part_2_messages()) {
                assert!(gate.check(&m).is_err(), "3011 took {:02X?}", &m[..4]);
                assert!(gate.check(&padded(&m, 512)).is_err());
            }
        }
        let fake: &'static Model = Box::leak(Box::new(Model {
            pid: BOOTLOADER,
            ..*like
        }));
        let io = MockIo::new();
        io.push_reply(firmware_reply([1, 0, 0]));
        io.push_reply(a_status([6, 0, 0, 2]));
        assert!(connect_on(io.clone(), fake, meta(), false).is_err() || io.writes().is_empty());
        assert!(io.writes().is_empty(), "3011 was written to");
    }
}

#[test]
fn a_device_list_with_the_bootloader_and_no_strings_still_works() {
    // Part 2, section 2.3: the bootloader lists without string descriptors, so its
    // serial number can't be read. Detection plans around it.
    let listed: Vec<(usize, Interface, String)> = [
        (NZXT, BOOTLOADER, 0),
        (NZXT, 0x3012, 1),
        (NZXT, 0x2022, 0),
    ]
    .iter()
    .enumerate()
    .map(|(i, &(vid, pid, number))| {
        let path = format!("/dev/hidraw{i}");
        (i, Interface::new(vid, pid, number, 0xFF00, 0x01, &path), path)
    })
    .collect();
    let key = |i: usize| {
        let iface = &listed[i].1;
        // No serial number, no USB location: only ids and path, as unreadable
        // strings leave them.
        crate::hid_util::physical_key_of(iface.vid, iface.pid, None, None, &listed[i].2)
    };
    let matcher = crate::Matcher::new(&[]);
    let opts = crate::DetectOptions {
        experimental: true,
        ..Default::default()
    };
    let planned: Vec<(u16, &str)> = crate::plan(&listed, key, &matcher, &opts)
        .into_iter()
        .map(|(_, m, path)| (m.entry.pid.unwrap_or(0), path))
        .collect();
    assert_eq!(planned, [(0x3012, "/dev/hidraw1"), (0x2022, "/dev/hidraw2")]);
    // Skipping it changes nothing either.
    let opts = crate::DetectOptions {
        experimental: true,
        skip_paths: vec!["/dev/hidraw0".into()],
        ..Default::default()
    };
    assert_eq!(crate::plan(&listed, key, &matcher, &opts).len(), 2);
}

#[test]
fn never_opened_ids_match_no_entry_on_any_interface() {
    for (vid, pid) in never_ids() {
        assert!(
            models::never_opened(vid, pid).is_some(),
            "{vid:04x}:{pid:04x} must be never-opened"
        );
        for number in [-1, 0, 1, 2] {
            for (page, usage) in [
                (0xFF00, 0x01),
                (0xFF00, 0x02),
                (0xFF01, 0x01),
                (0x0001, 0x06),
                (0, 0),
            ] {
                let iface = Interface::new(vid, pid, number, page, usage, "mock");
                assert!(
                    SUPPORTED.iter().all(|e| !e.matches_interface(&iface)),
                    "{vid:04x}:{pid:04x} matched an entry"
                );
                let found = crate::Matcher::new(&[]).find(&iface);
                assert!(
                    found.is_none_or(|m| m.open_as.driver != DRIVER),
                    "{vid:04x}:{pid:04x} would be opened by {DRIVER}"
                );
            }
        }
    }
}

#[test]
fn never_opened_ids_are_refused_whatever_entry_hands_them_over() {
    // A device rule opens new ids with a known device's entry: never these.
    for (vid, pid) in never_ids() {
        for entry in SUPPORTED {
            let found = Found {
                vid,
                pid,
                usage_page: 0xFF00,
                usage: 0x01,
            };
            assert!(models::admit(&found, entry).is_err(), "{vid:04x}:{pid:04x}");
        }
    }
    // Nor an id of another maker.
    let found = Found {
        vid: 0x1234,
        pid: 0x2001,
        usage_page: 0xFF00,
        usage: 0x01,
    };
    assert!(models::admit(&found, &SUPPORTED[0]).is_err());
}

/// Every D message the driver can build, and those the sources name for the
/// hubs (section 11 of both parts): LC's start, firmware read, fixed colour,
/// effects and five-slot duty.
fn d_messages() -> Vec<Vec<u8>> {
    let mut out = vec![
        variant_de::firmware_request().to_vec(),
        variant_de::accessories_request().to_vec(),
        variant_de::interval(Variant::D).to_vec(),
        variant_de::interval(Variant::E).to_vec(),
        variant_de::detection().to_vec(),
        msg64(&[0x60, 0x02, 0x01, 0xE8, 0x01, 0x01, 0xE8, 0x01]),
        msg64(&[0x66, 0x01]),
        msg64(&[0x10, 0x02]),
        msg64(&[0x26, 0x04, 0x01, 0x00]),
        msg64(&[0x26, 0x06, 0x01, 0x00]),
        msg64(&[0x2A, 0x04, 0x01, 0x01]),
        msg64(&[0x62, 0x01, 0x1F, 0x28, 0x28, 0x28, 0x28, 0x28]),
    ];
    for n in 0..3 {
        for duty in [20, 40, 100] {
            out.push(variant_de::duty(n, duty).to_vec());
        }
    }
    for c in 0..6 {
        let mask = variant_de::mask(c);
        out.extend(
            variant_de::frame(mask, &[Rgb::WHITE; 24])
                .iter()
                .map(|m| m.to_vec()),
        );
    }
    out
}

/// Every message part 2 lets this driver build: the hubs' start line, firmware
/// read and duties, and the 2024 Krakens' `26 14`.
fn part_2_messages() -> Vec<Vec<u8>> {
    let mut out = vec![
        variant_h::start().to_vec(),
        variant_h::firmware_request().to_vec(),
    ];
    for n in 0..5 {
        out.push(variant_de::duty(n, 50).to_vec());
    }
    for mask in [0x01, 0x02] {
        out.push(variant_live::frame(mask, &[Rgb::WHITE; 8]));
        out.push(variant_live::frame(mask, &[Rgb::WHITE; 24]));
    }
    out
}

#[test]
fn every_never_opened_id_gets_not_even_d_messages() {
    let d_model = *model(0x2020);
    let b_model = *model(0x3008);
    for (_, pid) in never_ids() {
        // A model made up for the id, of the D family, of the Krakens, of the 2024
        // Krakens and of the hubs: the gate refuses everything to it.
        for like in [d_model, b_model, *model(0x3012), *model(0x2022)] {
            let fake = Model { pid, ..like };
            let mut gate = Gate::on(fake, false);
            gate.allow_tables();
            for m in d_messages().into_iter().chain(part_2_messages()) {
                assert!(gate.check(&m).is_err(), "{pid:04x} took {:02X?}", &m[..4]);
            }
            for m in variant_b::start() {
                assert!(gate.check(&msg64(&m)).is_err());
            }
        }
        // And opened as one, it gets nothing: the first message is refused.
        let fake: &'static Model = Box::leak(Box::new(Model { pid, ..d_model }));
        let io = MockIo::new();
        io.push_reply(firmware_reply([1, 0, 0]));
        assert!(connect(io.clone(), fake, meta()).is_err());
        assert!(io.writes().is_empty(), "{pid:04x} was written to");
    }
}

#[test]
fn only_the_vendor_collection_of_the_ids_of_section_2_1_is_matched() {
    let mut pids: Vec<u16> = SUPPORTED.iter().map(|e| e.pid.unwrap()).collect();
    pids.sort_unstable();
    let mut expected = SECTION_2_1.to_vec();
    expected.sort_unstable();
    assert_eq!(pids, expected, "one entry per id of section 2.1");
    assert_eq!(MODELS.len(), SECTION_2_1.len());
    for e in SUPPORTED {
        assert_eq!(e.driver, DRIVER);
        assert_eq!(
            (e.vid, e.usage_page, e.usage, e.interface, e.collection),
            (NZXT, Some(0xFF00), Some(0x01), None, None)
        );
        assert!(e.experimental, "new drivers start experimental");
        let pid = e.pid.unwrap();
        // Whatever the interface number (the 2024 Plus's is 1).
        for number in [-1, 0, 1, 2] {
            assert!(e.matches_interface(&Interface::new(NZXT, pid, number, 0xFF00, 0x01, "mock")));
        }
        for (page, usage) in [
            (0xFF00, 0x02),
            (0xFF01, 0x01),
            (0x0001, 0x06),
            (0x000C, 0x01),
            (0, 0),
        ] {
            assert!(!e.matches_interface(&Interface::new(NZXT, pid, 0, page, usage, "mock")));
        }
    }
}

#[test]
fn a_device_is_opened_only_as_itself_and_only_its_vendor_collection() {
    for e in SUPPORTED {
        let pid = e.pid.unwrap();
        let found = Found {
            vid: NZXT,
            pid,
            usage_page: 0xFF00,
            usage: 0x01,
        };
        assert_eq!(models::admit(&found, e).unwrap().pid, pid);
        assert!(
            models::admit(
                &Found {
                    usage: 0x02,
                    ..found
                },
                e
            )
            .is_err()
        );
        assert!(
            models::admit(
                &Found {
                    usage_page: 0xFF01,
                    ..found
                },
                e
            )
            .is_err()
        );
        assert!(
            models::admit(
                &Found {
                    vid: 0x1E72,
                    ..found
                },
                e
            )
            .is_err()
        );
        let other = SUPPORTED.iter().find(|o| o.pid != e.pid).unwrap();
        assert!(
            models::admit(&found, other).is_err(),
            "opened {pid:04x} as another model"
        );
    }
}

#[test]
fn only_hid_collections_are_opened_never_a_screens_bulk_interface() {
    // The interface that carries a Kraken's images is a bulk one, not HID: hidapi
    // never lists it, and this driver opens HID collections only.
    let d = crate::descriptor(DRIVER).unwrap();
    assert!(matches!(d.open, crate::Open::Hid(_)));
    assert_eq!(d.devices, SUPPORTED);
}

// ---- Golden packets of section 13 ----

#[test]
fn golden_1_and_2_firmware_request_and_reply() {
    assert_eq!(variant_de::firmware_request().to_vec(), golden(G1));
    assert_eq!(variant_de::parse_firmware(&golden(G2)), Some([1, 4, 2]));
    let (d, io) = open_with(0x2001, &[golden(G2), golden(G13)]);
    assert_eq!(messages(&io)[0], golden(G1));
    assert_eq!(d.info.firmware.as_deref(), Some("1.4.2"));
}

#[test]
fn golden_3_and_4_b_start() {
    let [first, second] = variant_b::start();
    assert_eq!(first.to_vec(), golden(G3));
    assert_eq!(second.to_vec(), golden(G4));
    for pid in [0x2007, 0x2014, 0x3008, 0x300E, 0x300C, 0x3012, 0x3014] {
        let (_, io) = open(pid);
        let m = messages(&io);
        assert_eq!(m[..3], [golden(G3), golden(G4), golden(G1)], "{pid:04x}");
    }
}

#[test]
fn golden_5_and_6_status_request_and_a_z63_status() {
    assert_eq!(variant_b::status_request().to_vec(), golden(G5));
    let s = variant_b::parse_status(&golden(G6), true).unwrap();
    assert_eq!(s.liquid, variant_b::Liquid::Celsius(31.6));
    assert_eq!(
        (s.pump_rpm, s.pump_duty, s.fan),
        (1840, 55, Some((960, 40)))
    );

    let (mut d, io) = open(0x3008);
    d.set_fan("pump", FanSet::Duty(70.0)).unwrap();
    io.clear();
    io.push_reply(golden(G6));
    let readings = d.fan_readings();
    assert_eq!(messages(&io), vec![golden(G5)]);
    assert_eq!(
        readings,
        vec![
            FanReading::new("pump", Some(1840), Some(55.0)),
            FanReading::new("fan", Some(960), Some(40.0)),
        ]
    );
    let sensors = d.sensor_readings();
    assert_eq!(sensors.len(), 1);
    assert_eq!(sensors[0].kind, SensorKind::Temperature);
    assert_eq!(sensors[0].label, "Liquid temperature");
    assert!((sensors[0].value - 31.6).abs() < 1e-4);
}

#[test]
fn golden_7_a_sensor_fault_gives_no_temperature_and_no_fresh_data() {
    let s = variant_b::parse_status(&golden(G7), false).unwrap();
    assert_eq!(s.liquid, variant_b::Liquid::Fault);
    assert_eq!((s.pump_rpm, s.pump_duty), (2730, 100));

    let (mut d, io) = open(0x2007);
    io.push_reply(golden(G7));
    assert!(d.sensor_readings().is_empty());
    assert_eq!(d.fan_readings(), vec![FanReading::new("pump", None, None)]);
    let notes = d.capabilities().notes;
    assert!(
        notes
            .iter()
            .any(|n| n.contains("liquid sensor") && n.contains("SATA power"))
    );
    assert_eq!(d.warning().as_deref(), Some("The cooler reports a fault of its liquid sensor."));
    // A good report clears it.
    io.push_reply(b_status((30, 2), (1500, 60), (0, 0)));
    assert_eq!(d.sensor_readings().len(), 1);
    assert_eq!(d.warning(), None);
    assert!(
        !d.capabilities()
            .notes
            .iter()
            .any(|n| n.contains("SATA power"))
    );
}

#[test]
fn golden_8_a_kraken_2023_pump_at_a_fixed_50() {
    let mut duties = [50u8; 40];
    duties[39] = 100;
    assert_eq!(
        variant_b::table(Variant::Bn, variant_b::PUMP, &duties).to_vec(),
        golden(G8)
    );
    // Candela's own rises to 100 % above 45 °C.
    let (mut d, io) = open(0x300E);
    io.clear();
    d.set_fan("pump", FanSet::Duty(50.0)).unwrap();
    let mut expected = golden(G8);
    expected[29..44].copy_from_slice(&[
        50, 54, 58, 61, 65, 68, 72, 75, 79, 83, 86, 90, 93, 97, 100,
    ]);
    assert_eq!(messages(&io), vec![expected]);
}

/// After a crash the cooler follows the last table alone: a low duty must not hold
/// while the liquid gets hot, and nothing may jump on the way.
#[test]
fn a_flat_table_rises_in_a_straight_line_above_45_degrees() {
    let check = |points: &[(u8, u8)], d: u8, last: u8| {
        for &(t, p) in points {
            let above = f64::from(t.saturating_sub(45)) / f64::from(last - 45);
            let line = f64::from(d) + f64::from(100 - d) * above;
            assert!(p >= d, "never below the flat table: {d} % at {t} °C");
            assert!(
                (line - 1e-9..line + 1.0).contains(&f64::from(p)),
                "{d} % at {t} °C: {p}, the line is at {line}"
            );
        }
        assert_eq!(points.last(), Some(&(last, 100)));
    };
    for (pump, low) in [(true, 20), (false, 20), (false, 0)] {
        for d in low..=100u8 {
            let t = cooling::table_b(Want::Flat(d), pump, low);
            let points: Vec<_> = (20..=59).zip(t).collect();
            check(&points, d, 59);
        }
    }
    for (pump, low) in [(true, 50), (false, 25)] {
        for d in low..=100u8 {
            let t = cooling::table_a(Want::Flat(d), pump, low);
            let points: Vec<_> = variant_a::TEMPS.into_iter().zip(t).collect();
            check(&points, d, 60);
        }
    }
}

#[test]
fn an_a_coolers_shown_duty_follows_its_table_when_the_liquid_is_warm() {
    let (mut d, io) = open(0x170E);
    d.set_fan("pump", FanSet::Duty(60.0)).unwrap();
    d.set_fan("fan", FanSet::Duty(70.0)).unwrap();
    for (liquid, pump, fan) in [(45, 60.0, 70.0), (46, 63.0, 72.0), (54, 84.0, 88.0)] {
        let mut status = a_status([6, 0, 0, 2]);
        status[1] = liquid;
        io.push_reply(status);
        let r = d.fan_readings();
        assert_eq!((r[0].duty, r[1].duty), (Some(pump), Some(fan)), "{liquid} °C");
    }
    // The table goes out for a new duty only, however warm the liquid is.
    io.clear();
    d.set_fan("pump", FanSet::Duty(60.0)).unwrap();
    assert!(io.writes().is_empty());
}

#[test]
fn golden_9_a_kraken_2023_fan_handed_back_gets_the_sloped_table() {
    let (mut d, io) = open(0x300E);
    io.clear();
    d.set_fan("fan", FanSet::Hardware).unwrap();
    d.set_fan("fan", FanSet::Release).unwrap();
    assert_eq!(messages(&io), vec![golden(G9)]);
}

#[test]
fn golden_10_an_x63_pump_handed_back_gets_the_sloped_table() {
    let (mut d, io) = open(0x2007);
    io.clear();
    d.set_fan("pump", FanSet::Hardware).unwrap();
    assert_eq!(messages(&io), vec![golden(G10)]);
    // A Z cooler's fan table has the same form, with channel 02.
    let mut fan = golden(G10);
    fan[1] = 0x02;
    let duties: [u8; 40] = fan[4..44].try_into().unwrap();
    assert_eq!(
        variant_b::table(Variant::Bz, variant_b::FAN, &duties).to_vec(),
        fan
    );
    assert!(open_gate(0x3008).check(&msg64(&fan)).is_ok());
}

#[test]
fn golden_11_and_12_an_x63_ring() {
    let acc = variant_de::parse_accessories(&golden(G11)).unwrap();
    assert_eq!(acc.len(), 3);
    assert_eq!(acc[0], [0x0B, 0x0B, 0, 0, 0, 0]);
    assert_eq!(acc[1][0], 0x10);
    assert_eq!(acc[2][0], 0x11);

    let (mut d, io) = open_with(0x2007, &[firmware_reply([2, 1, 0]), golden(G11)]);
    let names: Vec<(&str, usize)> = d
        .zones()
        .iter()
        .map(|z| (z.name.as_str(), z.led_count))
        .collect();
    assert_eq!(
        names,
        [
            ("RGB connector, Aer RGB 2 120 mm 1", 8),
            ("RGB connector, Aer RGB 2 120 mm 2", 8),
            ("Ring", 8),
            ("Logo", 1),
        ]
    );
    let ring = grb(&golden(G12_COLOURS)[4..28]);
    let mut frame = vec![Rgb::new(1, 2, 3); 16];
    frame.extend(&ring);
    frame.push(Rgb::WHITE);
    io.clear();
    d.write_frame(&frame).unwrap();
    let m = messages(&io);
    // The connector (two messages), the ring, the logo: one colour message each.
    assert_eq!(m.len(), 6);
    assert_eq!(m[2], golden(G12_COLOURS));
    assert_eq!(m[3], golden(G12_APPLY));
    assert_eq!(m[0][2], 0x01);
    assert_eq!(m[4][2], 0x04);
}

#[test]
fn golden_13_and_14_a_hue_2() {
    let acc = variant_de::parse_accessories(&golden(G13)).unwrap();
    assert_eq!(
        acc,
        vec![
            [0x04, 0x04, 0, 0, 0, 0],
            [0; 6],
            [0x13, 0x13, 0, 0, 0, 0],
            [0x0C, 0x0B, 0, 0, 0, 0]
        ]
    );
    let first = golden(G14_FIRST);
    let second = golden(G14_SECOND);
    let mut colours = grb(&first[4..]);
    colours.extend(grb(&second[4..16]));
    assert_eq!(colours.len(), 24);
    let msgs: Vec<Vec<u8>> = variant_de::frame(0x04, &colours)
        .iter()
        .map(|m| m.to_vec())
        .collect();
    assert_eq!(msgs, vec![first.clone(), second.clone(), golden(G14_APPLY)]);

    // On a HUE 2 with 24 LEDs on its third channel.
    let (mut d, io) = open_with(
        0x2001,
        &[golden(G2), accessories_reply(&[&[], &[], &[0x1D], &[]])],
    );
    assert_eq!(d.total_leds(), 24);
    io.clear();
    d.write_frame(&colours).unwrap();
    assert_eq!(messages(&io), vec![first, second, golden(G14_APPLY)]);
}

#[test]
fn golden_15_to_18_d_cooling_starts_with_interval_detection_then_the_duty() {
    assert_eq!(variant_de::interval(Variant::D).to_vec(), golden(G15));
    assert_eq!(variant_de::detection().to_vec(), golden(G16));
    assert_eq!(
        variant_de::parse_detection(&golden(G17)),
        Some([2, 1, 0, 0, 0, 0, 0, 0])
    );
    assert_eq!(variant_de::duty(1, 40).to_vec(), golden(G18));

    let (mut d, io) = open(0x2006);
    io.clear();
    io.push_reply(golden(G17));
    d.set_fan("fan2", FanSet::Duty(40.0)).unwrap();
    assert_eq!(messages(&io), vec![golden(G15), golden(G16), golden(G18)]);
    // Fan 3 is empty, as detection found.
    let channels = d.fan_channels();
    assert_eq!(
        channels.iter().map(|c| c.fans).collect::<Vec<_>>(),
        [1, 1, 0]
    );
}

/// A detection that answers after the driver stopped waiting: it reset every duty, so
/// they go out again with the next round, though none changed. The E as the D.
#[test]
fn a_late_detection_sends_the_duties_again() {
    for (pid, fan) in [(0x2006, "fan2"), (0x2015, "fan2")] {
        let (mut d, io) = open(pid);
        io.clear();
        d.set_fan(fan, FanSet::Duty(40.0)).unwrap();
        assert_eq!(messages(&io).last(), Some(&variant_de::duty(1, 40).to_vec()), "{pid:04x}");
        io.clear();
        io.push_reply(detection_reply(&[2, 2, 2]));
        d.fan_readings();
        assert_eq!(messages(&io), vec![variant_de::duty(1, 40).to_vec()], "{pid:04x}");
        io.clear();
        d.fan_readings();
        assert!(messages(&io).is_empty(), "{pid:04x}: once");
    }
}

#[test]
fn golden_19_d_speeds() {
    let s = variant_de::parse_speeds(&golden(G19)).unwrap();
    assert_eq!(s.types[..3], [2, 1, 0]);
    assert_eq!(s.rpm[..3], [1104, 788, 0]);
    assert_eq!(s.duty[..3], [50, 40, 40]);

    let (mut d, io) = open(0x2006);
    io.push_reply(golden(G17));
    d.set_fan("fan1", FanSet::Duty(50.0)).unwrap();
    io.push_reply(golden(G19));
    let r = d.fan_readings();
    assert_eq!(r[0], FanReading::new("fan1", Some(1104), Some(50.0)));
    assert_eq!(r[1], FanReading::new("fan2", Some(788), Some(40.0)));
}

#[test]
fn golden_20_h1_v2_status() {
    let s = variant_de::parse_case_status(&golden(G20)).unwrap();
    assert_eq!(
        (s.pump_rpm, s.modes, s.rpm, s.duty),
        (2100, [2, 2], [900, 1100], [35, 50])
    );

    let (mut d, io) = open(0x2015);
    io.push_reply(golden(G20));
    assert_eq!(
        d.fan_readings(),
        vec![
            FanReading::new("fan1", Some(900), Some(35.0)),
            FanReading::new("fan2", Some(1100), Some(50.0)),
        ]
    );
    let pump: Vec<_> = d
        .sensor_readings()
        .into_iter()
        .filter(|s| s.label == "Pump")
        .collect();
    assert_eq!(pump.len(), 1);
    assert_eq!((pump[0].kind, pump[0].value), (SensorKind::Fan, 2100.0));
}

#[test]
fn golden_21_22_and_24_c_start_duty_and_status() {
    assert_eq!(variant_c::START[0].to_vec(), golden(G21_DETECT));
    assert_eq!(variant_c::START[1].to_vec(), golden(G21_REPORTS));
    assert_eq!(variant_c::duty(2, 70).to_vec(), golden(G22));
    let s = variant_c::parse_status(&golden(G24)).unwrap();
    assert_eq!(
        (s.channel, s.mode, s.rpm),
        (1, variant_c::FanMode::Pwm, 1200)
    );
    assert!((s.volts - 12.05).abs() < 1e-4 && (s.amps - 0.13).abs() < 1e-4);
    assert_eq!(
        (s.firmware, s.strand, s.count),
        ([1, 0, 0, 7], variant_c::Strand::AerRgb, 3)
    );

    let (mut d, io) = open_with(0x1714, &[golden(G24)]);
    assert_eq!(io.writes()[..2], [golden(G21_DETECT), golden(G21_REPORTS)]);
    assert_eq!(d.info.firmware.as_deref(), Some("1.7"));
    assert_eq!(d.total_leds(), 24, "three Aer RGB fans");
    io.clear();
    d.set_fan("fan3", FanSet::Duty(70.0)).unwrap();
    assert_eq!(io.writes(), vec![golden(G22)]);
    // Its readings: channel 2 (from 1), with its voltage and current.
    io.push_reply(golden(G24));
    assert_eq!(
        d.fan_readings()[1],
        FanReading::new("fan2", Some(1200), None)
    );
    let sensors = d.sensor_readings();
    let volts = sensors.iter().find(|s| s.label == "Fan 2 voltage").unwrap();
    assert!((volts.value - 12.05).abs() < 1e-4);
    assert!(
        sensors
            .iter()
            .any(|s| s.label == "Fan 2 current" && (s.value - 0.13).abs() < 1e-4)
    );
}

#[test]
fn golden_23_c_frame_of_thirty_leds() {
    let first = golden(G23_FIRST);
    let second = golden(G23_SECOND);
    let mut colours = grb(&first[5..62]);
    colours.extend(grb(&second[1..34]));
    assert_eq!(colours.len(), 30);
    let [a, b] = variant_c::frame(&colours);
    assert_eq!((a.to_vec(), b.to_vec()), (first.clone(), second.clone()));

    // A Smart Device V1 with three HUE+ strips.
    let (mut d, io) = open_with(0x1714, &[c_status(0, 2, 0x00, 3)]);
    assert_eq!(d.total_leds(), 30);
    io.clear();
    d.write_frame(&colours).unwrap();
    assert_eq!(io.writes(), vec![first, second]);
}

#[test]
fn golden_25_an_x62_frame() {
    let g = golden(G25);
    let logo = grb(&g[5..8])[0];
    let ring = rgb(&g[8..32]);
    assert_eq!(
        variant_a::frame(logo, &ring.clone().try_into().unwrap()).to_vec(),
        g
    );
    let (mut d, io) = open(0x170E);
    let mut frame = vec![logo];
    frame.extend(&ring);
    io.clear();
    d.write_frame(&frame).unwrap();
    assert_eq!(io.writes(), vec![g]);
}

#[test]
fn golden_26_an_a_pump_table_at_a_fixed_60() {
    let (mut d, io) = open(0x170E);
    io.clear();
    d.set_fan("pump", FanSet::Duty(60.0)).unwrap();
    d.set_fan("fan", FanSet::Duty(60.0)).unwrap();
    let w = io.writes();
    assert_eq!(w.len(), 72, "both tables, 36 points each");
    assert_eq!(w[0], golden(G26_FIRST));
    // The 31st point is at 50 °C, where Candela's table has risen to 74 %.
    let mut at_50 = golden(G26_31ST);
    at_50[4] = 74;
    assert_eq!(w[30], at_50);
    assert_eq!(w[35], golden(G26_LAST));
    for (i, fan) in w[36..].iter().enumerate() {
        let mut expected = w[i].clone();
        expected[2] = 0x80 + i as u8;
        assert_eq!(fan, &expected, "the fan table is the same with 80 + i");
    }
}

#[test]
fn golden_27_an_a_status() {
    let s = variant_a::parse_status(&golden(G27)).unwrap();
    assert_eq!((s.liquid, s.fan_rpm, s.pump_rpm), (30.5, 850, 2700));
    assert_eq!(variant_a::firmware_text(s.firmware), "6.2");
    assert_eq!(variant_a::firmware_text([4, 0, 3, 1]), "4.3.1");

    let (mut d, _) = open_with(0x170E, &[golden(G27)]);
    assert_eq!(d.info.firmware.as_deref(), Some("6.2"));
    // The readings of the status read at open.
    assert_eq!(
        d.fan_readings(),
        vec![
            FanReading::new("pump", Some(2700), None),
            FanReading::new("fan", Some(850), None),
        ]
    );
    assert_eq!(d.sensor_readings()[0].value, 30.5);
}

#[test]
fn golden_28_screen_information() {
    assert_eq!(variant_b::screen_request().to_vec(), golden(G28_REQUEST));
    let s = variant_b::parse_screen(&golden(G28_REPLY)).unwrap();
    assert_eq!(
        (s.width, s.height, s.brightness, s.rotation),
        (320, 320, 70, 1)
    );
    let (d, io) = open_with(
        0x3008,
        &[
            firmware_reply([1, 0, 0]),
            accessories_reply(&[&[]]),
            golden(G28_REPLY),
        ],
    );
    assert!(messages(&io).contains(&golden(G28_REQUEST)));
    assert!(
        d.notes
            .iter()
            .any(|n| n.contains("320 × 320 screen is a device of its own"))
    );
    // The others get no screen request.
    for pid in [0x2007, 0x2014] {
        let (_, io) = open(pid);
        assert!(!messages(&io).iter().any(|m| m[..2] == [0x30, 0x01]));
    }
}

// ---- Section 11: every row refused ----

#[test]
fn section_11_screen_commands_other_than_the_information_read() {
    for pid in [0x3008, 0x300E, 0x300C, 0x3012, 0x3014] {
        let mut g = open_gate(pid);
        assert!(
            g.check(&msg64(&[0x30, 0x01])).is_ok(),
            "the information read"
        );
        for head in [
            &[0x30, 0x02, 0x01, 0x46, 0x00, 0x00, 0x01, 0x01][..],
            &[0x30, 0x04],
            &[0x32, 0x01],
            &[0x32, 0x02],
            &[0x36, 0x01],
            &[0x36, 0x02],
            &[0x36, 0x03],
            &[0x38, 0x01, 0x02, 0x00],
            &[0x38, 0x01, 0x04, 0x01],
            &[0x38, 0x01, 0x05, 0x00],
        ] {
            assert!(g.check(&msg64(head)).is_err(), "{pid:04x} took {head:02X?}");
        }
    }
}

#[test]
fn section_11_a_animations_direct_duty_and_other_reports() {
    for pid in [0x170E, 0x1715] {
        let mut g = open_gate(pid);
        let ok = variant_a::frame(Rgb::WHITE, &[Rgb::WHITE; 8]);
        assert!(g.check(&ok).is_ok());
        for mode in 1..=255u8 {
            let mut r = ok;
            r[3] = mode;
            assert!(g.check(&r).is_err(), "mode {mode:02X}");
        }
        for target in [0x08, 0x10, 0x09, 0x0A, 0x11, 0x12, 0x18, 0x01, 0x02] {
            let mut r = ok;
            r[2] = target;
            assert!(g.check(&r).is_err(), "target {target:02X}");
        }
        for step in [0x00, 0x01, 0x03, 0x04, 0x0A, 0x22, 0x42, 0x62, 0xE2] {
            let mut r = ok;
            r[4] = step;
            assert!(g.check(&r).is_err(), "byte 4 {step:02X}");
        }
        for duty in 0..=100u8 {
            assert!(g.check(&report65(&[0x02, 0x4D, 0x00, 0x00, duty])).is_err());
            assert!(g.check(&report65(&[0x02, 0x4D, 0x40, 0x00, duty])).is_err());
        }
        for id in [0x01, 0x03, 0x10, 0xF0] {
            let mut r = ok;
            r[0] = id;
            assert!(g.check(&r).is_err(), "report {id:02X}");
            assert!(g.check(&[id, 0x00]).is_err());
            let mut long = vec![0u8; 65];
            long[0] = id;
            assert!(g.check(&long).is_err());
        }
    }
}

#[test]
fn section_11_c_animations() {
    let mut g = open_gate(0x1714);
    let [first, second] = variant_c::frame(&[Rgb::WHITE; 40]);
    assert!(g.check(&first).is_ok() && g.check(&second).is_ok());
    for (at, values) in [
        (2, &[0x01, 0x02, 0x03, 0x04, 0x0A, 0xFF][..]),
        (3, &[0x08, 0x10, 0x18, 0x01]),
        (4, &[0x00, 0x22, 0x42, 0x62, 0xE2, 0x01, 0x03]),
    ] {
        for &v in values {
            let mut r = first;
            r[at] = v;
            assert!(g.check(&r).is_err(), "byte {at} = {v:02X}");
            // Nor a second half without an allowed first.
            assert!(g.check(&second).is_err());
        }
    }
}

#[test]
fn section_11_b_and_d_effects_animations_and_apply_modes() {
    // The Kraken 2024 Elite takes the per-LED messages only in whole sets, between its
    // screen's frames (part 2, question 31): see
    // `part_2_section_11_the_2024_elite_takes_hue_2_sets_slowly_and_never_26_14`.
    for pid in [
        0x2007, 0x2014, 0x3008, 0x2001, 0x2002, 0x2006, 0x2011, 0x2019, 0x201F, 0x2020, 0x2012,
        0x2021,
    ] {
        let mut g = open_gate(pid);
        assert!(
            g.check(&msg64(&variant_de::apply(0x01))).is_ok(),
            "{pid:04x}"
        );
        for head in [
            &[0x28, 0x03, 0x01, 0x01][..],
            &[0x28, 0x03, 0x02],
            &[0x2A, 0x04, 0x01, 0x01],
            &[0x2A, 0x04, 0x07, 0x07],
            &[0x22, 0x20, 0x01, 0x00],
            &[0x22, 0x20, 0x01, 0x03],
            &[0x22, 0x03, 0x01, 0x08],
        ] {
            assert!(g.check(&msg64(head)).is_err(), "{pid:04x} took {head:02X?}");
        }
        for mode in (0..=255u8).filter(|&m| m != 0x01) {
            let mut apply = variant_de::apply(0x01);
            apply[4] = mode;
            assert!(g.check(&msg64(&apply)).is_err(), "apply mode {mode:02X}");
        }
    }
}

#[test]
fn section_11_effects_fixed_colours_and_every_size_but_the_right_one() {
    // Part 2 lets `26 14` through on the 2024 Plus and 512-byte reports on Windows to
    // the models that have them; `26 04`, `26 06` and `2A 04` never.
    for pid in [0x3014, 0x3012, 0x2022, 0x2001, 0x3008] {
        let long = model(pid).long;
        for windows in [false, true] {
            let full = long && windows;
            let size = if full { 512 } else { 64 };
            let mut g = Gate::on(*model(pid), windows);
            for head in [
                &[0x26, 0x04, 0x01, 0x00][..],
                &[0x26, 0x06, 0x01, 0x00],
                &[0x26, 0x04, 0x01, 0x01],
                &[0x2A, 0x04, 0x01, 0x01],
                &[0x2A, 0x04, 0x01, 0x00],
            ] {
                for len in [64, 512] {
                    assert!(
                        g.check(&padded(head, len)).is_err(),
                        "{pid:04x} took {head:02X?}"
                    );
                }
            }
            for len in [512, 513, 1024, 63, 65, 76, 128] {
                if len == size {
                    continue;
                }
                let mut wrong = vec![0u8; len];
                wrong[..2].copy_from_slice(&[0x10, 0x01]);
                assert!(g.check(&wrong).is_err(), "{pid:04x}: {len} bytes");
            }
            // Nor with a report id 00 in front of the command.
            let mut behind_00 = vec![0u8];
            behind_00.extend(padded(&[0x10, 0x01], size));
            assert!(g.check(&behind_00).is_err());
            behind_00.truncate(size);
            assert!(g.check(&behind_00).is_err());
            // A request at its right size goes, and nothing after the message.
            let request = if model(pid).variant == Variant::H {
                [0x10, 0x02]
            } else {
                [0x10, 0x01]
            };
            assert!(g.check(&padded(&request, size)).is_ok(), "{pid:04x}");
            if full {
                let mut tail = padded(&request, size);
                tail[64] = 0x01;
                assert!(g.check(&tail).is_err(), "a byte after the message");
            }
        }
    }
}

#[test]
fn section_11_the_hub_messages_on_the_d_controllers() {
    for m in MODELS.iter().filter(|m| m.variant == Variant::D) {
        let mut g = open_gate(m.pid);
        for head in [
            &[0x60, 0x02, 0x01, 0xE8, 0x01, 0x01, 0xE8, 0x01][..],
            &[0x66, 0x01],
            &[0x10, 0x02],
            &[0x26, 0x04, 0x01, 0x00],
            &[0x26, 0x06, 0x01, 0x00],
            &[0x2A, 0x04, 0x01, 0x01],
            &[0x62, 0x01, 0x1F, 0x28, 0x28, 0x28, 0x28, 0x28],
            &[0x62, 0x01, 0x10, 0x00, 0x00, 0x00, 0x00, 0x28],
            &[0x62, 0x01, 0x01, 0x28, 0x28],
        ] {
            assert!(
                g.check(&msg64(head)).is_err(),
                "{:04x} took {head:02X?}",
                m.pid
            );
        }
    }
}

#[test]
fn section_11_nothing_outside_section_6_goes_out() {
    // Every two-byte head with nothing after it: only the plain requests of
    // section 6 that carry nothing else pass, and only on the models that use them.
    for m in MODELS {
        let mut g = Gate::on(*m, false);
        g.allow_tables();
        if m.variant == Variant::A || m.variant == Variant::C {
            for id in 0..=255u8 {
                for command in 0..=255u8 {
                    assert!(
                        g.check(&report65(&[id, command])).is_err(),
                        "{:04x}: {id:02X} {command:02X}",
                        m.pid
                    );
                }
            }
            for a in 0..=255u8 {
                for b in 0..=255u8 {
                    let allowed = m.variant == Variant::C && a == 0x01 && matches!(b, 0x5C | 0x5D);
                    assert_eq!(
                        g.check(&[a, b]).is_ok(),
                        allowed,
                        "{:04x}: {a:02X} {b:02X}",
                        m.pid
                    );
                }
            }
            continue;
        }
        let hub = m.variant == Variant::H;
        let fans = matches!(m.variant, Variant::D | Variant::E) && m.cooling.fans() > 0;
        let mut windows = Gate::on(*m, true);
        windows.allow_tables();
        for a in 0..=255u8 {
            for b in 0..=255u8 {
                let allowed = match (a, b) {
                    (0x10, 0x01) => !hub,
                    // Part 2: the hubs' firmware read and accessory read.
                    (0x10, 0x02) => hub,
                    (0x20, 0x03) => hub || m.lighting.asks_accessories(),
                    (0x70, 0x01) => m.variant.kraken_b(),
                    (0x74, 0x01) => m.variant.asks_status(),
                    (0x30, 0x01) => m.screen.is_some(),
                    (0x60, 0x03) => fans,
                    _ => false,
                };
                assert_eq!(
                    g.check(&padded(&[a, b], if m.whole_reports(false) { 512 } else { 64 }))
                        .is_ok(),
                    allowed,
                    "{:04x}: {a:02X} {b:02X}",
                    m.pid
                );
                // On Windows the same, in the 512-byte report where the model has one.
                let size = if m.long { 512 } else { 64 };
                assert_eq!(
                    windows.check(&padded(&[a, b], size)).is_ok(),
                    allowed,
                    "{:04x} on Windows: {a:02X} {b:02X}",
                    m.pid
                );
            }
        }
    }
}

#[test]
fn section_11_the_ids_of_section_2_4_get_nothing() {
    // Covered for every message above; here every model's own messages too.
    for (_, pid) in never_ids() {
        for like in MODELS {
            let mut g = Gate::new(Model { pid, ..*like });
            g.allow_tables();
            assert!(g.check(&msg64(&[0x10, 0x01])).is_err());
            assert!(
                g.check(&variant_a::frame(Rgb::WHITE, &[Rgb::WHITE; 8]))
                    .is_err()
            );
            assert!(g.check(&variant_c::START[0]).is_err());
        }
    }
}

/// Section 11, third check: on the Krakens whose screens Candela streams, a duty table
/// goes out only while the driver holds the unit's frame lock, so never while frame
/// data is on its way; elsewhere it needs none.
#[test]
fn section_11_third_check_a_streamed_krakens_table_goes_only_between_frames() {
    assert_eq!(frames::STREAMED, [0x300E, 0x300C, 0x3012, 0x3014]);
    for pid in [0x2007, 0x3008, 0x300E, 0x300C, 0x3012, 0x3014] {
        let m = model(pid);
        for windows in [false, true] {
            let size = if m.whole_reports(windows) { 512 } else { 64 };
            let mut g = Gate::on(*m, windows);
            let mut duties = [60u8; 40];
            duties[39] = 100;
            let table = padded(&variant_b::table(m.variant, variant_b::PUMP, &duties), size);
            let streamed = frames::STREAMED.contains(&pid);
            assert_eq!(g.check(&table).is_ok(), !streamed, "{pid:04x}");
            g.between_frames(true);
            assert!(g.check(&table).is_ok(), "{pid:04x}");
            g.between_frames(false);
            assert_eq!(g.check(&table).is_ok(), !streamed, "{pid:04x}");
            // Status requests go at any time: a lost one only times out.
            if m.variant.asks_status() {
                assert!(g.check(&padded(&variant_b::status_request(), size)).is_ok());
            }
        }
    }
}

/// Question 28: on the Krakens whose screens Candela streams, a duty table waits
/// while the screen's frame data goes out, at most a frame's time, and otherwise goes
/// with a later set; a release waits as long as a frame can hold the lock, and says
/// so if it still can't go. Changed in the review of the third check: a set whose
/// table the frame data kept back returned Ok, as if the cooler had it; now it is an
/// error (the service's next set tries again), and the misses in a row are counted.
/// Elsewhere nothing waits.
#[test]
fn a_streamed_krakens_table_waits_for_its_screens_frame_data() {
    let tables = |io: &MockIo| messages(io).iter().filter(|m| m[..2] == [0x72, 0x01]).count();
    for pid in frames::STREAMED {
        let (mut d, io) = open(pid);
        let lock = frame_lock(&d.unit);
        // The screen keeps it longer than a frame: nothing goes, and the set says so.
        let held = lock.lock().unwrap();
        io.clear();
        for missed in 1..=3 {
            let started = Instant::now();
            let e = d.set_fan("pump", FanSet::Duty(60.0)).unwrap_err();
            assert!(e.to_string().contains("kept the duty table from going out"), "{e}");
            assert!(started.elapsed() >= FRAME_WAIT, "{pid:04x}");
            assert_eq!(d.tables[PUMP].missed, missed, "{pid:04x}");
        }
        assert_eq!(tables(&io), 0, "{pid:04x}");
        assert!(d.tables[PUMP].sent.is_none(), "{pid:04x}");
        // The table that waits can't go with a release either: the cooler keeps what
        // it had. Once only, as it waits MUST_GO_WAIT.
        if pid == KRAKEN_2024_PLUS {
            let started = Instant::now();
            let e = d.set_fan("pump", FanSet::Release).unwrap_err();
            assert!(e.to_string().contains("kept the duty table from going out"), "{e}");
            assert!(started.elapsed() >= MUST_GO_WAIT);
            assert_eq!(tables(&io), 0, "{pid:04x}");
        }
        // Once the frame data is out, the next set sends it.
        drop(held);
        d.set_fan("pump", FanSet::Duty(60.0)).unwrap();
        assert_eq!(tables(&io), 1, "{pid:04x}");
        assert_eq!(d.tables[PUMP].missed, 0, "{pid:04x}");
        // A frame shorter than FRAME_WAIT: the table waits for it, then goes. The
        // screen lets go as soon as the table asks for its turn. On a machine so
        // busy that the screen's thread doesn't get to run within FRAME_WAIT, the
        // set says that the table didn't go (as above), and the next one sends it.
        let (tx, rx) = std::sync::mpsc::channel();
        let screen = {
            let (lock, unit) = (lock.clone(), d.unit.clone());
            std::thread::spawn(move || {
                let _frame = lock.lock().unwrap();
                tx.send(()).unwrap();
                while !frames::table_asked(&unit) {
                    std::thread::sleep(Duration::from_millis(1));
                }
            })
        };
        rx.recv().unwrap();
        let mut missed = 0;
        while let Err(e) = d.set_fan("pump", FanSet::Duty(90.0)) {
            assert!(e.to_string().contains("kept the duty table from going out"), "{e}");
            missed += 1;
            assert!(missed < 50, "{pid:04x}: the screen never let the table go");
        }
        assert_eq!(tables(&io), 2, "{pid:04x}");
        assert_eq!(d.tables[PUMP].missed, 0, "{pid:04x}");
        screen.join().unwrap();
    }
    // The Z53 and the X53: their screens' frames (or none) hold nothing up. The table
    // goes while the lock is held, so nothing waited for it.
    for pid in [0x3008, 0x2007] {
        let (mut d, io) = open(pid);
        let lock = frame_lock(&d.unit);
        let _held = lock.lock().unwrap();
        io.clear();
        d.set_fan("pump", FanSet::Duty(60.0)).unwrap();
        assert_eq!(tables(&io), 1, "{pid:04x}");
    }
}

/// Review of the third check (question 28): a duty table asks the screen to let it
/// go first ([`table_waiting`]), so a screen that takes the lock again as soon as it
/// let it go doesn't keep the tables out. Its frames take 10 ms, a tenth of
/// [`FRAME_WAIT`].
#[test]
fn a_table_gets_through_a_screen_that_takes_the_lock_again_at_once() {
    let tables = |io: &MockIo| messages(io).iter().filter(|m| m[..2] == [0x72, 0x01]).count();
    let (mut d, io) = open(0x300E);
    let unit = d.unit.clone();
    let streaming = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let screen = {
        let (unit, streaming) = (unit.clone(), streaming.clone());
        std::thread::spawn(move || {
            while streaming.load(std::sync::atomic::Ordering::Relaxed) {
                let_tables_through(&unit);
                let lock = frame_lock(&unit);
                let _frame = lock.lock().unwrap();
                std::thread::sleep(Duration::from_millis(10));
                frame_ended(&unit);
            }
        })
    };
    while last_frame_end(&unit).is_none() {
        std::thread::sleep(Duration::from_millis(1));
    }
    io.clear();
    for duty in [40.0, 60.0, 80.0] {
        d.set_fan("pump", FanSet::Duty(duty)).unwrap();
    }
    streaming.store(false, std::sync::atomic::Ordering::Relaxed);
    screen.join().unwrap();
    assert_eq!(tables(&io), 3);
    assert_eq!(d.tables[PUMP].missed, 0);
}

/// Review of the third check: a table that must go out (full speed, a hand-back)
/// waits as long as a frame can hold the lock ([`MUST_GO_WAIT`]), so it gets out
/// behind a long frame, which a table that may wait ([`FRAME_WAIT`]) doesn't. The
/// frame holds the lock half a second: five times FRAME_WAIT, a fifth of
/// MUST_GO_WAIT.
#[test]
fn a_table_that_must_go_waits_behind_a_long_frame() {
    const LONG: Duration = Duration::from_millis(500);
    let tables = |io: &MockIo| messages(io).iter().filter(|m| m[..2] == [0x72, 0x01]).count();
    // Holds `unit`'s lock for LONG; gives when it took it.
    let long_frame = |unit: String| {
        let (tx, rx) = std::sync::mpsc::channel();
        let screen = std::thread::spawn(move || {
            let lock = frame_lock(&unit);
            let _frame = lock.lock().unwrap();
            tx.send(Instant::now()).unwrap();
            std::thread::sleep(LONG);
        });
        (screen, rx.recv().unwrap())
    };
    // Full speed.
    let (mut d, io) = open(0x3012);
    io.clear();
    let (screen, taken) = long_frame(d.unit.clone());
    d.set_fan("pump", FanSet::Duty(100.0)).unwrap();
    assert!(taken.elapsed() >= LONG, "it went after the frame");
    assert_eq!(tables(&io), 1);
    screen.join().unwrap();
    // A hand-back of a table the frame data kept back.
    let (mut d, io) = open(0x300E);
    let lock = frame_lock(&d.unit);
    let held = lock.lock().unwrap();
    io.clear();
    assert!(d.set_fan("pump", FanSet::Duty(60.0)).is_err());
    drop(held);
    let (screen, taken) = long_frame(d.unit.clone());
    d.set_fan("pump", FanSet::Release).unwrap();
    assert!(taken.elapsed() >= LONG, "it went after the frame");
    assert_eq!(tables(&io), 1);
    assert_eq!(d.tables[PUMP].want, None);
    screen.join().unwrap();
}

/// Review of the third check: a table a wake has to leave for later, as the screen's
/// frame data keeps it back, isn't taken as sent: it stays owed, and the next flush
/// sends it, also on a channel Candela let go (7.6).
#[test]
fn a_table_a_wake_leaves_for_later_goes_out_with_the_next_flush() {
    let tables = |io: &MockIo| messages(io).iter().filter(|m| m[..2] == [0x72, 0x01]).count();
    let (mut d, io) = open(0x300E);
    d.set_fan("pump", FanSet::Duty(60.0)).unwrap();
    d.set_fan("pump", FanSet::Release).unwrap();
    d.stop().unwrap();
    let lock = frame_lock(&d.unit);
    let held = lock.lock().unwrap();
    io.clear();
    d.start().unwrap();
    assert_eq!(tables(&io), 0);
    assert_eq!(d.tables[PUMP].owed, Some(Want::Flat(60)));
    assert_eq!(d.tables[PUMP].pacer.has(), None);
    drop(held);
    d.fan_readings();
    assert_eq!(tables(&io), 1);
    assert_eq!(d.tables[PUMP].owed, None);
    assert_eq!(d.tables[PUMP].pacer.has(), Some(Want::Flat(60)));
    // Sent: nothing more.
    io.clear();
    d.fan_readings();
    assert_eq!(tables(&io), 0);
}

/// Section 11, third check: C's start reports are `5C` and `5D` alone (LHM's `59`
/// never goes out).
#[test]
fn section_11_third_check_c_starts_with_5c_and_5d_only() {
    for pid in [0x1714, 0x1711] {
        let mut g = open_gate(pid);
        assert!(g.check(&[0x01, 0x5C]).is_ok() && g.check(&[0x01, 0x5D]).is_ok());
        assert!(g.check(&[0x01, 0x59]).is_err(), "{pid:04x}");
        assert!(g.check(&report65(&[0x01, 0x59])).is_err());
    }
}

/// Question 30: the H1 V2's update interval is code 01, as LC sends it; the D
/// controllers keep code 03, from their kernel driver.
#[test]
fn the_h1_v2_gets_interval_code_01_and_d_code_03() {
    let e = padded(&[0x60, 0x02, 0x01, 0xE8, 0x01, 0x01, 0xE8, 0x01], 64);
    assert_eq!(variant_de::interval(Variant::E).to_vec(), e);
    assert_eq!(variant_de::interval(Variant::D).to_vec(), golden(G15));
    let mut g = open_gate(0x2015);
    assert!(g.check(&e).is_ok());
    assert!(g.check(&golden(G15)).is_err());
    let mut g = open_gate(0x2006);
    assert!(g.check(&golden(G15)).is_ok());
    assert!(g.check(&e).is_err());
    let (mut d, io) = open(0x2015);
    io.clear();
    io.push_reply(detection_reply(&[2, 2]));
    d.set_fan("fan1", FanSet::Duty(40.0)).unwrap();
    assert_eq!(messages(&io)[..2], [e, golden(G16)]);
}

// ---- Section 8: floors, the hottest point, pacing, 0 % ----

#[test]
fn every_kraken_table_ends_at_full_speed_and_never_goes_below_its_floor() {
    for d in 0..=100u8 {
        for want in [Want::Flat(d), Want::Sloped] {
            for (pump, low) in [(true, 50), (false, 25)] {
                let t = cooling::table_a(want, pump, low);
                assert_eq!(t[35], 100);
                assert!(
                    t.iter().all(|&p| (low..=100).contains(&p)),
                    "{want:?} {t:?}"
                );
            }
            for (pump, low) in [(true, 20), (false, 20), (false, 0)] {
                let t = cooling::table_b(want, pump, low);
                assert_eq!(t[39], 100);
                assert!(
                    t.iter().all(|&p| (low..=100).contains(&p)),
                    "{want:?} {t:?}"
                );
            }
        }
    }
    // Candela's own pump table on A stays at 60 % or more.
    assert!(
        cooling::table_a(Want::Sloped, true, 50)
            .iter()
            .all(|&p| p >= 60)
    );
}

#[test]
fn the_gate_refuses_tables_below_the_floor_or_without_full_speed_at_the_hottest_point() {
    // B pump: the 20 % floor, and 100 % at 59 °C.
    let mut g = Gate::new(*model(0x2007));
    let mut duties = [50u8; 40];
    duties[39] = 100;
    let table = |d: &[u8; 40]| msg64(&variant_b::table(Variant::Bx, variant_b::PUMP, d));
    assert!(g.check(&table(&duties)).is_ok());
    duties[10] = 19;
    assert!(g.check(&table(&duties)).is_err());
    duties[10] = 20;
    assert!(g.check(&table(&duties)).is_ok());
    duties[39] = 99;
    assert!(g.check(&table(&duties)).is_err());
    duties[39] = 101;
    assert!(g.check(&table(&duties)).is_err());
    // No fan table on a cooler without a fan channel.
    let mut fan = [40u8; 40];
    fan[39] = 100;
    assert!(
        g.check(&msg64(&variant_b::table(Variant::Bx, variant_b::FAN, &fan)))
            .is_err()
    );
    // BN fan: 0 % only once the user lets the fans stop; other flags refused. Changed
    // in the third check: the Kraken 2023's tables go only between its screen's
    // frames (question 28), so the gate is told the driver holds the frame lock.
    let mut g = Gate::new(*model(0x300E));
    g.between_frames(true);
    fan[0] = 0;
    let fan_table = msg64(&variant_b::table(Variant::Bn, variant_b::FAN, &fan));
    assert!(g.check(&fan_table).is_err());
    g.let_stop(KRAKEN_FAN, true);
    assert!(g.check(&fan_table).is_ok());
    let mut wrong_flags = fan_table.clone();
    wrong_flags[3] = 0x00;
    assert!(
        g.check(&wrong_flags).is_err(),
        "the BN fan's flags are 01 01"
    );

    // A: nothing before firmware 4 is known; then the floors, 100 % at 60 °C, and
    // a table's points in order.
    let mut g = Gate::new(*model(0x170E));
    let pump = variant_a::Channel::Pump;
    let fan = variant_a::Channel::Fan;
    assert!(g.check(&variant_a::point(pump, 0, 60)).is_err());
    g.allow_tables();
    assert!(g.check(&variant_a::point(pump, 0, 49)).is_err());
    assert!(g.check(&variant_a::point(fan, 0, 24)).is_err());
    assert!(g.check(&variant_a::point(pump, 0, 50)).is_ok());
    assert!(
        g.check(&variant_a::point(pump, 2, 50)).is_err(),
        "point 1 comes first"
    );
    for i in 1..35 {
        assert!(g.check(&variant_a::point(pump, i, 50)).is_ok());
    }
    assert!(g.check(&variant_a::point(pump, 35, 99)).is_err());
    assert!(g.check(&variant_a::point(pump, 35, 100)).is_ok());
    let mut wrong_temp = variant_a::point(fan, 0, 30);
    wrong_temp[3] = 25;
    assert!(g.check(&wrong_temp).is_err());
    assert!(g.check(&variant_a::point(fan, 0, 101)).is_err());
}

#[test]
fn every_table_the_driver_sends_keeps_the_floor_and_ends_at_full_speed() {
    for pid in [0x170E, 0x2007, 0x3008, 0x300E, 0x300C, 0x3012, 0x3014] {
        let (mut d, io) = open(pid);
        io.clear();
        for ch in d.fan_channels() {
            for duty in [0.0, 10.0, 49.0, f32::NAN, 75.0, 140.0] {
                d.set_fan(&ch.id, FanSet::Duty(duty)).unwrap();
                d.set_fan(&ch.id, FanSet::Release).unwrap();
            }
            d.set_fan(&ch.id, FanSet::Hardware).unwrap();
        }
        let floor = if pid == 0x170E { 50 } else { 20 };
        let writes = io.writes();
        assert!(!writes.is_empty(), "{pid:04x}");
        for w in writes {
            if pid == 0x170E {
                let low = if w[2] >= 0xC0 { floor } else { 25 };
                assert!(w[4] >= low && w[4] <= 100);
                if w[2] & 0x3F == 35 {
                    assert_eq!(w[4], 100);
                }
            } else {
                let duties = &w[4..44];
                assert!(duties.iter().all(|&p| p <= 100));
                if w[1] == 0x01 {
                    assert!(
                        duties.iter().all(|&p| p >= floor),
                        "{pid:04x} pump {duties:?}"
                    );
                } else {
                    assert!(
                        duties.iter().all(|&p| p >= 20),
                        "fans stop only when allowed"
                    );
                }
                assert_eq!(duties[39], 100);
            }
        }
    }
}

#[test]
fn the_channels_carry_the_limits_of_section_8() {
    let (a, _) = open(0x170E);
    let ch = a.fan_channels();
    assert_eq!((ch[0].floor, ch[0].min_duty), (Some(50.0), 50.0));
    assert_eq!((ch[1].min_duty, ch[1].can_stop), (25.0, false));
    assert!(ch.iter().all(|c| c.can_hand_back));
    let (bx, _) = open(0x2007);
    let ch = bx.fan_channels();
    assert_eq!(ch.len(), 1, "the X53/X63/X73 has no fan channel");
    assert_eq!(ch[0].floor, Some(20.0));
    let (mut bn, _) = open(0x300E);
    assert_eq!(bn.fan_channels()[1].min_duty, 20.0);
    bn.set_option("fan_may_stop", &json!(true)).unwrap();
    assert_eq!(
        (bn.fan_channels()[1].min_duty, bn.fan_channels()[1].can_stop),
        (0.0, true)
    );
    // The controllers: nothing takes a channel over, so they keep a duty at exit
    // (the hubs too: part 2, section 7.5).
    for pid in [0x1714, 0x1711, 0x2006, 0x2020, 0x2015, 0x2022] {
        let (d, _) = open(pid);
        let ch = d.fan_channels();
        assert_eq!(ch.len(), usize::from(model(pid).cooling.fans()));
        assert!(
            ch.iter()
                .all(|c| !c.can_hand_back && c.floor.is_none() && c.min_duty == 20.0)
        );
    }
    // The Control Hub Lite had 3 of them here; the third check left it unopened (part
    // 2, question 29): it has no model, and nothing goes to it.
    assert!(models::find(0x2029).is_none());
    assert!(models::never_opened(NZXT, 0x2029).is_some());
    // The H1 V2's pump can't be set.
    let (mut h1, io) = open(0x2015);
    assert!(h1.fan_channels().iter().all(|c| c.id != "pump"));
    io.clear();
    assert!(h1.set_fan("pump", FanSet::Duty(100.0)).is_err());
    assert!(io.writes().is_empty());
    // Lighting-only devices have none.
    for pid in [0x1715, 0x2001, 0x2002, 0x2012, 0x2021] {
        let (mut d, io) = open(pid);
        assert!(d.fan_channels().is_empty());
        io.clear();
        assert!(d.set_fan("fan1", FanSet::Duty(50.0)).is_err());
        assert!(d.set_fan("pump", FanSet::Duty(50.0)).is_err());
        assert!(io.writes().is_empty());
    }
}

#[test]
fn tables_are_paced_with_a_deadband_and_a_minimum_gap() {
    let t0 = Instant::now();
    let s = Duration::from_secs;
    let mut p = Pacer::default();
    assert!(p.due(Want::Flat(50), t0), "the first table at once");
    p.wrote(Want::Flat(50), t0);
    assert!(!p.due(Want::Flat(50), t0 + s(10)), "unchanged");
    assert!(!p.due(Want::Flat(51), t0 + s(10)), "inside the deadband");
    assert!(!p.due(Want::Flat(49), t0 + s(10)));
    assert!(!p.due(Want::Flat(55), t0 + s(1)), "too soon");
    assert!(!p.due(Want::Flat(45), t0 + s(2)), "too soon");
    assert!(p.due(Want::Flat(55), t0 + s(3)));
    assert!(p.due(Want::Flat(60), t0), "a rise of 10 at once");
    assert!(p.due(Want::Flat(100), t0), "full speed at once");
    assert!(p.due(Want::Sloped, t0), "handed back at once");
    p.forget();
    assert!(p.due(Want::Flat(50), t0));
}

#[test]
fn a_kraken_gets_a_table_when_the_duty_changes_and_the_held_one_at_release() {
    let (mut d, io) = open(0x300E);
    io.clear();
    let pump = |io: &MockIo| messages(io).iter().filter(|m| m[1] == 0x01).count();
    d.set_fan("pump", FanSet::Duty(50.0)).unwrap();
    assert_eq!(pump(&io), 1);
    d.set_fan("pump", FanSet::Duty(50.0)).unwrap();
    d.set_fan("pump", FanSet::Duty(51.0)).unwrap();
    d.set_fan("pump", FanSet::Duty(55.0)).unwrap();
    assert_eq!(pump(&io), 1, "unchanged, inside the deadband, too soon");
    d.set_fan("pump", FanSet::Duty(65.0)).unwrap();
    assert_eq!(pump(&io), 2, "a rise of 10 or more goes at once");
    d.set_fan("pump", FanSet::Duty(60.0)).unwrap();
    assert_eq!(pump(&io), 2);
    d.set_fan("pump", FanSet::Release).unwrap();
    let m = messages(&io);
    assert_eq!(
        m.len(),
        3,
        "the exit setting that waited goes out at the release"
    );
    assert!(m[2][4..30].iter().all(|&p| p == 60) && m[2][43] == 100);
    // Taken again: the cooler still has that table, so nothing goes out for it;
    // a rise of 10 goes out at once.
    d.set_fan("pump", FanSet::Duty(60.0)).unwrap();
    assert_eq!(messages(&io).len(), 3);
    d.set_fan("pump", FanSet::Duty(75.0)).unwrap();
    assert_eq!(messages(&io).len(), 4);
    // Its reading shows the flat table the cooler runs, released or not.
    d.set_fan("pump", FanSet::Release).unwrap();
    assert_eq!(d.fan_readings()[0].duty, Some(75.0));
}

/// Question 26: a status's duty agrees with a table when it is within 2 points of what
/// the table gives at the liquid's temperature or the degree next to it. Changed in
/// the review of the third check: the degree below counts too, as a duty lags a
/// rising temperature (47.2 °C and 62 %).
#[test]
fn a_status_agrees_with_a_table_within_two_points_at_its_temperature_or_the_next() {
    let duties = cooling::table_b(Want::Flat(60), true, 20);
    assert_eq!(duties[25..28], [60, 63, 66], "45, 46 and 47 °C");
    let sent = Sent::new(duties, Instant::now());
    for (liquid, duty, agrees) in [
        (45.5, 60, true),
        (45.5, 63, true),
        (45.5, 65, true),
        (45.5, 66, false),
        (45.5, 57, false),
        (45.0, 58, true),
        (47.2, 62, true),
        (47.2, 60, false),
        (30.0, 61, true),
        (30.0, 40, false),
        (12.0, 60, true),
        (12.0, 100, false),
        (70.0, 100, true),
        (70.0, 60, false),
    ] {
        assert_eq!(sent.agrees(liquid, duty), agrees, "{duty} % at {liquid} °C");
    }
}

/// Question 26: when two statuses in a row show another duty than the table, it goes
/// out again outside the 3 s pacing, no sooner than 2 s after the last; while the
/// cooler still shows another one, twice as long each time (so a cooler slow to show
/// a new duty isn't flooded). A status that agrees ends it; only statuses that came
/// after the table count (question 27).
#[test]
fn a_table_the_statuses_disagree_with_goes_out_again_slower_each_time() {
    let (mut d, io) = open(0x300E);
    let other = b_status((30, 0), (1500, 40), (900, 40));
    let agrees = b_status((30, 0), (1800, 60), (900, 40));
    let tables = |io: &MockIo| messages(io).iter().filter(|m| m[..2] == [0x72, 0x01]).count();
    // Statuses queued before the table are read before it, and don't count.
    io.push_reply(other.clone());
    io.push_reply(other.clone());
    d.set_fan("pump", FanSet::Duty(60.0)).unwrap();
    assert_eq!(d.tables[PUMP].sent.unwrap().off, 0);
    // As if the table went out `s` seconds earlier.
    let back = |d: &mut Nzxt<MockIo>, s: u64| {
        let sent = d.tables[PUMP].sent.as_mut().unwrap();
        sent.at -= Duration::from_secs(s);
    };
    let heard = |d: &mut Nzxt<MockIo>, io: &MockIo, status: &[u8]| {
        io.push_reply(status.to_vec());
        d.drain().unwrap();
    };
    // One status that disagrees, or two with one that agrees between them: not yet.
    back(&mut d, 2);
    heard(&mut d, &io, &other);
    io.clear();
    d.set_fan("pump", FanSet::Duty(60.0)).unwrap();
    assert_eq!(tables(&io), 0, "one status isn't enough");
    heard(&mut d, &io, &agrees);
    heard(&mut d, &io, &other);
    d.set_fan("pump", FanSet::Duty(60.0)).unwrap();
    assert_eq!(tables(&io), 0, "not two in a row");
    // Two in a row, 2 s after the table: it goes out again, the pacing's 3 s or not.
    heard(&mut d, &io, &other);
    d.set_fan("pump", FanSet::Duty(60.0)).unwrap();
    assert_eq!(tables(&io), 1);
    // Still another duty: not again before 4 s, then 8 s.
    for wait in [4, 8] {
        io.clear();
        heard(&mut d, &io, &other);
        heard(&mut d, &io, &other);
        back(&mut d, wait - 1);
        d.set_fan("pump", FanSet::Duty(60.0)).unwrap();
        assert_eq!(tables(&io), 0, "{wait} s");
        back(&mut d, 1);
        d.set_fan("pump", FanSet::Duty(60.0)).unwrap();
        assert_eq!(tables(&io), 1, "{wait} s");
    }
    // The cooler shows it now: it ends, and the next disagreement waits 2 s again.
    heard(&mut d, &io, &agrees);
    assert_eq!((d.tables[PUMP].sent.unwrap().off, d.tables[PUMP].again), (0, 0));
    io.clear();
    heard(&mut d, &io, &other);
    heard(&mut d, &io, &other);
    back(&mut d, 2);
    d.set_fan("pump", FanSet::Duty(60.0)).unwrap();
    assert_eq!(tables(&io), 1);
    // The fan's table alike, from the fan's duty in the status.
    d.set_fan("fan", FanSet::Duty(50.0)).unwrap();
    let fan_other = b_status((30, 0), (1800, 60), (900, 20));
    io.clear();
    heard(&mut d, &io, &fan_other);
    heard(&mut d, &io, &fan_other);
    d.tables[FAN].sent.as_mut().unwrap().at -= Duration::from_secs(2);
    d.set_fan("fan", FanSet::Duty(50.0)).unwrap();
    assert_eq!(messages(&io).iter().filter(|m| m[..2] == [0x72, 0x02]).count(), 1);
    // A table let go of isn't sent again.
    d.set_fan("pump", FanSet::Release).unwrap();
    heard(&mut d, &io, &other);
    heard(&mut d, &io, &other);
    back(&mut d, 30);
    io.clear();
    d.set_fan("fan", FanSet::Duty(50.0)).unwrap();
    assert_eq!(tables(&io), 0);
}

/// Review of the third check (question 26): the count of resends belongs to one
/// table. Another table starts it afresh, so its first resend comes 2 s after it; the
/// same table goes out again six times at most, until a status agrees with it.
#[test]
fn a_new_table_starts_the_resends_afresh_and_one_goes_out_again_six_times_at_most() {
    let (mut d, io) = open(0x300E);
    let other = b_status((30, 0), (1500, 40), (900, 40));
    let tables = |io: &MockIo| messages(io).iter().filter(|m| m[..2] == [0x72, 0x01]).count();
    // Two statuses that disagree, the last table as if `s` seconds old, and a set of
    // `duty`: the tables that went out.
    let resent = |d: &mut Nzxt<MockIo>, io: &MockIo, duty: f32, s: u64| -> usize {
        io.clear();
        for _ in 0..2 {
            io.push_reply(other.clone());
            d.drain().unwrap();
        }
        d.tables[PUMP].sent.as_mut().unwrap().at -= Duration::from_secs(s);
        d.set_fan("pump", FanSet::Duty(duty)).unwrap();
        tables(io)
    };
    d.set_fan("pump", FanSet::Duty(60.0)).unwrap();
    assert_eq!(resent(&mut d, &io, 60.0, 2), 1);
    assert_eq!(resent(&mut d, &io, 60.0, 4), 1);
    assert_eq!(d.tables[PUMP].again, 2);
    // Another table: the count starts afresh, and its first resend comes after 2 s
    // (not 8 s).
    io.clear();
    d.set_fan("pump", FanSet::Duty(80.0)).unwrap();
    assert_eq!(tables(&io), 1);
    assert_eq!(d.tables[PUMP].again, 0);
    assert_eq!(resent(&mut d, &io, 80.0, 2), 1, "2 s after a new table");
    // Six resends of one table at most, then no more (with one warning).
    for s in [4, 8, 16, 30, 30] {
        assert_eq!(resent(&mut d, &io, 80.0, s), 1, "{s} s");
    }
    assert_eq!(d.tables[PUMP].again, cooling::RESENDS_MAX);
    assert_eq!(resent(&mut d, &io, 80.0, 30), 0, "a seventh");
    // A status that agrees starts the count afresh.
    io.push_reply(b_status((30, 0), (1800, 80), (900, 40)));
    d.drain().unwrap();
    assert_eq!(d.tables[PUMP].again, 0);
    assert_eq!(resent(&mut d, &io, 80.0, 2), 1);
}

/// Question 27: the X53's status comes by itself every 0.5 s; the rescue's read-back
/// takes one that came after the table, never one queued before it.
#[test]
fn the_x53s_read_back_takes_a_status_that_came_after_the_table() {
    let pump = rescue_sets(&[("pump", FanSet::Duty(100.0))]);
    let before = b_status((30, 0), (2000, 60), (0, 0));
    let after = b_status((30, 0), (2800, 100), (0, 0));
    // One from before, then none: it can't be read back, and the old duty doesn't
    // fail the rescue.
    let (mut d, io) = open(0x2007);
    io.push_reply(before.clone());
    assert_eq!(rescued(&d.rescue_fans(&pump)), [("pump", true)]);
    // One from before, then the cooler's next: that one counts.
    let (mut d, io) = answering(0x2007, 0x72, vec![after.clone()]);
    io.push_reply(before.clone());
    assert_eq!(rescued(&d.rescue_fans(&pump)), [("pump", true)]);
    assert_eq!(d.readings.pump, Some((2800, Some(100))));
    // One from before shows the duty asked for, the next still the old one: that
    // fails (it read the old one before the third check).
    let (mut d, io) = answering(0x2007, 0x72, vec![before.clone()]);
    io.push_reply(after.clone());
    let done = d.rescue_fans(&pump);
    assert!(done[0].1.as_ref().unwrap_err().to_string().contains("it reads 60 %"), "{done:?}");
    assert!(d.tables[PUMP].doubted, "its table goes out again with the next try");
}

/// A write that reports an error may have arrived: the speed from before goes out
/// again when it is wanted again, on a cooler and on a controller.
#[test]
fn after_a_failed_write_the_old_speed_goes_out_again() {
    let (mut d, io) = open(0x300E);
    d.set_fan("pump", FanSet::Duty(60.0)).unwrap();
    io.fail_writes(1);
    assert!(d.set_fan("pump", FanSet::Duty(100.0)).is_err());
    assert_eq!(d.fan_readings()[0].duty, None, "nobody knows which table it has");
    io.clear();
    d.set_fan("pump", FanSet::Duty(60.0)).unwrap();
    let m = messages(&io);
    let table = m.iter().find(|m| m[1] == 0x01).unwrap();
    assert!(table[4..30].iter().all(|&p| p == 60));

    let (mut d, io) = open(0x2006);
    io.push_reply(detection_reply(&[2, 2, 2]));
    d.set_fan("fan3", FanSet::Duty(60.0)).unwrap();
    io.fail_writes(1);
    assert!(d.set_fan("fan3", FanSet::Duty(30.0)).is_err());
    io.clear();
    d.set_fan("fan3", FanSet::Duty(60.0)).unwrap();
    assert_eq!(io.writes().len(), 1);
    d.set_fan("fan3", FanSet::Duty(60.0)).unwrap();
    assert_eq!(io.writes().len(), 1, "once is enough");
}

#[test]
fn an_a_cooler_gets_both_tables_together_once_both_channels_have_a_mode() {
    let (mut d, io) = open(0x170E);
    io.clear();
    d.set_fan("pump", FanSet::Duty(60.0)).unwrap();
    assert!(
        io.writes().is_empty(),
        "nothing before the fan has a mode too"
    );
    assert!(
        d.capabilities()
            .notes
            .iter()
            .any(|n| n.contains("choose a mode for both"))
    );
    d.set_fan("fan", FanSet::Duty(40.0)).unwrap();
    let w = io.writes();
    assert_eq!(w.len(), 72);
    for (i, r) in w.iter().enumerate() {
        let (first, duty) = if i < 36 { (0xC0, 60) } else { (0x80, 40) };
        let point = i % 36;
        assert_eq!(r[2], first + point as u8);
        assert_eq!(r[3], variant_a::TEMPS[point]);
        if variant_a::TEMPS[point] <= 45 {
            assert_eq!(r[4], duty);
        }
    }
    io.clear();
    d.set_fan("fan", FanSet::Duty(70.0)).unwrap();
    let w = io.writes();
    assert_eq!(w.len(), 36, "afterwards only the channel that changed");
    assert!(w.iter().all(|r| (0x80..=0xA3).contains(&r[2])));
    // A pump left alone at release: nothing was written before both were joined.
    let (mut d, io) = open(0x170E);
    io.clear();
    d.set_fan("pump", FanSet::Duty(100.0)).unwrap();
    d.set_fan("pump", FanSet::Release).unwrap();
    assert!(io.writes().is_empty());
}

#[test]
fn an_a_cooler_below_firmware_4_and_the_m22_get_no_cooling() {
    let (mut d, io) = open_with(0x170E, &[a_status([3, 0, 0, 9])]);
    assert_eq!(d.info.firmware.as_deref(), Some("3.0.9"));
    assert!(d.fan_channels().is_empty());
    assert!(d.set_fan("pump", FanSet::Duty(60.0)).is_err());
    assert!(d.set_fan("fan", FanSet::Duty(60.0)).is_err());
    assert!(io.writes().is_empty());
    // A later status on firmware 4 brings the channels.
    io.push_reply(a_status([4, 0, 3, 1]));
    d.fan_readings();
    assert_eq!(d.fan_channels().len(), 2);

    let (mut m22, io) = open_with(0x1715, &[a_status([6, 0, 0, 2])]);
    assert!(m22.fan_channels().is_empty());
    assert!(m22.set_fan("pump", FanSet::Duty(60.0)).is_err());
    assert!(m22.sensor_readings().is_empty(), "no useful temperature");
    assert!(io.writes().is_empty());
    let mut g = Gate::new(*model(0x1715));
    g.allow_tables();
    assert!(
        g.check(&variant_a::point(variant_a::Channel::Pump, 0, 60))
            .is_err()
    );
}

#[test]
fn zero_goes_out_only_where_the_user_lets_the_fans_stop() {
    // D.
    let (mut d, io) = open(0x2006);
    io.push_reply(detection_reply(&[2, 2, 2]));
    d.set_fan("fan1", FanSet::Duty(0.0)).unwrap();
    assert_eq!(
        messages(&io).last().unwrap(),
        &variant_de::duty(0, 20).to_vec()
    );
    d.set_option("fan1_may_stop", &json!(true)).unwrap();
    d.set_fan("fan1", FanSet::Duty(0.0)).unwrap();
    assert_eq!(
        messages(&io).last().unwrap(),
        &variant_de::duty(0, 0).to_vec()
    );
    // C.
    let (mut d, io) = open(0x1711);
    d.set_fan("fan6", FanSet::Duty(0.0)).unwrap();
    assert_eq!(
        io.writes().last().unwrap(),
        &variant_c::duty(5, 20).to_vec()
    );
    d.set_option("fan6_may_stop", &json!(true)).unwrap();
    d.set_fan("fan6", FanSet::Duty(0.0)).unwrap();
    assert_eq!(io.writes().last().unwrap(), &variant_c::duty(5, 0).to_vec());
    // A Kraken's fans (a fresh cooler each time: a lower table waits 3 s).
    let (mut d, io) = open(0x3008);
    d.set_fan("fan", FanSet::Duty(0.0)).unwrap();
    let last = messages(&io).last().unwrap().clone();
    assert_eq!((last[1], last[4], last[43]), (0x02, 20, 100));
    let (mut d, io) = open(0x3008);
    d.set_option("fan_may_stop", &json!(true)).unwrap();
    d.set_fan("fan", FanSet::Duty(0.0)).unwrap();
    let last = messages(&io).last().unwrap().clone();
    assert_eq!((last[1], last[4], last[43]), (0x02, 0, 100));
    // Taken back, the next table keeps to 20 % again, and goes out at once.
    d.set_option("fan_may_stop", &json!(false)).unwrap();
    d.set_fan("fan", FanSet::Duty(0.0)).unwrap();
    let last = messages(&io).last().unwrap().clone();
    assert_eq!((last[4], last[43]), (20, 100));
    // The pump never may stop.
    assert!(d.options().iter().all(|o| !o.key.starts_with("pump")));
    assert!(d.set_option("pump_may_stop", &json!(true)).is_err());
}

// ---- Section 7.1: open ----

#[test]
fn an_x63_waits_for_its_first_status_at_open() {
    let status = b_status((28, 4), (1500, 60), (0, 0));
    let (mut d, io) = open_with(0x2007, &[firmware_reply([1, 0, 0]), golden(G11), status]);
    assert!(io.replies.lock().unwrap().is_empty(), "read at open");
    assert_eq!(d.readings.pump, Some((1500, Some(60))));
    io.clear();
    assert!((d.sensor_readings()[0].value - 28.4).abs() < 1e-4);
    assert_eq!(
        d.fan_readings(),
        vec![FanReading::new("pump", Some(1500), Some(60.0))]
    );
    assert!(io.writes().is_empty(), "it is never asked");
}

#[test]
fn a_smart_device_v1_is_read_until_every_channel_has_reported() {
    let replies = [
        c_status(0, 2, 0x08, 3),
        c_status(1, 1, 0x08, 3),
        c_status(2, 0, 0x08, 3),
        c_status(0, 2, 0x08, 3),
    ];
    let (d, io) = open_with(0x1714, &replies);
    assert_eq!(
        io.replies.lock().unwrap().len(),
        1,
        "the fourth report wasn't needed"
    );
    let fans: Vec<u8> = d.fan_channels().iter().map(|c| c.fans).collect();
    assert_eq!(fans, [1, 1, 0], "nothing detected on fan 3");
    assert_eq!(d.total_leds(), 24, "three Aer RGB fans");
}

#[test]
fn controllers_say_when_their_readings_start() {
    let grid_note = |d: &Nzxt<MockIo>| {
        d.capabilities()
            .notes
            .iter()
            .any(|n| n.contains("40 % for a few seconds"))
    };
    let d_note = |d: &Nzxt<MockIo>| {
        d.capabilities()
            .notes
            .iter()
            .any(|n| n.contains("fan detection"))
    };
    let (mut d, _) = open(0x1711);
    assert!(grid_note(&d));
    d.set_fan("fan1", FanSet::Duty(50.0)).unwrap();
    assert!(!grid_note(&d));
    let (mut d, io) = open(0x2006);
    assert!(d_note(&d));
    io.push_reply(detection_reply(&[2, 2, 2]));
    d.set_fan("fan1", FanSet::Duty(50.0)).unwrap();
    assert!(!d_note(&d));
    for pid in [0x2001, 0x2012, 0x2015, 0x1714, 0x3008] {
        let (d, _) = open(pid);
        assert!(!grid_note(&d) && !d_note(&d), "{pid:04x}");
    }
}

// ---- Section 7: start, stop, sleep and wake ----

#[test]
fn nothing_goes_to_a_fan_until_the_user_picks_a_mode() {
    for m in MODELS {
        let (mut d, io) = open(m.pid);
        d.start().unwrap();
        io.clear();
        d.fan_readings();
        d.sensor_readings();
        let w = io.writes();
        let fan_messages = w.iter().filter(|w| {
            (w.len() == 64 && matches!(w[0], 0x60 | 0x62 | 0x72 | 0x74))
                || (w.len() == 65 && w[0] == 0x02 && w[1] == 0x4D)
                || starts_or_detects(w)
        });
        assert_eq!(fan_messages.count(), 0, "{:04x}", m.pid);
    }
}

#[test]
fn stop_sends_no_start_or_detection_messages_and_the_chosen_lighting() {
    for m in MODELS {
        for choice in ["Keep the last colours", "Lights off", "One colour"] {
            let (mut d, io) = open(m.pid);
            d.start().unwrap();
            let n = d.total_leds();
            if n > 0 {
                d.set_option("on_stop", &json!(choice)).unwrap();
                d.set_option("stop_colour", &json!("#102030")).unwrap();
                d.write_frame(&vec![Rgb::new(200, 100, 50); n]).unwrap();
            } else {
                assert!(d.options().iter().all(|o| o.key != "on_stop"));
            }
            io.clear();
            d.stop().unwrap();
            let w = io.writes();
            assert!(!w.iter().any(|w| starts_or_detects(w)), "{:04x}", m.pid);
            if n == 0 || choice == "Keep the last colours" {
                assert!(w.is_empty(), "{:04x} {choice}", m.pid);
            } else {
                assert!(!w.is_empty(), "{:04x} {choice}", m.pid);
            }
        }
    }
}

#[test]
fn stop_shows_black_or_the_chosen_colour() {
    let (mut d, io) = open(0x170E);
    d.write_frame(&[Rgb::WHITE; 9]).unwrap();
    d.set_option("on_stop", &json!("Lights off")).unwrap();
    io.clear();
    d.stop().unwrap();
    assert_eq!(
        io.writes(),
        vec![variant_a::frame(Rgb::BLACK, &[Rgb::BLACK; 8]).to_vec()]
    );
    let (mut d, io) = open(0x2001);
    d.set_option("on_stop", &json!("One colour")).unwrap();
    d.set_option("stop_colour", &json!("#102030")).unwrap();
    io.clear();
    d.stop().unwrap();
    let m = messages(&io);
    let colour = Rgb::new(0x10, 0x20, 0x30);
    // Channel 1 (two F120 RGB, 36 LEDs) and channel 2 (one strip of 10).
    assert_eq!(
        m[..3].to_vec(),
        variant_de::frame(0x01, &[colour; 36])
            .iter()
            .map(|x| x.to_vec())
            .collect::<Vec<_>>()
    );
    assert_eq!(
        m[3..].to_vec(),
        variant_de::frame(0x02, &[colour; 10])
            .iter()
            .map(|x| x.to_vec())
            .collect::<Vec<_>>()
    );
}

#[test]
fn after_a_stop_the_start_messages_go_out_again() {
    // B: the start messages, alone while Candela had set no table.
    let (mut d, io) = open(0x3008);
    d.start().unwrap();
    io.clear();
    d.start().unwrap();
    assert!(io.writes().is_empty(), "nothing again without a stop");
    d.stop().unwrap();
    io.clear();
    d.start().unwrap();
    assert_eq!(messages(&io), vec![golden(G3), golden(G4)]);
    // C, Smart Device V1: its start reports (its lighting needs the status).
    let (mut d, io) = open(0x1714);
    d.stop().unwrap();
    io.clear();
    d.start().unwrap();
    assert_eq!(io.writes(), vec![golden(G21_DETECT), golden(G21_REPORTS)]);
    // The Grid+ V3 and a D controller, whose fans Candela never set: nothing.
    for pid in [0x1711, 0x2006, 0x2015] {
        let (mut d, io) = open(pid);
        io.clear();
        d.stop().unwrap();
        d.start().unwrap();
        d.fan_readings();
        assert!(io.writes().is_empty(), "{pid:04x}");
    }
}

#[test]
fn after_a_wake_a_kraken_gets_its_start_messages_and_the_tables_it_had() {
    // B: the start messages, then each channel's last table, at once.
    let (mut d, io) = open(0x300E);
    d.set_fan("pump", FanSet::Duty(70.0)).unwrap();
    d.set_fan("fan", FanSet::Duty(40.0)).unwrap();
    // The service's exit settings before a sleep: the pump at 100 %, the fan
    // handed back.
    d.set_fan("pump", FanSet::Duty(100.0)).unwrap();
    d.set_fan("pump", FanSet::Release).unwrap();
    d.set_fan("fan", FanSet::Hardware).unwrap();
    d.set_fan("fan", FanSet::Release).unwrap();
    let exit: Vec<Vec<u8>> = messages(&io).split_off(messages(&io).len() - 2);
    assert_eq!(exit[1], golden(G9), "the fan's sloped table");
    io.clear();
    d.stop().unwrap();
    assert!(io.writes().is_empty(), "nothing at a stop without lighting");
    d.start().unwrap();
    let mut expected = vec![golden(G3), golden(G4)];
    expected.extend(exit);
    assert_eq!(messages(&io), expected);
    // A: both tables together again, as the cooler had them.
    let (mut d, io) = open(0x170E);
    d.set_fan("pump", FanSet::Duty(70.0)).unwrap();
    d.set_fan("fan", FanSet::Duty(50.0)).unwrap();
    d.set_fan("pump", FanSet::Release).unwrap();
    d.set_fan("fan", FanSet::Hardware).unwrap();
    d.set_fan("fan", FanSet::Release).unwrap();
    let before = io.writes();
    assert_eq!(
        before.len(),
        72 + 36,
        "both tables, then the fan's sloped one"
    );
    d.stop().unwrap();
    io.clear();
    d.start().unwrap();
    let after = io.writes();
    assert_eq!(after[..36], before[..36], "the pump's flat table");
    assert_eq!(after[36..], before[72..], "the fan's sloped table");
    // Taken again with the same settings: nothing new.
    io.clear();
    d.set_fan("pump", FanSet::Duty(70.0)).unwrap();
    d.set_fan("fan", FanSet::Hardware).unwrap();
    assert!(io.writes().is_empty());
    // An A cooler whose tables never went out together gets none at a wake.
    let (mut d, io) = open(0x170E);
    d.set_fan("pump", FanSet::Duty(70.0)).unwrap();
    d.set_fan("pump", FanSet::Release).unwrap();
    d.stop().unwrap();
    d.start().unwrap();
    assert!(io.writes().is_empty());
}

#[test]
fn a_d_controller_detects_again_after_a_wake_and_restores_every_duty_it_set() {
    let (mut d, io) = open(0x2006);
    io.push_reply(detection_reply(&[2, 2, 2]));
    d.set_fan("fan1", FanSet::Duty(50.0)).unwrap();
    d.set_fan("fan2", FanSet::Duty(70.0)).unwrap();
    // The service leaves them at their exit settings before a sleep.
    d.set_fan("fan1", FanSet::Duty(100.0)).unwrap();
    d.set_fan("fan1", FanSet::Release).unwrap();
    d.set_fan("fan2", FanSet::Duty(90.0)).unwrap();
    d.set_fan("fan2", FanSet::Release).unwrap();
    io.clear();
    d.stop().unwrap();
    assert!(io.writes().is_empty(), "no detection at a stop");
    io.push_reply(detection_reply(&[2, 2, 2]));
    d.start().unwrap();
    assert_eq!(
        messages(&io),
        vec![
            golden(G15),
            golden(G16),
            variant_de::duty(0, 100).to_vec(),
            variant_de::duty(1, 90).to_vec(),
        ]
    );
    // Taken again, only what changes goes out.
    io.clear();
    d.set_fan("fan1", FanSet::Duty(40.0)).unwrap();
    d.set_fan("fan2", FanSet::Duty(90.0)).unwrap();
    assert_eq!(messages(&io), vec![variant_de::duty(0, 40).to_vec()]);
}

#[test]
fn a_grid_v3_starts_again_after_a_wake_and_gets_its_duties_once_detection_is_over() {
    let (mut d, io) = open(0x1711);
    d.set_fan("fan2", FanSet::Duty(60.0)).unwrap();
    io.push_reply(c_status(1, 2, 0x00, 0));
    d.fan_readings();
    d.set_fan("fan2", FanSet::Duty(80.0)).unwrap();
    d.set_fan("fan2", FanSet::Release).unwrap();
    io.clear();
    d.stop().unwrap();
    assert!(io.writes().is_empty(), "no start reports at a stop");
    d.start().unwrap();
    assert_eq!(io.writes(), vec![golden(G21_DETECT), golden(G21_REPORTS)]);
    // Its first status ends its detection: the exit duty goes out again.
    io.clear();
    io.push_reply(c_status(1, 2, 0x00, 0));
    d.fan_readings();
    assert_eq!(io.writes(), vec![variant_c::duty(1, 80).to_vec()]);
    // Without a status, once the detection time is up.
    let (mut d, io) = open(0x1711);
    d.set_fan("fan1", FanSet::Duty(60.0)).unwrap();
    d.set_fan("fan1", FanSet::Release).unwrap();
    d.stop().unwrap();
    d.start().unwrap();
    io.clear();
    d.fan_readings();
    assert!(io.writes().is_empty(), "still detecting");
    let Some(old) = Instant::now().checked_sub(C_DETECTION) else {
        return;
    };
    d.detecting = Some(old);
    d.fan_readings();
    assert_eq!(io.writes(), vec![variant_c::duty(0, 60).to_vec()]);
}

#[test]
fn a_c_controller_sends_its_duties_again_while_it_detects_and_once_after() {
    // The Grid+ V3 is started only when a fan is first managed.
    let (mut d, io) = open(0x1711);
    assert!(io.writes().is_empty());
    d.set_fan("fan1", FanSet::Duty(60.0)).unwrap();
    assert_eq!(
        io.writes(),
        vec![
            golden(G21_DETECT),
            golden(G21_REPORTS),
            variant_c::duty(0, 60).to_vec()
        ]
    );
    io.clear();
    d.set_fan("fan1", FanSet::Duty(60.0)).unwrap();
    assert_eq!(
        io.writes(),
        vec![variant_c::duty(0, 60).to_vec()],
        "again while it detects"
    );
    // Its first status: detection is over, the duty goes out once more, then
    // only when it changes.
    io.clear();
    io.push_reply(c_status(0, 2, 0x00, 0));
    d.fan_readings();
    assert_eq!(io.writes(), vec![variant_c::duty(0, 60).to_vec()]);
    io.clear();
    d.set_fan("fan1", FanSet::Duty(60.0)).unwrap();
    assert!(io.writes().is_empty());
    d.set_fan("fan1", FanSet::Duty(65.0)).unwrap();
    assert_eq!(io.writes(), vec![variant_c::duty(0, 65).to_vec()]);
}

#[test]
fn a_controllers_channel_handed_back_keeps_its_last_duty() {
    let (mut d, io) = open(0x2006);
    io.push_reply(detection_reply(&[2, 2, 2]));
    d.set_fan("fan3", FanSet::Duty(55.0)).unwrap();
    io.clear();
    d.set_fan("fan3", FanSet::Hardware).unwrap();
    d.set_fan("fan3", FanSet::Release).unwrap();
    assert!(io.writes().is_empty());
}

#[test]
fn sleep_lighting_is_frames_and_none_without_leds() {
    let (d, _) = open(0x2001);
    assert!(d.sleep_lighting().off_and_dim);
    let (d, _) = open(0x300E);
    assert!(!d.sleep_lighting().off_and_dim);
}

// ---- Replies and readings ----

#[test]
fn replies_are_matched_on_their_first_two_bytes_and_the_rest_is_read_and_skipped() {
    let replies = [
        b_status((30, 1), (1800, 50), (900, 40)),
        golden(G11),
        firmware_reply([2, 1, 0]),
        msg64(&[0x71, 0x01]),
        accessories_reply(&[&[0x13]]),
        screen_reply(320),
    ];
    let (mut d, _) = open_with(0x3008, &replies);
    assert_eq!(d.info.firmware.as_deref(), Some("2.1.0"));
    let names: Vec<&str> = d.zones().iter().map(|z| z.name.as_str()).collect();
    assert_eq!(names, ["RGB connector, F120 RGB"]);
    // The status read on the way went into the readings.
    assert!((d.sensor_readings()[0].value - 30.1).abs() < 1e-4);
}

#[test]
fn a_reply_is_given_up_after_twelve_other_reports() {
    // Twelve replies to something else (an older `71 01`, an unknown report).
    let other = msg64(&[0x71, 0x01]);
    let mut replies = vec![other.clone(); 12];
    replies.push(firmware_reply([2, 1, 0]));
    let (d, _) = open_with(0x300E, &replies);
    assert_eq!(d.info.firmware, None);
    let mut replies = vec![other; 11];
    replies.push(firmware_reply([2, 1, 0]));
    let (d, _) = open_with(0x300E, &replies);
    assert_eq!(d.info.firmware.as_deref(), Some("2.1.0"));
}

#[test]
fn statuses_acknowledgements_and_the_screens_replies_pass_without_counting() {
    // Part 2, section 3: a 2024 Kraken sends its status all the time; `FF xx`
    // answers are never a status; the screen's driver gets its replies on the same
    // collection. None of them counts as a try, and the statuses are read.
    let mut replies = Vec::new();
    for _ in 0..40 {
        replies.push(b_status((31, 2), (1700, 40), (800, 30)));
        replies.push(ff_reply(0x01, [0x72, 0x01]));
        replies.push(ff_reply(0x02, [0x32, 0x02]));
    }
    for head in [[0x31, 0x01], [0x33, 0x01], [0x37, 0x01], [0x37, 0x02], [0x39, 0x01]] {
        replies.push(msg64(&head));
    }
    replies.extend(vec![msg64(&[0x71, 0x01]); 11]);
    replies.push(firmware_reply([1, 2, 12]));
    let (mut d, _) = open_with(0x3014, &replies);
    assert_eq!(d.info.firmware.as_deref(), Some("1.2.12"));
    assert!((d.sensor_readings()[0].value - 31.2).abs() < 1e-4);
    // An `FF 01` is no status: the readings stay as the last status left them.
    assert!(variant_b::parse_status(&ff_reply(0x01, [0x62, 0x01]), true).is_none());
    // At most 200 of them per reply.
    let mut replies = vec![b_status((30, 0), (1800, 50), (900, 40)); 200];
    replies.push(firmware_reply([2, 1, 0]));
    let (d, _) = open_with(0x300E, &replies);
    assert_eq!(d.info.firmware, None);
    // A hub's statuses pass as well (part 2, section 4.6).
    let mut replies = vec![hub_status(); 30];
    replies.push(hub_firmware_reply());
    replies.push(hub_accessories_reply());
    let (d, _) = open_with(0x2022, &replies);
    assert_eq!(d.info.firmware.as_deref(), Some("1.0.5"));
}

#[test]
fn either_status_sub_kind_answers_the_status_request() {
    let mut status = golden(G6);
    status[1] = 0x02;
    let (mut d, io) = open(0x300E);
    d.set_fan("pump", FanSet::Duty(60.0)).unwrap();
    io.push_reply(status);
    assert_eq!(d.fan_readings()[0].rpm, Some(1840));
    // Shorter than 20 bytes: ignored, as LT does.
    assert!(variant_b::parse_status(&golden(G6)[..19], true).is_none());
}

#[test]
fn a_z_cooler_is_asked_for_its_status_only_while_candela_manages_a_channel() {
    let (mut d, io) = open(0x3008);
    io.clear();
    assert!(d.sensor_readings().is_empty());
    assert!(d.fan_readings().iter().all(|r| r.rpm.is_none()));
    assert!(io.writes().is_empty());
    d.set_fan("fan", FanSet::Duty(50.0)).unwrap();
    io.clear();
    d.fan_readings();
    assert_eq!(messages(&io), vec![golden(G5)]);
    // One request a tick: the sensors read the same status.
    d.sensor_readings();
    assert_eq!(messages(&io).len(), 1);
    d.set_fan("fan", FanSet::Release).unwrap();
    io.clear();
    d.asked = None;
    d.fan_readings();
    assert!(io.writes().is_empty());
}

#[test]
fn a_d_controller_takes_no_status_before_detection() {
    let (mut d, io) = open(0x2006);
    io.push_reply(golden(G19));
    assert!(d.fan_readings().iter().all(|r| r.rpm.is_none()));
    io.push_reply(golden(G17));
    d.set_fan("fan2", FanSet::Duty(40.0)).unwrap();
    io.push_reply(golden(G19));
    let r = d.fan_readings();
    assert_eq!(r[0], FanReading::new("fan1", Some(1104), Some(50.0)));
    assert_eq!(r[1], FanReading::new("fan2", Some(788), Some(40.0)));
}

#[test]
fn stale_readings_are_dropped() {
    let (mut d, _) = open_with(0x170E, &[golden(G27)]);
    let Some(old) = Instant::now().checked_sub(STALE_KRAKEN + Duration::from_millis(1)) else {
        return;
    };
    d.readings.kraken_at = Some(old);
    assert!(d.sensor_readings().is_empty());
    assert!(d.fan_readings().iter().all(|r| r.rpm.is_none()));
}

// ---- Section 9: LED layouts ----

#[test]
fn a_kraken_x42_to_x72_has_its_logo_then_its_ring() {
    let (d, _) = open(0x170E);
    let zones: Vec<(&str, usize)> = d
        .zones()
        .iter()
        .map(|z| (z.name.as_str(), z.led_count))
        .collect();
    assert_eq!(zones, [("Logo", 1), ("Ring", 8)]);
    assert_eq!(d.zones()[1].layout, candela_core::ZoneLayout::Ring);
}

#[test]
fn a_hue_2_has_one_zone_per_accessory_in_chain_order() {
    let (d, _) = open_with(0x2001, &[golden(G2), golden(G13)]);
    let zones: Vec<(&str, usize)> = d
        .zones()
        .iter()
        .map(|z| (z.name.as_str(), z.led_count))
        .collect();
    assert_eq!(
        zones,
        [
            ("Channel 1, HUE 2 LED strip 300 mm 1", 10),
            ("Channel 1, HUE 2 LED strip 300 mm 2", 10),
            ("Channel 3, F120 RGB 1", 18),
            ("Channel 3, F120 RGB 2", 18),
            ("Channel 4, Aer RGB 2 140 mm 1", 8),
            ("Channel 4, Aer RGB 2 120 mm 2", 8),
        ]
    );
    assert_eq!(
        d.lights.targets,
        [
            Target::Channel(0x01),
            Target::Channel(0x04),
            Target::Channel(0x08)
        ]
    );
}

#[test]
fn a_frame_goes_to_the_channels_that_changed_with_a_second_message_only_past_20_leds() {
    let (mut d, io) = open_with(0x2001, &[golden(G2), golden(G13)]);
    let mut frame = vec![Rgb::new(9, 9, 9); 72];
    io.clear();
    d.write_frame(&frame).unwrap();
    let heads: Vec<[u8; 3]> = messages(&io).iter().map(|m| [m[0], m[1], m[2]]).collect();
    assert_eq!(
        heads,
        [
            [0x22, 0x10, 0x01],
            [0x22, 0xA0, 0x01],
            [0x22, 0x10, 0x04],
            [0x22, 0x11, 0x04],
            [0x22, 0xA0, 0x04],
            [0x22, 0x10, 0x08],
            [0x22, 0xA0, 0x08],
        ]
    );
    // Only channel 3 changes.
    frame[25] = Rgb::WHITE;
    io.clear();
    d.write_frame(&frame).unwrap();
    assert!(messages(&io).iter().all(|m| m[2] == 0x04));
    assert_eq!(messages(&io).len(), 3);
    // A still frame again: nothing, until the service has it forgotten.
    io.clear();
    d.write_frame(&frame).unwrap();
    assert!(io.writes().is_empty());
    d.forget_shown();
    d.write_frame(&frame).unwrap();
    assert_eq!(messages(&io).len(), 7);
    assert!(
        d.write_frame(&frame[1..]).is_err(),
        "the wrong number of colours"
    );
}

#[test]
fn a_channel_takes_40_leds_and_unknown_accessories_are_sized_by_the_user() {
    // Three F120 RGB fans: 54 LEDs, cut to 40.
    let (d, _) = open_with(
        0x2001,
        &[golden(G2), accessories_reply(&[&[0x13, 0x13, 0x13]])],
    );
    assert_eq!(d.total_leds(), 40);
    assert!(d.notes.iter().any(|n| n.contains("more than 40 LEDs")));
    // A cable comb (07) and an accessory the descriptions don't list (7E): no
    // count known.
    let (mut d, _) = open_with(
        0x2001,
        &[golden(G2), accessories_reply(&[&[0x07, 0x13, 0x7E]])],
    );
    let zones = d.zones().to_vec();
    assert_eq!(zones.len(), 3);
    assert_eq!((zones[0].led_count, zones[0].resizable), (0, Some([0, 22])));
    assert_eq!((zones[1].led_count, zones[1].resizable), (18, None));
    assert_eq!(zones[2].resizable, Some([0, 22]));
    d.set_zone_size(0, 14).unwrap();
    assert!(d.set_zone_size(2, 10).is_err(), "40 on the channel at most");
    d.set_zone_size(2, 8).unwrap();
    assert_eq!(d.total_leds(), 40);
    assert!(d.set_zone_size(1, 10).is_err(), "a known count is fixed");
    // An id the description doesn't list.
    let (d, _) = open_with(0x2001, &[golden(G2), accessories_reply(&[&[0x7E]])]);
    assert_eq!(d.zones()[0].name, "Channel 1, accessory 7E");
    assert_eq!(d.zones()[0].resizable, Some([0, 40]));
}

#[test]
fn an_x63_without_its_ring_and_logo_in_place_is_not_lit() {
    let (d, io) = open_with(
        0x2007,
        &[
            firmware_reply([1, 0, 0]),
            accessories_reply(&[&[0x0B], &[0x11], &[0x10]]),
        ],
    );
    assert_eq!(d.total_leds(), 0);
    assert!(d.notes.iter().any(|n| n.contains("ring and the logo")));
    let mut g = open_gate(0x2007);
    g.light_channels(0);
    assert!(g.check(&msg64(&variant_de::apply(0x02))).is_err());
    // Without any accessory reply, no lighting either; its cooling stays.
    let (d, _) = open_with(0x2007, &[firmware_reply([1, 0, 0])]);
    assert_eq!(d.total_leds(), 0);
    assert_eq!(d.fan_channels().len(), 1);
    drop(io);
}

#[test]
fn a_smart_device_v1_chain() {
    // Two HUE+ strips, five Aer RGB fans, more than the chain takes, nothing.
    for (strand, count, leds) in [(0x00, 2, 20), (0x08, 5, 40), (0x00, 6, 40), (0x08, 0, 0)] {
        let (d, _) = open_with(0x1714, &[c_status(0, 2, strand, count)]);
        assert_eq!(d.total_leds(), leds, "{strand:02X} × {count}");
    }
    // No status at open: one zone the user sizes.
    let (d, _) = open_with(0x1714, &[]);
    assert_eq!(d.zones()[0].resizable, Some([0, 40]));
    // A frame reaches 40 LEDs at most, split after 19.
    let colours: Vec<Rgb> = (0..40u8).map(|i| Rgb::new(i, i, i)).collect();
    let [first, second] = variant_c::frame(&colours);
    assert_eq!(first[5..8], [0, 0, 0]);
    assert_eq!(first[59..62], [18, 18, 18]);
    assert_eq!(second[1..4], [19, 19, 19]);
    assert_eq!(second[61..64], [39, 39, 39]);
    // The Grid+ V3 has no lighting.
    let (d, _) = open(0x1711);
    assert_eq!(d.total_leds(), 0);
}

#[test]
fn the_lighting_of_the_2023_krakens_grid_h1_v2_and_control_hub_is_off() {
    // The Kraken Plus 360 RGB was on this list; the third check left it unopened (part
    // 2, question 28) and took the Control Hub's lighting away (question 30).
    for pid in [0x300E, 0x300C, 0x1711, 0x2015, 0x2022] {
        let (d, io) = open(pid);
        assert_eq!(d.total_leds(), 0, "{pid:04x}");
        assert!(
            !io.writes()
                .iter()
                .any(|w| matches!(w[0], 0x22 | 0x26 | 0x28 | 0x2A))
        );
        let mut g = open_gate(pid);
        for mask in [0x01, 0x02, 0x04] {
            assert!(g.check(&msg64(&variant_de::apply(mask))).is_err());
            assert!(g.check(&msg64(&[0x22, 0x10, mask])).is_err());
            assert!(g.check(&variant_live::frame(mask, &[Rgb::WHITE; 8])).is_err());
            assert!(g.check(&variant_live::frame(mask, &[Rgb::WHITE; 24])).is_err());
            let long = padded(&variant_live::frame(mask, &[Rgb::WHITE; 24]), 512);
            assert!(g.check(&long).is_err());
        }
    }
}

#[test]
fn the_disputed_models_say_so() {
    for pid in [0x2011, 0x2019, 0x201F] {
        let (d, _) = open(pid);
        assert!(
            d.capabilities()
                .notes
                .iter()
                .any(|n| n.contains("sources disagree")),
            "{pid:04x}"
        );
        assert!(
            SUPPORTED
                .iter()
                .find(|e| e.pid == Some(pid))
                .unwrap()
                .experimental
        );
    }
}

#[test]
fn every_device_opens_starts_runs_and_stops_on_the_mock() {
    for m in MODELS {
        let (mut d, io) = open(m.pid);
        d.start().unwrap();
        let n = d.total_leds();
        d.write_frame(&vec![Rgb::new(1, 2, 3); n]).unwrap();
        for ch in d.fan_channels() {
            if matches!(m.variant, Variant::D | Variant::E) {
                io.push_reply(detection_reply(&[2, 2, 2]));
            }
            d.set_fan(&ch.id, FanSet::Duty(60.0)).unwrap();
        }
        d.fan_readings();
        d.sensor_readings();
        for ch in d.fan_channels() {
            d.set_fan(&ch.id, FanSet::Duty(100.0)).unwrap();
            d.set_fan(&ch.id, FanSet::Release).unwrap();
        }
        d.stop().unwrap();
        assert!(!io.writes().is_empty() || n == 0, "{:04x}", m.pid);
        assert!(d.info.name.starts_with("NZXT "));
    }
}

// ---- Part 2 (docs/protocols/nzxt-2.md): golden packets of its section 13 ----

/// Golden packet 8: the 2024 Elite's ring all red, 76 bytes.
fn golden_8() -> Vec<u8> {
    let mut m = vec![0x26, 0x14, 0x01, 0x01];
    for _ in 0..24 {
        m.extend([0x00, 0xFF, 0x00]);
    }
    m
}

/// A set of per-LED messages for channel `mask` showing `colors`, `size` bytes each.
/// The channels of the 2024 Elite's sets that went out, in order.
fn set_masks(io: &MockIo) -> Vec<u8> {
    messages(io).iter().filter(|w| w[..2] == [0x22, 0x10]).map(|w| w[2]).collect()
}

/// The gate's check of `m` at `now`, and the write it lets through.
fn sent(g: &mut Gate, m: &[u8], now: Instant) -> Result<(), String> {
    g.check_at(m, now)?;
    g.wrote(m, now);
    Ok(())
}

fn hue_2_set(mask: u8, colors: &[Rgb], size: usize) -> Vec<Vec<u8>> {
    variant_de::frame(mask, colors)
        .iter()
        .map(|m| padded(m, size))
        .collect()
}

/// Golden packets 8 and 9 are the 2024 Elite's `26 14`. Changed in the third check
/// (part 2, question 31): the 2024 Elite gets the HUE 2 per-LED messages the public
/// driver sends, so the same colours go out as one set per channel, one set a second,
/// and the gate refuses the `26 14` of these packets.
#[test]
fn part_2_golden_8_and_9_the_2024_elite_ring_and_fans() {
    let g8 = golden_8();
    assert_eq!(g8.len(), 76);
    assert_eq!(variant_live::frame(0x01, &[Rgb::new(255, 0, 0); 24]), g8);
    // 9: the first LED blue and the rest off.
    let mut g9 = vec![0x26, 0x14, 0x01, 0x01, 0x00, 0x00, 0xFF];
    g9.extend([0u8; 69]);
    let mut ring = vec![Rgb::BLACK; 24];
    ring[0] = Rgb::new(0, 0, 255);
    assert_eq!(variant_live::frame(0x01, &ring), g9);
    for windows in [false, true] {
        let mut g = Gate::on(*model(0x3012), windows);
        g.between_frames(true);
        for m in [&g8, &g9] {
            for len in [64, 76, 512] {
                assert!(g.check(&padded(m, len)).is_err(), "{len} bytes");
            }
        }
    }
    // From the driver: the ring's set, and the F360 RGB Core's on the header a
    // second later, the next turn.
    let fans = [Rgb::new(255, 0, 0); 24];
    let mut frame = ring.clone();
    frame.extend(fans);
    for windows in [false, true] {
        let (mut d, io) = if windows {
            open_on_windows(0x3012)
        } else {
            open(0x3012)
        };
        let size = if windows { 512 } else { 64 };
        assert_eq!(d.total_leds(), 48);
        io.clear();
        d.write_frame(&frame).unwrap();
        assert_eq!(io.writes(), hue_2_set(0x01, &ring, size));
        io.clear();
        d.write_frame(&frame).unwrap();
        assert!(io.writes().is_empty(), "the header's set waits for its second");
        std::thread::sleep(gate::PACED_GAP);
        d.write_frame(&frame).unwrap();
        assert_eq!(io.writes(), hue_2_set(0x02, &fans, size));
        assert!(!io.writes().iter().any(|w| w[..2] == variant_live::COMMAND));
    }
}

/// Changed in the third check (part 2, question 32): the 2024 Plus's `26 14` is the
/// 512-byte report on Linux too, as OR writes it, and the next one waited for the
/// `FF 01` to the last, at most five times 100 ms. Changed in the review of the third
/// check: that wait held the worker up to half a second a frame, and the fan sets
/// behind it, so nothing waits now: a frame that comes while the last `26 14` is
/// unanswered and younger than 500 ms is dropped (the newest colours go with the
/// next), and once 500 ms have passed the next goes all the same.
#[test]
fn part_2_golden_10_the_2024_plus_fans_all_green() {
    let mut g10 = vec![0x26, 0x14, 0x01, 0x01];
    for _ in 0..24 {
        g10.extend([0xFF, 0x00, 0x00]);
    }
    let green = [Rgb::new(0, 255, 0); 24];
    for windows in [false, true] {
        let (mut d, io) = if windows {
            open_on_windows(0x3014)
        } else {
            open(0x3014)
        };
        io.clear();
        d.write_frame(&green).unwrap();
        assert_eq!(io.writes(), vec![padded(&g10, 512)]);
        // No `FF 01` yet: the next frame is dropped (the wait of before sent it once
        // the 500 ms were up).
        io.clear();
        d.write_frame(&[Rgb::new(1, 2, 3); 24]).unwrap();
        assert!(io.writes().is_empty(), "dropped");
        // The answer came, after a status: the next goes, the readings have the status.
        io.push_reply(b_status((30, 5), (1500, 60), (700, 40)));
        io.push_reply(ff_reply(0x01, [0x26, 0x14]));
        d.write_frame(&[Rgb::new(1, 2, 3); 24]).unwrap();
        assert_eq!(io.writes().len(), 1);
        assert_eq!(d.readings.pump, Some((1500, Some(60))));
        // None comes: once 500 ms have passed, the next goes all the same.
        io.clear();
        d.write_frame(&green).unwrap();
        assert!(io.writes().is_empty(), "younger than 500 ms");
        d.live_ack = d.live_ack.map(|t| t - LIVE_ACK_WAIT);
        d.write_frame(&green).unwrap();
        assert_eq!(io.writes(), vec![padded(&g10, 512)]);
        // An answer read meanwhile, with the readings, spares the wait.
        io.push_reply(ff_reply(0x01, [0x26, 0x14]));
        d.drain().unwrap();
        assert_eq!(d.live_ack, None);
    }
    assert_eq!(LIVE_ACK_WAIT, Duration::from_millis(500), "five times 100 ms");
    // An `FF 01` to anything else isn't its answer.
    assert!(!variant_live::acknowledges(&ff_reply(0x01, [0x72, 0x01])));
    assert!(!variant_live::acknowledges(&ff_reply(0x02, [0x26, 0x14])));
    // It is no status, and passes later waits.
    let (mut d, io) = open(0x3014);
    io.push_reply(ff_reply(0x01, [0x26, 0x14]));
    d.set_fan("pump", FanSet::Duty(60.0)).unwrap();
    io.push_reply(b_status((30, 5), (1500, 60), (700, 40)));
    assert_eq!(d.fan_readings()[0].rpm, Some(1500));
    assert!(variant_b::parse_status(&ff_reply(0x01, [0x26, 0x14]), true).is_none());
}

#[test]
fn part_2_golden_11_hub_duties() {
    let fan_4 = padded(&[0x62, 0x01, 0x08, 0x00, 0x00, 0x00, 0x32, 0x00], 64);
    let fan_1 = padded(&[0x62, 0x01, 0x01, 0x64, 0x00, 0x00, 0x00, 0x00], 64);
    assert_eq!(variant_de::duty(3, 50).to_vec(), fan_4);
    assert_eq!(variant_de::duty(0, 100).to_vec(), fan_1);
    let (mut d, io) = open(0x2022);
    io.clear();
    d.set_fan("fan4", FanSet::Duty(50.0)).unwrap();
    d.set_fan("fan1", FanSet::Duty(100.0)).unwrap();
    assert_eq!(messages(&io), vec![fan_4.clone(), fan_1]);
    // On Windows in the 512-byte report.
    let (mut d, io) = open_on_windows(0x2022);
    io.clear();
    d.set_fan("fan4", FanSet::Duty(50.0)).unwrap();
    assert_eq!(io.writes(), vec![padded(&fan_4, 512)]);
}

#[test]
fn part_2_golden_12_hub_replies_and_how_a_hub_opens() {
    assert_eq!(
        variant_h::parse_firmware(&hub_firmware_reply()),
        Some([1, 0, 5])
    );
    let acc = variant_de::parse_accessories(&hub_accessories_reply()).unwrap();
    assert_eq!(acc.len(), 5);
    assert_eq!((acc[3][0], acc[4][0]), (0x1D, 0x13));
    let s = variant_h::parse_status(&hub_status()).unwrap();
    assert_eq!(s.modes, [0, 0, 0, 1, 2]);
    assert_eq!(s.rpm, [0, 0, 0, 1333, 623]);
    assert_eq!(s.duty, [30; 5]);
    assert_eq!(s.noise, 0);
    // LC's `67 02` reads alike (†).
    let mut lc = hub_status();
    lc[1] = 0x02;
    assert_eq!(variant_h::parse_status(&lc), Some(s));
    // Opening (part 2, 7.1 step 5): `10 02`, `20 03`, then the start line; nothing
    // else, no `60 03` or `66 01` (question 8). The Control Hub Lite opened alike
    // until the third check left it unopened (question 29).
    {
        let pid = 0x2022;
        let (mut d, io) = open(pid);
        let start = padded(&[0x60, 0x02, 0x01, 0xE8, 0x01, 0x01, 0xE8, 0x01], 64);
        assert_eq!(variant_h::start().to_vec(), start);
        assert_eq!(
            messages(&io),
            vec![
                padded(&[0x10, 0x02], 64),
                padded(&[0x20, 0x03], 64),
                start
            ]
        );
        assert_eq!(d.info.firmware.as_deref(), Some("1.0.5"));
        assert_eq!(d.info.kind, DeviceKind::Controller);
        // Its LED channels had zones here; the third check took its lighting away
        // (question 30), whatever the accessory reply lists.
        assert!(d.zones().is_empty());
        assert_eq!(d.total_leds(), 0);
        assert!(!d.notes.iter().any(|n| n.contains("untested")));
        // Fans 1–3 not connected, fan 4 DC at 1333 rpm, fan 5 PWM at 623 rpm.
        io.push_reply(hub_status());
        let r = d.fan_readings();
        assert_eq!(r.len(), 5);
        let ch = d.fan_channels();
        assert_eq!(ch.iter().map(|c| c.fans).collect::<Vec<_>>(), [0, 0, 0, 1, 1]);
        assert_eq!(r[3], FanReading::new("fan4", Some(1333), Some(30.0)));
        assert_eq!(r[4], FanReading::new("fan5", Some(623), Some(30.0)));
        assert!(ch.iter().all(|c| !c.can_hand_back));
    }
}

// ---- Part 2: section 11 against the gate ----

/// Changed in the third check (part 2, section 11 and question 31): this test said
/// that no HUE 2 per-LED message reaches the 2024 Elite and that `26 14` does. Now it
/// takes the per-LED messages as OR sends them, but only a whole set at a time, one
/// set a second at most and between its screen's frames, and never `26 14`. Changed
/// in the review of the third check: a set counts from when its first message went
/// out ([`Gate::wrote`]), not from when the gate let it through, so one that failed
/// doesn't hold the next back; and no set goes within half a second of the screen's
/// last frame ([`gate::FRAME_QUIET`]), which the 2024 Elite drops.
#[test]
fn part_2_section_11_the_2024_elite_takes_hue_2_sets_slowly_and_never_26_14() {
    let t0 = Instant::now();
    let gap = gate::PACED_GAP;
    for windows in [false, true] {
        let size = if windows { 512 } else { 64 };
        let mut g = Gate::on(*model(0x3012), windows);
        let set = |c: usize, leds: usize| {
            hue_2_set(variant_de::mask(c), &vec![Rgb::WHITE; leds], size)
        };
        // Not while the screen's frame data may be on its way.
        for m in set(0, 24) {
            assert!(sent(&mut g, &m, t0).is_err());
        }
        g.between_frames(true);
        // A whole set in order: `22 10`, `22 11` past 20 LEDs, `22 A0`.
        for m in set(0, 24) {
            assert!(sent(&mut g, &m, t0).is_ok());
        }
        // The next set no sooner than a second after the last began.
        let next = set(1, 8);
        assert_eq!(next.len(), 2);
        assert!(sent(&mut g, &next[0], t0 + gap - Duration::from_millis(1)).is_err());
        let t1 = t0 + gap;
        for m in &next {
            assert!(sent(&mut g, m, t1).is_ok());
        }
        // Out of order, or another channel's message inside a set: refused, and the
        // set is over.
        let t2 = t1 + gap;
        let ring = set(0, 24);
        assert!(sent(&mut g, &ring[1], t2).is_err(), "22 11 without its 22 10");
        assert!(sent(&mut g, &ring[2], t2).is_err(), "22 A0 without its 22 10");
        assert!(sent(&mut g, &ring[0], t2).is_ok());
        assert!(sent(&mut g, &set(1, 24)[1], t2).is_err(), "another channel's 22 11");
        assert!(sent(&mut g, &ring[2], t2).is_err(), "the set was over");
        let t3 = t2 + gap;
        assert!(sent(&mut g, &ring[0], t3).is_ok());
        assert!(sent(&mut g, &ring[2], t3).is_ok(), "22 A0 straight after 22 10");
        assert!(sent(&mut g, &ring[1], t3).is_err(), "22 11 after the apply");
        // Any other message ends a set too.
        let t4 = t3 + gap;
        assert!(sent(&mut g, &ring[0], t4).is_ok());
        assert!(sent(&mut g, &padded(&variant_b::status_request(), size), t4).is_ok());
        assert!(sent(&mut g, &ring[1], t4).is_err());
        // Its two channels only, the apply in mode 01 only.
        let t5 = t4 + gap;
        for mask in [0x00, 0x03, 0x04, 0x80] {
            let m = padded(&[0x22, 0x10, mask, 0x00], size);
            assert!(sent(&mut g, &m, t5).is_err(), "{mask:02X}");
        }
        assert!(sent(&mut g, &ring[0], t5).is_ok());
        let mut apply = variant_de::apply(0x01);
        apply[4] = 0x02;
        assert!(sent(&mut g, &padded(&apply, size), t5).is_err());
        // `26 14` never: any mask, any size.
        for mask in [0x01, 0x02] {
            let m = variant_live::frame(mask, &[Rgb::WHITE; 24]);
            for len in [76, 512] {
                assert!(sent(&mut g, &padded(&m, len), t5 + gap).is_err(), "{mask:02X}");
            }
        }
        // Half a second after the screen's last frame, not sooner.
        let t6 = t5 + 2 * gap;
        g.last_frame(Some(t6));
        let quiet = gate::FRAME_QUIET;
        let early = sent(&mut g, &ring[0], t6 + quiet - Duration::from_millis(1));
        assert!(early.unwrap_err().contains("half a second"));
        assert!(sent(&mut g, &ring[0], t6 + quiet).is_ok());
        // A `22 10` the gate let through but that didn't go out doesn't count.
        let t7 = t6 + 2 * gap;
        g.last_frame(None);
        assert!(g.check_at(&ring[0], t7).is_ok());
        let soon = t7 + Duration::from_millis(1);
        assert!(sent(&mut g, &ring[0], soon).is_ok(), "the last one out began 1.5 s ago");
        assert!(sent(&mut g, &ring[0], soon + Duration::from_millis(1)).is_err());
    }
    // The driver: per-LED sets only, one a second: a frame's set, then at the stop
    // the colour on each channel in turn.
    let (mut d, io) = open(0x3012);
    d.set_option("on_stop", &json!("One colour")).unwrap();
    let n = d.total_leds();
    io.clear();
    let started = Instant::now();
    d.write_frame(&vec![Rgb::WHITE; n]).unwrap();
    d.stop().unwrap();
    let w = messages(&io);
    assert!(!w.iter().any(|w| w[..2] == variant_live::COMMAND));
    let sets: Vec<u8> = w.iter().filter(|w| w[..2] == [0x22, 0x10]).map(|w| w[2]).collect();
    assert_eq!(sets, [0x01, 0x02, 0x01], "the ring, then the header and the ring");
    assert!(started.elapsed() >= 2 * gap, "one set a second");
    let notes = d.capabilities().notes;
    assert!(notes.iter().any(|n| n.contains("change slowly") && n.contains("live dashboard")));
    // A set whose first message failed holds nothing back: the next frame sends it.
    let (mut d, io) = open(0x3012);
    let n = d.total_leds();
    io.fail_writes(1);
    assert!(d.write_frame(&vec![Rgb::WHITE; n]).is_err());
    io.clear();
    d.write_frame(&vec![Rgb::WHITE; n]).unwrap();
    assert_eq!(set_masks(&io), [0x01]);
}

/// Review of the third check (part 2, question 31): the 2024 Elite drops a set that
/// comes while its screen takes frame data or within half a second after it, so none
/// goes then: its colours stay owed, and go out once the screen is quiet. Its stop
/// tries [`STOP_SETS`] long, then drops what is left without an error.
#[test]
fn the_2024_elites_colours_wait_for_its_screen_to_be_quiet() {
    let (mut d, io) = open(0x3012);
    let n = d.total_leds();
    let unit = d.unit.clone();
    // A frame every 20 ms or so: the gaps between frames are far shorter than
    // FRAME_QUIET, however busy the machine is.
    let stream = || {
        let streaming = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        let before = last_frame_end(&unit);
        let screen = {
            let (unit, streaming) = (unit.clone(), streaming.clone());
            std::thread::spawn(move || {
                while streaming.load(std::sync::atomic::Ordering::Relaxed) {
                    {
                        let lock = frame_lock(&unit);
                        let _frame = lock.lock().unwrap();
                        std::thread::sleep(Duration::from_millis(10));
                        frame_ended(&unit);
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
            })
        };
        while last_frame_end(&unit) == before {
            std::thread::sleep(Duration::from_millis(1));
        }
        (streaming, screen)
    };
    let (streaming, screen) = stream();
    io.clear();
    let started = Instant::now();
    while started.elapsed() < Duration::from_millis(1500) {
        d.write_frame(&vec![Rgb::WHITE; n]).unwrap();
        std::thread::sleep(Duration::from_millis(20));
    }
    streaming.store(false, std::sync::atomic::Ordering::Relaxed);
    screen.join().unwrap();
    assert!(io.writes().is_empty(), "no set while the screen streams");
    assert!(d.shown.iter().all(Option::is_none), "the colours stay owed");
    // Not within half a second of the last frame either, then they go.
    frame_ended(&unit);
    d.write_frame(&vec![Rgb::WHITE; n]).unwrap();
    assert!(io.writes().is_empty(), "too soon after a frame");
    std::thread::sleep(gate::FRAME_QUIET);
    d.write_frame(&vec![Rgb::WHITE; n]).unwrap();
    assert_eq!(set_masks(&io), [0x01]);
    // A stop while it streams: no set, no error, after STOP_SETS.
    d.set_option("on_stop", &json!("Lights off")).unwrap();
    let (streaming, screen) = stream();
    io.clear();
    let stopping = Instant::now();
    d.stop().unwrap();
    let took = stopping.elapsed();
    streaming.store(false, std::sync::atomic::Ordering::Relaxed);
    screen.join().unwrap();
    assert!(took >= STOP_SETS, "{took:?}");
    assert!(io.writes().is_empty());
}

#[test]
fn part_2_section_11_the_2024_plus_takes_26_14_on_its_one_channel_only() {
    for windows in [false, true] {
        let size = if windows { 512 } else { 64 };
        let mut g = Gate::on(*model(0x3014), windows);
        let ok = variant_live::frame(0x01, &[Rgb::WHITE; 24]);
        assert!(g.check(&padded(&ok, 512)).is_ok());
        // Changed in the third check (part 2, question 32): the 512-byte report on
        // every system, never shorter.
        for len in [64, 76, 124, 511, 513] {
            assert!(g.check(&padded(&ok, len)).is_err(), "{len} bytes");
        }
        let two = variant_live::frame(0x02, &[Rgb::WHITE; 24]);
        assert!(g.check(&padded(&two, 512)).is_err());
        let mut once = padded(&ok, 512);
        once[3] = 0x00;
        assert!(g.check(&once).is_err(), "its mask twice");
        let mut many = padded(&ok, 512);
        many[variant_live::MAX_LEN] = 0xFF;
        assert!(g.check(&many).is_err(), "a 41st LED");
        for head in [
            &[0x22, 0x10, 0x01, 0x00][..],
            &[0x22, 0xA0, 0x01, 0x00],
            &[0x26, 0x04, 0x01, 0x00],
            &[0x26, 0x06, 0x01, 0x00],
            &[0x2A, 0x04, 0x01, 0x01],
            &[0x32, 0x02, 0x00],
        ] {
            assert!(g.check(&padded(head, size)).is_err(), "{head:02X?}");
        }
    }
}

#[test]
fn part_2_section_11_the_hub_gets_no_lighting_and_no_other_start() {
    // The Control Hub Lite was tested here too, and `26 14` went to the hubs' own
    // channels; the third check left the Lite unopened and took the hub's lighting
    // away (part 2, questions 29 and 30, section 11).
    for pid in [0x2022] {
        for windows in [false, true] {
            let size = if windows { 512 } else { 64 };
            let mut g = Gate::on(*model(pid), windows);
            for n in 0..8 {
                g.let_stop(n, true);
            }
            for m in [
                &[0x66, 0x01][..],
                &[0x60, 0x03],
                &[0x10, 0x01],
                &[0x60, 0x02, 0x01, 0xE8, 0x03, 0x01, 0xE8, 0x03],
                &[0x26, 0x04, 0x01, 0x00],
                &[0x26, 0x06, 0x01, 0x00],
                &[0x2A, 0x04, 0x01, 0x01],
                &[0x26, 0x14, 0x01, 0x03],
                &[0x26, 0x14, 0x03, 0x03],
                &[0x26, 0x14, 0x00, 0x00],
                &[0x26, 0x14, 0x20, 0x20],
                &[0x26, 0x15, 0x01, 0x01],
                &[0x24, 0x01],
                &[0x2C, 0x01],
                &[0x60, 0x01],
                &[0x66, 0x03],
                &[0xF4, 0x01, 0x02],
                &[0xF2, 0x01],
                &[0xE2, 0x01],
                &[0xE4, 0x01],
                &[0xFE, 0x01],
                &[0x22, 0x10, 0x01, 0x00],
                &[0x22, 0x11, 0x01, 0x00],
                &[0x28, 0x03, 0x01],
                &[0x62, 0x01, 0x1F, 0x28, 0x28, 0x28, 0x28, 0x28],
                &[0x62, 0x01, 0x20, 0x00, 0x00, 0x00, 0x00, 0x00, 0x28],
                &[0x30, 0x01],
                &[0x36, 0x03],
                &[0x38, 0x01, 0x02, 0x00],
                &[0x70, 0x02, 0x01, 0xB8, 0x01],
                &[0x74, 0x01],
            ] {
                for size in [size, 512] {
                    assert!(
                        g.check(&padded(m, size)).is_err(),
                        "{pid:04x} took {m:02X?}"
                    );
                }
            }
            // No `26 14` to any channel, at any size.
            for c in 0..8 {
                let mut m = vec![0u8; 512];
                m[..4].copy_from_slice(&[0x26, 0x14, 1 << c, 1 << c]);
                m[4..4 + 3 * 96].fill(0xFF);
                assert!(g.check(&m).is_err(), "{pid:04x} channel {c}");
                assert!(g.check(&m[..292]).is_err());
                assert!(g.check(&m[..64]).is_err());
            }
            for m in d_messages().into_iter().filter(|m| m[0] == 0x22) {
                assert!(g.check(&padded(&m, size)).is_err());
            }
            // What section 6 gives the hubs goes.
            for m in [
                variant_h::start(),
                variant_h::firmware_request(),
                variant_de::accessories_request(),
                variant_de::duty(usize::from(model(pid).cooling.fans()) - 1, 100),
            ] {
                assert!(
                    g.check(&padded(&m, size)).is_ok(),
                    "{pid:04x} refused {:02X?}",
                    &m[..2]
                );
            }
        }
    }
}

#[test]
fn part_2_every_write_to_the_long_report_models_is_512_bytes_on_windows() {
    for pid in [0x3012, 0x3014, 0x2022] {
        let run = |d: &mut Nzxt<MockIo>| {
            let n = d.total_leds();
            d.write_frame(&vec![Rgb::new(1, 2, 3); n]).unwrap();
            for ch in d.fan_channels() {
                d.set_fan(&ch.id, FanSet::Duty(60.0)).unwrap();
            }
            d.stop().unwrap();
        };
        let (mut d, io) = open_on_windows(pid);
        run(&mut d);
        let windows = io.writes();
        assert!(!windows.is_empty());
        assert!(windows.iter().all(|w| w.len() == 512), "{pid:04x}");
        // The same messages as on Linux, filled with zeros.
        let (mut d, io) = open(pid);
        run(&mut d);
        let linux: Vec<Vec<u8>> = io.writes().iter().map(|m| padded(m, 512)).collect();
        assert_eq!(windows, linux, "{pid:04x}");
    }
    // The 64-byte models write 64 bytes on Windows too.
    for pid in [0x3008, 0x300E, 0x300C, 0x2001, 0x2006] {
        let (_, io) = open_on_windows(pid);
        assert!(io.writes().iter().all(|w| w.len() == 64), "{pid:04x}");
    }
}

// ---- Part 2: LED layouts (section 9), limits (section 8), the screen's frames ----

#[test]
fn part_2_the_2024_elite_has_its_ring_then_its_rgb_header() {
    let (d, _) = open(0x3012);
    let zones: Vec<(&str, usize)> = d
        .zones()
        .iter()
        .map(|z| (z.name.as_str(), z.led_count))
        .collect();
    assert_eq!(zones, [("Ring", 24), ("RGB header, F360 RGB Core", 24)]);
    assert_eq!(d.zones()[0].layout, candela_core::ZoneLayout::Ring);
    assert_eq!(
        d.lights.targets,
        [Target::Channel(0x01), Target::Channel(0x02)]
    );
    // Without RGB fans (the bundle sold as the Kraken Elite): the ring alone.
    let (d, _) = open_with(
        0x3012,
        &[firmware_reply([1, 2, 0]), accessories_reply(&[&[0x1E], &[]])],
    );
    assert_eq!(d.total_leds(), 24);
    // No accessory reply: the ring, part of the cooler; its header left alone.
    let (d, _) = open_with(0x3012, &[firmware_reply([1, 2, 0])]);
    assert_eq!(d.total_leds(), 24);
    assert!(d.notes.iter().any(|n| n.contains("RGB header")));
    // At most 40 LEDs on the header.
    let (d, _) = open_with(
        0x3012,
        &[
            firmware_reply([1, 2, 0]),
            accessories_reply(&[&[0x1E], &[0x1D, 0x1D]]),
        ],
    );
    assert_eq!(d.total_leds(), 24 + 40);
    // Something else than the ring listed on channel 1: the reply is followed.
    let (d, _) = open_with(
        0x3012,
        &[firmware_reply([1, 2, 0]), accessories_reply(&[&[0x13]])],
    );
    assert_eq!(d.zones()[0].name, "Channel 1, F120 RGB");
}

#[test]
fn part_2_the_2024_plus_has_three_fans_of_8_even_when_it_lists_nothing() {
    for replies in [
        vec![firmware_reply([1, 0, 0]), accessories_reply(&[&[0x2A]])],
        vec![firmware_reply([1, 0, 0]), accessories_reply(&[&[]])],
        vec![firmware_reply([1, 0, 0]), accessories_reply(&[])],
        vec![firmware_reply([1, 0, 0])],
    ] {
        let (d, _) = open_with(0x3014, &replies);
        let zones: Vec<(&str, usize)> = d
            .zones()
            .iter()
            .map(|z| (z.name.as_str(), z.led_count))
            .collect();
        assert_eq!(zones, [("Fan 1", 8), ("Fan 2", 8), ("Fan 3", 8)]);
        assert_eq!(d.lights.targets, [Target::Channel(0x01)]);
        assert!(
            d.capabilities()
                .notes
                .iter()
                .any(|n| n.contains("No source has tried"))
        );
    }
    // LEDs 0–7 the first fan, 8–15 the second, 16–23 the third, in one `26 14`.
    let (mut d, io) = open(0x3014);
    io.clear();
    let frame: Vec<Rgb> = (0..24u8).map(|i| Rgb::new(i, 0, 0)).collect();
    d.write_frame(&frame).unwrap();
    let w = messages(&io);
    assert_eq!(w.len(), 1);
    assert_eq!(w[0][4..7], [0, 0, 0]);
    assert_eq!(w[0][4 + 3 * 8..7 + 3 * 8], [0, 8, 0]);
    assert_eq!(w[0][4 + 3 * 23..7 + 3 * 23], [0, 23, 0]);
    // Something else listed on its channel: the reply is followed.
    let (d, _) = open_with(
        0x3014,
        &[firmware_reply([1, 0, 0]), accessories_reply(&[&[0x13]])],
    );
    assert_eq!(d.zones()[0].name, "Channel 1, F120 RGB");
}

#[test]
fn part_2_rgb_core_fans_and_the_2024_plus_fans_have_their_counts() {
    for (id, leds) in [
        (0x17, 8),
        (0x18, 8),
        (0x19, 8),
        (0x1B, 16),
        (0x1C, 16),
        (0x1D, 24),
        (0x1E, 24),
        (0x2A, 24),
    ] {
        let a = models::find_accessory(id).unwrap();
        assert_eq!(a.leds, Some(leds), "{id:02X}");
        // Only the F240 RGB Core's count is a guess (question 10).
        assert_eq!(a.guessed, id == 0x1B, "{id:02X}");
    }
    let (d, _) = open_with(0x2001, &[golden(G2), accessories_reply(&[&[0x1B]])]);
    assert_eq!(d.zones()[0].led_count, 16);
    assert_eq!(d.zones()[0].resizable, None);
    assert!(d.notes.iter().any(|n| n.contains("16 LEDs are a guess")));
}

/// Changed in the third check (part 2, question 31): the 2024 Elite ran at 20 frames
/// a second with `26 14`; with its per-LED sets it gets one a second, and its frame
/// goes out again soon after the last change, so that a channel whose set had to wait
/// gets it.
#[test]
fn part_2_the_2024_krakens_lighting_runs_at_its_own_pace() {
    for (pid, fps) in [(0x3012, 1.0), (0x3014, 20.0), (0x3008, 10.0)] {
        let (d, _) = open(pid);
        assert!(
            matches!(d.capabilities().output, candela_core::OutputMode::Live { max_fps } if max_fps == fps),
            "{pid:04x}"
        );
        let resend = if pid == 0x3012 {
            PACED_RESEND
        } else {
            Resend::DEFAULT
        };
        assert_eq!(d.resend(), resend, "{pid:04x}");
    }
    let first = PACED_RESEND.first.unwrap();
    assert!(first > gate::PACED_GAP, "after the set that waited may go");
}

/// On the 2024 Plus (`26 14`) and the 2024 Elite (its per-LED sets since the third
/// check, part 2, question 31). Changed in the review of the third check: the 2024
/// Elite's set doesn't wait for the lock at all; it stays owed for a later frame, so
/// its colours never hold up the fan sets. The 2024 Plus's still waits a frame's time.
#[test]
fn part_2_a_26_14_waits_while_its_screen_s_frame_data_goes_out() {
    for (pid, sent) in [(0x3014, 1), (0x3012, 3)] {
        let (mut d, io) = open(pid);
        let n = d.total_leds();
        let lock = frame_lock(&d.unit);
        let held = lock.lock().unwrap();
        io.clear();
        let started = Instant::now();
        d.write_frame(&vec![Rgb::WHITE; n]).unwrap();
        assert!(io.writes().is_empty(), "nothing while frame data goes out");
        if pid == KRAKEN_2024_PLUS {
            assert!(started.elapsed() >= FRAME_WAIT);
        } else {
            assert!(d.shown.iter().all(Option::is_none), "the 2024 Elite's stay owed");
        }
        // Another cooler's screen doesn't hold it up.
        let (mut other, other_io) = open(pid);
        other_io.clear();
        other.write_frame(&vec![Rgb::WHITE; n]).unwrap();
        assert_eq!(messages(&other_io).len(), sent, "{pid:04x}");
        // Once the frame data is out, the colours go: nothing was taken as shown.
        drop(held);
        d.write_frame(&vec![Rgb::WHITE; n]).unwrap();
        assert_eq!(messages(&io).len(), sent, "{pid:04x}");
    }
}

#[test]
fn part_2_the_hubs_keep_their_duties_at_a_stop_and_start_again_after_a_wake() {
    let (mut d, io) = open(0x2022);
    d.set_fan("fan2", FanSet::Duty(40.0)).unwrap();
    // The service's exit duty, then the stop: nothing goes out at the stop.
    d.set_fan("fan2", FanSet::Duty(70.0)).unwrap();
    d.set_fan("fan2", FanSet::Release).unwrap();
    io.clear();
    d.stop().unwrap();
    assert!(io.writes().is_empty());
    // After a wake: the start line again, then the duty it had.
    d.start().unwrap();
    assert_eq!(
        messages(&io),
        vec![
            variant_h::start().to_vec(),
            variant_de::duty(1, 70).to_vec()
        ]
    );
    // Nothing takes a hub's fan over: the last duty stays.
    io.clear();
    d.set_fan("fan2", FanSet::Hardware).unwrap();
    assert!(io.writes().is_empty());
}

/// This test checked that the Control Hub Lite opened only with the Control Hub's
/// report descriptor. Changed in the third check (part 2, questions 28 and 29): the
/// Lite and the Kraken Plus 360 RGB are never opened, for want of a public driver,
/// and nothing reaches them (section 11).
#[test]
fn part_2_the_control_hub_lite_and_the_kraken_plus_360_are_never_opened() {
    for pid in [0x2029, 0x3016] {
        assert!(models::find(pid).is_none(), "{pid:04x}");
        let why = models::never_opened(NZXT, pid).unwrap();
        assert!(why.contains("no public driver"), "{pid:04x}: {why}");
        assert!(!SUPPORTED.iter().any(|e| e.pid == Some(pid)));
        let found = Found {
            vid: NZXT,
            pid,
            usage_page: 0xFF00,
            usage: 0x01,
        };
        for entry in SUPPORTED {
            let err = models::admit(&found, entry).unwrap_err();
            assert!(err.contains("no public driver"), "{err}");
        }
        // A model made up for it, of the hub's kind or a Kraken's: not one message,
        // its old pump table neither.
        for like in [*model(0x2022), *model(0x3014)] {
            for windows in [false, true] {
                let mut g = Gate::on(Model { pid, ..like }, windows);
                g.between_frames(true);
                let mut table = vec![0x72, 0x01, 0x01, 0x00];
                table.extend([0x3C; 41]);
                for m in d_messages()
                    .into_iter()
                    .chain(part_2_messages())
                    .chain([table, msg64(&[0x36, 0x04]), msg64(&[0x74, 0x01])])
                {
                    for len in [64, 512] {
                        assert!(g.check(&padded(&m, len.max(m.len()))).is_err());
                    }
                }
            }
        }
    }
}

// ---- Detect connected devices (attached-device-detection.md 4.5) ----

#[test]
fn detection_asks_for_the_accessories_again_and_names_them() {
    use candela_core::{AttachedDevice, Detection};
    // A HUE 2 that had an F360 RGB Core on channel 3 when it was opened.
    let (mut d, io) = open_with(
        0x2001,
        &[golden(G2), accessories_reply(&[&[], &[], &[0x1D], &[]])],
    );
    assert_eq!(d.detection(), Detection::READS);
    io.clear();
    // Golden packet 13 (D6 of the detection description).
    io.push_reply(golden(G13));
    let found = d.detect_attached().unwrap();
    assert_eq!(messages(&io), vec![variant_de::accessories_request().to_vec()], "only the read");
    assert_eq!(found.channels.len(), 4);
    assert_eq!(
        found.channels[0].devices,
        vec![AttachedDevice::new("HUE 2 LED strip 300 mm", Some(10)).times(2)]
    );
    assert_eq!(found.channels[0].leds, Some(20));
    assert!(found.channels[1].devices.is_empty());
    assert_eq!(found.channels[1].leds, Some(0));
    assert_eq!(
        found.channels[2].devices,
        vec![AttachedDevice::new("F120 RGB", Some(18)).times(2)]
    );
    assert_eq!(
        found.channels[3].devices,
        vec![
            AttachedDevice::new("Aer RGB 2 140 mm", Some(8)),
            AttachedDevice::new("Aer RGB 2 120 mm", Some(8))
        ]
    );
    assert_eq!(found.channels[3].name, "Channel 4");
    assert!(found.fans.is_empty(), "the HUE 2 has no fans");
    assert!(found.notes.iter().any(|n| n.contains("off and on")), "not what it had at open");

    // Opened with the same accessories: nothing to say.
    let (mut d, io) = open_with(0x2001, &[golden(G2), golden(G13)]);
    io.push_reply(golden(G13));
    let found = d.detect_attached().unwrap();
    assert!(found.notes.is_empty(), "{:?}", found.notes);
    // No answer: an error, not an empty report.
    assert!(d.detect_attached().is_err());
}

#[test]
fn detection_never_runs_fan_detection() {
    use candela_core::FanFound;
    let (mut d, io) = open(0x2006);
    io.clear();
    io.push_reply(accessories_reply(&[&[0x13, 0x13], &[0x04]]));
    let found = d.detect_attached().unwrap();
    assert_eq!(messages(&io), vec![variant_de::accessories_request().to_vec()]);
    assert!(found.fans.is_empty());
    assert!(found.notes.iter().any(|n| n.contains("resets every fan's speed")));
    assert!(found.notes.iter().all(|n| !n.contains("off and on")), "the same as at open");

    // Once Candela took a fan (and so ran the detection), its result is shown.
    io.push_reply(golden(G17));
    d.set_fan("fan2", FanSet::Duty(40.0)).unwrap();
    io.clear();
    io.push_reply(accessories_reply(&[&[0x13, 0x13], &[0x04]]));
    let found = d.detect_attached().unwrap();
    assert!(!messages(&io).iter().any(|m| m[..2] == [0x60, 0x03]));
    let kinds: Vec<FanFound> = found.fans.iter().map(|f| f.found).collect();
    assert_eq!(kinds, [FanFound::FourPin, FanFound::ThreePin, FanFound::Nothing]);
}

#[test]
fn the_smart_device_v1_reports_from_its_status() {
    use candela_core::{AttachedDevice, Detection, FanFound};
    // Golden packet 24: channel 2 (from 1) runs a PWM fan, three Aer RGB fans hang
    // on the LED channel.
    let (mut d, io) = open_with(0x1714, &[golden(G24)]);
    assert_eq!(d.detection(), Detection::READS);
    io.clear();
    let found = d.detect_attached().unwrap();
    assert!(io.writes().is_empty(), "nothing is sent");
    assert_eq!(
        found.channels[0].devices,
        vec![AttachedDevice::new("Aer RGB fan", Some(8)).times(3)]
    );
    assert_eq!(found.channels[0].leds, Some(24));
    let kinds: Vec<FanFound> = found.fans.iter().map(|f| f.found).collect();
    assert_eq!(kinds, [FanFound::Detecting, FanFound::FourPin, FanFound::Detecting]);
    assert!(found.notes.iter().any(|n| n.contains("detect again")));

    // The other channels' statuses come by themselves.
    io.push_reply(c_status(0, 1, 0x08, 3));
    io.push_reply(c_status(2, 0, 0x08, 3));
    let found = d.detect_attached().unwrap();
    let kinds: Vec<FanFound> = found.fans.iter().map(|f| f.found).collect();
    assert_eq!(kinds, [FanFound::ThreePin, FanFound::FourPin, FanFound::Nothing]);
    assert!(found.notes.iter().any(|n| n.contains("when Candela started it")));

    // A Grid+ V3 Candela hasn't started: nothing to tell yet, and nothing is sent.
    let (mut d, io) = open(0x1711);
    io.clear();
    let found = d.detect_attached().unwrap();
    assert!(io.writes().is_empty());
    assert!(found.fans.is_empty() && found.channels.is_empty());
    assert!(found.notes.iter().any(|n| n.contains("only once it is started")));
}

#[test]
fn krakens_report_nothing_for_detection() {
    // The Kraken Plus 360 RGB was here too until the third check left it unopened
    // (part 2, question 28).
    for pid in [0x2007, 0x1715, 0x2015] {
        let (mut d, io) = open(pid);
        io.clear();
        assert!(!d.detection().reads, "{pid:04x}");
        assert!(d.detect_attached().is_err());
        assert!(io.writes().is_empty());
    }
}

#[test]
fn parts_on_unknown_accessories_send_what_their_led_counts_sent() {
    use candela_core::with_parts::{Ports, WithParts};
    let replies = || [golden(G2), accessories_reply(&[&[0x07, 0x13, 0x7E]])];
    let colours = |n: usize| (0..n).map(|i| Rgb::new(i as u8, 7, 8)).collect::<Vec<_>>();
    let (mut plain, pio) = open_with(0x2001, &replies());
    plain.set_zone_size(0, 14).unwrap();
    plain.set_zone_size(2, 8).unwrap();
    plain.start().unwrap();
    pio.clear();
    plain.write_frame(&colours(40)).unwrap();
    let want = pio.writes();

    let (dev, io) = open_with(0x2001, &replies());
    let mut dev = WithParts::new(Box::new(dev), Ports::resizable());
    assert_eq!(dev.setup().unwrap().limits["channels"].as_array().unwrap().len(), 2, "the known fan isn't a port");
    io.clear();
    dev.set_setup(&json!({ "channels": [
        { "devices": [{ "component": "generic.argb.fan120_8" }, { "leds": 6 }] },
        { "devices": [{ "component": "generic.argb.fan120_8" }] } ] }))
    .unwrap();
    assert!(io.writes().is_empty(), "choosing parts sends nothing");
    assert_eq!(dev.zones().len(), 4);
    assert_eq!(dev.zones()[2].led_count, 18, "the known fan stays as it is");
    dev.start().unwrap();
    io.clear();
    dev.write_frame(&colours(40)).unwrap();
    assert_eq!(io.writes(), want, "the same messages");
    // The channel's 40: the driver refuses, nothing changes.
    let e = dev
        .set_setup(&json!({ "channels": [{ "devices": [{ "leds": 14 }] }, { "devices": [{ "component": "generic.argb.fan120_12" }] }] }))
        .unwrap_err()
        .to_string();
    assert!(!e.is_empty());
    assert_eq!(dev.total_leds(), 40);
}

// ---- Part 2: the hubs' lighting (4.6) and the Kraken Plus 360 RGB (4.7) ----
//
// These tests drove the hubs' `26 14` and the Kraken Plus 360 RGB's pump. Changed in
// the third check (part 2, questions 28 to 30): the hub keeps its fans and gets no
// lighting, and the Control Hub Lite and the Kraken Plus 360 RGB are never opened. The
// golden packets of both stay, as what must not go out.

/// Opens a hub whose reply lists `channels`.
fn hub(pid: u16, channels: &[&[u8]]) -> (Nzxt<MockIo>, MockIo) {
    open_with(pid, &[hub_firmware_reply(), accessories_reply(channels)])
}

#[test]
fn part_2_golden_13_and_14_the_hubs_frames_are_refused_now() {
    // 13: the Control Hub's channel 1, 32 LEDs all red; 14: the Lite's third channel,
    // its first LED blue.
    let mut red = vec![0x26, 0x14, 0x01, 0x01];
    for _ in 0..32 {
        red.extend([0x00, 0xFF, 0x00]);
    }
    let blue = padded(&[0x26, 0x14, 0x04, 0x04, 0x00, 0x00, 0xFF], 512);
    for windows in [false, true] {
        let mut g = Gate::on(*model(0x2022), windows);
        assert!(g.check(&padded(&red, 512)).is_err());
        assert!(g.check(&blue).is_err());
    }
    // The hub with an F120 Ultra RGB on channel 1: no zones, and a frame sends nothing.
    let (mut d, io) = hub(0x2022, &[&[0x2C], &[], &[], &[], &[]]);
    assert!(d.zones().is_empty());
    io.clear();
    d.write_frame(&[]).unwrap();
    assert!(d.write_frame(&[Rgb::new(255, 0, 0); 32]).is_err(), "it has no LEDs");
    assert!(io.writes().is_empty());
    // The Lite isn't opened at all.
    assert!(models::find(0x2029).is_none());
}

#[test]
fn part_2_the_hub_keeps_its_lighting_as_it_is() {
    // Its accessories don't make zones, so there is no stop colour to choose, and its
    // answers to colours (should another program send them) pass harmlessly.
    let (mut d, io) = hub(0x2022, &[&[0x30], &[0x2E, 0x2D], &[0x17], &[], &[]]);
    assert_eq!(d.total_leds(), 0);
    assert!(d.set_option("on_stop", &json!("Lights off")).is_err());
    assert!(!d.sleep_lighting().off_and_dim);
    let mut answer = ff_reply(0x01, [0x26, 0x14]);
    answer[16] = 1;
    io.push_reply(answer);
    io.push_reply(hub_status());
    assert_eq!(d.fan_readings()[4].rpm, Some(623));
    // A stop sends nothing; the wake only the start line.
    io.clear();
    d.stop().unwrap();
    assert!(io.writes().is_empty());
    d.start().unwrap();
    assert_eq!(io.writes(), [variant_h::start().to_vec()]);
}

#[test]
fn part_2_a_hub_says_what_is_plugged_in() {
    // Changed in the third check (part 2, question 30): this test read the hub's LED
    // channels too; it has no lighting now, so detection reports its fans alone and
    // sends nothing.
    use candela_core::FanFound;
    let (mut d, io) = open(0x2022);
    io.clear();
    io.push_reply(hub_status());
    let found = d.detect_attached().unwrap();
    assert!(io.writes().is_empty());
    assert!(found.channels.is_empty());
    let kinds: Vec<FanFound> = found.fans.iter().map(|f| f.found).collect();
    assert_eq!(
        kinds,
        [
            FanFound::Nothing,
            FanFound::Nothing,
            FanFound::Nothing,
            FanFound::ThreePin,
            FanFound::FourPin
        ]
    );
}

// ---- Part 2, section 2.5: the N7 motherboards' lighting controllers ----

const BOARDS: [u16; 3] = [0x2005, 0x200B, 0x201B];

/// Lighting only: no fan channel, whatever D offers elsewhere, no fan message the
/// gate lets through, and a rescue that sends nothing.
#[test]
fn part_2_a_motherboard_has_no_fan_channel() {
    for pid in BOARDS {
        let m = model(pid);
        assert_eq!((m.variant, m.cooling, m.board), (Variant::D, Cooling::Off, true));
        let (mut d, io) = open(pid);
        // Its open: the firmware, then the accessories, nothing else.
        assert_eq!(
            messages(&io),
            [golden(G1), variant_de::accessories_request().to_vec()]
        );
        assert!(d.fan_channels().is_empty(), "{pid:04x}");
        assert!(d.fan_readings().is_empty());
        io.clear();
        for ch in ["fan1", "fan2", "fan3", "pump", "fan"] {
            io.push_reply(detection_reply(&[2, 2, 2]));
            assert!(d.set_fan(ch, FanSet::Duty(60.0)).is_err(), "{pid:04x} {ch}");
            assert!(d.set_fan(ch, FanSet::Release).is_err());
        }
        let done = d.rescue_fans(&rescue_sets(&[
            ("fan1", FanSet::Duty(100.0)),
            ("fan2", FanSet::Duty(100.0)),
            ("fan3", FanSet::Duty(100.0)),
        ]));
        assert_eq!(rescued(&done), [("fan1", false), ("fan2", false), ("fan3", false)]);
        d.start().unwrap();
        d.stop().unwrap();
        assert!(!io.writes().iter().any(|w| matches!(w[0], 0x60 | 0x62)), "{pid:04x}");
        // Nor can one go out: the interval, the detection, a duty for any channel.
        let mut g = open_gate(pid);
        assert!(g.check(&golden(G15)).is_err());
        assert!(g.check(&golden(G16)).is_err());
        for n in 0..8 {
            for duty in [0, 40, 100] {
                assert!(g.check(&variant_de::duty(n, duty)).is_err(), "{pid:04x} fan {n}");
            }
        }
    }
}

/// Part 1's variant D packets, unchanged, on channels 1–2 (2005, 200B) or 1–6 (201B).
#[test]
fn part_2_a_motherboard_takes_part_1s_frames() {
    let ring = grb(&golden(G12_COLOURS)[4..28]);
    for pid in BOARDS {
        // An Aer RGB 2 120 mm (8 LEDs) on channel 2: golden packet 12.
        let (mut d, io) = open_with(
            pid,
            &[golden(G2), accessories_reply(&[&[0x13], &[0x0B]])],
        );
        let mut frame = vec![Rgb::new(1, 2, 3); 18];
        frame.extend(&ring);
        io.clear();
        d.write_frame(&frame).unwrap();
        let m = messages(&io);
        assert_eq!(m.len(), 4, "{pid:04x}");
        assert_eq!(m[2..], [golden(G12_COLOURS), golden(G12_APPLY)]);
    }
    // 24 LEDs on the B650E's third channel: golden packet 14.
    let first = golden(G14_FIRST);
    let second = golden(G14_SECOND);
    let mut colours = grb(&first[4..]);
    colours.extend(grb(&second[4..16]));
    let (mut d, io) = open_with(
        0x201B,
        &[
            golden(G2),
            accessories_reply(&[&[0x13], &[0x13], &[0x1D], &[], &[], &[]]),
        ],
    );
    let mut frame = vec![Rgb::BLACK; 36];
    frame.extend(&colours);
    io.clear();
    d.write_frame(&frame).unwrap();
    let m = messages(&io);
    assert_eq!(m[m.len() - 3..], [first, second, golden(G14_APPLY)]);
    // Channels 4 to 6 report nothing, and nothing goes to them.
    assert!(m.iter().all(|w| w[2] <= 0x04));
}

/// A channel that reports nothing may hold a plain ARGB strip (question 26): a port of
/// 0 LEDs the user sizes, which gets nothing until then.
#[test]
fn part_2_a_motherboards_silent_channel_is_a_port_the_user_sizes() {
    let (mut d, io) = open_with(0x201B, &[golden(G2), accessories_reply(&[&[0x13], &[], &[], &[], &[], &[]])]);
    let zones: Vec<(&str, usize, Option<[usize; 2]>)> = d
        .zones()
        .iter()
        .map(|z| (z.name.as_str(), z.led_count, z.resizable))
        .collect();
    assert_eq!(
        zones,
        [
            ("Channel 1, F120 RGB", 18, None),
            ("Channel 2", 0, Some([0, 40])),
            ("Channel 3", 0, Some([0, 40])),
            ("Channel 4", 0, Some([0, 40])),
            ("Channel 5", 0, Some([0, 40])),
            ("Channel 6", 0, Some([0, 40])),
        ]
    );
    assert!(d.notes.iter().any(|n| n.contains("plain ARGB strip")));
    assert!(d.notes.iter().any(|n| n.contains("nobody has tried it")));
    io.clear();
    d.write_frame(&[Rgb::WHITE; 18]).unwrap();
    assert!(messages(&io).iter().all(|m| m[2] == 0x01), "nothing to the empty ports");
    // 30 LEDs on the fifth: its frames go out on its mask (channel 1's again, as a
    // new size sends every channel).
    d.set_zone_size(4, 30).unwrap();
    assert!(d.set_zone_size(4, 41).is_err());
    io.clear();
    d.write_frame(&[Rgb::WHITE; 48]).unwrap();
    let heads: Vec<[u8; 3]> = messages(&io).iter().map(|m| [m[0], m[1], m[2]]).collect();
    assert_eq!(
        heads,
        [
            [0x22, 0x10, 0x01],
            [0x22, 0xA0, 0x01],
            [0x22, 0x10, 0x10],
            [0x22, 0x11, 0x10],
            [0x22, 0xA0, 0x10],
        ]
    );
    // A controller of the D family that isn't a board keeps its old ways: a silent
    // channel has no zones.
    let (d, _) = open_with(0x2020, &[golden(G2), accessories_reply(&[&[0x13], &[], &[], &[], &[], &[]])]);
    assert_eq!(d.zones().len(), 1);
}

/// Question 25: where the accessory reply names another number of channels than
/// the model's, the smaller one counts, and the user is told.
#[test]
fn part_2_a_motherboard_whose_reply_disagrees_uses_the_fewer_channels() {
    let six: Vec<&[u8]> = vec![&[0x13]; 6];
    let (d, _) = open_with(0x2005, &[golden(G2), accessories_reply(&six)]);
    assert_eq!(d.zones().len(), 2);
    assert!(d.notes.iter().any(|n| n == "It reports 6 lighting channels, not 2: Candela uses 2."));
    let mut g = d.port.gate.clone();
    assert!(g.check(&msg64(&variant_de::apply(0x02))).is_ok());
    assert!(g.check(&msg64(&variant_de::apply(0x04))).is_err());
    let (d, _) = open_with(0x201B, &[golden(G2), accessories_reply(&six[..4])]);
    assert_eq!(d.zones().len(), 4);
    assert!(d.notes.iter().any(|n| n == "It reports 4 lighting channels, not 6: Candela uses 4."));
    let mut g = d.port.gate.clone();
    assert!(g.check(&msg64(&variant_de::apply(0x08))).is_ok());
    assert!(g.check(&msg64(&variant_de::apply(0x10))).is_err());
    // As many as the model's: no note. No reply at all: no lighting, as on any D.
    let (d, _) = open_with(0x201B, &[golden(G2), accessories_reply(&six)]);
    assert!(!d.notes.iter().any(|n| n.contains("lighting channels, not")));
    let (d, _) = open_with(0x2005, &[golden(G2)]);
    assert_eq!(d.total_leds(), 0);
    assert!(!d.notes.iter().any(|n| n.contains("nobody has tried it")));
}

/// A board whose channels all report nothing has only ports of 0 LEDs: nothing goes out
/// at a stop, so "When Candela stops" isn't offered until a port has LEDs.
#[test]
fn part_2_a_board_with_only_empty_ports_offers_nothing_for_the_stop() {
    let silent: Vec<&[u8]> = vec![&[]; 2];
    let (mut d, io) = open_with(0x2005, &[golden(G2), accessories_reply(&silent)]);
    assert_eq!(d.zones().len(), 2);
    assert_eq!(d.total_leds(), 0);
    assert!(d.options().iter().all(|o| o.key != OPTION_ON_STOP && o.key != OPTION_STOP_COLOUR));
    io.clear();
    d.stop().unwrap();
    assert!(io.writes().is_empty(), "nothing at a stop");
    // A port with LEDs: offered again.
    d.set_zone_size(1, 12).unwrap();
    assert!(d.options().iter().any(|o| o.key == OPTION_ON_STOP));
    assert!(d.options().iter().any(|o| o.key == OPTION_STOP_COLOUR));
}

/// What is attached (question 26): a board's channel that reports nothing is unknown,
/// not "nothing, 0 LEDs", as a plain ARGB strip may be on it; one that reports an
/// accessory names it. A hub's silent channel stays empty.
#[test]
fn part_2_a_motherboards_silent_channel_is_unknown_when_asked_what_is_attached() {
    let reply = || accessories_reply(&[&[0x13], &[], &[], &[], &[], &[]]);
    let (mut d, io) = open_with(0x201B, &[golden(G2), reply()]);
    assert_eq!(d.detection(), candela_core::Detection::READS);
    io.clear();
    io.push_reply(reply());
    let found = d.detect_attached().unwrap();
    assert_eq!(messages(&io), vec![variant_de::accessories_request().to_vec()], "only the read");
    assert_eq!(found.channels.len(), 6);
    assert_eq!(found.channels[0].leds, Some(18));
    assert!(!found.channels[0].unknown);
    for (c, ch) in found.channels.iter().enumerate().skip(1) {
        assert_eq!(ch.name, format!("Channel {}", c + 1));
        assert!(ch.unknown && ch.devices.is_empty() && ch.leds.is_none(), "{ch:?}");
    }
    assert!(found.fans.is_empty(), "a board has no fans");
    // The HUE 2 (not a board): a silent channel is nothing, 0 LEDs, as before.
    let (mut d, io) = open_with(0x2001, &[golden(G2), golden(G13)]);
    io.push_reply(accessories_reply(&[&[0x13], &[], &[], &[]]));
    let found = d.detect_attached().unwrap();
    assert!(!found.channels[1].unknown);
    assert_eq!(found.channels[1].leds, Some(0));
}

/// Like every id of section 2.1: only the vendor collection FF00:01, only as itself.
#[test]
fn part_2_a_motherboard_without_the_vendor_collection_stays_closed() {
    for pid in BOARDS {
        let found = Found {
            vid: NZXT,
            pid,
            usage_page: 0xFF00,
            usage: 0x01,
        };
        let entry = SUPPORTED.iter().find(|e| e.pid == Some(pid)).unwrap();
        assert_eq!(models::admit(&found, entry).unwrap().pid, pid);
        for (usage_page, usage) in [(0xFF00, 0x02), (0x0001, 0x06), (0, 0)] {
            let why = models::admit(&Found { usage_page, usage, ..found }, entry).unwrap_err();
            assert!(why.contains("only the vendor collection FF00:01"), "{why}");
        }
        let other = SUPPORTED.iter().find(|e| e.pid == Some(0x2020)).unwrap();
        assert!(models::admit(&found, other).is_err());
    }
}

/// Golden packet 16 is the Kraken Plus 360 RGB's pump table in its unsaved form; the
/// saved form differs in byte 2 alone. Neither goes out, nor anything else, as the
/// cooler is never opened (part 2, question 28). This replaces the tests of its pump
/// table, its answer and its unsaved form.
#[test]
fn part_2_golden_16_the_kraken_plus_360_gets_no_pump_table() {
    let mut unsaved = vec![0x72, 0x01, 0x01, 0x00];
    unsaved.extend([0x3C; 41]);
    let mut saved = unsaved.clone();
    saved[2] = 0x00;
    for like in MODELS.iter().filter(|m| m.variant.kraken_b()) {
        for windows in [false, true] {
            let mut g = Gate::on(Model { pid: 0x3016, ..*like }, windows);
            g.between_frames(true);
            for m in [&unsaved, &saved] {
                for len in [64, 512] {
                    assert!(g.check(&padded(m, len)).is_err());
                }
            }
        }
    }
    let io = MockIo::new();
    let fake: &'static Model = Box::leak(Box::new(Model {
        pid: 0x3016,
        ..*model(0x3014)
    }));
    io.push_reply(firmware_reply([1, 0, 0]));
    assert!(connect(io.clone(), fake, meta()).is_err());
    assert!(io.writes().is_empty());
}

/// A device that is gone while nothing changes: the service hears of it with the next read
/// of the speeds, which Candela itself shows only as missing.
#[test]
fn a_device_that_is_gone_is_noticed_though_no_speed_changes() {
    // (The Kraken Plus 360 RGB was here too until the third check left it unopened.)
    for (pid, channel) in [(0x1711, "fan1"), (0x300E, "pump"), (0x300C, "pump"), (0x1714, "fan1"), (0x2007, "pump")] {
        let mock = MockIo::new();
        for r in usual_replies(pid) {
            mock.push_reply(r);
        }
        let (io, pulled) = pulled::cable(mock);
        let mut d = connect_on(io, model(pid), meta(), false).unwrap();
        let noticed = pulled::noticed(&mut d, channel, &pulled, |d| {
            // The detection is over, and the next status due.
            if d.detecting.is_some() {
                d.detecting = Instant::now().checked_sub(C_DETECTION);
            }
            d.asked = None;
        });
        assert_eq!(noticed, Some(1), "{}", d.model.name);
    }
}

/// The parts of a plain port and the accessories the controller recognises are the
/// same things: the LED counts agree.
#[test]
fn the_parts_have_the_counts_of_the_accessories() {
    let set = candela_core::products::component::ComponentSet::with_builtins();
    for (code, ids) in [
        (0x01, &["nzxt.hue_plus_strip"][..]),
        (0x02, &["nzxt.aer_rgb_120", "nzxt.aer_rgb_140"]),
        (0x04, &["nzxt.hue_2_strip_300"]),
        (0x05, &["nzxt.hue_2_strip_250"]),
        (0x06, &["nzxt.hue_2_strip_200"]),
        (0x08, &["nzxt.cable_comb"]),
        (0x09, &["nzxt.underglow_300"]),
        (0x0A, &["nzxt.underglow_200"]),
        (0x0B, &["nzxt.aer_rgb_2_120"]),
        (0x0C, &["nzxt.aer_rgb_2_140"]),
        (0x13, &["nzxt.f120_rgb"]),
        (0x14, &["nzxt.f140_rgb"]),
        (0x15, &["nzxt.f120_rgb_duo"]),
        (0x16, &["nzxt.f140_rgb_duo"]),
        (0x17, &["nzxt.f120_rgb_core", "nzxt.f140_rgb_core"]),
        (0x1B, &["nzxt.f240_rgb_core"]),
        (0x1C, &["nzxt.f280_rgb_core"]),
        (0x1D, &["nzxt.f360_rgb_core"]),
        (0x1F, &["nzxt.f420_rgb_core"]),
        (0x2C, &["nzxt.f120_ultra"]),
        (0x2D, &["nzxt.f140_ultra"]),
        (0x2E, &["nzxt.f240_ultra"]),
        (0x2F, &["nzxt.f280_ultra"]),
        (0x30, &["nzxt.f360_ultra"]),
        (0x32, &["nzxt.f420_ultra"]),
    ] {
        let accessory = models::find_accessory(code).unwrap();
        for id in ids {
            let def = &set.get(id).unwrap_or_else(|| panic!("{id}")).def;
            assert_eq!(Some(def.led_count()), accessory.leds.map(usize::from), "{id}");
        }
    }
}

// ---- The emergency service's rescue (`rescue.rs`) ----

/// The emergency service's sets, as it asks for them.
fn rescue_sets(sets: &[(&str, FanSet)]) -> Vec<(String, FanSet)> {
    sets.iter().map(|(c, s)| (c.to_string(), *s)).collect()
}

/// Which channels a rescue says are done.
fn rescued(done: &[(String, DeviceResult<()>)]) -> Vec<(&str, bool)> {
    done.iter().map(|(c, r)| (c.as_str(), r.is_ok())).collect()
}

/// An A table of `channel`: runs of (points, duty) in order, 36 points in all.
fn a_table(channel: variant_a::Channel, runs: &[(usize, u8)]) -> Vec<Vec<u8>> {
    let duties: Vec<u8> = runs.iter().flat_map(|&(n, d)| std::iter::repeat_n(d, n)).collect();
    assert_eq!(duties.len(), variant_a::POINTS);
    duties
        .iter()
        .enumerate()
        .map(|(i, &d)| variant_a::point(channel, i, d).to_vec())
        .collect()
}

/// A B table of `channel` with `flags`, every point at 100 %.
fn b_full(channel: u8, flags: [u8; 2]) -> Vec<u8> {
    let mut m = msg64(&[0x72, channel, flags[0], flags[1]]);
    m[4..44].fill(100);
    m
}

/// A cooler that answers when it is written to: after each write whose first byte
/// is `on`, the next of `replies` comes (a status after a status request, or the
/// X53's own status after a table).
struct Answers {
    io: MockIo,
    on: u8,
    replies: std::collections::VecDeque<Vec<u8>>,
}

impl HidIo for Answers {
    fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
        let n = self.io.write(data)?;
        if data[0] == self.on
            && let Some(r) = self.replies.pop_front()
        {
            self.io.push_reply(r);
        }
        Ok(n)
    }
    fn read_timeout(&mut self, buf: &mut [u8], ms: i32) -> DeviceResult<usize> {
        self.io.read_timeout(buf, ms)
    }
    fn send_feature_report(&mut self, _: &[u8]) -> DeviceResult<()> {
        unreachable!()
    }
    fn get_feature_report(&mut self, _: &mut [u8]) -> DeviceResult<usize> {
        unreachable!()
    }
}

/// Opens `pid` as [`open`] does, answering writes that start with `on` with `replies`.
fn answering(pid: u16, on: u8, replies: Vec<Vec<u8>>) -> (Nzxt<Answers>, MockIo) {
    let io = MockIo::new();
    for r in usual_replies(pid) {
        io.push_reply(r);
    }
    let cooler = Answers {
        io: io.clone(),
        on,
        replies: replies.into(),
    };
    (connect_on(cooler, model(pid), meta(), false).unwrap(), io)
}

/// What a B Kraken's status follows: the BX's comes after a table, the others'
/// answers a status request.
fn status_after(pid: u16) -> u8 {
    if model(pid).variant == Variant::Bx { 0x72 } else { 0x74 }
}

#[test]
fn every_pump_and_fan_channel_is_rescued_by_one_set() {
    for m in MODELS {
        let (d, _) = open(m.pid);
        for c in d.fan_channels() {
            assert_eq!(c.rescued_by, candela_core::RescueBy::OneSet, "{} {}", m.name, c.id);
        }
    }
}

/// What the emergency service does with a Kraken X42–X72 it opened afresh (its status
/// came at the open; never started): both tables together, the pump's first, as at
/// the first takeover; a channel not asked for gets full speed with them. Nothing
/// else goes out.
#[test]
fn the_emergency_service_rescues_an_a_kraken_with_one_set() {
    use variant_a::Channel::{Fan, Pump};
    let pump_full = a_table(Pump, &[(36, 100)]);
    let fan_full = a_table(Fan, &[(36, 100)]);
    // Candela's sloped tables for a hand-back.
    let pump_sloped = a_table(Pump, &[(15, 60), (10, 70), (8, 85), (3, 100)]);
    let fan_sloped = a_table(Fan, &[(10, 25), (10, 40), (10, 65), (5, 85), (1, 100)]);
    for (sets, expected) in [
        (vec![("pump", FanSet::Duty(100.0)), ("fan", FanSet::Hardware)], [&pump_full, &fan_sloped]),
        (vec![("pump", FanSet::Hardware), ("fan", FanSet::Duty(100.0))], [&pump_sloped, &fan_full]),
        // One channel alone: the other's table goes with it, at full speed.
        (vec![("pump", FanSet::Hardware)], [&pump_sloped, &fan_full]),
        (vec![("fan", FanSet::Duty(100.0))], [&pump_full, &fan_full]),
    ] {
        let (mut d, io) = open(0x170E);
        io.clear();
        let done = d.rescue_fans(&rescue_sets(&sets));
        assert!(done.iter().all(|(_, r)| r.is_ok()), "{sets:?}: {done:?}");
        assert_eq!(io.writes(), [expected[0].as_slice(), expected[1].as_slice()].concat(), "{sets:?}");
    }
}

/// The Krakens from the X53 on, opened afresh (the start messages went out at the
/// open): one table per channel, the pump's first, then the status, which shows the
/// duty (asked for on the Z and the newer coolers, sent by itself on the X, after the
/// table: question 27). Nothing else goes out.
#[test]
fn the_emergency_service_rescues_b_krakens_with_one_set() {
    for pid in [0x2007, 0x2014, 0x3008, 0x300E, 0x300C, 0x3012, 0x3014] {
        let m = model(pid);
        let fan = m.cooling == (Cooling::Kraken { fan: true });
        let flags = |channel| variant_b::flags(m.variant, channel);
        let mut fan_sloped = golden(G9);
        fan_sloped[2..4].copy_from_slice(&flags(variant_b::FAN));
        let mut pump_sloped = golden(G10);
        pump_sloped[2..4].copy_from_slice(&flags(variant_b::PUMP));
        let pump_full = b_full(variant_b::PUMP, flags(variant_b::PUMP));
        let fan_full = b_full(variant_b::FAN, flags(variant_b::FAN));
        for (pump, fan_set) in [(FanSet::Duty(100.0), FanSet::Hardware), (FanSet::Hardware, FanSet::Duty(100.0))] {
            // Its status at full speed: the answer to `74 01`, or the X's own.
            let full = b_status((30, 0), (2800, 100), (1800, 100));
            let (mut d, io) = answering(pid, status_after(pid), vec![full]);
            io.clear();
            let mut sets = vec![("pump", pump)];
            let mut expected = vec![if pump == FanSet::Hardware { pump_sloped.clone() } else { pump_full.clone() }];
            if fan {
                sets.push(("fan", fan_set));
                expected.push(if fan_set == FanSet::Hardware { fan_sloped.clone() } else { fan_full.clone() });
            }
            // A duty is read back; a hand-back's isn't (it follows the liquid).
            if m.variant.asks_status() && sets.iter().any(|(_, s)| matches!(s, FanSet::Duty(_))) {
                expected.push(golden(G5));
            }
            let done = d.rescue_fans(&rescue_sets(&sets));
            assert!(done.iter().all(|(_, r)| r.is_ok()), "{}: {done:?}", m.name);
            assert_eq!(messages(&io), expected, "{}", m.name);
            if sets.iter().any(|(_, s)| matches!(s, FanSet::Duty(_))) {
                assert!(io.replies.lock().unwrap().is_empty(), "{}: read back", m.name);
            }
        }
    }
}

/// The Kraken Plus 360 RGB's rescue was tested here; the third check left it
/// unopened (part 2, question 28). In its place, the Krakens whose screens Candela
/// streams: the emergency service streams none, so the frame lock their tables take is
/// free, and nothing waits for it (part 1, question 28).
#[test]
fn the_emergency_service_rescues_a_streamed_kraken_without_waiting_for_its_screen() {
    for pid in frames::STREAMED {
        let full = b_status((30, 0), (2800, 100), (1800, 100));
        let (mut d, io) = answering(pid, 0x74, vec![full]);
        io.clear();
        let both = rescue_sets(&[("pump", FanSet::Duty(100.0)), ("fan", FanSet::Duty(100.0))]);
        let done = d.rescue_fans(&both);
        assert_eq!(rescued(&done), [("pump", true), ("fan", true)], "{done:?}");
        let flags = |channel| variant_b::flags(Variant::Bn, channel);
        assert_eq!(
            messages(&io),
            [
                b_full(variant_b::PUMP, flags(variant_b::PUMP)),
                b_full(variant_b::FAN, flags(variant_b::FAN)),
                golden(G5)
            ],
            "{pid:04x}"
        );
        assert!(frame_lock(&d.unit).try_lock().is_ok(), "nothing holds it afterwards");
    }
}

/// C, opened afresh: the Grid+ V3's start reports (the Smart Device V1 had them at
/// the open), its first status, which ends its own detection, then every fan at full
/// speed, those not asked for too: the start may have changed each one's duty.
#[test]
fn the_emergency_service_rescues_c_controllers_with_one_set() {
    let (mut d, io) = open(0x1711);
    assert!(io.writes().is_empty(), "nothing at the open");
    io.push_reply(c_status(1, 2, 0x00, 0));
    let done = d.rescue_fans(&rescue_sets(&[("fan2", FanSet::Duty(100.0))]));
    assert_eq!(rescued(&done), [("fan2", true)], "{done:?}");
    let mut expected = vec![golden(G21_DETECT), golden(G21_REPORTS)];
    expected.extend((0..6).map(|n| variant_c::duty(n, 100).to_vec()));
    assert_eq!(io.writes(), expected);

    let (mut d, io) = open(0x1714);
    io.clear();
    let done = d.rescue_fans(&rescue_sets(&[("fan1", FanSet::Duty(100.0)), ("fan3", FanSet::Duty(100.0))]));
    assert_eq!(rescued(&done), [("fan1", true), ("fan3", true)], "{done:?}");
    let expected: Vec<Vec<u8>> = (0..3).map(|n| variant_c::duty(n, 100).to_vec()).collect();
    assert_eq!(io.writes(), expected);
}

/// D and E, opened afresh: the update interval, fan detection and its answer, then
/// every fan at full speed, those not asked for too: the detection reset each one's
/// duty. Changed in the third check (question 29): a channel the detection found
/// empty gets full speed as well, where it did nothing before; and the H1 V2 gets
/// interval code 01 (question 30). Then the status, which shows the duty on the fans
/// it found. Nothing else goes out.
#[test]
fn the_emergency_service_rescues_d_and_e_controllers_with_one_set() {
    let (mut d, io) = open(0x2006);
    io.clear();
    io.push_reply(detection_reply(&[2, 1, 0]));
    let mut status = golden(G19);
    status[40..42].copy_from_slice(&[100, 100]);
    io.push_reply(status);
    let done = d.rescue_fans(&rescue_sets(&[("fan1", FanSet::Duty(100.0))]));
    assert_eq!(rescued(&done), [("fan1", true)], "{done:?}");
    assert_eq!(
        messages(&io),
        vec![
            golden(G15),
            golden(G16),
            variant_de::duty(0, 100).to_vec(),
            variant_de::duty(1, 100).to_vec(),
            variant_de::duty(2, 100).to_vec()
        ],
        "fan 3 is empty, and gets full speed too"
    );
    // Asked for, an empty channel gets it as well, and isn't read back: it reports
    // no duty of its own.
    let (mut d, io) = open(0x2006);
    io.clear();
    io.push_reply(detection_reply(&[2, 1, 0]));
    let mut status = golden(G19);
    status[40..42].copy_from_slice(&[100, 100]);
    io.push_reply(status);
    let done = d.rescue_fans(&rescue_sets(&[("fan3", FanSet::Duty(100.0))]));
    assert_eq!(rescued(&done), [("fan3", true)], "{done:?}");
    assert!(messages(&io).contains(&variant_de::duty(2, 100).to_vec()));

    let (mut d, io) = open(0x2015);
    io.clear();
    io.push_reply(detection_reply(&[2, 2]));
    let mut status = golden(G20);
    status[25] = 100;
    status[30] = 100;
    io.push_reply(status);
    let done = d.rescue_fans(&rescue_sets(&[("fan2", FanSet::Duty(100.0))]));
    assert_eq!(rescued(&done), [("fan2", true)], "{done:?}");
    let e_interval = padded(&[0x60, 0x02, 0x01, 0xE8, 0x01, 0x01, 0xE8, 0x01], 64);
    assert_eq!(
        messages(&io),
        vec![e_interval, golden(G16), variant_de::duty(0, 100).to_vec(), variant_de::duty(1, 100).to_vec()]
    );
}

/// The hub, opened afresh (the start line went out at the open): the duty of the fan
/// asked for, which changes only that fan, then the status. Nothing else goes out.
/// (The Control Hub Lite was rescued alike until the third check left it unopened.)
#[test]
fn the_emergency_service_rescues_hub_fans_with_one_set() {
    let (mut d, io) = open(0x2022);
    io.clear();
    let mut status = hub_status();
    status[41] = 100;
    io.push_reply(status);
    let done = d.rescue_fans(&rescue_sets(&[("fan2", FanSet::Duty(100.0))]));
    assert_eq!(rescued(&done), [("fan2", true)], "{done:?}");
    assert_eq!(messages(&io), vec![variant_de::duty(1, 100).to_vec()]);
}

/// A device that isn't ready fails the channels that wait for it, and the next try
/// (the emergency service's, 2 s later) goes on from there; one that is gone says so.
#[test]
fn the_emergency_service_waits_for_a_device_that_isnt_ready() {
    let both = rescue_sets(&[("pump", FanSet::Duty(100.0)), ("fan", FanSet::Duty(100.0))]);
    // A without a status: its firmware is unknown, nothing goes out; then it comes.
    let (mut d, io) = open_with(0x170E, &[]);
    let done = d.rescue_fans(&both);
    assert_eq!(rescued(&done), [("pump", false), ("fan", false)]);
    assert!(done[0].1.as_ref().unwrap_err().to_string().contains("firmware is unknown"));
    assert!(io.writes().is_empty());
    io.push_reply(a_status([6, 0, 0, 2]));
    let done = d.rescue_fans(&both);
    assert_eq!(rescued(&done), [("pump", true), ("fan", true)]);
    assert_eq!(io.writes().len(), 72);
    // A below firmware 4 takes no tables.
    let (mut d, io) = open_with(0x170E, &[a_status([3, 0, 0, 9])]);
    let done = d.rescue_fans(&both);
    assert!(matches!(done[0].1, Err(DeviceError::Unsupported(_))), "{done:?}");
    assert!(io.writes().is_empty());

    // B: a status after the table that still shows the duty from before. Changed in
    // the third check (question 26): the table wasn't sent again on the next try, and
    // a cooler that missed it kept the crashed process's table; now it goes out again
    // on every try while the read-back shows another duty, one table a try.
    let (mut d, io) = answering(
        0x300E,
        0x74,
        vec![
            b_status((30, 0), (2000, 60), (1000, 60)),
            b_status((30, 0), (2000, 60), (1000, 60)),
            b_status((30, 0), (2800, 100), (1000, 60)),
            b_status((30, 0), (2800, 100), (1000, 60)),
        ],
    );
    io.clear();
    let pump = rescue_sets(&[("pump", FanSet::Duty(100.0))]);
    let table = b_full(0x01, [0x01, 0x00]);
    let done = d.rescue_fans(&pump);
    assert!(done[0].1.as_ref().unwrap_err().to_string().contains("it reads 60 %, not 100 %"));
    assert_eq!(messages(&io), [table.clone(), golden(G5)]);
    for (again, ok) in [(true, false), (true, true), (false, true)] {
        io.clear();
        d.asked = None;
        assert_eq!(rescued(&d.rescue_fans(&pump)), [("pump", ok)]);
        let expected = if again {
            vec![table.clone(), golden(G5)]
        } else {
            vec![golden(G5)]
        };
        assert_eq!(messages(&io), expected, "again: {again}, done: {ok}");
    }

    // C without a status since its start: the duties go out once the detection time
    // is up, but don't count; its first status ends the detection, and they go out
    // again.
    let (mut d, io) = open(0x1711);
    let fan1 = rescue_sets(&[("fan1", FanSet::Duty(100.0))]);
    let done = d.rescue_fans(&fan1);
    assert!(done[0].1.as_ref().unwrap_err().to_string().contains("may not be over"), "{done:?}");
    let duties: Vec<Vec<u8>> = (0..6).map(|n| variant_c::duty(n, 100).to_vec()).collect();
    assert_eq!(io.writes(), [vec![golden(G21_DETECT), golden(G21_REPORTS)], duties.clone()].concat());
    io.clear();
    io.push_reply(c_status(0, 2, 0x00, 0));
    assert_eq!(rescued(&d.rescue_fans(&fan1)), [("fan1", true)]);
    assert_eq!(io.writes(), duties, "no new start");

    // D whose detection doesn't answer: the duties go out, but don't count; its
    // answer comes later, so they go out again, to the fans it found.
    let (mut d, io) = open(0x2006);
    io.clear();
    let two = rescue_sets(&[("fan1", FanSet::Duty(100.0)), ("fan3", FanSet::Duty(100.0))]);
    let done = d.rescue_fans(&two);
    assert_eq!(rescued(&done), [("fan1", false), ("fan3", false)]);
    assert!(done[0].1.as_ref().unwrap_err().to_string().contains("detection hasn't answered"));
    let duty = |n| variant_de::duty(n, 100).to_vec();
    assert_eq!(messages(&io), [golden(G15), golden(G16), duty(0), duty(1), duty(2)]);
    // Changed in the third check (question 29): fan 3, which the detection then finds
    // empty, failed here ("found no fan") and got nothing; now it gets full speed too.
    io.clear();
    io.push_reply(detection_reply(&[2, 2, 0]));
    let done = d.rescue_fans(&two);
    assert_eq!(rescued(&done), [("fan1", true), ("fan3", true)]);
    assert_eq!(messages(&io), [duty(0), duty(1), duty(2)], "no new detection");
    io.clear();
    d.rescue_fans(&two[1..]);
    assert!(io.writes().is_empty(), "nothing new to send");

    // A device that is gone.
    for (pid, channel) in [(0x300E, "pump"), (0x2006, "fan1"), (0x1711, "fan1"), (0x2022, "fan1")] {
        let mock = MockIo::new();
        for r in usual_replies(pid) {
            mock.push_reply(r);
        }
        let (io, pulled) = pulled::cable(mock);
        let mut d = connect_on(io, model(pid), meta(), false).unwrap();
        pulled.store(true, std::sync::atomic::Ordering::SeqCst);
        let done = d.rescue_fans(&rescue_sets(&[(channel, FanSet::Duty(100.0))]));
        assert!(matches!(done[0].1, Err(DeviceError::Disconnected)), "{pid:04x}: {done:?}");
    }
}
