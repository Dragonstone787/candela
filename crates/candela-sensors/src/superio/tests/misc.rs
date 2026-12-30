//! Header names (section 9), the records file, base and pin rules (3.2, 10.2),
//! chip names (2.6), the limits of section 8, the EC page wait, Fintek, the
//! NCT6701D's other base, and the sensor source.

use super::super::board::ROUND_AGE;
use super::super::chips::{self, BoardName, Pins, Temps};
use super::super::detect::{PinRegs, valid_base};
use super::super::device::{READ_BACK, RESUME_WAIT, RETRY_EVERY, RETRY_FOR, WRITE_EVERY};
use super::super::headers::{self, Use};
use super::super::lpc::HOLD_WAIT;
use super::super::records::{Record, RecordFile, Saved};
use super::super::regs::{self, ec};
use super::super::source::SuperIoSource;
use super::{Rig, Scratch, SioChip, hold};
use crate::poller::BlockingSource;
use candela_smbus::sysmutex::Acquired;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn asus(product: &str) -> BoardName {
    BoardName::new("ASUSTeK COMPUTER INC.", product)
}

fn gigabyte(product: &str) -> BoardName {
    BoardName::new("Gigabyte Technology Co., Ltd.", product)
}

fn msi(product: &str) -> BoardName {
    BoardName::new("Micro-Star International Co., Ltd.", product)
}

fn name(chip: &str, second: bool, board: &BoardName, n: u8) -> Option<(String, Use)> {
    headers::header(chip, second, board, n).map(|h| (h.name, h.use_))
}

fn named(text: &str, use_: Use) -> Option<(String, Use)> {
    Some((text.to_string(), use_))
}

#[test]
fn asus_boards_name_their_headers_by_exact_product() {
    let hero = asus("ROG CROSSHAIR X870E HERO");
    let all: Vec<_> = (1..=7).map(|n| name("NCT6799D", false, &hero, n)).collect();
    assert_eq!(
        all,
        [
            named("Chassis 1", Use::Fan),
            named("CPU", Use::Fan),
            named("Chassis 2", Use::Fan),
            named("Chassis 3", Use::Fan),
            named("Chassis 4", Use::Fan),
            named("Water Pump", Use::Pump),
            named("AIO Pump", Use::Pump),
        ]
    );
    assert_eq!(name("NCT6701D", false, &hero, 2), named("CPU", Use::Fan));
    assert_eq!(
        name("NCT6799D", false, &asus(" rog crosshair x870e hero "), 2),
        named("CPU", Use::Fan)
    );
    assert_eq!(
        name("NCT6799D", false, &asus("ROG CROSSHAIR X870E HERO BTF"), 2),
        named("Fan 2", Use::Fan)
    );
    assert_eq!(
        name("NCT6799D", false, &asus("ROG CROSSHAIR X870E APEX"), 5),
        None,
        "not wired"
    );
    let prime = asus("PRIME B650-PLUS");
    assert_eq!(
        name("NCT6799D", false, &prime, 5),
        named("CPU Optional", Use::SpeedOnly)
    );
    assert_eq!(
        name("NCT6799D", false, &prime, 6),
        named("AIO Pump", Use::Pump)
    );
    assert_eq!(name("NCT6799D", false, &prime, 7), None);
    assert_eq!(
        name("NCT6799D", false, &asus("ROG STRIX X870E-E GAMING WIFI"), 6),
        named("Chassis 5", Use::Fan)
    );
    // Unknown boards and other makers: "Fan n".
    assert_eq!(
        name("NCT6799D", false, &asus("ROG CROSSHAIR X870E EXTREME"), 7),
        named("Fan 7", Use::Fan)
    );
    assert_eq!(
        name("NCT6799D", false, &gigabyte("ROG CROSSHAIR X870E HERO"), 2),
        named("Fan 2", Use::Fan)
    );
}

#[test]
fn gigabyte_boards_name_both_chips_headers() {
    for p in [
        "B650 AORUS ELITE",
        "B650 AORUS ELITE AX",
        "B650 AORUS ELITE AX V2",
        "B650M AORUS PRO",
    ] {
        assert_eq!(
            name("IT8689E", false, &gigabyte(p), 5),
            named("System 4 / Pump", Use::Pump),
            "{p}"
        );
        assert_eq!(
            name("IT8689E", false, &gigabyte(p), 6),
            named("CPU Optional", Use::Fan),
            "{p}"
        );
    }
    assert_eq!(
        name("IT8689E", false, &gigabyte("B650 EAGLE AX"), 5),
        named("CPU Optional", Use::Fan)
    );
    assert_eq!(
        name("IT8689E", false, &gigabyte("B650 EAGLE AX V2"), 5),
        named("Fan 5", Use::Fan)
    );
    let x870 = gigabyte("X870E AORUS PRO");
    assert_eq!(name("IT8696E", false, &x870, 1), named("CPU", Use::Fan));
    let second: Vec<_> = (1..=3).map(|n| name("IT87952E", true, &x870, n)).collect();
    assert_eq!(
        second,
        [
            named("System 5 / Pump", Use::Pump),
            named("System 6 / Pump", Use::Pump),
            named("System 4", Use::Fan),
        ]
    );
    assert_eq!(
        name("IT8688E", false, &x870, 1),
        named("Fan 1", Use::Fan),
        "another chip than the row's"
    );
    assert_eq!(
        name("IT8689E", false, &gigabyte("Z690 AORUS PRO"), 1),
        named("Fan 1", Use::Fan)
    );
    assert_eq!(
        name("IT8792E", true, &gigabyte("X570 AORUS MASTER"), 1),
        named("System 5 / Pump", Use::Pump)
    );
}

#[test]
fn msi_and_asrock_boards_name_the_ec_layouts_headers() {
    let tomahawk = msi("MAG X670E TOMAHAWK WIFI (MS-7E12)");
    let all: Vec<_> = (1..=8)
        .map(|n| name("NCT6687D", false, &tomahawk, n))
        .collect();
    assert_eq!(all[0], named("CPU Fan", Use::Fan));
    assert_eq!(all[1], named("Pump Fan", Use::Pump));
    assert_eq!(all[7], named("System Fan 6", Use::Fan));
    let x870 = msi("MAG X870 TOMAHAWK WIFI (MS-7E51)");
    let chip = chips::on_board(chips::nuvoton(0xD5, 0x92).unwrap(), &x870);
    assert_eq!(chip.name, "NCT6687D-R");
    assert_eq!(
        name(chip.name, false, &x870, 2),
        named("Pump Fan", Use::Pump)
    );
    let taichi = BoardName::new("ASRock", "X870E Taichi");
    assert_eq!(
        name("NCT6686D", false, &taichi, 1),
        named("Water Pump", Use::Pump)
    );
    assert_eq!(
        name("NCT6686D", false, &taichi, 4),
        named("MOS Fan", Use::Fan)
    );
    let z790 = BoardName::new("ASRock", "Z790 Taichi");
    assert_eq!(
        name("NCT6687D", false, &z790, 3),
        named("CPU Fan 2", Use::Fan)
    );
    let lightning = BoardName::new("ASRock", "B850I Lightning WiFi");
    assert_eq!(
        name("NCT6686D", false, &lightning, 2),
        named("AIO Pump", Use::Pump)
    );
    assert_eq!(
        name("NCT6686D", false, &lightning, 3),
        named("Fan 3", Use::Fan)
    );
}

#[test]
fn a_header_named_as_a_pump_is_a_pump() {
    for n in [
        "Pump",
        "AIO Pump",
        "Water Pump",
        "W_PUMP",
        "System Fan 4 / Pump",
        "pump fan",
    ] {
        assert!(headers::is_pump_name(n), "{n}");
    }
    for n in ["CPU Fan", "Chassis 1", "System 4", "CPU Optional", "Fan 7"] {
        assert!(!headers::is_pump_name(n), "{n}");
    }
}

#[test]
fn temperature_labels_follow_section_9() {
    let elite = gigabyte("B650 AORUS ELITE AX");
    let first: Vec<_> = (0..7)
        .map(|i| headers::ite_temp_label("IT8689E", false, &elite, i))
        .collect();
    assert_eq!(
        first,
        [
            Some("System"),
            Some("PCH"),
            Some("CPU"),
            Some("PCIe x16"),
            Some("VRM MOS"),
            Some("VSoC MOS"),
            None
        ]
    );
    assert_eq!(
        headers::ite_temp_label("IT87952E", true, &elite, 2),
        Some("System 2")
    );
    let wifi7 = gigabyte("X870 AORUS ELITE WIFI7");
    assert_eq!(
        headers::ite_temp_label("IT8696E", false, &wifi7, 5),
        Some("EC")
    );
    assert_eq!(
        headers::ite_temp_label("IT8696E", false, &gigabyte("X870E AORUS PRO"), 5),
        None
    );
    assert_eq!(
        headers::ite_temp_label("IT8689E", false, &asus("B650 AORUS ELITE AX"), 0),
        None
    );
    let tomahawk = msi("MAG X670E TOMAHAWK WIFI (MS-7E12)");
    assert_eq!(
        headers::ec_temp_label("NCT6687D", &tomahawk, 0),
        Some("CPU")
    );
    assert_eq!(
        headers::ec_temp_label("NCT6687D", &tomahawk, 6),
        Some("M.2 slot 1")
    );
    assert_eq!(headers::ec_temp_label("NCT6687D", &tomahawk, 7), None);
    assert_eq!(
        headers::ec_temp_label("NCT6687D-R", &tomahawk, 0),
        Some("CPU core")
    );
    assert_eq!(
        headers::ec_temp_label("NCT6687D", &BoardName::default(), 0),
        None
    );
}

fn record(header: u8, duty: u8) -> Record {
    Record {
        chip: "NCT6799D".into(),
        id: 0xD802,
        base: 0x290,
        header,
        saved: Saved::Nuvoton { mode: 0x42, duty },
        bios: true,
        lowest: 0,
        device: None,
        slot: None,
        board: None,
    }
}

#[test]
fn the_records_file_keeps_one_record_per_header_and_goes_when_empty() {
    let s = Scratch::new("records");
    let path = s.0.join("superio-fans.json");
    let file = RecordFile::new(path.clone());
    assert!(file.load().is_empty());
    file.put(record(2, 0x66)).unwrap();
    file.put(record(3, 0x50)).unwrap();
    file.put(record(2, 0x77)).unwrap();
    assert_eq!(file.load().len(), 2);
    assert_eq!(
        file.find(0xD802, 0x290, 2, None).unwrap().unwrap().saved,
        Saved::Nuvoton {
            mode: 0x42,
            duty: 0x77
        }
    );
    assert!(file.find(0xD802, 0x290, 2, Some("nct6775.656")).unwrap().is_none());
    assert!(file.find(0xD802, 0x2A0, 2, None).unwrap().is_none());
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("\"kind\": \"nuvoton\""), "{text}");
    assert!(!path.with_extension("json.tmp").exists());
    file.remove(&record(2, 0)).unwrap();
    assert!(path.exists());
    file.remove(&record(3, 0)).unwrap();
    assert!(!path.exists(), "removed when empty");
    file.remove(&record(3, 0)).unwrap();
}

#[test]
fn a_records_file_that_cant_be_read_is_moved_aside() {
    let s = Scratch::new("records-bad");
    let path = s.0.join("superio-fans.json");
    std::fs::write(&path, "{ not json").unwrap();
    let file = RecordFile::new(path.clone());
    assert!(file.load().is_empty());
    assert!(!path.exists());
    assert_eq!(
        std::fs::read_to_string(path.with_extension("json.bad")).unwrap(),
        "{ not json"
    );
}

#[test]
fn saved_settings_of_every_kind_read_back_as_written() {
    for saved in [
        Saved::Nuvoton {
            mode: 0x42,
            duty: 0x66,
        },
        Saved::Ite {
            control: 0x80,
            duty: 0x33,
            main_bit: Some(true),
        },
        Saved::Ite {
            control: 0x80,
            duty: 0x33,
            main_bit: None,
        },
        Saved::Sysfs {
            enable: 5,
            pwm: 128,
        },
    ] {
        let text = serde_json::to_string(&saved).unwrap();
        assert_eq!(
            serde_json::from_str::<Saved>(&text).unwrap(),
            saved,
            "{text}"
        );
    }
}

#[test]
fn a_base_must_read_the_same_twice_and_fit_3_2() {
    assert_eq!(valid_base(0x290, 0x290), Some(0x290));
    assert_eq!(
        valid_base(0x297, 0x290),
        Some(0x290),
        "the low three bits don't count"
    );
    assert_eq!(valid_base(0x207, 0x207), Some(0x200));
    assert_eq!(valid_base(0xA40, 0xA40), Some(0xA40));
    assert_eq!(valid_base(0x290, 0x2A0), None);
    assert_eq!(valid_base(0x0FF, 0x0FF), None);
    assert_eq!(valid_base(0x0000, 0x0000), None);
    assert_eq!(valid_base(0xFFFF, 0xFFFF), None);
    assert_eq!(valid_base(0x1008, 0x1008), None);
}

fn numbers(present: [bool; 7]) -> Vec<u8> {
    (1..=7u8).filter(|n| present[usize::from(*n) - 1]).collect()
}

fn pins(f: impl FnOnce(&mut PinRegs)) -> PinRegs {
    let mut p = PinRegs::default();
    f(&mut p);
    p
}

#[test]
fn the_pin_rules_of_10_2() {
    let cases: [(Pins, PinRegs, &[u8], &[u8]); 6] = [
        (
            Pins::Nct6799,
            PinRegs::default(),
            &[1, 2, 3, 7],
            &[1, 2, 3, 4, 5, 7],
        ),
        (
            Pins::Nct6799,
            pins(|p| {
                p.r1c = 0xE7;
                p.r2f = 0x81;
                p.r1b = 0x21;
                p.eb = 0x14;
            }),
            &[1, 2, 4, 5, 7],
            &[1, 2, 6, 7],
        ),
        (
            Pins::Nct6799,
            pins(|p| {
                p.e6 = 0x28;
                p.r2f = 0x01;
                p.r2b = 0x04;
                p.r1d = 0x0C;
            }),
            &[1, 2, 3, 6],
            &[1, 2, 3, 4, 5, 6],
        ),
        (
            Pins::Nct6798,
            PinRegs::default(),
            &[1, 2, 3, 4, 5, 7],
            &[1, 2, 3, 4, 5, 7],
        ),
        (
            Pins::Nct6798,
            pins(|p| {
                p.r1c = 0xC0;
                p.r2b = 0x04;
                p.r1d = 0x0C;
                p.r2a = 0x18;
            }),
            &[1, 2, 3, 6],
            &[1, 2, 3, 4, 5, 6],
        ),
        (Pins::Guess, PinRegs::default(), &[1, 2], &[1, 2]),
    ];
    for (i, (rules, regs, fans, outputs)) in cases.iter().enumerate() {
        let (f, o) = regs.present(*rules);
        assert_eq!(
            (numbers(f).as_slice(), numbers(o).as_slice()),
            (*fans, *outputs),
            "case {i}"
        );
    }
}

#[test]
fn chips_are_named_by_their_whole_id_and_the_board() {
    let by_id = |id: u8, rev: u8| chips::nuvoton(id, rev).map(|c| c.name);
    assert_eq!(by_id(0xD8, 0x02), Some("NCT6799D"));
    assert_eq!(by_id(0xD8, 0x06), Some("NCT6701D"));
    assert_eq!(by_id(0xD4, 0x2B), Some("NCT6798D"));
    assert_eq!(by_id(0xD4, 0x2A), Some("NCT6796D-R"));
    assert_eq!(by_id(0xD4, 0x23), Some("NCT6796D"));
    assert_eq!(by_id(0xC5, 0x62), Some("NCT6779D"));
    assert_eq!(by_id(0xD5, 0x92), Some("NCT6687D"));
    assert_eq!(by_id(0xD8, 0x03), None, "the revision counts");
    assert_eq!(by_id(0xD4, 0x2C), None);
    let on = |id, rev, board: &BoardName| chips::on_board(chips::nuvoton(id, rev).unwrap(), board);
    let nova = BoardName::new("ASRock", "X870E Nova WiFi");
    let s = on(0xD8, 0x02, &nova);
    assert_eq!((s.name, s.temps), ("NCT6796D-S", Temps::TableNoCalibrated));
    assert_eq!(on(0xD4, 0x2A, &nova).name, "NCT5585D");
    assert_eq!(
        on(0xD8, 0x02, &BoardName::new("ASRock", "B650M HDV/M.2")).name,
        "NCT6796D-S"
    );
    assert_eq!(on(0xD8, 0x02, &asus("X870E NOVA WIFI")).name, "NCT6799D");
    assert_eq!(
        on(0xD5, 0x92, &msi("PRO B850-P WIFI (MS-7E56)")).name,
        "NCT6687D-R"
    );
    assert_eq!(
        on(0xD5, 0x92, &msi("MAG X670E TOMAHAWK WIFI (MS-7E12)")).name,
        "NCT6687D"
    );
    assert_eq!(chips::ite_chip_of(0x8689).map(|c| c.name), Some("IT8689E"));
    assert_eq!(chips::ite_chip_of(0x8733).map(|c| c.name), Some("IT8792E"));
    assert!(chips::ite_chip_of(chips::IT8883).is_none());
    assert_eq!(chips::fintek_chip(0x0723).map(|c| c.name), Some("F71889F"));
}

#[test]
fn the_limits_of_section_8() {
    assert_eq!(HOLD_WAIT, Duration::from_millis(250));
    assert_eq!(READ_BACK, Duration::from_secs(2));
    assert_eq!(
        (RETRY_EVERY, RETRY_FOR),
        (Duration::from_secs(1), Duration::from_secs(10))
    );
    assert_eq!(WRITE_EVERY, Duration::from_secs(1));
    assert_eq!(RESUME_WAIT, Duration::from_secs(3));
    assert_eq!(ec::PAGE_WAIT, Duration::from_millis(500));
    // One round a second, with room for the poller's jitter.
    assert_eq!(ROUND_AGE, Duration::from_millis(900));
}

#[test]
fn a_busy_ec_page_port_is_freed_after_500_ms() {
    let s = Scratch::new("page");
    let mut chip = SioChip::ec(0xD592, 0xA20);
    chip.hm.insert(0x140, 0x04);
    let rig = Rig::new(&s, Some(chip), None);
    let mut board = rig.open();
    rig.chip(0, |c| c.page_busy = 10_000);
    rig.take();
    let v = board.hold(0, |io| regs::ec_read(io, 0xA20, 0x140)).unwrap();
    assert_eq!(v, 0x04);
    let j = rig.take();
    assert_eq!(j.iter().filter(|l| *l == "sleep 1ms").count(), 500);
    let forced = j.iter().position(|l| l == "pio_outb [A24, FF]").unwrap();
    assert_eq!(
        j[forced + 1..forced + 3],
        ["pio_outb [A24, 01]", "pio_outb [A25, 40]"]
    );
}

#[test]
fn a_fintek_chip_is_read_and_needs_its_vendor_word() {
    let s = Scratch::new("fintek");
    let mut chip = SioChip::fintek(0x0723, 0xA00);
    chip.hm.insert(0xA0, 0x04);
    chip.hm.insert(0xA1, 0xE2);
    chip.hm.insert(0x72, 0x2D);
    chip.hm.insert(0x20, 0x96);
    let rig = Rig::new(&s, Some(chip), None);
    let mut board = rig.open();
    assert_eq!(board.chips[0].found.chip.name, "F71889F");
    board.refresh(0, Duration::ZERO);
    let (_, r) = board.chips[0].last.as_ref().unwrap();
    assert_eq!(r.fans[0].rpm, Some(1200));
    assert_eq!(r.temps[0].value, 45.0);
    assert!((r.volts[0].value - 1.2).abs() < 1e-9);
    let mut other = SioChip::fintek(0x0723, 0xA00);
    other.global.insert(0x23, 0x00);
    let rig = Rig::new(&s, Some(other), None);
    assert!(rig.open().chips.is_empty());
}

#[test]
fn an_nct6701d_with_its_base_at_0x64_is_found() {
    let s = Scratch::new("6701");
    let mut chip = SioChip::nuvoton(0xD806, 0x290);
    chip.ldn.insert((0x0B, 0x60), 0x00);
    chip.ldn.insert((0x0B, 0x61), 0x00);
    chip.ldn.insert((0x0B, 0x64), 0x02);
    chip.ldn.insert((0x0B, 0x65), 0x90);
    let rig = Rig::new(&s, Some(chip), None);
    let board = rig.open();
    assert_eq!(board.chips[0].found.chip.name, "NCT6701D");
    assert_eq!(board.chips[0].found.base, 0x290);
    assert!(hold(&rig.take(), 0).contains(&"superio_inw [64] = [290]".to_string()));
}

#[test]
fn the_source_names_its_readings_by_base_and_key() {
    let s = Scratch::new("source");
    let mut chip = SioChip::nuvoton(0xD802, 0x290);
    chip.hm.insert(0x4C2, 0x04);
    chip.hm.insert(0x4C3, 0xB3);
    chip.hm.insert(0x300, 0x01);
    chip.hm.insert(0x077, 0x1E);
    chip.hm.insert(0x480, 0x96);
    let mut rig = Rig::new(&s, Some(chip), None);
    rig.board = asus("ROG CROSSHAIR X870E HERO");
    let board = Arc::new(Mutex::new(rig.open()));
    let shared = Arc::clone(&board);
    let mut source = SuperIoSource::new(Box::new(move || Ok((Arc::clone(&shared), false))));
    assert_eq!(source.name(), "Motherboard (Super I/O)");
    let readings = source.poll().unwrap();
    let get = |id: &str| {
        readings
            .iter()
            .find(|r| r.id == id)
            .unwrap_or_else(|| panic!("{id}: {readings:?}"))
    };
    let fan = get("superio/0290/fan2");
    assert_eq!(
        (fan.hardware.as_str(), fan.label.as_str(), fan.value),
        ("Nuvoton NCT6799D", "CPU", 1203.0)
    );
    assert_eq!(get("superio/0290/duty2").label, "CPU duty");
    let systin = get("superio/0290/systin");
    assert_eq!((systin.label.as_str(), systin.value), ("SYSTIN", 30.0));
    let in0 = get("superio/0290/in0");
    assert_eq!((in0.label.as_str(), in0.value), ("CPU core (in0)", 1.2));
    // Within the round's age nothing new is read from the chip.
    rig.take();
    source.poll().unwrap();
    assert!(rig.take().is_empty());
}

fn shared_source(rig: &Rig) -> (Arc<Mutex<super::super::board::Board>>, SuperIoSource) {
    let board = Arc::new(Mutex::new(rig.open()));
    let shared = Arc::clone(&board);
    let source = SuperIoSource::new(Box::new(move || Ok((Arc::clone(&shared), false))));
    (board, source)
}

/// A curve on a temperature must see that it is gone, not follow the last one.
#[test]
fn the_source_has_no_readings_of_a_chip_it_cant_read() {
    let s = Scratch::new("source-stale");
    let rig = Rig::new(&s, Some(SioChip::nuvoton(0xD802, 0x290)), None);
    let (board, mut source) = shared_source(&rig);
    assert!(!source.poll().unwrap().is_empty());
    rig.mutex.set_outcome(None);
    rig.clock.advance(Duration::from_secs(1));
    assert!(!source.poll().unwrap().is_empty(), "one missed round");
    rig.clock.advance(Duration::from_secs(3));
    assert!(source.poll().is_err(), "too old");
    rig.mutex.set_outcome(Some(Acquired::Clean));
    assert!(!source.poll().unwrap().is_empty());
    // No longer read at all.
    rig.chip(0, |c| c.hm.insert(0x804F, 0x12));
    for _ in 0..3 {
        rig.clock.advance(Duration::from_secs(1));
        let _ = source.poll();
    }
    assert!(super::lock(&board).chips[0].stopped.is_some());
    let e = source.poll().unwrap_err();
    assert!(e.to_string().contains("three rounds in a row"), "{e}");
}

/// Another program held the mutex just then: the chip is looked for again.
#[test]
fn a_board_that_was_busy_at_the_open_is_looked_for_again() {
    let s = Scratch::new("source-busy");
    let rig = Rig::new(&s, Some(SioChip::nuvoton(0xD802, 0x290)), None);
    rig.mutex.set_outcome(None);
    let (board, mut source) = shared_source(&rig);
    assert!(source.poll().is_err());
    rig.mutex.set_outcome(Some(Acquired::Clean));
    assert!(source.poll().is_err(), "not at once");
    rig.clock.advance(Duration::from_secs(30));
    assert!(!source.poll().unwrap().is_empty());
    drop((board, source));
    // At the open itself, a second later.
    rig.mutex.set_outcome(None);
    let mut board = rig.open();
    assert!(board.chips.is_empty());
    rig.mutex.set_outcome(Some(Acquired::Clean));
    board.wait_for_busy();
    assert_eq!(board.chips.len(), 1);
}

/// One port pair was busy: a header Candela has at the other isn't handed back by
/// looking again.
#[test]
fn looking_again_waits_while_a_header_is_managed() {
    let s = Scratch::new("busy-managed");
    let rig = Rig::new(&s, Some(SioChip::nuvoton(0xD802, 0x290)), None);
    let mut board = rig.open();
    board.take_over(0, 2, 0x80, 0).unwrap();
    board.set_busy();
    rig.clock.advance(Duration::from_secs(60));
    board.look_again();
    assert_eq!(rig.chip(0, |c| c.hm[&0x209]), 0x80);
    board.hand_back(0, 2, true).unwrap();
    rig.take();
    board.look_again();
    assert!(!rig.take().is_empty());
}

#[test]
fn the_source_says_why_it_has_nothing() {
    let s = Scratch::new("source-none");
    let rig = Rig::new(&s, None, None);
    let board = Arc::new(Mutex::new(rig.open()));
    let mut source = SuperIoSource::new(Box::new(move || Ok((Arc::clone(&board), true))));
    let e = source.poll().unwrap_err();
    assert!(e.to_string().contains("no Super I/O chip"), "{e}");
    let calls = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&calls);
    let mut failing = SuperIoSource::new(Box::new(move || {
        counted.fetch_add(1, Ordering::SeqCst);
        Err("PawnIO is not installed".into())
    }));
    for _ in 0..3 {
        let e = failing.poll().unwrap_err();
        assert!(e.to_string().contains("PawnIO is not installed"), "{e}");
    }
    assert_eq!(
        calls.load(Ordering::SeqCst),
        1,
        "not tried again within 30 s"
    );
}
