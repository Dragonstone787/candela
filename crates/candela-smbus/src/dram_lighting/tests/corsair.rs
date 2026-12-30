//! Corsair DDR4 sticks (2.9): the golden packets G12 to G16, the gate in front of
//! them, and what happens around sleep and a stick that stops answering.

use super::*;
use crate::mock::{SimCorsairDram, smbios_table_with_parts};

const RS: &str = "CMG8GX4M1E3200C16";
const PLATINUM: &str = "CMT64GX4M2C3600C18";
const PRO: &str = "CMW16GX4M2C3200C16";
const UNLIT: &str = "CMK16GX4M2B3200C16";

/// The information blocks of G12, G13 and G14; the bytes that differ from stick
/// to stick are 0xEE.
const G12: [u8; 12] = [
    0x1C, 0x1B, 0x01, 0x04, 0x04, 0x00, 0x0D, 0x00, 0x06, 0x00, 0x24, 0x00,
];
const G13: [u8; 12] = [
    0x1C, 0x1B, 0x01, 0x02, 0x03, 0x00, 0x11, 0x00, 0x03, 0x01, 0x1A, 0x00,
];
const G14: [u8; 12] = [
    0x1C, 0x1B, 0x01, 0x01, 0x5F, 0x00, 0x38, 0x00, 0x60, 0x00, 0x39, 0x00,
];

fn stick(head: [u8; 12], protocol: u8) -> SimCorsairDram {
    let sim = SimCorsairDram::new(0, protocol);
    {
        let mut s = sim.state();
        s.info = [0xEE; 32];
        s.info[..12].copy_from_slice(&head);
        s.info[28..].copy_from_slice(&[protocol, 0, 0, 0]);
    }
    sim
}

/// A board whose memory table lists Corsair DDR4 sticks with these part numbers.
fn corsair_board(parts: &[&str]) -> Board {
    let sticks: Vec<_> = parts
        .iter()
        .map(|p| ("DIMM", 0x1A, "Corsair", [0x02, 0x9E], *p))
        .collect();
    board_from(&smbios_table_with_parts(&sticks))
}

/// A stick as the kernel's SPD file at 0x50 + `slot` tells it.
fn file(slot: u8, maker: Maker, part: &str) -> Stick {
    Stick {
        part: part.into(),
        spd: Some(0x50 + slot),
        ..table_stick(Memory::Ddr4, maker)
    }
}

fn on() -> DramSettings {
    settings(|s| s.corsair_ddr4 = true)
}

/// A rig with `chip` in slot `slot`.
fn rig_with(slot: u8, chip: &SimCorsairDram) -> Rig {
    let rig = Rig::new();
    rig.mock.attach(0x50 + slot, ddr4_spd());
    rig.mock.attach(0x58 + slot, chip.clone());
    rig
}

/// The identity as G12 writes it, at `addr`.
fn identity(addr: u8) -> Vec<String> {
    let mut out = vec![
        format!("R {addr:02X}: 43"),
        format!("R {addr:02X}: 44"),
        format!("W {addr:02X}: 61 00"),
        format!("W {addr:02X}: 21 00"),
    ];
    out.extend((0..32).map(|_| format!("R {addr:02X}: 40")));
    out.push(format!("R {addr:02X}: 42"));
    out
}

fn no_writes(log: &[String]) {
    assert!(log.iter().all(|l| l.starts_with('R')), "{log:?}");
}

#[test]
fn g12_and_g15_a_vengeance_rs_is_identified_and_lit() {
    let sim = stick(G12, 4);
    let mut rig = rig_with(1, &sim);
    let mut found = rig.detect(&on(), &corsair_board(&[RS]));
    assert!(found.notes.is_empty(), "{:?}", found.notes);
    // The slot search reads, then the identity at the one filled slot: nothing else.
    let mut want: Vec<String> = (0x50..=0x57).map(|a| format!("R {a:02X}: 02")).collect();
    want.extend(identity(0x59));
    assert_eq!(rig.take_log(), want);

    let dev = &mut found.devices[0];
    assert_eq!(dev.info().id, "dram_lighting:piix4-0:59");
    assert_eq!(dev.info().name, "Corsair Vengeance RGB RS (0x59)");
    assert_eq!(dev.info().vendor, "Corsair");
    assert_eq!(dev.info().firmware.as_deref(), Some("6.0.36"));
    assert_eq!(dev.zones()[0].led_count, 6);
    dev.start().unwrap();
    assert!(rig.take_log().is_empty(), "there is no mode to enter");
    let mut colors = [Rgb::BLACK; 6];
    colors[0] = rgb(255, 0, 0);
    colors[5] = rgb(0, 0, 255);
    dev.write_frame(&colors).unwrap();
    assert_eq!(
        rig.take_log(),
        ["BW 59: 31 14 06 FF 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 FF A0"]
    );
    dev.write_frame(&[Rgb::BLACK; 6]).unwrap();
    assert!(rig.take_log()[0].ends_with("FA"), "the CRC of all black");
    // The engine repeats a still frame now and then; it goes out whole.
    dev.write_frame(&[Rgb::BLACK; 6]).unwrap();
    assert_eq!(rig.take_log().len(), 1);
    // Nothing leads back to the stored effect: the last frame stays.
    dev.stop().unwrap();
    assert!(rig.take_log().is_empty());
}

#[test]
fn g13_and_g15_a_dominator_platinum_runs_the_other_way_in_two_blocks() {
    let mut rig = rig_with(2, &stick(G13, 4));
    let mut found = rig.detect(&on(), &corsair_board(&[PLATINUM]));
    let dev = &mut found.devices[0];
    assert_eq!(
        dev.info().name,
        "Corsair Dominator Platinum RGB DDR4 (0x5A)"
    );
    dev.start().unwrap();
    rig.mock.take_log();
    let mut colors = [Rgb::BLACK; 12];
    colors[0] = rgb(255, 0, 0);
    colors[11] = rgb(0, 0, 255);
    dev.write_frame(&colors).unwrap();
    assert_eq!(
        rig.mock.holds().last().map(Vec::len),
        Some(2),
        "one hold of the mutex"
    );
    assert_eq!(
        rig.take_log(),
        [
            "BW 5A: 31 20 0C 00 00 FF 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00",
            "BW 5A: 32 06 00 00 FF 00 00 28",
        ]
    );
    dev.write_frame(&[Rgb::BLACK; 12]).unwrap();
    assert!(rig.take_log()[1].ends_with("56"));
}

#[test]
fn g15_a_vengeance_pro_frame_fills_one_block() {
    let mut head = G14;
    head[2] = 0x00;
    let mut rig = rig_with(1, &stick(head, 4));
    let mut found = rig.detect(&on(), &corsair_board(&[PRO]));
    let dev = &mut found.devices[0];
    dev.start().unwrap();
    rig.mock.take_log();
    let mut colors = [Rgb::BLACK; 10];
    colors[0] = rgb(255, 0, 0);
    colors[9] = rgb(0, 0, 255);
    dev.write_frame(&colors).unwrap();
    assert_eq!(
        rig.take_log(),
        [
            "BW 59: 31 20 0A FF 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 FF 28"
        ]
    );
}

#[test]
fn g14_protocol_3_and_unknown_products_are_named_and_get_nothing_more() {
    for (head, protocol, words) in [
        (G14, 3, "can't be lit live"),
        (
            [0x1C, 0x1B, 0x00, 0x05, 0, 0, 0, 0, 1, 0, 0, 0],
            4,
            "0x0500",
        ),
        (
            [0x86, 0x80, 0x01, 0x04, 0, 0, 0, 0, 1, 0, 0, 0],
            4,
            "0x0401",
        ),
    ] {
        let mut rig = rig_with(1, &stick(head, protocol));
        let board = corsair_board(&[PRO]);
        let found = rig.detect(&on(), &board);
        assert!(found.devices.is_empty());
        assert!(
            found.notes.iter().any(|n| n.contains(words)),
            "{:?}",
            found.notes
        );
        let log = rig.take_log();
        assert!(log.ends_with(&identity(0x59)), "nothing after the block");
        // Not even its identity again, in a new search the user asks for.
        ask_new_search_on(&mut rig.run);
        let found = rig.detect(&on(), &board);
        assert!(found.notes.iter().any(|n| n.contains(words)));
        assert!(rig.take_log().iter().all(|l| !l.contains(" 59")));
    }
}

#[test]
fn g16_a_wrong_signature_is_left_without_a_write() {
    for signature in [(0xBA, 0xBA), (0xFF, 0xFF), (0x1A, 0x02), (0x00, 0x04)] {
        let sim = stick(G12, 4);
        sim.state().signature = signature;
        let mut rig = rig_with(1, &sim);
        let found = rig.detect(&on(), &corsair_board(&[RS]));
        assert!(found.devices.is_empty());
        no_writes(&rig.take_log());
    }
    // Nothing at 0x59 (a NACK), and slots that aren't filled are never asked.
    let mut rig = Rig::new();
    rig.mock.attach(0x51, ddr4_spd());
    assert!(rig.detect(&on(), &corsair_board(&[RS])).devices.is_empty());
    let log = rig.take_log();
    no_writes(&log);
    assert_eq!(
        log.iter()
            .filter(|l| l.as_str() > "R 58")
            .collect::<Vec<_>>(),
        ["R 59: 43"]
    );
}

/// 2.9.2's conditions, before the first access at 0x58 plus the slot.
#[test]
fn g16_only_boards_whose_corsair_slots_are_known_are_looked_at() {
    let kit = |sticks: &[(u8, &str, [u8; 2], &str)]| {
        let v: Vec<_> = sticks
            .iter()
            .map(|(t, m, i, p)| ("DIMM", *t, *m, *i, *p))
            .collect();
        board_from(&smbios_table_with_parts(&v))
    };
    let corsair = |part| (0x1A, "Corsair", [0x02, 0x9E], part);
    let kingston = (0x1A, "Kingston", [0x01, 0x98], "KF432C16BBA/8");
    let dark = [
        (
            "DDR5",
            kit(&[(0x22, "Corsair", [0x02, 0x9E], "CMH32GX5M2B5200C40")]),
        ),
        (
            "both generations",
            kit(&[corsair(RS), (0x22, "Corsair", [0x02, 0x9E], RS)]),
        ),
        ("a mixed kit without files", kit(&[corsair(RS), kingston])),
        (
            "a slot whose maker isn't named",
            kit(&[corsair(RS), (0x1A, "", [0, 0], "")]),
        ),
        (
            "an id and a name that differ",
            kit(&[(0x1A, "Corsair", [0x04, 0xCD], RS)]),
        ),
        ("only unlit sticks", corsair_board(&[UNLIT, UNLIT])),
        (
            "the single-colour Vengeance RGB",
            corsair_board(&["CMR16GX4M2C3000C15"]),
        ),
        (
            "no memory table",
            Board {
                table: Vec::new(),
                files: vec![file(1, Maker::Corsair, RS)],
                unread: Vec::new(),
            },
        ),
        ("no source at all", Board::default()),
    ];
    for (what, board) in dark {
        let mut rig = rig_with(1, &stick(G12, 4));
        let found = rig.detect(&on(), &board);
        assert!(found.devices.is_empty(), "{what}");
        assert!(!found.notes.is_empty(), "{what}");
        assert!(rig.take_log().is_empty(), "{what}: the bus was touched");
    }
    // The switch off: nothing either.
    let mut rig = rig_with(1, &stick(G12, 4));
    let other = settings(|s| s.ene_ddr4 = true);
    assert!(rig.detect(&other, &corsair_board(&[RS])).devices.is_empty());
    assert!(rig.take_log().is_empty());

    // On Linux the kernel's files name the slots: only the lit Corsair one of a
    // mixed kit is asked, and no SPD is read.
    let mut board = kit(&[corsair(RS), kingston, corsair(UNLIT)]);
    board.files = vec![
        file(0, Maker::Kingston, "KF432C16BBA/8"),
        file(1, Maker::Corsair, RS),
        file(3, Maker::Corsair, UNLIT),
    ];
    let mut rig = rig_with(1, &stick(G12, 4));
    let found = rig.detect(&on(), &board);
    assert_eq!(found.devices.len(), 1);
    assert_eq!(rig.take_log(), identity(0x59));
}

/// Third part of the boot memo's fix, decision 2: a stick the last search found is
/// asked again only where a search now may look: where the kernel's files tell the
/// slots, only those they name for a lit Corsair stick.
#[test]
fn a_corsair_stick_found_before_is_asked_again_only_where_the_files_now_name_one() {
    let kit = |second: &str| {
        let mut b = corsair_board(&[RS, RS]);
        b.files = vec![file(1, Maker::Corsair, RS), file(2, Maker::Corsair, second)];
        b
    };
    let mut rig = Rig::new();
    for slot in [1, 2] {
        rig.mock.attach(0x50 + slot, ddr4_spd());
        rig.mock.attach(0x58 + slot, stick(G12, 4));
    }
    let found = rig.detect(&on(), &kit(RS));
    assert_eq!(found.devices.len(), 2, "{:?}", found.notes);
    rig.take_log();
    let found = rig.detect(&on(), &kit(UNLIT));
    assert_eq!(found.devices.len(), 1, "{:?}", found.notes);
    assert_eq!(rig.take_log(), identity(0x59));
}

/// 2.9.2: the probes meant for other makers' chips have made Corsair sticks stop
/// answering.
#[test]
fn no_other_family_runs_on_a_board_whose_sticks_are_all_corsair() {
    let everything = settings(|s| {
        s.ene_ddr4 = true;
        s.ene_ddr4_move = true;
        s.ene_ddr5 = true;
        s.xtreem = true;
        s.kingston = true;
        s.corsair_ddr4 = true;
    });
    let board = corsair_board(&[RS, UNLIT]);
    let f = detect::families(&everything, &board, Memory::Ddr4);
    assert_eq!(
        f,
        detect::Families {
            corsair: true,
            ..detect::Families::default()
        }
    );
    let mut rig = rig_with(1, &stick(G12, 4));
    rig.mock.attach(0x77, ene("DIMM_LED-0102", 5));
    assert_eq!(rig.detect(&everything, &board).devices.len(), 1);
    let log = rig.mock.take_log();
    assert!(
        log.iter().all(|op| (0x50..=0x5F).contains(&op.addr())),
        "{log:?}"
    );
    assert!(log.iter().all(|op| !op.is_write() || op.addr() == 0x59));

    // Corsair's DDR5 sticks have their own driver, and nothing else is probed there.
    let ddr5 = board_from(&smbios_table_with_parts(&[(
        "DIMM",
        0x22,
        "Corsair",
        [0x02, 0x9E],
        "CMH",
    )]));
    let f = detect::families(&everything, &ddr5, Memory::Ddr5);
    assert_eq!(f, detect::Families::default());

    // In a mixed kit Kingston's reads stay away from a slot that is Corsair's.
    let s = everything_on(Memory::Ddr4);
    s.allow_corsair(2);
    let word = |addr| [Op::ReadWordData { addr, cmd: 0x01 }];
    assert!(refused(&s, Scope::Detect, &word(0x5A)));
    assert!(!refused(&s, Scope::Detect, &word(0x5B)));
}

fn line(leds: usize) -> Chip {
    Chip::CorsairDdr4 {
        line: p::CORSAIR_LINES.iter().find(|l| l.leds == leds).unwrap(),
    }
}

/// Every single request there is, with every command, that a Corsair stick with
/// each history gets through: exactly the signature reads. Writes pass only as a
/// whole block read or a whole frame.
#[test]
fn a_corsair_stick_gets_only_its_identity_and_whole_frames() {
    let fresh = || {
        let s = Session::new(
            Rules {
                board: Some(Memory::Ddr4),
                corsair: true,
                slot_search: true,
                ..Rules::default()
            },
            Arc::default(),
            0,
        );
        s.allow_corsair(1);
        s
    };
    let block = crate::corsair_dram::info_ops(0x59);
    let frame = |leds: usize| p::corsair_frame(0x59, &vec![Rgb::WHITE; leds], false);
    let single = |s: &Session| {
        for cmd in 0..=0xFFu8 {
            for scope in [Scope::Detect, Scope::Stick(0x59)] {
                let read = Op::ReadByteData { addr: 0x59, cmd };
                assert_eq!(
                    !refused(s, scope, &[read]),
                    matches!(cmd, 0x43 | 0x44),
                    "{cmd:02X}"
                );
                for op in [
                    write_byte(0x59, cmd, 0x00),
                    write_byte(0x59, cmd, 0x01),
                    Op::WriteWordData {
                        addr: 0x59,
                        cmd,
                        value: 0,
                    },
                    Op::ReadWordData { addr: 0x59, cmd },
                    Op::ReadBlockData { addr: 0x59, cmd },
                    Op::WriteBlockData {
                        addr: 0x59,
                        cmd,
                        data: vec![6; 20],
                    },
                    Op::ReadI2cBlock {
                        addr: 0x59,
                        cmd,
                        len: 1,
                    },
                ] {
                    assert!(refused(s, scope, std::slice::from_ref(&op)), "{op:?}");
                }
            }
        }
        for op in [
            Op::ReadByte { addr: 0x59 },
            Op::I2cRead { addr: 0x59, len: 1 },
            Op::I2cWrite {
                addr: 0x59,
                data: vec![0x82],
            },
        ] {
            assert!(refused(s, Scope::Detect, &[op]));
        }
        // What must never be reached from here: SPDs, page and protection commands,
        // thermal sensors, and the lighting address of a slot that isn't known.
        for addr in (0x50..=0x57)
            .chain(0x30..=0x37)
            .chain(0x18..=0x1F)
            .chain([0x58, 0x5A])
        {
            assert_all_refused(s, &every_write(addr), "not the stick's own address");
            assert!(refused(s, Scope::Detect, &[write_byte(addr, 0x82, 0)]));
            let elsewhere = crate::corsair_dram::info_ops(addr);
            assert!(refused(s, Scope::Detect, &elsewhere));
        }
    };

    // Before the signature: no write at all.
    let s = fresh();
    single(&s);
    assert!(refused(&s, Scope::Detect, &block));
    assert!(refused(&s, Scope::Detect, &frame(6)));
    // After it: the block's read, whole and in one hold.
    s.sign_corsair(0x59);
    single(&s);
    assert!(!refused(&s, Scope::Detect, &block));
    assert!(refused(&s, Scope::Detect, &block[..34]));
    assert!(refused(&s, Scope::Detect, &block[1..]));
    let mut save = block.clone();
    save.push(write_byte(0x59, 0x82, 0));
    assert!(refused(&s, Scope::Detect, &save), "the commit register");
    assert!(refused(&s, Scope::Detect, &frame(6)));
    // Identified: whole frames of its own length, with the right CRC.
    s.verify(0x59, line(6));
    single(&s);
    assert!(!refused(&s, Scope::Stick(0x59), &frame(6)));
    assert!(refused(&s, Scope::Stick(0x59), &frame(10)));
    assert!(refused(&s, Scope::Stick(0x59), &frame(12)));
    let mut wrong = frame(6);
    if let Op::WriteBlockData { data, .. } = &mut wrong[0] {
        data[19] ^= 1;
    }
    assert!(refused(&s, Scope::Stick(0x59), &wrong));
    s.verify(0x59, line(12));
    assert!(!refused(&s, Scope::Stick(0x59), &frame(12)));
    assert!(
        refused(&s, Scope::Stick(0x59), &frame(12)[..1]),
        "half a frame"
    );
    assert!(refused(&s, Scope::Stick(0x59), &frame(12)[1..]));
    // Shut: nothing, reads included.
    s.shut(0x59);
    for ops in [
        &block,
        &frame(12),
        &vec![Op::ReadByteData {
            addr: 0x59,
            cmd: 0x43,
        }],
    ] {
        assert!(refused(&s, Scope::Stick(0x59), ops));
    }

    // Without the rule, or on a DDR5 board (the clock drivers' addresses there),
    // naming a slot changes nothing.
    for (memory, corsair) in [(Memory::Ddr4, false), (Memory::Ddr5, true)] {
        let s = Session::new(
            Rules {
                board: Some(memory),
                corsair,
                ..Rules::default()
            },
            Arc::default(),
            0,
        );
        s.allow_corsair(1);
        s.sign_corsair(0x59);
        assert_all_refused(
            &s,
            &every_request(0x59),
            "not a DDR4 board looked at for Corsair",
        );
        assert!(refused(&s, Scope::Detect, &block));
    }
}

#[test]
fn a_block_with_a_wrong_crc_is_read_at_most_four_times() {
    let sim = stick(G12, 4);
    sim.state().bad_checksum = Some(0x00);
    let mut rig = rig_with(1, &sim);
    let found = rig.detect(&on(), &corsair_board(&[RS]));
    assert!(found.devices.is_empty());
    assert!(
        found.notes[0].contains("couldn't be identified"),
        "{:?}",
        found.notes
    );
    let selects = rig
        .take_log()
        .iter()
        .filter(|l| *l == "W 59: 61 00")
        .count();
    assert_eq!(selects, 4);
}

#[test]
fn after_a_wake_up_the_stick_is_identified_before_the_next_frame() {
    let mut rig = rig_with(1, &stick(G12, 4));
    let mut found = rig.detect(&on(), &corsair_board(&[RS]));
    let dev = &mut found.devices[0];
    dev.start().unwrap();
    rig.mock.take_log();
    rig.run.woke(Instant::now());
    dev.write_frame(&[Rgb::WHITE; 6]).unwrap();
    let log = rig.take_log();
    assert_eq!(log[..37], identity(0x59));
    assert!(log[37].starts_with("BW 59: 31 14 06 FF"));
    assert_eq!(log.len(), 38);
}

/// 2.9.2: a stick that was identified and stops answering gets no more writes
/// until Candela starts again, and isn't tried in a loop.
#[test]
fn a_stick_that_stops_answering_is_left_alone_until_the_next_start() {
    let mut rig = rig_with(1, &stick(G12, 4));
    let board = corsair_board(&[RS]);
    let mut found = rig.detect(&on(), &board);
    let mut dev = found.devices.remove(0);
    dev.start().unwrap();
    dev.write_frame(&[Rgb::WHITE; 6]).unwrap();
    rig.mock.take_log();
    // A busy bus isn't the stick's doing.
    rig.mock
        .set_hook(|op| (op.addr() == 0x59).then_some(Err(DeviceError::Timeout)));
    for _ in 0..5 {
        assert!(dev.write_frame(&[Rgb::WHITE; 6]).is_err());
    }
    assert_eq!(rig.take_log().len(), 5);
    // Now it is silent: one frame, one read, then nothing more.
    rig.mock.set_hook(|op| {
        (op.addr() == 0x59).then(|| Err(DeviceError::Io("no acknowledgement".into())))
    });
    assert!(dev.write_frame(&[Rgb::WHITE; 6]).is_err());
    let log = rig.take_log();
    assert_eq!(log.len(), 2, "{log:?}");
    assert!(log[0].starts_with("BW 59: 31") && log[1] == "R 59: 43");
    rig.mock.clear_hook();
    assert!(dev.write_frame(&[Rgb::WHITE; 6]).is_err());
    assert!(dev.start().is_err());
    rig.run.woke(Instant::now());
    assert!(dev.start().is_err());
    drop(dev);
    ask_new_search_on(&mut rig.run);
    let found = rig.detect(&on(), &board);
    assert!(found.devices.is_empty());
    assert!(
        found.notes.iter().any(|n| n.contains("stopped answering")),
        "{:?}",
        found.notes
    );
    assert!(rig.take_log().iter().all(|l| !l.contains(" 59")));
}

#[test]
fn frames_that_keep_failing_end_even_when_the_stick_still_answers() {
    let mut rig = rig_with(1, &stick(G12, 4));
    let mut found = rig.detect(&on(), &corsair_board(&[RS]));
    let dev = &mut found.devices[0];
    dev.start().unwrap();
    rig.mock.take_log();
    rig.mock.set_hook(|op| {
        op.is_write()
            .then(|| Err(DeviceError::Io("no acknowledgement".into())))
    });
    for _ in 0..10 {
        assert!(dev.write_frame(&[Rgb::WHITE; 6]).is_err());
    }
    let frames = rig
        .take_log()
        .iter()
        .filter(|l| l.starts_with("BW"))
        .count();
    assert_eq!(frames, 3);
}

/// Fourth fix round, point 2, at the older families: a frame that never reached
/// the bus (the memory bus paused, PawnIO that couldn't be opened again) isn't the
/// stick's doing: no failed frame, no look at its signature, and it isn't left
/// alone.
#[test]
fn frames_that_never_reach_the_bus_arent_the_sticks_failures() {
    let mut rig = rig_with(1, &stick(G12, 4));
    let mut found = rig.detect(&on(), &corsair_board(&[RS]));
    let dev = &mut found.devices[0];
    dev.start().unwrap();
    rig.mock.take_log();
    rig.mock.set_not_run(|_| true);
    for _ in 0..5 {
        assert!(dev.write_frame(&[Rgb::WHITE; 6]).is_err());
    }
    assert!(rig.take_log().is_empty(), "nothing reached the bus, no signature read either");
    rig.mock.set_not_run(|_| false);
    dev.write_frame(&[Rgb::WHITE; 6]).unwrap();
    assert!(rig.take_log()[0].starts_with("BW 59: 31"));
}

/// An RT stick answers with another line's product id: the name comes from the
/// part number, the LED count from the id (2.9.1).
#[test]
fn the_part_number_names_the_stick_and_the_product_id_counts_its_leds() {
    let head = [0x1C, 0x1B, 0x00, 0x03, 0, 0, 0, 0, 1, 0, 0, 0];
    let name = |parts: &[&str]| {
        let mut rig = rig_with(1, &stick(head, 4));
        let found = rig.detect(&on(), &corsair_board(parts));
        (
            found.devices[0].info().name.clone(),
            found.devices[0].zones()[0].led_count,
        )
    };
    assert_eq!(
        name(&["CMN16GX4M2Z3200C16"]),
        ("Corsair Vengeance RGB RT (0x59)".into(), 10)
    );
    assert_eq!(name(&[RS]), ("Corsair Vengeance RGB RS (0x59)".into(), 10));
    // Different lines in the table: the id names this one.
    assert_eq!(
        name(&[RS, PRO]),
        ("Corsair Vengeance RGB PRO SL (0x59)".into(), 10)
    );
}

#[test]
fn a_lit_corsair_kit_asks_for_pawnio_once_its_switch_is_on() {
    let raw = smbios_table_with_parts(&[
        ("A2", 0x1A, "Corsair", [0x02, 0x9E], RS),
        ("B2", 0x1A, "Corsair", [0x02, 0x9E], UNLIT),
    ]);
    assert_eq!(driven_sticks(&raw, &on()), [format!("Corsair {RS}")]);
    assert!(driven_sticks(&raw, &DramSettings::default()).is_empty());
}

/// Fifth fix round, put back: a Corsair DDR4 stick isn't handed back, so the
/// last frame it gets is what it shows through a restart. Once the service stops
/// it still takes a frame (the session's end look on Windows comes after the
/// mark) and a take, here with its identity after a wake-up.
#[test]
fn after_the_services_mark_a_corsair_stick_still_takes_a_frame_and_a_take() {
    let mut rig = rig_with(1, &stick(G12, 4));
    let mut found = rig.detect(&on(), &corsair_board(&[RS]));
    let dev = &mut found.devices[0];
    dev.start().unwrap();
    rig.run.kit.ending.set(Instant::now());
    rig.run.woke(Instant::now());
    rig.mock.take_log();
    dev.start().unwrap();
    assert_eq!(rig.take_log(), identity(0x59));
    dev.write_frame(&[Rgb::WHITE; 6]).unwrap();
    let log = rig.take_log();
    assert!(log.len() == 1 && log[0].starts_with("BW 59: 31 14 06 FF"), "{log:?}");
}
