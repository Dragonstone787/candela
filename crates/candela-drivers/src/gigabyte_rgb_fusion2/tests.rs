//! Tests: what is never opened (section 2), the golden packets of section 13 byte
//! for byte, the allow-list against section 11, and the sequences of section 7.

use super::layout::{GIGABYTE, ITE, PAGE_VENDOR, USAGE_LIGHTING};
use super::*;
use crate::hid_util::MockIo;
use crate::{DetectOptions, Interface, Matcher, hid_lamparray, plan};
use serde_json::json;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// A 64-byte report from the bytes a golden packet lists (offsets such as "16:"
/// skipped), the rest zero.
fn packet(hex: &str) -> Vec<u8> {
    let mut out: Vec<u8> = hex
        .split_whitespace()
        .filter(|t| !t.ends_with(':'))
        .map(|t| u8::from_str_radix(t, 16).unwrap())
        .collect();
    assert!(out.len() <= LEN, "{hex}");
    out.resize(LEN, 0);
    out
}

/// Golden packet 2: an IT5702's identification block (Z490 Vision D, 1.0.10.0).
const IT5702_BLOCK: &str = "
    00: CC 01 00 07 01 00 0A 00 00 00 00 00 49 54 35 37
    16: 30 32 2D 47 49 47 41 42 59 54 45 20 56 31 2E 30
    32: 2E 31 30 2E 30 00 00 00 00 01 02 00 02 00 01 00
    48: 02 00 01 00 00 01 02 00 00 01 02 57 00 00 00 00";

/// Golden packet 3: an IT8297's (X570 Aorus Elite, 1.0.6.0), with 0x00 in byte 0.
const IT8297_BLOCK: &str = "
    00: 00 01 00 01 01 00 06 00 00 00 00 00 49 54 38 32
    16: 39 37 42 58 2D 47 42 58 35 37 30 00 00 00 00 00
    32: 00 00 00 00 00 00 00 00 00 00 00 00 02 00 01 00
    48: 02 00 01 00 00 01 02 00 00 01 97 82 00 00 00 00";

/// Golden packet 4: an IT5711's (1.0.27.5).
const IT5711_BLOCK: &str = "
    00: CC 01 00 01 01 00 1B 05 00 01 00 03 49 54 35 37
    16: 31 31 2D 47 49 47 41 42 59 54 45 20 56 31 2E 30
    32: 2E 32 37 2E 35 00 00 00 00 01 02 00 02 00 01 00
    48: 02 00 01 00 00 01 02 00 00 C0 11 57 00 01 02 00";

/// Golden packet 5: the IT5711's second block.
const IT5711_SECOND: &str = "
    00: CC 00 00 00 02 00 01 00 02 00 01 00 02 00 01 00
    16: 02 00 01 00";

/// A block with some bytes changed.
fn edited(block: &str, changes: &[(usize, u8)]) -> Vec<u8> {
    let mut raw = packet(block);
    for &(at, value) in changes {
        raw[at] = value;
    }
    raw
}

/// No published block for the IT82950 (section 2): the IT5702's without a chip id.
fn it82950_block() -> Vec<u8> {
    edited(IT5702_BLOCK, &[(56, 0), (57, 0), (58, 0), (59, 0)])
}

fn meta() -> Meta {
    Meta {
        id: format!("{DRIVER}:048d:5702:test"),
        location: "/dev/hidraw-test".into(),
        board: None,
    }
}

/// A controller of `chip` that answered with `blocks`, opened, and its mock with
/// nothing recorded yet.
fn opened_with(chip: Chip, blocks: &[Vec<u8>]) -> (Fusion<MockIo>, MockIo) {
    let io = MockIo::new();
    for b in blocks {
        io.push_feature_reply(b.clone());
    }
    let dev = match Fusion::connect(io.clone(), chip, meta(), Timing::ZERO) {
        Ok(dev) => dev,
        Err(e) => panic!("{chip:?} didn't open: {e}"),
    };
    io.clear();
    (dev, io)
}

fn it5702() -> (Fusion<MockIo>, MockIo) {
    opened_with(Chip::It5702, &[packet(IT5702_BLOCK)])
}

fn it5711() -> (Fusion<MockIo>, MockIo) {
    opened_with(Chip::It5711, &[packet(IT5711_BLOCK), packet(IT5711_SECOND)])
}

/// Why `connect` refused, and what was sent.
fn refused_with(chip: Chip, replies: &[Vec<u8>]) -> (String, Vec<Vec<u8>>) {
    let io = MockIo::new();
    for r in replies {
        io.push_feature_reply(r.clone());
    }
    match Fusion::connect(io.clone(), chip, meta(), Timing::ZERO) {
        Ok(_) => panic!("{chip:?} opened"),
        Err(e) => (e.to_string(), io.features()),
    }
}

fn names(dev: &Fusion<MockIo>) -> Vec<String> {
    dev.zones().iter().map(|z| z.name.clone()).collect()
}

/// `CC <command>` and zeros.
fn bare(command: u8) -> Vec<u8> {
    packet(&format!("CC {command:02X}"))
}

const BLACK: Rgb = Rgb::BLACK;
const RED: Rgb = Rgb::new(0xFF, 0, 0);
const GREEN: Rgb = Rgb::new(0, 0xFF, 0);
const BLUE: Rgb = Rgb::new(0, 0, 0xFF);
const ORANGE: Rgb = Rgb::new(0xFF, 0x80, 0);
const WHITE: Rgb = Rgb::new(0xFF, 0xFF, 0xFF);

// --- Never open (section 2) ------------------------------------------------------

fn found(vid: u16, pid: u16, page: u16, usage: u16) -> Option<&'static str> {
    Matcher::new(&[])
        .find(&Interface::new(vid, pid, 1, page, usage, ""))
        .map(|m| m.entry.driver)
}

#[test]
fn only_the_lighting_collection_of_the_five_products_is_opened() {
    let five = [
        (ITE, 0x8297),
        (ITE, 0x5702),
        (ITE, 0x5711),
        (ITE, 0x8950),
        (GIGABYTE, 0xA100),
    ];
    assert_eq!(SUPPORTED.len(), five.len());
    for (entry, (vid, pid)) in SUPPORTED.iter().zip(five) {
        assert_eq!((entry.vid, entry.pid), (vid, Some(pid)));
        assert_eq!(
            (entry.usage_page, entry.usage),
            (Some(0xFF89), Some(0x00CC))
        );
        assert!(entry.experimental && entry.driver == DRIVER);
        assert_eq!(found(vid, pid, PAGE_VENDOR, USAGE_LIGHTING), Some(DRIVER));
        assert!(admit(vid, pid, PAGE_VENDOR, USAGE_LIGHTING).is_ok());
        // The other collection of the lighting interface (usage 0x10, report 0x5A).
        assert_eq!(
            found(vid, pid, PAGE_VENDOR, 0x0010),
            None,
            "{vid:04x}:{pid:04x}"
        );
        assert!(admit(vid, pid, PAGE_VENDOR, 0x0010).is_err());
        // Any other page or usage.
        assert_ne!(found(vid, pid, 0xFF00, 0x00CC), Some(DRIVER));
        assert_ne!(found(vid, pid, PAGE_VENDOR, 0x00CD), Some(DRIVER));
        assert!(admit(vid, pid, 0x0059, 0x0001).is_err());
    }
    // On Windows the collection is the interface's second (`col02`): it matches
    // there too, on its usage.
    let windows = Interface::new(
        ITE,
        0x5711,
        1,
        PAGE_VENDOR,
        USAGE_LIGHTING,
        r"\\?\hid#vid_048d&pid_5711&mi_01&col02#7&1a2b3c&0&0001#{4d1e55b2-f16f-11cf-88cb-001111000030}",
    );
    assert_eq!(
        Matcher::new(&[]).find(&windows).map(|m| m.entry.driver),
        Some(DRIVER)
    );
}

#[test]
fn the_update_mode_and_ids_one_digit_off_are_never_opened() {
    // ITE's update mode, as it shows itself and on the lighting usage.
    assert_eq!(found(ITE, 0x57DB, 0xFF57, 0x00DB), None);
    assert_ne!(
        found(ITE, 0x57DB, PAGE_VENDOR, USAGE_LIGHTING),
        Some(DRIVER)
    );
    assert!(admit(ITE, 0x57DB, PAGE_VENDOR, USAGE_LIGHTING).is_err());
    assert!(admit(ITE, 0x57DB, 0xFF57, 0x00DB).is_err());
    for (vid, pid) in [
        (ITE, 0x8296),
        (ITE, 0x8298),
        (ITE, 0x8397),
        (ITE, 0x9297),
        (ITE, 0x5701),
        (ITE, 0x5703),
        (ITE, 0x5712),
        (ITE, 0x5710),
        (ITE, 0x5611),
        (ITE, 0x5702 + 0x1000),
        (ITE, 0x8951),
        (ITE, 0x8940),
        (ITE, 0x0950),
        (ITE, 0xA100),
        (ITE, 0xC195),
        (0x048C, 0x5702),
        (0x048E, 0x8297),
        (0x148D, 0x5711),
        (GIGABYTE, 0xA101),
        (GIGABYTE, 0xA000),
        (GIGABYTE, 0xB100),
        (GIGABYTE, 0x5702),
        (0x0415, 0xA100),
    ] {
        assert_ne!(
            found(vid, pid, PAGE_VENDOR, USAGE_LIGHTING),
            Some(DRIVER),
            "{vid:04x}:{pid:04x}"
        );
        assert!(admit(vid, pid, PAGE_VENDOR, USAGE_LIGHTING).is_err());
    }
}

#[test]
fn the_lamparray_interfaces_stay_closed_and_other_ite_lamparray_devices_dont() {
    // The LampArray collection on the IT5702 and IT5711: neither this driver nor,
    // as the device is Gigabyte's, the LampArray driver opens it.
    for pid in [0x5702, 0x5711] {
        assert_eq!(found(ITE, pid, 0x59, 0x01), None, "{pid:04x}");
        assert!(crate::claimed(ITE, pid, &[]));
        assert!(admit(ITE, pid, 0x59, 0x01).is_err());
    }
    // Only the five ids are claimed, never ITE's whole vendor id: a LampArray
    // keyboard backlight under 048d stays the LampArray driver's.
    assert!(!crate::claimed(ITE, 0xC195, &[]));
    assert_eq!(found(ITE, 0xC195, 0x59, 0x01), Some(hid_lamparray::DRIVER));
}

#[test]
fn one_device_per_controller_and_only_with_experimental_drivers_on() {
    // One IT5711 board with two controllers: its LampArray interface, then the
    // two collections of the lighting interface, as Windows lists them.
    let path = |n: u8| format!(r"\\?\hid#vid_048d&pid_5711&mi_01&col0{n}#x");
    let listed = vec![
        (
            0usize,
            Interface::new(ITE, 0x5711, 0, 0x59, 0x01, ""),
            "lamps".to_string(),
        ),
        (
            0,
            Interface::new(ITE, 0x5711, 1, PAGE_VENDOR, 0x10, &path(1)),
            "usage 10".to_string(),
        ),
        (
            0,
            Interface::new(ITE, 0x5711, 1, PAGE_VENDOR, USAGE_LIGHTING, &path(2)),
            "first".to_string(),
        ),
        (
            1,
            Interface::new(ITE, 0x5711, 1, PAGE_VENDOR, USAGE_LIGHTING, &path(2)),
            "second".to_string(),
        ),
    ];
    let matcher = Matcher::new(&[]);
    let on = DetectOptions {
        experimental: true,
        ..Default::default()
    };
    let planned: Vec<&str> = plan(&listed, |i: usize| i.to_string(), &matcher, &on)
        .into_iter()
        .map(|(_, m, path)| {
            assert_eq!(m.entry.driver, DRIVER);
            path
        })
        .collect();
    assert_eq!(planned, ["first", "second"]);
    let off = DetectOptions::default();
    assert!(plan(&listed, |i: usize| i.to_string(), &matcher, &off).is_empty());
}

// --- Identification (sections 5 and 7.1) -------------------------------------------

#[test]
fn golden_1_the_identification_goes_out_first_and_alone() {
    assert_eq!(messages::identify().to_vec(), packet("00: CC 60 00 00"));
    let cases = [
        (Chip::It8297, vec![packet(IT8297_BLOCK)], vec![bare(0x60)]),
        (Chip::It5702, vec![packet(IT5702_BLOCK)], vec![bare(0x60)]),
        (
            Chip::It5711,
            vec![packet(IT5711_BLOCK), packet(IT5711_SECOND)],
            vec![bare(0x60), bare(0x61)],
        ),
        (Chip::It82950, vec![it82950_block()], vec![bare(0x60)]),
        (Chip::GcUsb, vec![packet(IT5702_BLOCK)], vec![bare(0x60)]),
    ];
    for (chip, blocks, sent) in cases {
        let io = MockIo::new();
        for b in &blocks {
            io.push_feature_reply(b.clone());
        }
        let dev = Fusion::connect(io.clone(), chip, meta(), Timing::ZERO);
        assert!(dev.is_ok(), "{chip:?}");
        assert_eq!(io.features(), sent, "{chip:?}: nothing else at open");
    }
}

#[test]
fn golden_2_to_5_the_blocks_read_as_published() {
    let b = Block::parse(&packet(IT5702_BLOCK)).unwrap();
    assert_eq!(b.controller, 0);
    assert_eq!(b.version(), "1.0.10.0");
    assert_eq!(b.ranges, [0, 0]);
    assert_eq!(b.flags, 0);
    assert!(!b.dynamic_lighting());
    assert_eq!(b.name, "IT5702-GIGABYTE V1.0.10.0");
    assert_eq!(b.chip_name(), "IT5702");
    assert_eq!(b.words, [[2, 0, 1, 0]; 2]);
    assert_eq!(Order::from_word(b.words[0]), Some(Order::GRB));
    assert_eq!(b.chip_id, 0x5702_0100);
    assert_eq!(Chip::It5702.check_id(b.chip_id), ChipCheck::Confirmed);

    let b = Block::parse(&packet(IT8297_BLOCK)).unwrap();
    assert_eq!((b.version(), b.chip_name()), ("1.0.6.0".into(), "IT8297BX"));
    assert_eq!(b.name, "IT8297BX-GBX570");
    assert_eq!(b.chip_id, 0x8297_0100);
    assert_eq!(Chip::It8297.check_id(b.chip_id), ChipCheck::Confirmed);
    // One Windows capture carried a 65th byte (section 3).
    let mut longer = packet(IT8297_BLOCK);
    longer.push(0x61);
    assert_eq!(Block::parse(&longer).unwrap(), b);

    let b = Block::parse(&packet(IT5711_BLOCK)).unwrap();
    assert_eq!(b.version(), "1.0.27.5");
    assert_eq!(b.series(), (0x05, 0x1B));
    assert_eq!(b.range_code(Output::Header1), Some(0));
    assert_eq!(b.range_code(Output::Header3), Some(1));
    assert_eq!(b.range_code(Output::Header4), Some(0));
    assert_eq!(b.range_code(Output::Strip1), None);
    assert_eq!(b.flags, 0x03);
    assert!(b.dynamic_lighting());
    assert_eq!(b.chip_id, 0x5711_C000);
    assert_eq!(Chip::It5711.check_id(b.chip_id), ChipCheck::Confirmed);

    let s = Second::parse(&packet(IT5711_SECOND)).unwrap();
    assert_eq!(s.words, [[2, 0, 1, 0]; 4]);
    assert_eq!(messages::second_block().to_vec(), packet("CC 61"));
}

#[test]
fn a_block_that_doesnt_check_out_keeps_the_device_closed() {
    let bad = [
        edited(IT5702_BLOCK, &[(0, 0x5A)]),
        edited(IT5702_BLOCK, &[(1, 0x02)]),
        edited(IT5702_BLOCK, &[(1, 0x00)]),
        edited(IT5702_BLOCK, &[(12, b'X')]),
        edited(IT5702_BLOCK, &[(14, 0x07)]),
        edited(IT5702_BLOCK, &[(12, 0)]),
        packet("CC"),
    ];
    for raw in bad {
        let (why, sent) = refused_with(Chip::It5702, &[raw]);
        // The read worked, so no second try: nothing but the request went out.
        assert_eq!(sent, [bare(0x60)], "{why}");
    }
}

#[test]
fn a_failed_read_is_tried_once_more_after_50_ms() {
    assert_eq!(Timing::REAL.retry, Duration::from_millis(50));
    // A short block is a failed read; the second answer opens the device.
    let short = packet(IT5702_BLOCK)[..40].to_vec();
    let io = MockIo::new();
    io.push_feature_reply(short);
    io.push_feature_reply(packet(IT5702_BLOCK));
    assert!(Fusion::connect(io.clone(), Chip::It5702, meta(), Timing::ZERO).is_ok());
    assert_eq!(io.features(), [bare(0x60), bare(0x60)]);
    // No answer at all: two tries, then it gives up.
    let (_, sent) = refused_with(Chip::It5702, &[]);
    assert_eq!(sent, [bare(0x60), bare(0x60)]);
}

#[test]
fn a_device_that_is_gone_is_not_asked_again() {
    let flaky = Flaky::default();
    flaky.gone.store(true, Ordering::Relaxed);
    let r = Fusion::connect(flaky.clone(), Chip::It5702, meta(), Timing::ZERO);
    assert!(matches!(r, Err(DeviceError::Disconnected)));
    assert_eq!(flaky.io.features(), [bare(0x60)]);
}

#[test]
fn the_it5711_second_block_must_check_out_too() {
    let (_, sent) = refused_with(
        Chip::It5711,
        &[packet(IT5711_BLOCK), edited(IT5711_SECOND, &[(1, 0x01)])],
    );
    assert_eq!(sent, [bare(0x60), bare(0x61)]);
    let (_, sent) = refused_with(Chip::It5711, &[packet(IT5711_BLOCK)]);
    assert_eq!(
        sent,
        [bare(0x60), bare(0x61)],
        "no retry for the second block"
    );
}

#[test]
fn a_chip_id_naming_another_chip_keeps_it_closed() {
    let (why, sent) = refused_with(Chip::It5711, &[packet(IT5702_BLOCK)]);
    assert!(why.contains("57020100"), "{why}");
    assert_eq!(sent, [bare(0x60)]);
    let (_, sent) = refused_with(Chip::It8297, &[packet(IT5711_BLOCK)]);
    assert_eq!(sent, [bare(0x60)]);
    // The GC-USB module carries IT5702 silicon; unknown ids pass.
    assert_eq!(Chip::GcUsb.check_id(0x5702_0100), ChipCheck::Unknown);
    assert_eq!(Chip::GcUsb.check_id(0x8297_0100), ChipCheck::Contradicts);
    assert_eq!(Chip::It82950.check_id(0x8950_0000), ChipCheck::Unknown);
    assert_eq!(Chip::It82950.check_id(0x5711_C000), ChipCheck::Contradicts);
    assert_eq!(Chip::It5702.check_id(0x5701_0000), ChipCheck::Unknown);
    assert_eq!(Chip::It5702.check_id(0), ChipCheck::Unknown);
    let _ = opened_with(Chip::GcUsb, &[packet(IT5702_BLOCK)]);
    let _ = opened_with(Chip::It82950, &[it82950_block()]);
}

#[test]
fn a_block_is_read_only_right_after_its_request() {
    let io = MockIo::new();
    io.push_feature_reply(packet(IT5702_BLOCK));
    let mut port = Port::new(io.clone(), Gate::new(Variant::A));
    assert!(port.read_block().is_err());
    assert_eq!(
        io.feature_replies.lock().unwrap().len(),
        1,
        "nothing was read"
    );
    // Refused before it goes out: nothing sent, and still no read.
    assert!(port.send(&messages::apply(0xFF)).is_err());
    assert!(port.read_block().is_err());
    assert!(io.features().is_empty());
    port.send(&messages::identify()).unwrap();
    assert!(port.read_block().is_ok());
    assert!(port.read_block().is_err(), "one read per request");
}

// --- The allow-list (sections 6, 9 and 11) -----------------------------------------

/// A gate for `variant`, armed with room for any chain.
fn armed(variant: Variant) -> Gate {
    let mut gate = Gate::new(variant);
    gate.arm([1024; 6]);
    gate
}

const VARIANTS: [Variant; 4] = [Variant::A, Variant::B, Variant::C, Variant::D];

/// Every request of section 11, as its table writes them.
fn forbidden() -> Vec<Vec<u8>> {
    let mut list = vec![
        packet("CC 5E"),
        packet("CC 47 01"),
        packet("CC 47 00"),
        packet(
            "CC 33 02 00 01 00 02 00 01 00 00 01 02 00 00 01 02 00 00 01 02 00 02 00 01 00 02 00 \
             01 00 02 00 01 00 02 00 01 00",
        ),
        packet("CC 33"),
        packet("CC 34 00 00"),
        packet("CC 34 22 00"),
        packet("CC 34 44 44"),
        packet("CC 48 01"),
        packet("CC 48 00"),
        packet("CC 31 01"),
        packet("CC 31 00"),
        packet("CC 53"),
        packet("CC 54"),
    ];
    // The Gen2 scan, start and result.
    for command in [0x3C, 0x3D, 0x38, 0x39, 0x3E, 0x3F, 0x3A, 0x3B] {
        list.push(bare(command));
    }
    // The usage-0x10 collection's report 0x5A, at its own length and at 64.
    let mut short = vec![0x5A, 0x60];
    short.resize(17, 0);
    list.push(short);
    list.push(packet("5A 60"));
    list.push(packet("5A 28 FF"));
    list
}

#[test]
fn section_11_is_refused_on_every_variant() {
    for variant in VARIANTS {
        for gate in [Gate::new(variant), armed(variant)] {
            for report in forbidden() {
                assert!(gate.check(&report).is_err(), "{variant:?}: {report:02X?}");
            }
        }
    }
}

#[test]
fn only_the_command_bytes_of_section_6_pass() {
    for variant in VARIANTS {
        let gate = armed(variant);
        let slot_codes: Vec<u8> = (0..variant.slot_count())
            .filter_map(|s| variant.code(s))
            .collect();
        let outputs: Vec<u8> = variant.outputs().iter().map(|o| o.byte()).collect();
        for command in 0..=u8::MAX {
            let known = command == messages::IDENTIFY
                || command == messages::SECOND_BLOCK && variant == Variant::B
                || command == messages::APPLY
                || command == messages::PER_LED_SWITCH
                || slot_codes.contains(&command)
                || outputs.contains(&command);
            // The shapes section 6 gives, under every command byte.
            let mut shapes = vec![
                bare(command),
                packet(&format!("CC {command:02X} 01")),
                packet(&format!("CC {command:02X} 01 00 00 00")),
                packet(&format!(
                    "CC {command:02X} 01 00 00 00 00 00 00 00 00 01 FF 00 00 80 FF"
                )),
                packet(&format!("CC {command:02X} 00 00 03 FF 00 80")),
            ];
            let mut cycle = messages::colour_cycle(messages::EVERY_SLOT, variant.all_slots());
            cycle[1] = command;
            shapes.push(cycle.to_vec());
            for shape in shapes {
                if !known {
                    assert!(gate.check(&shape).is_err(), "{variant:?}: {shape:02X?}");
                }
            }
            // With nothing after it, only the requests that need nothing pass.
            let passes = gate.check(&bare(command)).is_ok();
            let bare_ok = command == messages::IDENTIFY
                || command == messages::SECOND_BLOCK && variant == Variant::B
                || command == messages::PER_LED_SWITCH
                || slot_codes.contains(&command);
            assert_eq!(passes, bare_ok, "{variant:?}: {command:02X}");
        }
    }
}

#[test]
fn before_the_identification_checks_out_only_it_passes() {
    for variant in VARIANTS {
        let gate = Gate::new(variant);
        assert!(gate.check(&messages::identify()).is_ok());
        assert_eq!(
            gate.check(&messages::second_block()).is_ok(),
            variant == Variant::B
        );
        for report in [
            messages::clear_slot(0x20),
            messages::apply(1),
            messages::per_led_switch(0),
            messages::static_colour(0x20, 1, [1, 2, 3]),
            messages::per_led(0x58, 0, &[[1, 2, 3]]),
        ] {
            assert!(gate.check(&report).is_err(), "{variant:?}: {report:02X?}");
        }
        // Identification requests carry nothing else.
        assert!(gate.check(&packet("CC 60 01")).is_err());
        assert!(gate.check(&packet("CC 61 00 00 00 00 01")).is_err());
    }
}

#[test]
fn reports_of_another_length_or_id_are_refused() {
    let gate = armed(Variant::B);
    let identify = messages::identify();
    assert!(gate.check(&identify[..63]).is_err());
    let mut longer = identify.to_vec();
    longer.push(0);
    assert!(gate.check(&longer).is_err());
    for id in [0x00, 0x5A, 0xCD, 0xFF] {
        let mut other = identify;
        other[0] = id;
        assert!(gate.check(&other).is_err(), "{id:02X}");
    }
}

#[test]
fn the_gate_keeps_to_the_variants_slots_masks_and_outputs() {
    let a = armed(Variant::A);
    let b = armed(Variant::B);
    // Slots 8 to 10 and their bits are the IT5711's.
    for code in [0x90, 0x91, 0x92] {
        assert!(a.check(&messages::clear_slot(code)).is_err());
        assert!(b.check(&messages::clear_slot(code)).is_ok());
    }
    assert!(a.check(&messages::apply(0x7FF)).is_err());
    assert!(b.check(&messages::apply(0x7FF)).is_ok());
    assert!(b.check(&messages::apply(0xFFF)).is_err());
    // Never an apply with mask 0 (section 7.3).
    for variant in VARIANTS {
        assert!(armed(variant).check(&messages::apply(0)).is_err());
    }
    // Outputs 0x62 to 0x65 are the IT5711's; the GC-USB module has 0x58 only.
    for output in [0x62, 0x63, 0x64, 0x65] {
        assert!(
            a.check(&messages::per_led(output, 0, &[[1, 2, 3]]))
                .is_err()
        );
        assert!(b.check(&messages::per_led(output, 0, &[[1, 2, 3]])).is_ok());
    }
    let d = armed(Variant::D);
    assert!(d.check(&messages::per_led(0x58, 0, &[[1, 2, 3]])).is_ok());
    assert!(d.check(&messages::per_led(0x59, 0, &[[1, 2, 3]])).is_err());
    // Switch bits: the variant's outputs, never bit 2.
    assert!(a.check(&messages::per_led_switch(0x03)).is_ok());
    assert!(a.check(&messages::per_led_switch(0x08)).is_err());
    assert!(b.check(&messages::per_led_switch(0x7B)).is_ok());
    for variant in VARIANTS {
        assert!(
            armed(variant)
                .check(&messages::per_led_switch(0x04))
                .is_err()
        );
        assert!(
            armed(variant)
                .check(&messages::per_led_switch(0x80))
                .is_err()
        );
    }
    assert!(d.check(&messages::per_led_switch(0x02)).is_err());
    // Only outputs that may get per-LED data may be switched to it.
    let mut one = Gate::new(Variant::B);
    one.arm([32, 0, 0, 0, 0, 0]);
    assert!(one.check(&messages::per_led_switch(0x01)).is_ok());
    assert!(one.check(&messages::per_led_switch(0x02)).is_err());
    assert!(
        one.check(&messages::per_led(0x59, 0, &[[1, 2, 3]]))
            .is_err()
    );
}

#[test]
fn slot_messages_take_the_shapes_of_section_6_only() {
    let a = armed(Variant::A);
    let b = armed(Variant::B);
    assert!(
        a.check(&messages::static_colour(0x24, 0x10, [0, 0x80, 0xFF]))
            .is_ok()
    );
    // Another slot's bit, several slots under one code, mask 0 (Control Center
    // once sent `CC 22` with mask 0).
    assert!(
        a.check(&messages::static_colour(0x24, 0x20, [1, 2, 3]))
            .is_err()
    );
    assert!(
        a.check(&messages::static_colour(0x20, 0x05, [1, 2, 3]))
            .is_err()
    );
    assert!(
        a.check(&messages::static_colour(0x22, 0, [1, 2, 3]))
            .is_err()
    );
    // Every slot at once is code 0x20 with every bit.
    assert!(
        a.check(&messages::static_colour(0x20, 0xFF, [0; 3]))
            .is_ok()
    );
    assert!(
        a.check(&messages::static_colour(0x21, 0xFF, [0; 3]))
            .is_err()
    );
    assert!(
        b.check(&messages::static_colour(0x20, 0xFF, [0; 3]))
            .is_err()
    );
    assert!(
        b.check(&messages::static_colour(0x20, 0x7FF, [0; 3]))
            .is_ok()
    );
    // The colour cycle: every slot only, exactly as captured.
    assert!(a.check(&messages::colour_cycle(0x20, 0xFF)).is_ok());
    assert!(a.check(&messages::colour_cycle(0x24, 0x10)).is_err());
    let mut faster = messages::colour_cycle(0x20, 0xFF);
    faster[22] = 0x10;
    assert!(a.check(&faster).is_err());
    // The brightness byte is always 0xFF; the captured 0x64 with left-over times
    // (section 13's references) isn't Candela's shape.
    assert!(
        a.check(&packet(
            "CC 25 20 00 00 00 00 00 00 00 00 01 64 00 00 21 FF 00 00 00 00 00 00 00 EE 02 \
             F4 01 00 00 07 01 01"
        ))
        .is_err()
    );
    let mut dim = messages::static_colour(0x24, 0x10, [1, 2, 3]);
    dim[12] = 0x64;
    assert!(a.check(&dim).is_err());
    // Effects other than static and the colour cycle; a second mask; a second
    // colour; times.
    for (at, value) in [
        (11, 0x02),
        (11, 0x00),
        (6, 0x01),
        (18, 0x01),
        (22, 0x01),
        (13, 0x01),
    ] {
        let mut m = messages::static_colour(0x24, 0x10, [1, 2, 3]);
        m[at] = value;
        assert!(a.check(&m).is_err(), "byte {at} = {value:02X}");
    }
    // A clear carries nothing after its code.
    assert!(
        a.check(&packet(
            "CC 23 00 00 00 00 00 00 00 00 00 00 00 00 00 00 01"
        ))
        .is_err()
    );
}

#[test]
fn per_led_data_stays_within_the_outputs_limit() {
    let mut gate = Gate::new(Variant::A);
    gate.arm([32, 64, 0, 0, 0, 0]);
    let led = [[1, 2, 3]];
    assert!(gate.check(&messages::per_led(0x58, 31, &led)).is_ok());
    assert!(gate.check(&messages::per_led(0x58, 32, &led)).is_err());
    assert!(gate.check(&messages::per_led(0x59, 63, &led)).is_ok());
    assert!(gate.check(&messages::per_led(0x59, 64, &led)).is_err());
    assert!(
        gate.check(&messages::per_led(0x58, 19, &[[1, 2, 3]; 13]))
            .is_ok()
    );
    assert!(
        gate.check(&messages::per_led(0x58, 19, &[[1, 2, 3]; 14]))
            .is_err()
    );
    // Whole LEDs, at most 19 per message, nothing after them.
    assert!(gate.check(&packet("CC 58 00 00 00")).is_err());
    assert!(gate.check(&packet("CC 58 00 00 02 01 02")).is_err());
    assert!(gate.check(&packet("CC 58 01 00 03 01 02 03")).is_err());
    let mut twenty = messages::per_led(0x58, 0, &[[1, 2, 3]; 19]).to_vec();
    twenty[4] = 60;
    assert!(gate.check(&twenty).is_err());
    let mut tail = messages::per_led(0x58, 0, &led);
    tail[8] = 1;
    assert!(gate.check(&tail).is_err());
}

#[test]
fn only_the_port_writes_and_the_gate_comes_first() {
    let sources = [
        ("mod.rs", include_str!("mod.rs")),
        ("gate.rs", include_str!("gate.rs")),
        ("identify.rs", include_str!("identify.rs")),
        ("layout.rs", include_str!("layout.rs")),
        ("messages.rs", include_str!("messages.rs")),
    ];
    let count =
        |needle: &str| -> usize { sources.iter().map(|(_, s)| s.matches(needle).count()).sum() };
    // One write in the whole driver, and no other way out.
    assert_eq!(count("send_feature_report("), 1);
    for other in [
        ".write(",
        "send_output_report",
        "get_input_report",
        "read_timeout",
    ] {
        assert_eq!(count(other), 0, "{other}");
    }
    // It is in `Port::send`, right after the gate's check.
    let src = sources[0].1;
    let send = src
        .find("    fn send(&mut self, report: &Message)")
        .unwrap();
    let body = &src[send..send + src[send..].find("\n    }\n").unwrap()];
    let check = body.find("self.gate.check(report)").unwrap();
    let write = body.find("self.io.send_feature_report(report)").unwrap();
    assert!(check < write);
    assert_eq!(
        body[check..write].matches(';').count(),
        1,
        "nothing in between"
    );
    // The handle is touched in `Port` only: its write and its one read.
    assert_eq!(count(".io."), 2);
}

// --- Start, frames and stop (sections 7.2 to 7.5) ----------------------------------

fn clears(variant: Variant) -> Vec<Vec<u8>> {
    (0..variant.slot_count())
        .map(|s| bare(variant.code(s).unwrap()))
        .collect()
}

#[test]
fn golden_6_start_clears_every_slot_and_applies_them() {
    let (mut dev, io) = it5702();
    dev.start().unwrap();
    let sent = io.features();
    let mut expected: Vec<Vec<u8>> = (0x20..=0x27).map(bare).collect();
    assert_eq!(
        expected[3],
        packet("00: CC 23 00 00 00 00 00 00 00 00 00 00 00 00 00 00")
    );
    expected.push(packet(
        "00: CC 28 FF 00 00 00 00 00 00 00 00 00 00 00 00 00",
    ));
    // Then the per-LED switch: no header has LEDs yet.
    expected.push(packet("CC 32 00"));
    assert_eq!(sent, expected);

    let (mut dev, io) = it5711();
    dev.start().unwrap();
    let mut expected: Vec<Vec<u8>> = (0x20..=0x27).chain(0x90..=0x92).map(bare).collect();
    assert_eq!(expected, clears(Variant::B));
    expected.push(packet(
        "00: CC 28 FF 07 00 00 00 00 00 00 00 00 00 00 00 00",
    ));
    expected.push(packet("CC 32 00"));
    assert_eq!(io.features(), expected);
}

#[test]
fn golden_7_the_switch_takes_the_headers_with_leds() {
    assert_eq!(
        messages::per_led_switch(0x03).to_vec(),
        packet("00: CC 32 03 00 00")
    );
    assert_eq!(
        messages::per_led_switch(0x0B).to_vec(),
        packet("00: CC 32 0B 00 00")
    );
    assert_eq!(
        messages::per_led_switch(0x00).to_vec(),
        packet("00: CC 32 00 00 00")
    );
    assert_eq!(Timing::REAL.settle, Duration::from_millis(50));

    let (mut dev, io) = it5702();
    dev.set_zone_size(0, 3).unwrap();
    dev.set_zone_size(1, 20).unwrap();
    dev.start().unwrap();
    assert_eq!(io.features().last().unwrap(), &packet("CC 32 03"));

    let (mut dev, io) = it5711();
    for zone in 0..3 {
        dev.set_zone_size(zone, 10).unwrap();
    }
    dev.start().unwrap();
    assert_eq!(io.features().last().unwrap(), &packet("CC 32 0B"));
    // Handing back: the colour-cycle exit.
    dev.set_option("on_exit", &json!("Colour cycle (hardware effect)"))
        .unwrap();
    dev.stop().unwrap();
    assert_eq!(io.features().last().unwrap(), &packet("CC 32 00"));
}

/// Started, with every zone sent once, and the mock cleared.
fn running(dev: &mut Fusion<MockIo>, io: &MockIo) {
    dev.start().unwrap();
    dev.write_frame(&vec![BLACK; dev.total_leds()]).unwrap();
    io.clear();
}

#[test]
fn golden_8_one_zone_one_slot_message_and_its_apply() {
    // The Z490 Vision D: slot 4 is its 12 V header LED2.
    let (mut dev, io) = it5702();
    running(&mut dev, &io);
    assert_eq!(dev.zones()[6].name, "Light on slot 4");
    let mut frame = vec![BLACK; 6];
    frame[4] = ORANGE;
    dev.write_frame(&frame).unwrap();
    assert_eq!(
        io.features(),
        [
            packet(
                "00: CC 24 10 00 00 00 00 00 00 00 00 01 FF 00 00 80
                 16: FF 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00"
            ),
            packet("00: CC 28 10 00 00 00 00 00 00 00 00 00 00 00 00 00"),
        ]
    );
}

#[test]
fn golden_9_a_slot_above_7_on_the_it5711() {
    let (mut dev, io) = it5711();
    running(&mut dev, &io);
    // Headers 1 to 4 have no LEDs; slots 0–4, 8, 9 and 10 follow.
    assert_eq!(dev.zones()[10].name, "Light on slot 9");
    let mut frame = vec![BLACK; 8];
    frame[6] = BLUE;
    dev.write_frame(&frame).unwrap();
    assert_eq!(
        io.features(),
        [
            packet("00: CC 91 00 02 00 00 00 00 00 00 00 01 FF 00 FF 00"),
            packet("00: CC 28 00 02 00 00 00 00 00 00 00 00 00 00 00 00"),
        ]
    );
}

#[test]
fn golden_10_two_zones_in_one_frame_get_one_apply() {
    let (mut dev, io) = it5702();
    running(&mut dev, &io);
    let mut frame = vec![BLACK; 6];
    frame[0] = WHITE;
    frame[2] = WHITE;
    dev.write_frame(&frame).unwrap();
    assert_eq!(
        io.features(),
        [
            packet(
                "00: CC 20 01 00 00 00 00 00 00 00 00 01 FF 00 FF FF
                 16: FF 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00"
            ),
            packet(
                "00: CC 22 04 00 00 00 00 00 00 00 00 01 FF 00 FF FF
                 16: FF 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00"
            ),
            packet("00: CC 28 05 00 00 00 00 00 00 00 00 00 00 00 00 00"),
        ]
    );
}

#[test]
fn golden_11_three_leds_in_g_r_b_order() {
    let (mut dev, io) = it5702();
    dev.set_zone_size(0, 3).unwrap();
    running(&mut dev, &io);
    let mut frame = vec![RED, GREEN, BLUE];
    frame.extend([BLACK; 6]);
    dev.write_frame(&frame).unwrap();
    assert_eq!(
        io.features(),
        [packet(
            "00: CC 58 00 00 09 00 FF 00 FF 00 00 00 00 FF 00 00"
        )],
        "per-LED data needs no apply"
    );
}

#[test]
fn golden_12_a_20_led_chain_takes_two_messages() {
    let (mut dev, io) = it5702();
    dev.set_zone_size(1, 20).unwrap();
    running(&mut dev, &io);
    let mut frame: Vec<Rgb> = (0..20u8)
        .map(|i| Rgb::new(0x20 + 8 * i, 0x80, 0x40))
        .collect();
    frame.extend([BLACK; 6]);
    dev.write_frame(&frame).unwrap();
    assert_eq!(
        io.features(),
        [
            packet(
                "00: CC 59 00 00 39 80 20 40 80 28 40 80 30 40 80 38
                 16: 40 80 40 40 80 48 40 80 50 40 80 58 40 80 60 40
                 32: 80 68 40 80 70 40 80 78 40 80 80 40 80 88 40 80
                 48: 90 40 80 98 40 80 A0 40 80 A8 40 80 B0 40 00 00"
            ),
            packet("00: CC 59 39 00 03 80 B8 40 00 00 00 00 00 00 00 00"),
        ]
    );
}

#[test]
fn golden_13_the_users_colour_order() {
    let (mut dev, io) = it5702();
    dev.set_zone_size(0, 1).unwrap();
    dev.set_option("colour_order_58", &json!("R, B, G"))
        .unwrap();
    running(&mut dev, &io);
    let mut frame = vec![ORANGE];
    frame.extend([BLACK; 6]);
    dev.write_frame(&frame).unwrap();
    assert_eq!(
        io.features(),
        [packet(
            "00: CC 58 00 00 03 FF 00 80 00 00 00 00 00 00 00 00"
        )]
    );
    // A slot's order changes its three colour bytes the same way.
    dev.set_option("colour_order_slot4", &json!("R, G, B"))
        .unwrap();
    io.clear();
    frame[5] = ORANGE;
    dev.write_frame(&frame).unwrap();
    assert_eq!(
        io.features(),
        [
            packet("CC 24 10 00 00 00 00 00 00 00 00 01 FF 00 FF 80 00"),
            packet("CC 28 10"),
        ]
    );
}

#[test]
fn golden_14_stop_off() {
    let (mut dev, io) = it5702();
    dev.set_option("on_exit", &json!("Off")).unwrap();
    running(&mut dev, &io);
    dev.stop().unwrap();
    assert_eq!(
        io.features(),
        [
            packet("00: CC 20 FF 00 00 00 00 00 00 00 00 01 FF 00 00 00"),
            packet("00: CC 28 FF 00 00 00 00 00 00 00 00 00 00 00 00 00"),
        ]
    );

    let (mut dev, io) = it5711();
    dev.set_option("on_exit", &json!("Off")).unwrap();
    dev.set_zone_size(0, 2).unwrap();
    dev.set_zone_size(2, 20).unwrap();
    running(&mut dev, &io);
    dev.stop().unwrap();
    // Zeros on the outputs in use first.
    assert_eq!(
        io.features(),
        [
            packet("CC 58 00 00 06"),
            messages::per_led(0x62, 0, &[[0; 3]; 19]).to_vec(),
            packet("CC 62 39 00 03"),
            packet("00: CC 20 FF 07 00 00 00 00 00 00 00 01 FF 00 00 00"),
            packet("00: CC 28 FF 07 00 00 00 00 00 00 00 00 00 00 00 00"),
        ]
    );
}

#[test]
fn golden_15_stop_with_the_colour_cycle() {
    let golden = packet(
        "00: CC 20 FF 00 00 00 00 00 00 00 00 04 FF 00 00 00
         16: 00 00 00 00 00 00 78 05 B0 04 F4 01 00 00 07 01
         32: 02 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00
         48: 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
    );
    assert_eq!(messages::colour_cycle(0x20, 0xFF).to_vec(), golden);
    let (mut dev, io) = it5702();
    dev.set_option("on_exit", &json!("Colour cycle (hardware effect)"))
        .unwrap();
    running(&mut dev, &io);
    dev.stop().unwrap();
    assert_eq!(
        io.features(),
        [golden, packet("CC 28 FF"), packet("CC 32 00")]
    );
}

#[test]
fn stop_keeps_the_last_colours_by_default_and_sends_nothing() {
    let (mut dev, io) = it5702();
    let exit = dev
        .options()
        .into_iter()
        .find(|o| o.key == "on_exit")
        .unwrap();
    assert_eq!(exit.value, json!("Keep the last colours"));
    assert_eq!(exit.default, json!("Keep the last colours"));
    dev.set_zone_size(0, 5).unwrap();
    running(&mut dev, &io);
    dev.stop().unwrap();
    assert!(io.features().is_empty());
    assert!(dev.set_option("on_exit", &json!("Rainbow")).is_err());
    assert!(dev.set_option("on_exit", &json!(1)).is_err());
}

#[test]
fn nothing_goes_out_before_start_or_after_stop() {
    let (mut dev, io) = it5702();
    dev.set_option("on_exit", &json!("Off")).unwrap();
    assert!(dev.write_frame(&[BLACK; 6]).is_err());
    dev.stop().unwrap();
    running(&mut dev, &io);
    dev.stop().unwrap();
    io.clear();
    assert!(dev.write_frame(&[BLACK; 6]).is_err());
    dev.stop().unwrap();
    assert!(io.features().is_empty());
}

#[test]
fn frames_send_only_what_changed() {
    let (mut dev, io) = it5702();
    dev.set_zone_size(0, 3).unwrap();
    dev.start().unwrap();
    io.clear();
    // The first frame sends every zone, with one apply for every slot zone.
    let mut frame = vec![RED, GREEN, BLUE];
    frame.extend([WHITE; 6]);
    dev.write_frame(&frame).unwrap();
    let sent = io.features();
    assert_eq!(sent.len(), 1 + 6 + 1);
    assert_eq!(sent.last().unwrap(), &packet("CC 28 9F"));
    // The same frame again: nothing.
    io.clear();
    dev.write_frame(&frame).unwrap();
    assert!(io.features().is_empty());
    // One LED of the header: the whole chain, no apply.
    frame[1] = RED;
    dev.write_frame(&frame).unwrap();
    assert_eq!(
        io.features(),
        [packet("CC 58 00 00 09 00 FF 00 00 FF 00 00 00 FF")]
    );
    // Once sent again on purpose, every zone goes out again.
    io.clear();
    dev.forget_shown();
    dev.write_frame(&frame).unwrap();
    assert_eq!(io.features().len(), 8);
    assert!(dev.resend().every.is_none());
}

#[test]
fn a_failed_write_drops_the_frame_and_sends_everything_next() {
    let flaky = Flaky::default();
    flaky.io.push_feature_reply(packet(IT5702_BLOCK));
    let Ok(mut dev) = Fusion::connect(flaky.clone(), Chip::It5702, meta(), Timing::ZERO) else {
        panic!("didn't open");
    };
    dev.set_zone_size(0, 2).unwrap();
    dev.start().unwrap();
    let mut frame = vec![RED, RED];
    frame.extend([BLACK; 6]);
    dev.write_frame(&frame).unwrap();
    flaky.fail.store(true, Ordering::Relaxed);
    frame[0] = BLUE;
    assert!(dev.write_frame(&frame).is_err());
    flaky.fail.store(false, Ordering::Relaxed);
    flaky.io.clear();
    dev.write_frame(&frame).unwrap();
    let sent = flaky.io.features();
    assert_eq!(sent[0], packet("CC 32 01"), "the switch again");
    assert_eq!(sent.len(), 1 + 1 + 6 + 1);
}

#[test]
fn a_header_resized_while_running_is_switched_with_the_next_frame() {
    let (mut dev, io) = it5702();
    running(&mut dev, &io);
    dev.set_zone_size(0, 2).unwrap();
    let mut frame = vec![RED; 2];
    frame.extend([BLACK; 6]);
    dev.write_frame(&frame).unwrap();
    assert_eq!(
        io.features(),
        [
            packet("CC 32 01"),
            packet("CC 58 00 00 06 00 FF 00 00 FF 00")
        ]
    );
    // Back to 0 LEDs: it shows its slot again, which start cleared.
    io.clear();
    dev.set_zone_size(0, 0).unwrap();
    dev.write_frame(&[BLACK; 6]).unwrap();
    assert_eq!(io.features(), [packet("CC 32 00")]);
}

// --- Layouts and limits (sections 8 and 9) -------------------------------------------

#[test]
fn generic_layouts_follow_section_9_3() {
    let header = |n: u8| format!("Addressable header {n}");
    let slot = |n: u8| format!("Light on slot {n}");
    let (dev, _) = it5702();
    let mut expected = vec![header(1), header(2)];
    expected.extend([0, 1, 2, 3, 4, 7].map(slot));
    assert_eq!(names(&dev), expected);

    let (dev, _) = opened_with(Chip::It5702, &[edited(IT5702_BLOCK, &[(2, 1)])]);
    assert_eq!(names(&dev), (0..8).map(slot).collect::<Vec<_>>());
    assert_eq!(
        dev.info().name,
        "Gigabyte RGB Fusion 2.0 (IT5702) (controller 2)"
    );

    let (dev, _) = it5711();
    let mut expected: Vec<String> = (1..=4).map(header).collect();
    expected.extend([0, 1, 2, 3, 4, 8, 9, 10].map(slot));
    assert_eq!(names(&dev), expected);
    assert_eq!(
        dev.zones()[3].led_count,
        0,
        "0x63 has no LEDs until the user sets some"
    );

    let (dev, _) = opened_with(
        Chip::It5711,
        &[edited(IT5711_BLOCK, &[(2, 1)]), packet(IT5711_SECOND)],
    );
    assert_eq!(names(&dev), [0, 1, 2, 3, 4, 8, 9, 10].map(slot).to_vec());
    assert!(dev.options().iter().all(|o| !o.key.starts_with("strip_")));

    let (dev, _) = opened_with(Chip::It82950, &[it82950_block()]);
    assert_eq!(names(&dev), [header(1), header(2)]);

    let (dev, _) = opened_with(Chip::GcUsb, &[packet(IT5702_BLOCK)]);
    assert_eq!(names(&dev), ["Addressable connector"]);
    assert_eq!(dev.info().name, "Gigabyte GC-USB RGB module");
    assert_eq!(dev.info().kind, DeviceKind::Controller);

    for (variant, controller) in [(Variant::A, 3), (Variant::B, 2)] {
        assert!(
            layout::generic(variant, controller)
                .iter()
                .all(|l| matches!(l, Lane::Slot(_))),
            "an unknown controller number gets slots only"
        );
    }
}

#[test]
fn the_it82950_and_the_gc_usb_module_drive_their_own_outputs() {
    let (mut dev, io) = opened_with(Chip::It82950, &[it82950_block()]);
    dev.set_zone_size(1, 1).unwrap();
    dev.start().unwrap();
    let mut expected = clears(Variant::C);
    expected.push(packet("CC 28 FF"));
    expected.push(packet("CC 32 02"));
    assert_eq!(io.features(), expected);
    io.clear();
    dev.write_frame(&[RED]).unwrap();
    assert_eq!(io.features(), [packet("CC 59 00 00 03 00 FF 00")]);

    let (mut dev, io) = opened_with(Chip::GcUsb, &[packet(IT5702_BLOCK)]);
    dev.set_zone_size(0, 2).unwrap();
    dev.start().unwrap();
    assert_eq!(io.features().last().unwrap(), &packet("CC 32 01"));
    io.clear();
    dev.write_frame(&[GREEN, BLUE]).unwrap();
    assert_eq!(io.features(), [packet("CC 58 00 00 06 FF 00 00 00 00 FF")]);
}

#[test]
fn headers_take_at_most_the_reported_range_and_the_chips_limit() {
    assert_eq!(
        [0, 1, 2, 3, 4, 5, 15].map(layout::range_leds),
        [32, 64, 256, 512, 1024, 32, 32]
    );
    let max = |dev: &Fusion<MockIo>, zone: usize| dev.zones()[zone].resizable.unwrap()[1];
    // Code 0 on both headers of the published IT5702 and IT8297 blocks.
    let (mut dev, _) = it5702();
    assert_eq!((max(&dev, 0), max(&dev, 1)), (32, 32));
    assert!(dev.set_zone_size(0, 33).is_err());
    assert!(dev.set_zone_size(0, 32).is_ok());
    assert!(dev.set_zone_size(2, 2).is_err(), "a slot isn't resizable");
    // Code 4 (1024): 1000 on the IT8297's D_LED headers (Gigabyte's limit), 256 on the IT5702 (question 23).
    let (dev, _) = opened_with(Chip::It8297, &[edited(IT8297_BLOCK, &[(8, 0x44)])]);
    assert_eq!((max(&dev, 0), max(&dev, 1)), (1000, 1000));
    let (dev, _) = opened_with(Chip::It5702, &[edited(IT5702_BLOCK, &[(8, 0x42)])]);
    assert_eq!((max(&dev, 0), max(&dev, 1)), (256, 256));
    let (dev, _) = opened_with(Chip::GcUsb, &[edited(IT5702_BLOCK, &[(8, 0x04)])]);
    assert_eq!(max(&dev, 0), 1000);
    // The published IT5711 block: code 1 on output 0x62; 256 at most on ARGB_V2.
    let (dev, _) = it5711();
    assert_eq!(
        (0..4).map(|z| max(&dev, z)).collect::<Vec<_>>(),
        [32, 32, 64, 32]
    );
    assert_eq!(dev.port.gate.limit(Output::Header3), 64);
    let (dev, _) = opened_with(
        Chip::It5711,
        &[
            edited(IT5711_BLOCK, &[(8, 0x34), (9, 0x44)]),
            packet(IT5711_SECOND),
        ],
    );
    assert_eq!((0..4).map(|z| max(&dev, z)).collect::<Vec<_>>(), [256; 4]);
}

#[test]
fn the_it5711_strips_follow_section_9_7() {
    use layout::strip_lengths as lengths;
    let (a, b, c, d) = (
        Some(0x0130_01DF),
        Some(0x0150_01DF),
        Some(0x0160_01DF),
        Some(0x0170_01DF),
    );
    let (e, f, g) = (Some(0x0260_01DF), Some(0x0280_01DF), Some(0x3110_01DF));
    assert_eq!(lengths(0x00, 0x42, f), Some([27, 2]));
    assert_eq!(lengths(0x02, 0x20, a), Some([13, 6]));
    assert_eq!(lengths(0x02, 0x20, b), Some([6, 6]));
    assert_eq!(lengths(0x02, 0x20, e), Some([14, 6]));
    assert_eq!(lengths(0x02, 0x20, None), None);
    assert_eq!(lengths(0x02, 0x21, a), Some([4, 6]));
    assert_eq!(lengths(0x02, 0x21, b), Some([6, 6]));
    assert_eq!(lengths(0x02, 0x21, None), Some([14, 6]));
    assert_eq!(lengths(0x03, 0x01, None), Some([13, 0]));
    assert_eq!(lengths(0x08, 0x01, a), Some([13, 0]));
    assert_eq!(lengths(0x05, 0x1B, d), Some([16, 4]));
    assert_eq!(lengths(0x05, 0x1B, f), Some([26, 18]));
    assert_eq!(lengths(0x05, 0x1B, None), Some([8, 4]));
    assert_eq!(lengths(0x06, 0x1D, a), Some([12, 9]));
    assert_eq!(lengths(0x06, 0x24, g), Some([12, 9]));
    assert_eq!(lengths(0x06, 0x19, b), Some([12, 0]));
    assert_eq!(lengths(0x06, 0x20, a), Some([12, 0]));
    assert_eq!(lengths(0x09, 0x1A, g), Some([12, 9]));
    assert_eq!(lengths(0x09, 0x1D, a), Some([12, 0]));
    assert_eq!(lengths(0x0B, 0x05, None), Some([26, 18]));
    assert_eq!(lengths(0x0B, 0x06, f), None);
    assert_eq!(lengths(0x0C, 0x06, d), Some([16, 4]));
    assert_eq!(lengths(0x0C, 0x06, c), Some([8, 4]));
    assert_eq!(lengths(0x0C, 0x08, f), Some([26, 18]));
    assert_eq!(lengths(0x0C, 0x08, None), Some([10, 4]));
    assert_eq!(lengths(0x0C, 0x09, c), Some([10, 4]));
    assert_eq!(lengths(0x0C, 0x09, d), Some([16, 4]));
    assert_eq!(lengths(0x0C, 0x09, None), None);
    assert_eq!(lengths(0x0C, 0x07, d), None);
    assert_eq!(lengths(0x0D, 0x05, c), Some([8, 4]));
    assert_eq!(lengths(0x0D, 0x05, f), Some([26, 18]));
    assert_eq!(lengths(0x0D, 0x05, None), None);
    assert_eq!(lengths(0x0D, 0x06, c), None);
    assert_eq!(lengths(0x17, 0x01, c), Some([9, 5]));
    assert_eq!(lengths(0x17, 0x01, None), None);
    assert_eq!(lengths(0x10, 0x01, None), None);
    assert_eq!(layout::strip_max(0x05, 0x1B), [26, 18]);
    assert_eq!(layout::strip_max(0x03, 0x00), [13, 0]);
    assert_eq!(layout::strip_max(0x10, 0x00), [0, 0]);
}

#[test]
fn the_it5711_strips_are_opt_in() {
    // Firmware 1.0.27.5: series 0x05, "other" row 8 / 4.
    let (mut dev, io) = it5711();
    let strip = |dev: &Fusion<MockIo>, k: usize| {
        dev.options()
            .into_iter()
            .find(|o| o.key == format!("strip_{k}"))
            .unwrap()
    };
    assert_eq!(strip(&dev, 1).value, json!(false));
    assert_eq!(strip(&dev, 2).default, json!(false));
    dev.set_option("strip_1", &json!(true)).unwrap();
    assert_eq!(dev.zones()[10].name, "Built-in strip 1");
    assert_eq!(dev.zones()[10].led_count, 8);
    assert_eq!(dev.zones()[10].resizable, Some([0, 26]));
    assert_eq!(dev.zones()[11].name, "Light on slot 10");
    assert!(dev.set_zone_size(10, 27).is_err());
    dev.set_zone_size(10, 9).unwrap();
    dev.start().unwrap();
    assert_eq!(io.features().last().unwrap(), &packet("CC 32 20"));
    io.clear();
    // Slots 0–4 and 8, the strip's nine LEDs, slot 10.
    let mut frame = vec![BLACK; 6];
    frame.extend([RED; 9]);
    frame.push(BLACK);
    dev.write_frame(&frame).unwrap();
    let strip: Vec<Vec<u8>> = io.features().into_iter().filter(|m| m[1] == 0x64).collect();
    assert_eq!(
        strip,
        [messages::per_led(0x64, 0, &[[0, 0xFF, 0]; 9]).to_vec()]
    );
    // A colour order for the strip is taken while it is off too.
    dev.set_option("strip_1", &json!(false)).unwrap();
    assert_eq!(dev.zones()[10].name, "Light on slot 9");
    dev.set_option("colour_order_64", &json!("R, G, B"))
        .unwrap();
    dev.set_option("strip_2", &json!(true)).unwrap();
    assert_eq!(dev.zones()[11].led_count, 4);
    assert_eq!(dev.zones()[11].resizable, Some([0, 18]));
    // Not on boards whose firmware gives no strip length, nor on the IT5702.
    let (mut dev, _) = opened_with(
        Chip::It5711,
        &[
            edited(IT5711_BLOCK, &[(7, 0x0C), (6, 0x09)]),
            packet(IT5711_SECOND),
        ],
    );
    assert!(dev.set_option("strip_1", &json!(true)).is_err());
    let (mut dev, _) = it5702();
    assert!(dev.set_option("strip_1", &json!(true)).is_err());
}

#[test]
fn colour_orders_follow_the_byte_order_words() {
    // Section 4.8: byte 0 is where blue goes, byte 1 green, byte 2 red.
    assert_eq!(Order::from_word([2, 0, 1, 0]), Some(Order::GRB));
    assert_eq!(Order::from_word([2, 1, 0, 0]), Some(Order::RGB));
    assert_eq!(Order::from_word([0, 1, 2, 0]), Some(Order::BGR));
    assert_eq!(Order::from_word([1, 2, 0, 0]), Some(Order::RBG));
    // The table's other two rows say B, R, G and G, B, R; the rule gives these
    // (question 17).
    assert_eq!(Order::from_word([1, 0, 2, 0]), Some(Order::GBR));
    assert_eq!(Order::from_word([0, 2, 1, 0]), Some(Order::BRG));
    for word in [
        [0; 4],
        [0, 0, 1, 0],
        [3, 0, 1, 0],
        [2, 0, 1, 1],
        [2, 2, 2, 0],
    ] {
        assert_eq!(Order::from_word(word), None, "{word:?}");
    }
    assert_eq!(Order::GRB.pack(ORANGE), [0x80, 0xFF, 0x00]);
    assert_eq!(Order::SLOT.pack(ORANGE), [0x00, 0x80, 0xFF]);
    for order in Order::ALL {
        assert_eq!(Order::from_label(order.label()), Some(order));
    }

    // A zero word gives G, R, B for an output; slots are always B, G, R.
    let (dev, _) = opened_with(Chip::It5702, &[edited(IT5702_BLOCK, &[(44, 0), (46, 0)])]);
    let default = |key: &str| {
        dev.options()
            .into_iter()
            .find(|o| o.key == key)
            .unwrap()
            .default
    };
    assert_eq!(default("colour_order_58"), json!("G, R, B"));
    assert_eq!(default("colour_order_slot3"), json!("B, G, R"));
    let (dev, _) = opened_with(
        Chip::It5702,
        &[edited(IT5702_BLOCK, &[(48, 0), (49, 1), (50, 2)])],
    );
    let order = dev
        .options()
        .into_iter()
        .find(|o| o.key == "colour_order_59")
        .unwrap();
    assert_eq!(
        (order.value, order.default),
        (json!("B, G, R"), json!("B, G, R"))
    );
}

#[test]
fn colour_orders_are_options_per_zone() {
    let (mut dev, _) = it5702();
    let orders: Vec<String> = dev
        .options()
        .into_iter()
        .filter(|o| o.key.starts_with("colour_order_"))
        .map(|o| o.key)
        .collect();
    assert_eq!(orders.len(), dev.zones().len());
    dev.set_option("colour_order_58", &json!("R, B, G"))
        .unwrap();
    assert_eq!(dev.order(Lane::Output(Output::Header1)), Order::RBG);
    dev.set_option("colour_order_58", &json!("G, R, B"))
        .unwrap();
    assert!(dev.orders.is_empty(), "back to what the controller reports");
    assert!(
        dev.set_option("colour_order_58", &json!("R, R, B"))
            .is_err()
    );
    assert!(
        dev.set_option("colour_order_62", &json!("R, G, B"))
            .is_err()
    );
    assert!(
        dev.set_option("colour_order_slot8", &json!("R, G, B"))
            .is_err()
    );
    assert!(dev.set_option("power_limit", &json!(1)).is_err());
}

// --- Sleep and wake (section 7.6) ------------------------------------------------------

#[test]
fn sleep_shows_off_or_the_colour_cycle_and_the_wake_takes_the_controller_afresh() {
    let (mut dev, io) = it5702();
    assert!(dev.sleep_lighting().effect("colour-cycle").is_some());
    dev.set_zone_size(0, 2).unwrap();
    running(&mut dev, &io);
    dev.show_sleep(&SleepShow::Off).unwrap();
    assert_eq!(
        io.features(),
        [
            packet("CC 58 00 00 06"),
            packet("CC 20 FF 00 00 00 00 00 00 00 00 01 FF"),
            packet("CC 28 FF"),
        ]
    );
    // The wake: stop sends nothing, start identifies the controller again.
    io.clear();
    dev.stop().unwrap();
    assert!(io.features().is_empty());
    io.push_feature_reply(packet(IT5702_BLOCK));
    dev.start().unwrap();
    let mut expected = vec![bare(0x60)];
    expected.extend(clears(Variant::A));
    expected.push(packet("CC 28 FF"));
    expected.push(packet("CC 32 01"));
    assert_eq!(io.features(), expected);
    // The colour cycle, as at stop.
    dev.write_frame(&[BLACK; 8]).unwrap();
    io.clear();
    dev.show_sleep(&SleepShow::Effect("colour-cycle")).unwrap();
    assert_eq!(
        io.features(),
        [
            messages::colour_cycle(0x20, 0xFF).to_vec(),
            packet("CC 28 FF"),
            packet("CC 32 00"),
        ]
    );
    assert!(dev.show_sleep(&SleepShow::Off).is_err(), "already let go");
}

#[test]
fn sleep_dims_as_frames() {
    let (mut dev, io) = it5711();
    dev.set_zone_size(0, 1).unwrap();
    running(&mut dev, &io);
    assert!(dev.show_sleep(&SleepShow::Effect("rainbow")).is_err());
    assert!(io.features().is_empty());
    let last = vec![WHITE; 9];
    dev.show_sleep(&SleepShow::Dim {
        level: 0.5,
        last: &last,
    })
    .unwrap();
    let sent = io.features();
    assert_eq!(sent.len(), 1 + 8 + 1);
    assert_eq!(sent.last().unwrap(), &packet("CC 28 1F 07"));
}

#[test]
fn a_controller_that_comes_back_different_isnt_driven() {
    // Opened with room for 256 LEDs on each header.
    let (mut dev, io) = opened_with(Chip::It5702, &[edited(IT5702_BLOCK, &[(8, 0x22)])]);
    dev.set_zone_size(0, 40).unwrap();
    running(&mut dev, &io);
    dev.stop().unwrap();
    // Not identified: nothing but the request.
    dev.start().unwrap_err();
    assert_eq!(io.features(), [bare(0x60), bare(0x60)]);
    io.clear();
    dev.stop().unwrap();
    assert!(dev.write_frame(&[BLACK; 46]).is_err());
    assert!(io.features().is_empty());
    // Another controller number.
    io.push_feature_reply(edited(IT5702_BLOCK, &[(2, 1)]));
    assert!(dev.start().is_err());
    assert_eq!(io.features(), [bare(0x60)]);
    // The same one again, with the range at 32 now: per-LED data stops there.
    io.clear();
    io.push_feature_reply(packet(IT5702_BLOCK));
    dev.start().unwrap();
    assert_eq!(dev.port.gate.limit(Output::Header1), 32);
    assert_eq!(dev.zones()[0].led_count, 40, "the layout stays");
    io.clear();
    dev.write_frame(&[RED; 46]).unwrap();
    let header: Vec<Vec<u8>> = io.features().into_iter().filter(|m| m[1] == 0x58).collect();
    assert_eq!(
        header,
        [
            messages::per_led(0x58, 0, &[[0, 0xFF, 0]; 19]).to_vec(),
            messages::per_led(0x58, 19, &[[0, 0xFF, 0]; 13]).to_vec(),
        ]
    );
}

// --- What the device says about itself --------------------------------------------------

#[test]
fn it_is_named_after_the_board() {
    let block = Block::parse(&packet(IT5702_BLOCK)).unwrap();
    assert_eq!(
        device_name(Chip::It5702, Some("Z490 VISION D"), &block),
        "Gigabyte Z490 VISION D"
    );
    assert_eq!(
        device_name(Chip::It5702, None, &block),
        "Gigabyte RGB Fusion 2.0 (IT5702)"
    );
    assert_eq!(
        device_name(Chip::GcUsb, Some("Z490 VISION D"), &block),
        "Gigabyte GC-USB RGB module"
    );
    assert!(is_gigabyte("Gigabyte Technology Co., Ltd."));
    assert!(is_gigabyte("Giga-Byte Technology Co., Ltd"));
    assert!(!is_gigabyte("ASUSTeK COMPUTER INC."));
    let (dev, _) = it5702();
    let info = dev.info();
    assert_eq!(info.firmware.as_deref(), Some("1.0.10.0 (IT5702)"));
    assert_eq!(info.kind, DeviceKind::Motherboard);
    assert_eq!(
        (info.vendor.as_str(), info.driver.as_str()),
        ("Gigabyte", DRIVER)
    );
    assert_eq!(info.serial, None);
    let (dev, _) = opened_with(Chip::It8297, &[packet(IT8297_BLOCK)]);
    assert_eq!(dev.info().firmware.as_deref(), Some("1.0.6.0 (IT8297BX)"));
}

#[test]
fn it_says_what_it_leaves_to_windows_and_to_gigabytes_apps() {
    let (dev, _) = it5711();
    assert_eq!(dev.open_notes().len(), 1);
    assert!(dev.open_notes()[0].contains("Dynamic Lighting"));
    let notes = dev.capabilities().notes.join("\n");
    assert!(notes.contains("Dynamic Lighting"));
    assert!(notes.contains("Gigabyte Control Center"));
    assert!(notes.contains("Addressable header 3: 64"));
    let (dev, _) = it5702();
    assert!(dev.open_notes().is_empty());
    let (dev, _) = opened_with(Chip::It5702, &[edited(IT5702_BLOCK, &[(2, 1)])]);
    let notes = dev.capabilities().notes.join("\n");
    assert!(!notes.contains("Addressable headers"), "no headers there");
}

#[test]
fn the_frame_rate_follows_the_messages_a_frame_takes() {
    let fps = |dev: &Fusion<MockIo>| dev.capabilities().output.max_fps().unwrap();
    let (mut dev, _) = opened_with(Chip::It5702, &[edited(IT5702_BLOCK, &[(8, 0x22)])]);
    assert_eq!(fps(&dev), 30.0);
    dev.set_zone_size(0, 256).unwrap();
    dev.set_zone_size(1, 256).unwrap();
    // 14 messages per header, six slots and their apply.
    assert_eq!(fps(&dev), 400.0 / 35.0);
}

/// A mock whose writes fail while `fail` is set and whose reads find the device
/// gone while `gone` is.
#[derive(Clone, Default)]
struct Flaky {
    io: MockIo,
    fail: Arc<AtomicBool>,
    gone: Arc<AtomicBool>,
}

impl HidIo for Flaky {
    fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
        self.io.write(data)
    }

    fn read_timeout(&mut self, buf: &mut [u8], timeout_ms: i32) -> DeviceResult<usize> {
        self.io.read_timeout(buf, timeout_ms)
    }

    fn send_feature_report(&mut self, data: &[u8]) -> DeviceResult<()> {
        if self.fail.load(Ordering::Relaxed) {
            return Err(DeviceError::Io("broken pipe".into()));
        }
        self.io.send_feature_report(data)
    }

    fn get_feature_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
        if self.gone.load(Ordering::Relaxed) {
            return Err(DeviceError::Disconnected);
        }
        self.io.get_feature_report(buf)
    }
}

#[test]
fn parts_on_a_header_send_what_its_led_count_sent() {
    use candela_core::with_parts::{Ports, WithParts};
    let colours = |n: usize| (0..n).map(|i| Rgb::new(i as u8, 5, 6)).collect::<Vec<_>>();
    let (mut plain, pio) = it5711();
    plain.set_zone_size(0, 20).unwrap();
    pio.clear();
    plain.start().unwrap();
    plain.write_frame(&colours(plain.total_leds())).unwrap();
    let want = pio.features();

    let (dev, io) = it5711();
    let first = dev.zones()[0].name.clone();
    let mut dev = WithParts::new(Box::new(dev), Ports::resizable());
    io.clear();
    dev.set_setup(&json!({ "channels": [{ "devices": [{ "component": "generic.argb.fan120_8", "count": 2 }, { "leds": 4 }] }] }))
        .unwrap();
    assert!(io.features().is_empty(), "choosing parts sends nothing");
    assert_eq!(dev.zones()[1].name, format!("{first} · 2 · ARGB fan 120 mm, 8 LEDs"));
    dev.start().unwrap();
    dev.write_frame(&colours(dev.total_leds())).unwrap();
    assert_eq!(io.features(), want, "the same messages as 20 LEDs set by hand");
    // The output's own limit, by how much.
    let max = dev.setup().unwrap().limits["limits"][0]["max_leds"].as_u64().unwrap() as u16;
    let e = dev.set_setup(&json!({ "channels": [{ "devices": [{ "leds": max + 1 }] }] })).unwrap_err().to_string();
    assert!(e.contains(&format!("1 over the {max}")), "{e}");
}

/// `docs/protocols/ite-laptop-keyboards.md`, section 2.1: the ITE laptop driver's
/// and the Legion driver's devices under ITE's vendor id, the 829x on this
/// driver's very collection, are none of this driver's, also when one is handed
/// to it.
#[test]
fn the_other_ite_drivers_devices_are_refused() {
    for (pid, page, usage) in [
        (0x8910, PAGE_VENDOR, USAGE_LIGHTING),
        (0x600B, 0xFF03, 0x0001),
        (0x7001, 0xFF03, 0x0002),
        (0xC955, PAGE_VENDOR, USAGE_LIGHTING),
        (0xC995, PAGE_VENDOR, USAGE_LIGHTING),
        (0xC977, PAGE_VENDOR, 0x0007),
    ] {
        assert_ne!(found(ITE, pid, page, usage), Some(DRIVER), "{pid:04x}");
        assert!(admit(ITE, pid, page, usage).is_err(), "{pid:04x}");
        assert!(admit(ITE, pid, PAGE_VENDOR, USAGE_LIGHTING).is_err(), "{pid:04x}");
    }
}

/// Tuxedo's drivers drive a single-colour light in some Tuxedo laptops under
/// `048d:8297` with 64-byte feature reports starting `CC B0` (the ITE laptop
/// description, section 2): this driver opens that id, so where the system doesn't
/// tell the board's maker, only its identification keeps such a light out (a known
/// maker other than Gigabyte keeps it out before anything is sent, below). What the
/// light answers isn't known. For each answer tried here, nothing but the
/// identification request goes out (twice where the read fails), and the device
/// stays closed.
#[test]
fn a_tuxedo_light_under_8297_gets_the_identification_request_only() {
    let answers = [
        // An echo of the request, the light's own report's start, all zeros.
        bare(0x60),
        packet("CC B0"),
        packet("00"),
        // Byte 1 right, but no ITE name.
        packet("CC 01"),
        edited(IT8297_BLOCK, &[(12, b'T'), (13, b'X')]),
    ];
    for answer in answers {
        let (why, sent) = refused_with(Chip::It8297, std::slice::from_ref(&answer));
        assert_eq!(sent, [bare(0x60)], "{answer:02X?}: {why}");
    }
    // A light that doesn't answer the read: asked twice, then left.
    let (_, sent) = refused_with(Chip::It8297, &[]);
    assert_eq!(sent, [bare(0x60), bare(0x60)]);
}

/// [`open_admitted`] with a test device that gives `replies`, on a board whose
/// maker the system gives as `maker`: what it gave, the device, and whether the
/// device was opened at all.
fn admitted(chip: Chip, maker: Option<&str>, replies: &[Vec<u8>]) -> (Result<Fusion<MockIo>, String>, MockIo, bool) {
    let io = MockIo::new();
    for r in replies {
        io.push_feature_reply(r.clone());
    }
    let mut opened = false;
    let result = open_admitted(
        chip,
        || maker.map(String::from),
        || {
            opened = true;
            Ok(io.clone())
        },
        meta(),
        Timing::ZERO,
    );
    (result, io, opened)
}

/// Under ITE's four ids, a board whose maker is known and isn't Gigabyte gets
/// nothing, not even its device opened: such as a Tuxedo laptop with its light
/// under `048d:8297`. Gigabyte's spellings of its name, a maker the system doesn't
/// tell, and a field that names no maker (what a BIOS leaves unfilled) are
/// identified as before.
#[test]
fn only_a_gigabyte_or_unknown_board_is_identified() {
    for maker in [
        "Gigabyte Technology Co., Ltd.",
        "Giga-Byte Technology Co., Ltd",
        "GIGABYTE",
        "  gigabyte\n",
    ] {
        let (result, io, opened) = admitted(Chip::It8297, Some(maker), &[packet(IT8297_BLOCK)]);
        assert!(result.is_ok() && opened, "{maker:?}");
        assert_eq!(io.features(), [bare(0x60)], "{maker:?}: the identification, as before");
    }
    let says_nothing = [
        "Default string",
        "To be filled by O.E.M.",
        "System manufacturer",
        "Not Applicable",
        "Not Specified",
        "Unknown",
        "None",
        "OEM",
        "O.E.M.",
        "N/A",
        "n/a",
        "0",
        "00000000",
        "--",
        " - 0 - ",
    ];
    for maker in [None, Some(""), Some("  \n")].into_iter().chain(says_nothing.map(Some)) {
        let (result, io, opened) = admitted(Chip::It8297, maker, &[packet(IT8297_BLOCK)]);
        assert!(result.is_ok() && opened, "{maker:?}");
        assert_eq!(io.features(), [bare(0x60)], "{maker:?}");
    }
    for chip in [Chip::It8297, Chip::It5702, Chip::It5711, Chip::It82950] {
        for maker in ["TUXEDO", "Notebook", "CLEVO", "ASUSTeK COMPUTER INC.", "Micro-Star International Co., Ltd."] {
            let (result, io, opened) = admitted(chip, Some(maker), &[packet(IT8297_BLOCK)]);
            match result {
                Ok(_) => panic!("{chip:?} opened on a board by {maker}"),
                Err(why) => assert_eq!(why, format!("not a Gigabyte board (its maker is {maker})")),
            }
            assert!(!opened, "{chip:?}, {maker}: its device was opened");
            assert!(io.features().is_empty() && io.writes().is_empty(), "{chip:?}, {maker}");
        }
    }
}

/// The GC-USB module (`0414:a100`) sits on any board: the board's maker is never
/// asked for it, and it opens on another maker's board as before.
#[test]
fn the_gc_usb_module_never_asks_for_the_boards_maker() {
    let asked = std::cell::Cell::new(false);
    let io = MockIo::new();
    io.push_feature_reply(packet(IT5702_BLOCK));
    let result = open_admitted(
        Chip::GcUsb,
        || {
            asked.set(true);
            Some("ASUSTeK COMPUTER INC.".to_string())
        },
        || Ok(io.clone()),
        meta(),
        Timing::ZERO,
    );
    assert!(result.is_ok());
    assert!(!asked.get(), "the maker was asked");
    assert_eq!(io.features(), [bare(0x60)]);
}

/// What happens today to a device under `048d:8297` that answers with a block naming
/// an "IT8297…" on a board whose maker the system doesn't tell: it opens. Nothing in
/// section 5's checks is Gigabyte's own, so a Tuxedo light whose firmware answered
/// so would be taken for a board's controller; only a known maker other than
/// Gigabyte keeps it out (above). Pinned, so that a change here is seen.
#[test]
fn an_it8297_block_on_a_board_of_unknown_maker_opens() {
    // The IT8297's golden block with its name cut to "IT8297".
    let block = edited(IT8297_BLOCK, &[(18, 0), (19, 0), (20, 0), (21, 0), (22, 0), (23, 0), (24, 0), (25, 0), (26, 0)]);
    let (result, io, opened) = admitted(Chip::It8297, None, &[block]);
    assert!(result.is_ok() && opened);
    assert_eq!(io.features(), [bare(0x60)]);
}
