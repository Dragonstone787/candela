use super::*;
use crate::bus::Reply;
use crate::card_light::LOOK_EVERY;
use crate::gpu_cards::{GpuDriver, GpuDrivers, KnownCard};
use crate::mock::MockBus;
use crate::nvapi;
use crate::pci::PciIds;
use candela_core::{Device, DeviceKind, Resend};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

const RED: Rgb = Rgb::new(0xFF, 0, 0);

fn ids(device: u16, subsystem_device: u16) -> PciIds {
    PciIds {
        vendor: 0x10DE,
        device,
        subsystem_vendor: 0x1458,
        subsystem_device,
    }
}

/// The RTX 3090 Gaming OC (0x62).
fn rtx_3090() -> &'static GigabyteCard {
    find_card(&ids(0x2204, 0x4043)).unwrap()
}

/// The RTX 2080 Gaming OC (0x47).
fn rtx_2080() -> &'static GigabyteCard {
    find_card(&ids(0x1E87, 0x37A7)).unwrap()
}

/// A controller that acknowledges every write and reads out `answer`, over and over.
fn attach(mock: &MockBus, addr: u8, answer: [u8; 4]) {
    let mut at = 0;
    mock.attach(addr, move |op: &Op| {
        Ok(match op {
            Op::I2cRead { len, .. } => Reply::Block(answer[..*len].to_vec()),
            Op::ReadByte { .. } => {
                at += 1;
                Reply::Byte(answer[(at - 1) % 4])
            }
            Op::I2cWrite { .. } => Reply::Done,
            other => panic!("not a transfer of this protocol: {other:?}"),
        })
    });
}

fn try_open(mock: &MockBus, card: &'static GigabyteCard) -> Result<CardLight, String> {
    let bus = SharedBus::spawn(Box::new(mock.clone()), card.addresses).unwrap();
    open(
        &bus,
        card,
        "pci-01:00.0",
        "NVAPI GPU 0 (PCI 01:00.0), I2C port 1",
    )
}

fn rig(card: &'static GigabyteCard, answer: [u8; 4]) -> (MockBus, CardLight) {
    let mock = MockBus::new("NVAPI GPU 0 (PCI 01:00.0), I2C port 1");
    attach(&mock, card.addresses[0], answer);
    let dev = try_open(&mock, card).unwrap();
    (mock, dev)
}

fn write(addr: u8, data: &[u8]) -> Op {
    Op::I2cWrite {
        addr,
        data: data.to_vec(),
    }
}

/// `bytes` one transfer each.
fn singles(addr: u8, bytes: &[u8]) -> Vec<Op> {
    bytes.iter().map(|&b| write(addr, &[b])).collect()
}

/// Golden packets 4 and 5 (section 13) at 0x62.
#[test]
fn golden_packets_at_0x62() {
    let (mock, mut dev) = rig(rtx_3090(), [0xAB, 0x10, 0x52, 0x02]);
    assert_eq!(
        mock.take_log(),
        [
            write(0x62, &[0xAB, 0, 0, 0, 0, 0, 0, 0]),
            Op::I2cRead { addr: 0x62, len: 4 },
        ],
        "opening asks for the identity and nothing else"
    );
    dev.start().unwrap();
    assert_eq!(
        mock.take_log(),
        [write(0x62, &[0x88, 0x01, 0x00, 0x63, 0, 0, 0, 0])]
    );
    dev.write_frame(&[RED]).unwrap();
    assert_eq!(
        mock.take_log(),
        [write(0x62, &[0x40, 0xFF, 0, 0, 0, 0, 0, 0])]
    );
    // One write carries the whole colour: every value goes out as it is.
    dev.write_frame(&[Rgb::new(0xAA, 0x12, 0xAA)]).unwrap();
    assert_eq!(
        mock.take_log(),
        [write(0x62, &[0x40, 0xAA, 0x12, 0xAA, 0, 0, 0, 0])]
    );
}

/// Golden packets 4 and 5 (section 13) at 0x47: a transfer for each byte, and each
/// command one unbroken sequence.
#[test]
fn golden_packets_at_0x47() {
    let mock = MockBus::new("card");
    attach(&mock, 0x47, [0xAB, 0x14, 0, 0]);
    let mut dev = try_open(&mock, rtx_2080()).unwrap();
    let mut identify = singles(0x47, &[0xAB, 0, 0, 0]);
    identify.extend([const { Op::ReadByte { addr: 0x47 } }; 4]);
    dev.start().unwrap();
    dev.write_frame(&[RED]).unwrap();
    assert_eq!(
        mock.holds(),
        [
            identify,
            singles(0x47, &[0x88, 0x01, 0x00, 0x63]),
            singles(0x47, &[0x40, 0xFF, 0x00, 0x00]),
        ]
    );
    // The byte that starts a save never goes out, not even as a colour.
    mock.take_log();
    dev.write_frame(&[Rgb::new(0xAA, 0xAB, 0xAA)]).unwrap();
    assert_eq!(mock.take_log(), singles(0x47, &[0x40, 0xAB, 0xAB, 0xAB]));
}

#[test]
fn the_card_is_one_colour() {
    let (_mock, dev) = rig(rtx_3090(), [0xAB, 0x10, 0x52, 0x02]);
    let info = dev.info();
    assert_eq!(info.id, "gigabyte_gpu:pci-01:00.0");
    assert_eq!(info.name, "Gigabyte GeForce RTX 3090");
    assert_eq!(
        (info.vendor.as_str(), info.kind),
        ("Gigabyte", DeviceKind::Gpu)
    );
    assert_eq!(info.firmware.as_deref(), Some("0x10"));
    assert_eq!(
        info.location,
        "NVAPI GPU 0 (PCI 01:00.0), I2C port 1, address 0x62"
    );
    assert_eq!((dev.zones().len(), dev.total_leds()), (1, 1));
    let caps = dev.capabilities();
    assert_eq!(caps.output.max_fps(), Some(10.0));
    assert_eq!(caps.keepalive_ms, None);
    assert!(caps.notes[0].starts_with("Experimental"));
}

#[test]
fn only_a_changed_colour_goes_out() {
    let (mock, mut dev) = rig(rtx_3090(), [0xAB, 0x12, 0, 0]);
    assert!(dev.write_frame(&[RED]).is_err(), "not started");
    dev.start().unwrap();
    dev.write_frame(&[RED]).unwrap();
    mock.take_log();
    dev.write_frame(&[RED]).unwrap();
    assert!(mock.log().is_empty());
    assert_eq!(dev.resend(), Resend::NEVER);
    assert!(dev.write_frame(&[]).is_err() && dev.write_frame(&[RED; 2]).is_err());
    assert!(mock.log().is_empty());
    dev.write_frame(&[Rgb::BLACK]).unwrap();
    assert_eq!(mock.take_log(), [write(0x62, &[0x40, 0, 0, 0, 0, 0, 0, 0])]);
}

#[test]
fn the_mode_goes_out_again_after_a_failed_write_and_a_new_start() {
    let mode = write(0x62, &[0x88, 0x01, 0x00, 0x63, 0, 0, 0, 0]);
    let red = write(0x62, &[0x40, 0xFF, 0, 0, 0, 0, 0, 0]);
    let (mock, mut dev) = rig(rtx_3090(), [0xAB, 0x11, 0, 0]);
    dev.start().unwrap();
    mock.take_log();
    mock.set_hook(|op| {
        op.is_write()
            .then(|| Err(DeviceError::Io("no acknowledge".into())))
    });
    assert!(dev.write_frame(&[RED]).is_err());
    // The mode fails too: no colour follows it.
    assert!(dev.write_frame(&[RED]).is_err());
    assert_eq!(mock.take_log(), [red.clone(), mode.clone()]);
    mock.clear_hook();
    dev.write_frame(&[RED]).unwrap();
    dev.write_frame(&[RED]).unwrap();
    assert_eq!(mock.take_log(), [mode.clone(), red.clone()]);

    // Stopping sends nothing: the card keeps the colour. After it (or a sleep) the
    // mode and the colour go out afresh.
    dev.stop().unwrap();
    assert!(mock.log().is_empty());
    dev.start().unwrap();
    dev.write_frame(&[RED]).unwrap();
    assert_eq!(mock.take_log(), [mode, red]);

    mock.lose("the driver invalidated its handle");
    assert!(matches!(
        dev.write_frame(&[Rgb::WHITE]),
        Err(DeviceError::Disconnected)
    ));
    assert!(dev.lost_because().unwrap().contains("invalidated"));
}

#[test]
fn a_wrong_identity_leaves_the_card_alone() {
    for answer in [
        [0, 0, 0, 0],
        [0xFF; 4],
        [0xAB, 0x00, 0x52, 0x02],
        [0xAB, 0x13, 0x52, 0x02],
        // An echo.
        [0xAB; 4],
        [0x10, 0xAB, 0, 0],
    ] {
        for card in [rtx_3090(), rtx_2080()] {
            let mock = MockBus::new("card");
            attach(&mock, card.addresses[0], answer);
            let note = try_open(&mock, card).err().unwrap();
            assert!(
                note.starts_with(card.name) && note.ends_with("left alone"),
                "{note}"
            );
            assert_eq!(mock.log(), Command::Identify.ops(card.addresses[0]));
        }
    }
    for version in [0x10, 0x11, 0x12, 0x14] {
        assert!(is_identity(&[0xAB, version, 1, 2]));
    }
    assert!(!is_identity(&[0xAB, 0x10]), "a short answer");
    // Nothing at the address: one attempt.
    let mock = MockBus::new("empty");
    let note = try_open(&mock, rtx_3090()).err().unwrap();
    assert!(note.contains("no device acknowledged"), "{note}");
    assert_eq!(mock.log().len(), 1);
}

#[test]
fn a_card_with_two_addresses_is_asked_at_each_in_turn() {
    let card = find_card(&ids(0x1E84, 0x4008)).unwrap();
    assert_eq!(card.addresses, [0x47, 0x55]);
    for first_answers_wrongly in [true, false] {
        let mock = MockBus::new("card");
        if first_answers_wrongly {
            attach(&mock, 0x47, [0; 4]);
        }
        attach(&mock, 0x55, [0xAB, 0x10, 0, 0]);
        let mut dev = try_open(&mock, card).unwrap();
        assert!(dev.info().location.ends_with("address 0x55"));
        mock.take_log();
        dev.start().unwrap();
        dev.write_frame(&[RED]).unwrap();
        assert!(mock.log().iter().all(|op| op.addr() == 0x55));
        assert_eq!(dev.link.bus.allowed(), [0x55], "the other is out of reach");
    }
    // The first answers: the second is never touched.
    let mock = MockBus::new("card");
    attach(&mock, 0x47, [0xAB, 0x10, 0, 0]);
    attach(&mock, 0x55, [0xAB, 0x10, 0, 0]);
    try_open(&mock, card).unwrap();
    assert!(mock.log().iter().all(|op| op.addr() == 0x47));
    // A lost bus isn't asked again.
    let mock = MockBus::new("card");
    mock.set_hook(|_| Some(Err(DeviceError::Disconnected)));
    assert!(try_open(&mock, card).is_err());
    assert_eq!(mock.log().len(), 1);
}

/// Nothing but the three commands gets past the gate, whatever is handed to it.
#[test]
fn nothing_outside_the_allow_list_goes_out() {
    let mock = MockBus::new("card");
    for addr in [0x47, 0x55, 0x62, 0x63, 0x71] {
        attach(&mock, addr, [0xAB, 0x10, 0, 0]);
        let bus = SharedBus::spawn(Box::new(mock.clone()), &[addr]).unwrap();
        let link = Link::new(&bus, addr, allowed, Duration::ZERO);
        let whole = addr == 0x62;
        let shaped = |bytes: [u8; 4]| {
            if whole {
                vec![write(
                    addr,
                    &[bytes[0], bytes[1], bytes[2], bytes[3], 0, 0, 0, 0],
                )]
            } else {
                singles(addr, &bytes)
            }
        };
        let refused = |ops: Vec<Op>| {
            assert!(link.run(ops.clone()).is_err(), "{ops:02X?}");
            assert!(mock.log().is_empty(), "{ops:02X?} reached the bus");
        };
        // The save, first of all.
        refused(shaped([0xAA, 0, 0, 0]));
        // Every first byte that isn't a colour's, with every second byte; only the
        // static mode passes.
        for first in (0..=0xFF).filter(|&b| b != 0x40) {
            for second in 0..=0xFF {
                if (first, second) != (0x88, 0x01) {
                    refused(shaped([first, second, 0x00, 0x63]));
                }
            }
        }
        // The static mode at any other speed or brightness.
        for v in 0..=0xFF {
            if v != 0x00 {
                refused(shaped([0x88, 0x01, v, 0x63]));
            }
            if v != 0x63 {
                refused(shaped([0x88, 0x01, 0x00, v]));
            }
        }
        // The identity question without its read, half a command, two at once, and
        // the other shape.
        refused(shaped([0xAB, 0, 0, 0]));
        refused(Vec::new());
        refused(singles(addr, &[0x40, 1, 2]));
        refused([shaped([0x40, 1, 2, 3]), shaped([0x40, 1, 2, 3])].concat());
        refused([shaped([0x40, 1, 2, 3]), shaped([0xAA, 0, 0, 0])].concat());
        refused(vec![write(addr, &[0x40, 1, 2, 3])]);
        refused(vec![write(addr, &[0x40, 1, 2, 3, 0, 0, 0, 1])]);
        if whole {
            refused(singles(addr, &[0x40, 1, 2, 3]));
        } else {
            refused(shaped([0x40, 0xAA, 0, 0]));
            refused(shaped([0x40, 0, 0, 0xAA]));
        }
        // Another kind of transfer with the same bytes, a read, another address.
        refused(vec![Op::WriteByteData {
            addr,
            cmd: 0x40,
            value: 1,
        }]);
        refused(vec![Op::WriteBlockData {
            addr,
            cmd: 0x40,
            data: vec![1, 2, 3],
        }]);
        refused(vec![Op::ReadByte { addr }]);
        refused(Command::Colour(RED).ops(0x50));
        // What passes: the three commands.
        for command in [
            Command::Identify,
            Command::StaticMode,
            Command::Colour(Rgb::new(0xAA, 0x88, 0xAB)),
        ] {
            link.run(command.ops(addr)).unwrap();
            assert_eq!(mock.take_log(), command.ops(addr));
        }
    }
    // An address the card doesn't list never gets as far, even from an allowed command.
    let bus = SharedBus::spawn(Box::new(mock.clone()), rtx_3090().addresses).unwrap();
    assert!(
        Link::new(&bus, 0x47, allowed, Duration::ZERO)
            .run(Command::Colour(RED).ops(0x47))
            .is_err()
    );
    assert!(mock.log().is_empty());
}

/// Gigabyte's software starts while Candela has the card: nothing more goes out
/// until it is gone, then the mode and the colour do.
#[test]
fn the_card_is_left_to_another_program_that_starts_later() {
    let (mock, mut dev) = rig(rtx_3090(), [0xAB, 0x10, 0, 0]);
    let running = Arc::new(Mutex::new(vec!["LightingService.exe".to_string()]));
    let looks = Arc::new(AtomicUsize::new(0));
    let (names, count) = (Arc::clone(&running), Arc::clone(&looks));
    dev.running = Box::new(move || {
        count.fetch_add(1, Ordering::SeqCst);
        names.lock().unwrap().clone()
    });
    dev.start().unwrap();
    dev.write_frame(&[RED]).unwrap();
    dev.write_frame(&[Rgb::WHITE]).unwrap();
    assert_eq!(
        looks.load(Ordering::SeqCst),
        1,
        "a look counts for a while; ASUS's doesn't matter"
    );
    mock.take_log();

    let look_is_old = |dev: &mut CardLight| {
        let (at, _) = dev.looked.as_mut().unwrap();
        *at = at.checked_sub(LOOK_EVERY).unwrap();
    };
    running.lock().unwrap().push("GCC.exe".into());
    look_is_old(&mut dev);
    let e = dev.write_frame(&[RED]).unwrap_err().to_string();
    assert!(e.contains("Gigabyte Control Center"), "{e}");
    assert!(dev.write_frame(&[Rgb::BLACK]).is_err() && dev.start().is_err());
    dev.stop().unwrap();
    assert!(mock.log().is_empty());

    running.lock().unwrap().pop();
    dev.start().unwrap();
    dev.write_frame(&[RED]).unwrap();
    assert_eq!(
        mock.take_log(),
        [
            Command::StaticMode.ops(0x62),
            Command::Colour(RED).ops(0x62)
        ]
        .concat()
    );
}

#[test]
fn the_list_is_the_descriptions() {
    // 88 rows, less the three at 0x48, the one at 0x32 and the second row of
    // 1E84 / 4008.
    let one_colour = |c: &&GigabyteCard| c.protocol == Protocol::OneColour;
    assert_eq!(SUPPORTED.iter().filter(one_colour).count(), 83);
    for (i, c) in SUPPORTED.iter().enumerate() {
        assert!(
            SUPPORTED[..i]
                .iter()
                .all(|o| (o.vendor, o.device, o.subsystem) != (c.vendor, c.device, c.subsystem)),
            "{} twice",
            c.name
        );
        if c.protocol != Protocol::OneColour {
            continue;
        }
        assert!(
            !c.addresses.is_empty()
                && c.addresses
                    .iter()
                    .all(|a| [0x47, 0x55, 0x62, 0x63, 0x71].contains(a))
        );
    }
    let at = |device, sub| find_card(&ids(device, sub)).map(|c| c.addresses);
    assert_eq!(at(0x2204, 0x4043), Some(&[0x62][..]));
    assert_eq!(at(0x1C82, 0x372A), Some(&[0x47][..]), "not 0x48");
    assert_eq!(at(0x1F82, 0x3FE4), Some(&[0x55][..]));
    assert_eq!(at(0x2206, 0x4040), Some(&[0x63][..]));
    assert_eq!(at(0x2705, 0x413E), Some(&[0x71][..]));
    // Left out.
    for (device, sub) in [(0x1B80, 0x3702), (0x1C03, 0x3716), (0x2489, 0x405A)] {
        assert_eq!(at(device, sub), None);
    }
    // All four ids count.
    let card = ids(0x2204, 0x4043);
    for other in [
        PciIds {
            vendor: 0x1002,
            ..card
        },
        PciIds {
            subsystem_vendor: 0x1043,
            ..card
        },
        PciIds {
            device: 0x2206,
            ..card
        },
        PciIds {
            subsystem_device: 0x4042,
            ..card
        },
    ] {
        assert_eq!(find_card(&other), None);
    }
}

/// The way both platforms' detection takes: find, lock, narrow, open.
#[test]
fn a_found_card_opens_through_the_shared_detection_path() {
    let on = GpuDrivers::of(&[GpuDriver::Ene, GpuDriver::Gigabyte]);
    let card = on.find(&ids(0x2204, 0x4043)).unwrap();
    assert_eq!(card, KnownCard::Gigabyte(rtx_3090()));
    assert_eq!(
        (card.driver().id(), card.addresses()),
        ("gigabyte_gpu", vec![0x62])
    );
    assert_eq!(card.nvapi_speed(), nvapi::I2C_SPEED_100KHZ);
    let other = on.find(&ids(0x1E87, 0x37A7)).unwrap();
    assert_eq!(other.nvapi_speed(), nvapi::I2C_SPEED_DEFAULT);
    let off = on.without(GpuDriver::Gigabyte);
    assert_eq!(off.find(&ids(0x2204, 0x4043)), None);
    // An ASUS card stays the ENE driver's, at its address and the port's own speed.
    let astral = PciIds {
        subsystem_vendor: 0x1043,
        ..ids(0x2B85, 0x89E3)
    };
    let asus = on.find(&astral).unwrap();
    assert_eq!(
        (asus.driver().id(), asus.addresses(), asus.nvapi_speed()),
        ("asus_ene_gpu", vec![0x67], nvapi::I2C_SPEED_DEFAULT)
    );

    let mock = MockBus::new("port");
    attach(&mock, 0x62, [0xAB, 0x10, 0x52, 0x02]);
    let bus = SharedBus::spawn(
        card.locked(mock.clone(), "test:gigabyte", None),
        &card.addresses(),
    )
    .unwrap();
    let dev = card
        .open(
            bus,
            "pci-01:00.0".into(),
            "port".into(),
            &crate::SmbusSettings::default(),
        )
        .unwrap();
    assert_eq!(dev.info().driver, DRIVER);
    // The question and its answer go to the port as one sequence.
    assert_eq!(mock.holds(), [Command::Identify.ops(0x62)]);
}

/// Each left-alone card with the addresses the sources write to.
fn left_alone_cards() -> Vec<(&'static GigabyteCard, &'static [u8])> {
    fn at(
        device: u16,
        subsystem: u16,
        addresses: &'static [u8],
    ) -> (&'static GigabyteCard, &'static [u8]) {
        (find_card(&ids(device, subsystem)).unwrap(), addresses)
    }
    vec![
        at(0x2783, 0x4139, &[0x71]),
        at(0x2684, 0x40E4, &[0x71]),
        at(0x2704, 0x40BE, &[0x71]),
        at(0x2704, 0x40C5, &[0x71]),
        at(0x2782, 0x40BB, &[0x71]),
        at(0x2782, 0x40CA, &[0x71]),
        at(0x2782, 0x40D2, &[0x71]),
        at(0x2782, 0x40EC, &[0x71]),
        at(0x2786, 0x40E6, &[0x71]),
        at(0x2786, 0x40ED, &[0x71]),
        at(0x2204, 0x4044, &[0x63]),
        at(0x2208, 0x4087, &[0x63]),
        at(0x2486, 0x405E, &[0x62]),
        at(0x2489, 0x405E, &[0x62]),
        at(0x1E84, 0x3FF6, &[0x50, 0x47]),
    ]
}

/// Questions 68 and 80: fifteen cards are found by their ids and named, and get
/// nothing at all, not even the identity question, on either way of opening them.
#[test]
fn a_card_left_alone_gets_no_transfer_at_all() {
    let cards = left_alone_cards();
    assert_eq!(cards.len(), cards::LEFT_ALONE.len());
    let on = GpuDrivers::of(&[GpuDriver::Gigabyte]);
    for (card, addresses) in cards {
        assert!(card.left_alone.is_some(), "{}", card.name);
        assert!(card.controllers(false).is_empty() && card.controllers(true).is_empty());
        assert!(
            !SUPPORTED
                .iter()
                .any(|c| (c.device, c.subsystem) == (card.device, card.subsystem)),
            "{} is driven",
            card.name
        );
        // Something answers wherever the sources would write, so any transfer at
        // all would be logged.
        let mock = MockBus::new("port");
        for &addr in addresses {
            attach(&mock, addr, [0xAB, 0x10, 0x52, 0x07]);
        }

        let bus = SharedBus::spawn(Box::new(mock.clone()), addresses).unwrap();
        let note = open(&bus, card, "pci-01:00.0", "port").err().unwrap();
        assert!(note.starts_with(card.name), "{note}");
        assert!(note.ends_with("Candela sends this card nothing"), "{note}");

        // The way detection takes: no address is in reach, and the card's open
        // sends nothing either.
        let found = on.find(&ids(card.device, card.subsystem)).unwrap();
        assert_eq!(found, KnownCard::Gigabyte(card));
        assert_eq!(found.addresses(), Vec::<u8>::new());
        let bus = SharedBus::spawn(
            found.locked(mock.clone(), "test:gigabyte", None),
            &found.addresses(),
        )
        .unwrap();
        for &addr in addresses {
            let question = vec![write(addr, &[0xAB, 0, 0, 0, 0, 0, 0, 0])];
            assert!(bus.execute_all(question).is_err());
        }
        let note = found
            .open(
                bus,
                "pci-01:00.0".into(),
                "port".into(),
                &crate::SmbusSettings::default(),
            )
            .err()
            .unwrap();
        assert!(note.ends_with("Candela sends this card nothing"), "{note}");
        assert!(mock.log().is_empty() && mock.holds().is_empty(), "{}", card.name);
    }
    // Each with its one reason.
    let aero = find_card(&ids(0x2783, 0x4139)).unwrap();
    assert!(aero.left_alone.unwrap().contains("cut from the mains"));
    let eagle = find_card(&ids(0x2782, 0x40EC)).unwrap();
    assert!(eagle.left_alone.unwrap().contains("public sources disagree"));
    // The other RTX 40 Eagle and Aero cards are driven as before.
    for (device, subsystem) in [(0x2702, 0x4141), (0x2783, 0x413A), (0x2705, 0x414E)] {
        let card = find_card(&ids(device, subsystem)).unwrap();
        assert_eq!(card.left_alone, None, "{}", card.name);
        assert!(!card.controllers(false).is_empty());
    }
}

/// Section 11: G1 takes one length at each address, 8 bytes at 0x62 and single bytes
/// elsewhere; the other length, a four-byte write, and G2's 8-byte packets stay in.
#[test]
fn every_address_takes_one_length() {
    let mock = MockBus::new("card");
    for addr in [0x47, 0x55, 0x62, 0x63, 0x71] {
        attach(&mock, addr, [0xAB, 0x10, 0, 0]);
        let bus = SharedBus::spawn(Box::new(mock.clone()), &[addr]).unwrap();
        let link = Protocol::OneColour.link(&bus, addr, five_zones::ZONES);
        let refused = |ops: Vec<Op>| {
            assert!(link.run(ops.clone()).is_err(), "{ops:02X?}");
            assert!(mock.log().is_empty(), "{ops:02X?} reached the bus");
        };
        let other = if addr == ONE_WRITE { 0x47 } else { ONE_WRITE };
        for command in [Command::Identify, Command::StaticMode, Command::Colour(RED)] {
            // The form of the other kind of address, with this address on it.
            let shaped: Vec<Op> = command
                .ops(other)
                .into_iter()
                .map(|op| match op {
                    Op::I2cWrite { data, .. } => Op::I2cWrite { addr, data },
                    Op::I2cRead { len, .. } => Op::I2cRead { addr, len },
                    Op::ReadByte { .. } => Op::ReadByte { addr },
                    other => other,
                })
                .collect();
            refused(shaped);
            // The four bytes as one write.
            let mut four = vec![write(addr, &command.bytes(false))];
            if command == Command::Identify {
                four.push(Op::I2cRead { addr, len: 4 });
            }
            refused(four);
        }
        // G2's packets: the question (at 0x62 the same as G1's, where both write 8
        // bytes), a zone's mode and its colour.
        if addr != ONE_WRITE {
            refused(vec![
                write(addr, &[0xAB, 0, 0, 0, 0, 0, 0, 0]),
                Op::I2cRead { addr, len: 4 },
            ]);
        }
        refused(vec![
            write(addr, &[0x88, 0x01, 0x00, 0x63, 0x00, 0x04, 0, 0]),
            write(addr, &[0x40, 0xFF, 0, 0, 0x04, 0, 0, 0]),
        ]);
        refused(vec![write(addr, &[0x40, 0xFF, 0, 0, 0x04, 0, 0, 0])]);
        let len = Protocol::OneColour.write_len(addr);
        assert!(one_length(&Command::Colour(RED).ops(addr), len));
        mock.take_log();
    }
    let byte_data = Op::WriteByteData {
        addr: 0x47,
        cmd: 0x40,
        value: 1,
    };
    assert!(!one_length(&[byte_data], 1));
    assert!(!one_length(&[write(0x47, &[1]), write(0x47, &[1, 2])], 1));
}

/// Every row fixes one length for each address it reaches: no address is asked in
/// two protocols, and everything the driver builds for it has that length.
#[test]
fn each_row_gives_each_address_one_length() {
    for card in SUPPORTED {
        for windows in [false, true] {
            let controllers = card.controllers(windows);
            for (i, &(addr, protocol)) in controllers.iter().enumerate() {
                assert!(
                    controllers[..i].iter().all(|&(a, _)| a != addr),
                    "{}: 0x{addr:02X} twice",
                    card.name
                );
                let len = protocol.write_len(addr);
                let five = card.five_zones_lit;
                let leds: usize = protocol.zones(five).iter().map(|z| z.led_count).sum();
                let lighting = protocol.lighting(addr, five);
                let sent = [
                    vec![protocol.question(addr)],
                    lighting.begin(),
                    lighting.show(&vec![RED; leds], None),
                ]
                .concat();
                assert!(sent.len() >= 2, "{}", card.name);
                for ops in sent {
                    assert!(one_length(&ops, len), "{}: {ops:02X?}", card.name);
                }
            }
        }
    }
}
