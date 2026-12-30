//! Tests of the five-zone and 64-byte protocols (G2 and G3), from the golden
//! packets of `docs/protocols/gpu-lighting.md`, section 13.

use super::*;
use crate::bus::Reply;
use crate::ene::{AMD, NVIDIA};
use crate::gpu_cards::{GpuDriver, GpuDrivers};
use crate::mock::MockBus;
use crate::nvapi;
use crate::pci::PciIds;
use candela_core::{Device, Resend};
use std::time::Instant;

const RED: Rgb = Rgb::new(0xFF, 0, 0);
const BLUE: Rgb = Rgb::new(0, 0, 0xFF);
const G2_ANSWER: [u8; 4] = [0xAB, 0x10, 0x52, 0x07];
const G3_ANSWER: [u8; 4] = [0x01, 0x01, 0x01, 0x10];

fn card(vendor: u16, device: u16, subsystem_device: u16) -> &'static GigabyteCard {
    find_card(&PciIds {
        vendor,
        device,
        subsystem_vendor: 0x1458,
        subsystem_device,
    })
    .unwrap()
}

/// The AORUS RTX 4080 Master: five zones at 0x71.
fn rtx_4080() -> &'static GigabyteCard {
    card(NVIDIA, 0x2704, 0x40BD)
}

/// The AORUS RTX 5080 Master: 64-byte packets at 0x75, or five zones at 0x71.
fn rtx_5080() -> &'static GigabyteCard {
    card(NVIDIA, 0x2C02, 0x4178)
}

fn attach(mock: &MockBus, addr: u8, answer: [u8; 4]) {
    mock.attach(addr, move |op: &Op| {
        Ok(match op {
            Op::I2cRead { len: 4, .. } => Reply::Block(answer.to_vec()),
            Op::I2cWrite { .. } => Reply::Done,
            other => panic!("not a transfer of these protocols: {other:?}"),
        })
    });
}

fn try_open(
    mock: &MockBus,
    card: &'static GigabyteCard,
    windows: bool,
) -> Result<CardLight, String> {
    let addresses: Vec<u8> = card.controllers(windows).iter().map(|c| c.0).collect();
    let bus = SharedBus::spawn(Box::new(mock.clone()), &addresses).unwrap();
    let mut dev = open_on(&bus, card, "pci-01:00.0", "port", windows)?;
    // The pause between packets has a test of its own.
    dev.link.gap = Duration::ZERO;
    Ok(dev)
}

fn rig(card: &'static GigabyteCard, addr: u8, answer: [u8; 4]) -> (MockBus, CardLight) {
    let mock = MockBus::new("card");
    attach(&mock, addr, answer);
    let dev = try_open(&mock, card, false).unwrap();
    (mock, dev)
}

fn write(addr: u8, data: &[u8]) -> Op {
    Op::I2cWrite {
        addr,
        data: data.to_vec(),
    }
}

/// 64 bytes that start with `data`.
fn long(data: &[u8]) -> Op {
    let mut data = data.to_vec();
    data.resize(64, 0);
    write(0x75, &data)
}

/// Golden packets 6 to 8.
#[test]
fn five_zone_golden_packets() {
    let (mock, mut dev) = rig(rtx_4080(), 0x71, G2_ANSWER);
    assert_eq!(
        mock.take_log(),
        [
            write(0x71, &[0xAB, 0, 0, 0, 0, 0, 0, 0]),
            Op::I2cRead { addr: 0x71, len: 4 },
        ],
        "opening asks for the identity and nothing else"
    );
    dev.start().unwrap();
    assert!(mock.log().is_empty(), "the mode goes with the colours");
    let k = Rgb::BLACK;
    dev.write_frame(&[RED, k, k, RED, k]).unwrap();
    let mode = |n: u8| write(0x71, &[0x88, 0x01, 0x00, 0x63, 0x00, n, 0, 0]);
    let first_two = write(0x71, &[0xB0, 0x01, 0xFF, 0, 0, 0, 0, 0]);
    assert_eq!(
        mock.holds(),
        [
            [mode(1), first_two.clone()],
            [mode(2), first_two],
            [mode(3), write(0x71, &[0xB1, 0x01, 0, 0, 0, 0, 0, 0])],
            [mode(4), write(0x71, &[0x40, 0xFF, 0, 0, 0x04, 0, 0, 0])],
            [mode(5), write(0x71, &[0x40, 0, 0, 0, 0x05, 0, 0, 0])],
        ],
        "each zone's mode and colour are one unbroken sequence"
    );
    // Only a changed zone goes out again.
    mock.take_log();
    dev.write_frame(&[RED, k, BLUE, RED, k]).unwrap();
    assert_eq!(
        mock.take_log(),
        [mode(3), write(0x71, &[0xB1, 0x01, 0, 0, 0xFF, 0, 0, 0])]
    );
    dev.write_frame(&[RED, k, BLUE, RED, k]).unwrap();
    dev.stop().unwrap();
    assert!(mock.log().is_empty(), "the card keeps the colours");
}

/// Golden packets 41 and 7: the AORUS RTX 20 cards, at the addresses where other cards
/// may have a memory chip.
#[test]
fn a_controller_at_0x50_or_0x51_must_give_a_version_too() {
    for (card, addr) in [
        (card(NVIDIA, 0x1E07, 0x37BC), 0x50),
        (card(NVIDIA, 0x1E81, 0x4002), 0x51),
    ] {
        for version in [0x10, 0x11, 0x20] {
            let (mock, mut dev) = rig(card, addr, [0xAB, version, 0x01, 0x02]);
            assert_eq!(mock.take_log(), five_zones::question(addr));
            assert_eq!(dev.info().firmware, Some(format!("0x{version:02X}")));
            assert_eq!(dev.link.bus.allowed(), [addr]);
            dev.start().unwrap();
            let k = Rgb::BLACK;
            dev.write_frame(&[RED, k, k, k, k]).unwrap();
            assert_eq!(
                mock.holds()[0],
                [
                    write(addr, &[0x88, 0x01, 0x00, 0x63, 0x00, 0x01, 0, 0]),
                    write(addr, &[0xB0, 0x01, 0xFF, 0, 0, 0, 0, 0]),
                ]
            );
        }
        for answer in [
            [0xAB, 0x0F, 0x52, 0x07],
            [0xAB, 0x00, 0x52, 0x07],
            [0xAB; 4],
            [0xFF; 4],
            [0; 4],
        ] {
            let mock = MockBus::new("card");
            attach(&mock, addr, answer);
            let note = try_open(&mock, card, false).err().unwrap();
            assert!(note.ends_with("left alone"), "{note}");
            assert_eq!(mock.log(), five_zones::question(addr), "{answer:02X?}");
        }
    }
    // Elsewhere the version isn't asked for.
    assert!(five_zones::is_identity(0x71, &[0xAB, 0x0F, 0x52, 0x07]));
}

/// Golden packets 9 and 10.
#[test]
fn long_packet_golden_packets() {
    let one_zone = card(NVIDIA, 0x2F04, 0x417D);
    let (mock, mut dev) = rig(one_zone, 0x75, [0x01, 0x01, 0x01, 0x00]);
    assert_eq!(
        mock.take_log(),
        [long(&[0x10, 0x01]), Op::I2cRead { addr: 0x75, len: 4 }]
    );
    assert_eq!(dev.total_leds(), 1);
    dev.start().unwrap();
    dev.write_frame(&[RED]).unwrap();
    assert_eq!(
        mock.take_log(),
        [long(&[0x12, 0x01, 0x01, 0x00, 0x0A, 0xFF])]
    );
}

/// Golden packet 11: a fan of the Aorus Master with eight colours.
#[test]
fn aorus_master_fans_take_eight_colours() {
    let (mock, mut dev) = rig(rtx_5080(), 0x75, G3_ANSWER);
    mock.take_log();
    let names: Vec<_> = dev
        .zones()
        .iter()
        .map(|z| (z.name.as_str(), z.led_count))
        .collect();
    assert_eq!(
        names,
        [
            ("Fan 1", 8),
            ("Fan 2", 8),
            ("Fan 3", 8),
            ("Side logo", 1),
            ("Top logo", 1)
        ]
    );
    let mut frame = vec![RED; 26];
    for i in (9..16).step_by(2) {
        frame[i] = BLUE;
    }
    frame[25] = BLUE;
    dev.start().unwrap();
    dev.write_frame(&frame).unwrap();
    let mut fan = vec![0x12, 0x01, 0x01, 0x00, 0x0A, 0xFF, 0, 0, 0, 0x01, 0x08];
    for _ in 0..4 {
        fan.extend([0xFF, 0, 0, 0, 0, 0xFF]);
    }
    let red = |zone| long(&[0x12, 0x01, 0x01, 0x00, 0x0A, 0xFF, 0, 0, 0, zone]);
    let blue = |zone| long(&[0x12, 0x01, 0x01, 0x00, 0x0A, 0, 0, 0xFF, 0, zone]);
    let expected = [red(0), long(&fan), red(2), red(3), blue(4), blue(5)];
    assert_eq!(mock.holds(), expected.map(|op| vec![op]));
}

#[test]
fn each_layout_writes_its_own_hardware_zones() {
    // (card, zones, hardware zones in the packets of one full change)
    for (card, zones, hardware) in [
        (card(NVIDIA, 0x2C02, 0x4179), 1, vec![0]),
        (card(NVIDIA, 0x2B85, 0x416F), 4, vec![0, 1, 2, 3, 4, 5]),
        // Waterforce: two zones since the third check (question 70), three before;
        // hardware zone 2 is still written, with the backplate's colour.
        (card(NVIDIA, 0x2B85, 0x4172), 2, vec![0, 1, 2]),
        (card(NVIDIA, 0x2C02, 0x418B), 2, vec![0, 1, 2]),
        // Zone 0 doesn't exist there and is never written.
        (card(NVIDIA, 0x2C02, 0x418A), 4, vec![1, 2, 3, 4]),
        (rtx_5080(), 5, vec![0, 1, 2, 3, 4, 5]),
        (card(NVIDIA, 0x2B8C, 0x41CA), 5, vec![0, 1, 2, 3, 4, 5]),
    ] {
        let (mock, mut dev) = rig(card, 0x75, G3_ANSWER);
        assert_eq!(dev.zones().len(), zones, "{}", card.name);
        mock.take_log();
        dev.start().unwrap();
        let frame = vec![RED; dev.total_leds()];
        dev.write_frame(&frame).unwrap();
        let written: Vec<u8> = mock
            .take_log()
            .iter()
            .map(|op| match op {
                Op::I2cWrite { data, .. } => data[9],
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(written, hardware, "{}", card.name);
        // At most nine packets a second.
        let fps = dev.capabilities().output.max_fps().unwrap();
        assert!(fps * hardware.len() as f32 <= 9.0, "{}", card.name);
    }
}

#[test]
fn long_packets_go_out_no_faster_than_nine_a_second() {
    let (mock, mut dev) = rig(card(NVIDIA, 0x2B85, 0x4172), 0x75, G3_ANSWER);
    let bus = SharedBus::spawn(Box::new(mock.clone()), &[0x75]).unwrap();
    let link = Protocol::LongPackets(long_packets::ONE_ZONE).link(&bus, 0x75, five_zones::ZONES);
    assert!(link.gap >= Duration::from_secs(1) / 9);
    dev.link.gap = Duration::from_millis(30);
    dev.start().unwrap();
    let begun = Instant::now();
    // Two zones, three packets: two pauses.
    dev.write_frame(&[RED; 2]).unwrap();
    assert!(begun.elapsed() >= Duration::from_millis(60));
}

/// A card listed under both protocols: 0x75 first, 0x71 only when nothing there
/// identifies itself, and never both.
#[test]
fn a_card_listed_twice_is_driven_by_whichever_identifies_itself() {
    let question_75 = long_packets::question(0x75);
    let question_71 = five_zones::question(0x71);

    let mock = MockBus::new("both answer");
    attach(&mock, 0x75, G3_ANSWER);
    attach(&mock, 0x71, G2_ANSWER);
    let dev = try_open(&mock, rtx_5080(), false).unwrap();
    assert_eq!(mock.log(), question_75);
    assert_eq!(dev.link.bus.allowed(), [0x75], "the other is out of reach");

    // Nobody at 0x75, or somebody else.
    for other in [None, Some([0; 4])] {
        let mock = MockBus::new("the old one");
        if let Some(answer) = other {
            attach(&mock, 0x75, answer);
        }
        attach(&mock, 0x71, G2_ANSWER);
        let mut dev = try_open(&mock, rtx_5080(), false).unwrap();
        assert_eq!(dev.zones().len(), 5);
        assert_eq!(dev.link.bus.allowed(), [0x71]);
        assert!(mock.take_log().ends_with(&question_71));
        dev.start().unwrap();
        dev.write_frame(&[RED; 5]).unwrap();
        assert!(mock.log().iter().all(|op| op.addr() == 0x71));
    }

    // Neither: left alone, with nothing but the questions sent.
    let mock = MockBus::new("neither");
    attach(&mock, 0x75, [0; 4]);
    attach(&mock, 0x71, [0xAB; 4]);
    let note = try_open(&mock, rtx_5080(), false).err().unwrap();
    assert!(note.ends_with("left alone"), "{note}");
    assert_eq!(mock.log(), [question_75, question_71].concat());
}

/// AMD's Windows driver takes 12 bytes a write: Radeon cards never get the long
/// packets there, not even the question.
#[test]
fn radeon_cards_get_no_long_packets_on_windows() {
    let both = card(AMD, 0x7550, 0x2424);
    let mock = MockBus::new("RX 9070 XT");
    attach(&mock, 0x75, G3_ANSWER);
    attach(&mock, 0x73, G2_ANSWER);
    let dev = try_open(&mock, both, true).unwrap();
    assert_eq!(mock.log(), five_zones::question(0x73));
    assert_eq!(dev.zones().len(), 5);
    assert_eq!(
        try_open(&mock, both, false).unwrap().link.addr,
        0x75,
        "on Linux"
    );

    let long_only = card(AMD, 0x7550, 0x2431);
    let mock = MockBus::new("RX 9070 XT Gaming");
    attach(&mock, 0x75, G3_ANSWER);
    let note = try_open(&mock, long_only, true).err().unwrap();
    assert!(note.contains("Linux only"), "{note}");
    assert!(mock.log().is_empty());
    // GeForce cards are asked on both.
    assert_eq!(rtx_5080().controllers(true), rtx_5080().controllers(false));
    // The five-zone commands fit.
    for op in five_zones::question(0x73) {
        crate::adl::request(&op).unwrap();
    }
    assert!(crate::adl::request(&long(&[0x10, 0x01])).is_err());
}

#[test]
fn only_the_described_identities_count() {
    for answer in [
        [0xAB, 0x11, 0x52, 0x03],
        [0xAB, 0x10, 0x01, 0x02],
        [0xAB, 0x11, 0x01, 0x00],
    ] {
        assert!(five_zones::is_identity(0x71, &answer));
    }
    let not: [&[u8]; 6] = [
        &[0xAB; 4],
        &[0; 4],
        &[0xFF; 4],
        &[0x10, 0xAB, 0, 0],
        &[0xAB, 0x10],
        &[],
    ];
    assert!(not.iter().all(|a| !five_zones::is_identity(0x71, a)));
    for answer in [[1, 1, 1, 0], [1, 1, 1, 0x10], [1, 2, 1, 0]] {
        assert!(long_packets::is_identity(&answer));
    }
    let not: [&[u8]; 7] = [
        &[1, 0, 1, 0],
        &[1, 3, 1, 0],
        &[1, 1, 0, 0],
        // An echo of the question.
        &[0x10, 1, 0, 0],
        &[0; 4],
        &[0xFF; 4],
        &[1, 1, 1],
    ];
    assert!(not.iter().all(|a| !long_packets::is_identity(a)));
}

/// Every first byte, mode and zone but the described ones stays in.
#[test]
fn nothing_but_static_colours_and_the_question_goes_out() {
    let mock = MockBus::new("card");
    attach(&mock, 0x71, G2_ANSWER);
    attach(&mock, 0x75, G3_ANSWER);
    let bus = SharedBus::spawn(Box::new(mock.clone()), &[0x71, 0x75]).unwrap();
    let refused = |link: &Link, ops: Vec<Op>| {
        assert!(link.run(ops.clone()).is_err(), "{ops:02X?}");
        assert!(mock.log().is_empty(), "{ops:02X?} reached the bus");
    };

    let g2 = Protocol::FiveZones.link(&bus, 0x71, five_zones::ZONES);
    let mode = write(0x71, &[0x88, 0x01, 0x00, 0x63, 0x00, 0x04, 0, 0]);
    let colour = write(0x71, &[0x40, 1, 2, 3, 0x04, 0, 0, 0]);
    // The save, alone and after a good packet.
    let save = write(0x71, &[0xAA, 0, 0, 0, 0, 0, 0, 0]);
    refused(&g2, vec![save.clone()]);
    refused(&g2, vec![mode.clone(), save]);
    for at in 0..8 {
        for value in 0..=0xFF {
            // Any one byte of the mode changed.
            let mut data = [0x88, 0x01, 0x00, 0x63, 0x00, 0x04, 0, 0];
            if data[at] != value {
                data[at] = value;
                refused(&g2, vec![write(0x71, &data), colour.clone()]);
            }
            // Any one byte of the colour packet that isn't a colour's.
            let mut data = [0x40, 1, 2, 3, 0x04, 0, 0, 0];
            if !(1..4).contains(&at) && data[at] != value {
                data[at] = value;
                refused(&g2, vec![mode.clone(), write(0x71, &data)]);
            }
        }
    }
    refused(&g2, vec![mode.clone()]);
    refused(&g2, vec![colour.clone()]);
    refused(&g2, vec![write(0x71, &[0xAB, 0, 0, 0, 0, 0, 0, 0])]);
    refused(&g2, long_packets::question(0x75));
    g2.run(vec![mode, colour]).unwrap();
    mock.take_log();

    let g3 = Protocol::LongPackets(long_packets::GAMING).link(&bus, 0x75, five_zones::ZONES);
    // The save.
    refused(&g3, vec![long(&[0x13, 0x01])]);
    let good = [0x12, 0x01, 0x01, 0x00, 0x0A, 1, 2, 3, 0x00, 0x05];
    for at in (0..64).filter(|at| !(5..8).contains(at)) {
        for value in 0..=0xFF {
            let mut data = good.to_vec();
            data.resize(64, 0);
            let was = data[at];
            data[at] = value;
            // Another hardware zone the protocol has.
            if value == was || (at == 9 && value <= 5) {
                continue;
            }
            refused(&g3, vec![write(0x75, &data)]);
        }
    }
    // Eight colours for a zone that isn't a fan, seven colours, a short packet.
    let mut eight = vec![0x12, 0x01, 0x01, 0x00, 0x0A, 9, 0, 0, 0x00, 0x03, 0x08, 9];
    refused(&g3, vec![long(&eight)]);
    eight[9] = 0x02;
    eight[10] = 0x07;
    refused(&g3, vec![long(&eight)]);
    refused(&g3, vec![write(0x75, &good)]);
    refused(&g3, vec![long(&good), long(&good)]);
}

/// After a failed write everything goes out again.
#[test]
fn a_failed_write_is_followed_by_every_zone() {
    let (mock, mut dev) = rig(rtx_4080(), 0x71, G2_ANSWER);
    assert_eq!(dev.resend(), Resend::NEVER);
    dev.start().unwrap();
    dev.write_frame(&[RED; 5]).unwrap();
    mock.set_hook(|op| {
        op.is_write()
            .then(|| Err(DeviceError::Io("no acknowledge".into())))
    });
    let mut frame = [RED; 5];
    frame[4] = BLUE;
    assert!(dev.write_frame(&frame).is_err());
    mock.clear_hook();
    mock.take_log();
    dev.write_frame(&frame).unwrap();
    assert_eq!(mock.take_log().len(), 10);
}

#[test]
fn the_lists_are_the_descriptions() {
    let count = |f: fn(&&GigabyteCard) -> bool| SUPPORTED.iter().filter(f).count();
    // G2: 104 rows, less the two of 2489 / 405A and the three at 0x55; since the third
    // check (questions 68 and 80) also less the fifteen that are left alone, so 99
    // became 84, and 16 at 0x50 became 15.
    assert_eq!(count(|c| c.five_zones_at.is_some()), 84);
    assert_eq!(count(|c| c.five_zones_at == Some(0x50)), 15);
    assert_eq!(count(|c| c.five_zones_at == Some(0x51)), 2);
    // Four zones on one card only (question 71).
    let four: Vec<_> = SUPPORTED
        .iter()
        .filter(|c| c.five_zones_lit != five_zones::ZONES)
        .map(|c| (c.device, c.subsystem, c.five_zones_lit))
        .collect();
    assert_eq!(four, [(0x2684, 0x40BF, 4)]);
    // G3: 32 rows.
    let long = |c: &&GigabyteCard| matches!(c.protocol, Protocol::LongPackets(_));
    assert_eq!(count(long), 32);
    assert_eq!(
        count(|c| matches!(c.protocol, Protocol::LongPackets(_)) && c.five_zones_at.is_some()),
        12,
        "listed under both"
    );
    for c in SUPPORTED {
        assert!(!c.controllers(false).is_empty());
        for (addr, protocol) in c.controllers(false) {
            assert!(match protocol {
                Protocol::OneColour => true,
                Protocol::FiveZones => [
                    0x08, 0x50, 0x51, 0x62, 0x63, 0x64, 0x65, 0x66, 0x70, 0x71, 0x72, 0x73
                ]
                .contains(&addr),
                Protocol::LongPackets(_) => addr == 0x75,
            });
        }
    }
    // Detection knows them: the five-zone cards are asked at 100 kHz, those that may
    // have either controller at the port's own speed.
    let on = GpuDrivers::of(&[GpuDriver::Gigabyte]);
    let find = |vendor, device, subsystem_device| {
        on.find(&PciIds {
            vendor,
            device,
            subsystem_vendor: 0x1458,
            subsystem_device,
        })
    };
    let found = find(NVIDIA, 0x2486, 0x405A).unwrap();
    assert_eq!(found.addresses(), [0x62]);
    assert_eq!(found.nvapi_speed(), nvapi::I2C_SPEED_100KHZ);
    let either = find(NVIDIA, 0x2C02, 0x4178).unwrap();
    assert_eq!(either.nvapi_speed(), nvapi::I2C_SPEED_DEFAULT);
    assert!(on.drive(AMD));
    // The Radeon RX 7600 cards at 0x55 stay out.
    for subsystem in [0x240B, 0x2418, 0x242B] {
        assert_eq!(find(AMD, 0x7480, subsystem), None);
    }
}

/// The hardware zone each packet of `ops` is for, with its colour, and the count at
/// offset 10.
fn packets(ops: &[Op]) -> Vec<(u8, Rgb, u8)> {
    ops.iter()
        .map(|op| match op {
            Op::I2cWrite { data, .. } => {
                assert_eq!(data.len(), 64);
                (data[9], Rgb::new(data[5], data[6], data[7]), data[10])
            }
            other => panic!("{other:?}"),
        })
        .collect()
}

const GREEN: Rgb = Rgb::new(0, 0xFF, 0);
const YELLOW: Rgb = Rgb::new(0xFF, 0xFF, 0);

/// Question 69: the AORUS RTX 5090 D V2 Master ICE is no Aorus Master. Five zones of
/// one colour, six hardware zones, never eight colours in a packet.
#[test]
fn the_5090_d_v2_master_ice_has_five_zones_of_one_colour() {
    let ice = card(NVIDIA, 0x2B8C, 0x41CA);
    let (mock, mut dev) = rig(ice, 0x75, G3_ANSWER);
    mock.take_log();
    let names: Vec<_> = dev
        .zones()
        .iter()
        .map(|z| (z.name.as_str(), z.led_count))
        .collect();
    assert_eq!(
        names,
        [
            ("Right fan", 1),
            ("Left fan", 1),
            ("Middle fan", 1),
            ("Backplate", 1),
            ("Side logo", 1)
        ]
    );
    dev.start().unwrap();
    dev.write_frame(&[RED, GREEN, BLUE, Rgb::WHITE, YELLOW]).unwrap();
    assert_eq!(
        packets(&mock.take_log()),
        [
            (0, RED, 0),
            (1, GREEN, 0),
            (2, BLUE, 0),
            (3, Rgb::WHITE, 0),
            (4, YELLOW, 0),
            (5, YELLOW, 0),
        ],
        "hardware zone 5 gets the side logo's colour again"
    );
    // The Aorus Master's fan packet doesn't pass on this card.
    let mut fan = vec![0x12, 0x01, 0x01, 0x00, 0x0A, 0xFF, 0, 0, 0, 0x00, 0x08];
    for _ in 0..4 {
        fan.extend([0xFF, 0, 0, 0, 0, 0xFF]);
    }
    assert!(dev.link.run(vec![long(&fan)]).is_err());
    assert!(mock.log().is_empty());
    // On the Aorus Master it does.
    let (mock, master) = rig(rtx_5080(), 0x75, G3_ANSWER);
    mock.take_log();
    master.link.run(vec![long(&fan)]).unwrap();
}

/// Question 70: the Waterforce cards show the water block and the backplate, and
/// hardware zone 2 follows the backplate.
#[test]
fn the_waterforce_layout_is_water_block_and_backplate() {
    for (device, subsystem) in [(0x2B85, 0x4172), (0x2C02, 0x418B)] {
        let waterforce = card(NVIDIA, device, subsystem);
        let (mock, mut dev) = rig(waterforce, 0x75, G3_ANSWER);
        mock.take_log();
        let names: Vec<_> = dev.zones().iter().map(|z| z.name.clone()).collect();
        assert_eq!(names, ["Water block", "Backplate"], "{}", waterforce.name);
        dev.start().unwrap();
        dev.write_frame(&[RED, BLUE]).unwrap();
        assert_eq!(
            packets(&mock.take_log()),
            [(0, RED, 0), (1, BLUE, 0), (2, BLUE, 0)],
            "{}",
            waterforce.name
        );
    }
}

/// Question 71: the RTX 4090 Gaming OC blinks when the fifth zone is written, so it
/// has four, and its gate lets nothing out for the fifth.
#[test]
fn the_rtx_4090_gaming_oc_has_four_zones() {
    let gaming_oc = card(NVIDIA, 0x2684, 0x40BF);
    let (mock, mut dev) = rig(gaming_oc, 0x71, G2_ANSWER);
    mock.take_log();
    let names: Vec<_> = dev.zones().iter().map(|z| z.name.clone()).collect();
    assert_eq!(names, ["Zone 1", "Zone 2", "Zone 3", "Zone 4"]);
    dev.start().unwrap();
    dev.write_frame(&[RED; 4]).unwrap();
    let mode = |n: u8| write(0x71, &[0x88, 0x01, 0x00, 0x63, 0x00, n, 0, 0]);
    let first_two = write(0x71, &[0xB0, 0x01, 0xFF, 0, 0, 0xFF, 0, 0]);
    assert_eq!(
        mock.holds(),
        [
            [mode(1), first_two.clone()],
            [mode(2), first_two],
            [mode(3), write(0x71, &[0xB1, 0x01, 0xFF, 0, 0, 0, 0, 0])],
            [mode(4), write(0x71, &[0x40, 0xFF, 0, 0, 0x04, 0, 0, 0])],
        ]
    );
    // The fifth zone is refused on this card, and goes out on the others.
    let fifth = vec![mode(5), write(0x71, &[0x40, 0xFF, 0, 0, 0x05, 0, 0, 0])];
    mock.take_log();
    assert!(dev.link.run(fifth.clone()).is_err());
    assert!(mock.log().is_empty());
    let (mock, other) = rig(rtx_4080(), 0x71, G2_ANSWER);
    mock.take_log();
    other.link.run(fifth).unwrap();
    // The other cards keep their five.
    assert_eq!(other.zones().len(), 5);
}

/// Question 75: every change sends every hardware zone of the layout, in rising
/// order, a pause apart.
#[test]
fn long_packets_send_every_zone_on_every_change() {
    let gaming = card(NVIDIA, 0x2B85, 0x416F);
    let (mock, mut dev) = rig(gaming, 0x75, G3_ANSWER);
    dev.start().unwrap();
    dev.write_frame(&[RED; 4]).unwrap();
    mock.take_log();
    // Only the left fan changes.
    dev.link.gap = Duration::from_millis(30);
    let begun = Instant::now();
    dev.write_frame(&[RED, BLUE, RED, RED]).unwrap();
    assert!(begun.elapsed() >= Duration::from_millis(5 * 30), "five pauses");
    assert_eq!(
        packets(&mock.take_log()),
        [
            (0, RED, 0),
            (1, BLUE, 0),
            (2, RED, 0),
            (3, RED, 0),
            (4, RED, 0),
            (5, RED, 0),
        ]
    );
    // Nothing changed: nothing goes out.
    dev.write_frame(&[RED, BLUE, RED, RED]).unwrap();
    assert!(mock.log().is_empty());
}

/// Question 78: in the packet for zones 0 and 1, offset 4 is never 0xAA.
#[test]
fn a_blue_of_0xaa_at_offset_4_goes_out_as_0xab() {
    let (mock, mut dev) = rig(rtx_4080(), 0x71, G2_ANSWER);
    mock.take_log();
    dev.start().unwrap();
    let all = Rgb::new(0xAA, 0xAA, 0xAA);
    dev.write_frame(&[all; 5]).unwrap();
    let mode = |n: u8| write(0x71, &[0x88, 0x01, 0x00, 0x63, 0x00, n, 0, 0]);
    let first_two = write(0x71, &[0xB0, 0x01, 0xAA, 0xAA, 0xAB, 0xAA, 0xAA, 0xAA]);
    assert_eq!(
        mock.holds(),
        [
            [mode(1), first_two.clone()],
            [mode(2), first_two],
            [mode(3), write(0x71, &[0xB1, 0x01, 0xAA, 0xAA, 0xAA, 0, 0, 0])],
            [mode(4), write(0x71, &[0x40, 0xAA, 0xAA, 0xAA, 0x04, 0, 0, 0])],
            [mode(5), write(0x71, &[0x40, 0xAA, 0xAA, 0xAA, 0x05, 0, 0, 0])],
        ]
    );
    // The gate refuses 0xAA there, whoever builds the packet.
    mock.take_log();
    let at_4 = write(0x71, &[0xB0, 0x01, 0xAA, 0xAA, 0xAA, 0xAA, 0xAA, 0xAA]);
    assert!(dev.link.run(vec![mode(1), at_4]).is_err());
    assert!(mock.log().is_empty());
}

/// Section 11: G2 and G3 chips get their own length and no other, whatever the
/// bytes; G1's four-byte commands and single bytes stay in.
#[test]
fn g2_and_g3_take_one_length() {
    let mock = MockBus::new("card");
    attach(&mock, 0x71, G2_ANSWER);
    attach(&mock, 0x75, G3_ANSWER);
    let bus = SharedBus::spawn(Box::new(mock.clone()), &[0x71, 0x75]).unwrap();
    let refused = |link: &Link, ops: Vec<Op>| {
        assert!(link.run(ops.clone()).is_err(), "{ops:02X?}");
        assert!(mock.log().is_empty(), "{ops:02X?} reached the bus");
    };
    for five in [5, 4] {
        let g2 = Protocol::FiveZones.link(&bus, 0x71, five);
        // G1's question, mode and colour as four bytes, and one byte at a time.
        refused(
            &g2,
            vec![
                write(0x71, &[0xAB, 0, 0, 0]),
                Op::I2cRead { addr: 0x71, len: 4 },
            ],
        );
        refused(&g2, vec![write(0x71, &[0x88, 0x01, 0x00, 0x63])]);
        refused(&g2, vec![write(0x71, &[0x40, 1, 2, 3])]);
        let mut singles: Vec<Op> = [0xAB, 0, 0, 0]
            .iter()
            .map(|&b| write(0x71, &[b]))
            .collect();
        singles.extend((0..4).map(|_| Op::ReadByte { addr: 0x71 }));
        refused(&g2, singles);
        // A good mode with a colour one byte short or long, or as 64 bytes.
        let mode = write(0x71, &[0x88, 0x01, 0x00, 0x63, 0x00, 0x04, 0, 0]);
        refused(
            &g2,
            vec![mode.clone(), write(0x71, &[0x40, 1, 2, 3, 0x04, 0, 0])],
        );
        refused(
            &g2,
            vec![mode.clone(), write(0x71, &[0x40, 1, 2, 3, 0x04, 0, 0, 0, 0])],
        );
        let mut wide = vec![0x40, 1, 2, 3, 0x04];
        wide.resize(64, 0);
        refused(&g2, vec![mode.clone(), write(0x71, &wide)]);
        // Another kind of transfer.
        refused(
            &g2,
            vec![Op::WriteBlockData {
                addr: 0x71,
                cmd: 0x88,
                data: vec![1, 0, 0x63],
            }],
        );
        g2.run(vec![mode, write(0x71, &[0x40, 1, 2, 3, 0x04, 0, 0, 0])])
            .unwrap();
        mock.take_log();
    }
    for layout in [
        long_packets::GAMING,
        long_packets::AORUS_MASTER,
        long_packets::MASTER_ICE,
    ] {
        let g3 = Protocol::LongPackets(layout).link(&bus, 0x75, five_zones::ZONES);
        let good = [0x12, 0x01, 0x01, 0x00, 0x0A, 1, 2, 3, 0x00, 0x03];
        for len in [8, 10, 63, 65, 128] {
            let mut data = good.to_vec();
            data.resize(len, 0);
            refused(&g3, vec![write(0x75, &data)]);
        }
        refused(&g3, five_zones::question(0x75));
        refused(&g3, vec![long(&[0x10, 0x01]), Op::ReadByte { addr: 0x75 }]);
        g3.run(vec![long(&good)]).unwrap();
        mock.take_log();
    }
}
