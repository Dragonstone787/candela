//! The third check's changes (open questions 38 to 45) over the fake chip: the
//! ITE polarity test, the IT8613E's outputs, the Gigabyte chips without fan
//! control, configuration mode at 0x4E, and the crash recovery of question 45.

use super::super::board::LpcBackend;
use super::super::chips::BoardName;
use super::super::device::BoardFans;
use super::super::records::{Record, RecordFile, Saved};
use super::super::rescue;
use super::{Rig, Scratch, SioChip, hold, ite_data_writes, lock, writes};
use candela_core::{Device, FanSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const RESTART: &str =
    "restart the PC to give every header back to the board (its BIOS sets them all at every start)";

fn it8628() -> SioChip {
    SioChip::ite(0x8628, 0xA40)
}

fn gigabyte(product: &str) -> BoardName {
    BoardName::new("Gigabyte Technology Co., Ltd.", product)
}

fn ite_record(chip: &str, id: u16, header: u8, control: u8) -> Record {
    Record {
        chip: chip.into(),
        id,
        base: 0xA40,
        header,
        saved: Saved::Ite {
            control,
            duty: 0x33,
            main_bit: None,
        },
        bios: true,
        lowest: 0,
        device: None,
        slot: None,
        board: None,
    }
}

fn channel_ids(dev: &BoardFans) -> Vec<String> {
    dev.fan_channels().into_iter().map(|c| c.id).collect()
}

/// Every write into the ITE window at 0xA40 other than an index selection.
fn ite_data(j: &[String]) -> Vec<String> {
    writes(j)
        .into_iter()
        .filter(|w| w.starts_with("pio_outb [A46"))
        .collect()
}

// Open question 38.

#[test]
fn an_ite_chip_whose_outputs_are_active_low_is_read_only() {
    let s = Scratch::new("polarity");
    for (polarity, controlled) in [(0x00u8, false), (0x80, true), (0x01, true), (0x04, true), (0x78, false)] {
        let mut chip = it8628();
        chip.hm.insert(0x14, polarity);
        let rig = Rig::new(&s, Some(chip), None);
        let board = Arc::new(Mutex::new(rig.open()));
        assert_eq!(lock(&board).chips.len(), 1, "readings stay");
        lock(&board).refresh(0, Duration::ZERO);
        assert!(lock(&board).snapshot(0).is_some(), "readings stay");
        let made = LpcBackend::new(Arc::clone(&board), 0, rig.opener());
        assert_eq!(made.is_ok(), controlled, "0x14 = {polarity:02X}");
        if !controlled {
            let e = made.err().unwrap();
            assert!(
                e.contains(&format!(
                    "no fan control: its outputs are set up active low (register 0x14 reads 0x{polarity:02X})"
                )),
                "{e}"
            );
        }
    }
}

#[test]
fn the_polarity_is_read_in_bank_0_before_anything_is_written() {
    let s = Scratch::new("polarity-bank");
    let mut chip = SioChip::ite(0x8689, 0xA40);
    chip.hm.insert(0x06, 0x60);
    let rig = Rig::new(&s, Some(chip), None);
    rig.open();
    let j = rig.take();
    let bank = j.iter().position(|l| l == "pio_outb [A46, 00]").unwrap();
    let polarity = j.iter().position(|l| l == "pio_outb [A45, 14]").unwrap();
    assert!(bank < polarity, "{j:?}");
    assert_eq!(j[polarity + 2], "pio_inb [A46] = [80]", "{j:?}");
}

#[test]
fn the_polarity_is_tested_again_after_a_resume() {
    let s = Scratch::new("polarity-resume");
    let rig = Rig::new(&s, Some(it8628()), None);
    let (board, mut dev) = rig.device();
    // While asleep the firmware set the outputs up active low.
    rig.chip(0, |c| c.hm.insert(0x14, 0x00));
    lock(&board).reopen();
    rig.take();
    let e = dev.set_fan("header1", FanSet::Duty(50.0)).unwrap_err();
    assert!(e.to_string().contains("active low"), "{e}");
    assert!(ite_data(&rig.take()).is_empty());
    assert!(rig.records().is_empty());
}

#[test]
fn the_crash_recovery_writes_nothing_to_a_chip_that_fails_the_polarity_test() {
    let s = Scratch::new("polarity-rescue");
    let mut chip = it8628();
    chip.hm.insert(0x14, 0x00);
    chip.hm.insert(0x15, 0x00);
    chip.hm.insert(0x63, 0x80);
    let rig = Rig::new(&s, Some(chip), None);
    let file = RecordFile::new(rig.records.clone());
    file.put(ite_record("IT8628E", 0x8628, 1, 0x80)).unwrap();
    // The recovery at start (fresh module instances) and at the board's open.
    let done = rescue::recover_on(&mut rig.platform(), &file);
    assert_eq!(done.len(), 1);
    assert!(done[0].restart);
    assert!(done[0].text.contains("register 0x14 reads 0x00"), "{}", done[0].text);
    assert!(done[0].text.contains("nothing was written"), "{}", done[0].text);
    assert!(done[0].text.ends_with(RESTART), "{}", done[0].text);
    let board = rig.open();
    assert_eq!(board.attention.len(), 1, "{:?}", board.recovered);
    assert!(ite_data(&rig.take()).is_empty(), "nothing written");
    assert_eq!(rig.chip(0, |c| (c.hm[&0x15], c.hm[&0x63])), (0x00, 0x80));
    assert_eq!(rig.records().len(), 1, "the record stays");
}

// Open question 39.

#[test]
fn the_it8613e_has_outputs_2_and_3_only_and_its_0x13_is_never_touched() {
    let s = Scratch::new("it8613");
    let mut chip = SioChip::ite(0x8613, 0xA40);
    chip.hm.insert(0x13, 0x70);
    let rig = Rig::new(&s, Some(chip), None);
    let (_board, mut dev) = rig.device();
    assert_eq!(channel_ids(&dev), ["header2", "header3"]);
    // The pins are read with device 0x07 selected.
    rig.take();
    rig.open();
    let j = rig.take();
    let gpio = j.iter().position(|l| l == "superio_outb [07, 07]").unwrap();
    assert!(j[gpio + 1..].iter().take(3).any(|l| l.starts_with("superio_inb [27]")), "{j:?}");
    assert!(j[gpio + 1..].iter().take(3).any(|l| l.starts_with("superio_inb [29]")), "{j:?}");
    rig.take();
    dev.set_fan("header2", FanSet::Duty(50.0)).unwrap();
    dev.set_fan("header3", FanSet::Duty(50.0)).unwrap();
    assert!(dev.set_fan("header1", FanSet::Duty(50.0)).is_err());
    assert!(dev.set_fan("header4", FanSet::Duty(50.0)).is_err());
    let j = rig.take();
    assert!(!j.iter().any(|l| l == "pio_outb [A45, 13]"), "0x13 never selected: {j:?}");
    assert_eq!(rig.chip(0, |c| (c.hm[&0x16], c.hm[&0x17], c.hm[&0x13])), (0x00, 0x00, 0x70));
    assert_eq!(rig.chip(0, |c| (c.hm[&0x15], c.hm[&0x7F])), (0x80, 0x80));
}

#[test]
fn the_it8613e_pins_say_which_of_outputs_2_and_3_exist() {
    let s = Scratch::new("it8613-pins");
    for (r27, r29, want) in [
        (0x00u8, 0x00u8, vec!["header2", "header3"]),
        (0x00, 0x02, vec!["header3"]),
        (0x40, 0x00, vec!["header2"]),
        (0x40, 0x02, vec![]),
        // Fan inputs only: both outputs stay.
        (0x80, 0x04, vec!["header2", "header3"]),
    ] {
        let mut chip = SioChip::ite(0x8613, 0xA40);
        chip.global.insert(0x27, r27);
        chip.global.insert(0x29, r29);
        let rig = Rig::new(&s, Some(chip), None);
        let board = Arc::new(Mutex::new(rig.open()));
        let ids: Vec<String> = match LpcBackend::new(Arc::clone(&board), 0, rig.opener()) {
            Ok(backend) => channel_ids(&BoardFans::new(Box::new(backend))),
            Err(_) => Vec::new(),
        };
        assert_eq!(ids, want, "0x27 = {r27:02X}, 0x29 = {r29:02X}");
        let presence = &lock(&board).chips[0].presence;
        assert_eq!(presence.fans.contains(&2), r29 & 0x04 == 0, "fan 2");
        assert_eq!(presence.fans.contains(&3), r27 & 0x80 == 0, "fan 3");
    }
}

#[test]
fn an_it8613e_output_an_older_version_took_isnt_written() {
    // Output 1 (0x15) isn't driven now: nothing written, the user told to
    // restart.
    let s = Scratch::new("it8613-rescue");
    let mut chip = SioChip::ite(0x8613, 0xA40);
    chip.hm.insert(0x15, 0x00);
    let rig = Rig::new(&s, Some(chip), None);
    RecordFile::new(rig.records.clone())
        .put(ite_record("IT8613E", 0x8613, 1, 0x80))
        .unwrap();
    let board = rig.open();
    assert_eq!(board.attention.len(), 1, "{:?}", board.recovered);
    assert!(board.attention[0].contains("no longer writes this output"), "{:?}", board.attention);
    assert!(ite_data(&rig.take()).is_empty());
    assert_eq!(rig.records().len(), 1);
}

// Open question 40.

#[test]
fn an_output_whose_0x13_bit_is_clear_is_no_channel_on_the_named_chips() {
    let s = Scratch::new("main-bit");
    let mut chip = SioChip::ite(0x8689, 0xA40);
    chip.hm.insert(0x06, 0x00);
    chip.hm.insert(0x13, 0x75);
    let rig = Rig::new(&s, Some(chip), None);
    let (_board, mut dev) = rig.device();
    assert!(!channel_ids(&dev).contains(&"header2".to_string()));
    assert!(channel_ids(&dev).contains(&"header1".to_string()));
    assert!(
        dev.capabilities().notes.iter().any(|n| n.contains(
            "Header 2: not controlled: output 2 isn't set to follow its control register (register 0x13)"
        )),
        "{:?}",
        dev.capabilities().notes
    );
    rig.take();
    assert!(dev.set_fan("header2", FanSet::Duty(50.0)).is_err());
    dev.set_fan("header1", FanSet::Duty(50.0)).unwrap();
    assert!(ite_data_writes(&rig.take(), 0xA40, 0x13).is_empty());
}

// Open question 41.

#[test]
fn gigabytes_it8689e_and_it8688e_from_version_2_get_no_fan_channels() {
    let s = Scratch::new("gigabyte");
    for (id, version, board, controlled) in [
        (0x8689u16, 0x01u8, gigabyte("X570 AORUS MASTER"), false),
        (0x8688, 0x02, gigabyte("Z790 AORUS ELITE AX"), false),
        (0x8688, 0x03, gigabyte("Z790 AORUS ELITE AX"), false),
        (0x8688, 0x01, gigabyte("Z590 AORUS ELITE"), true),
        (0x8686, 0x02, gigabyte("Z390 AORUS PRO"), true),
        (0x8689, 0x01, BoardName::new("ASUSTeK COMPUTER INC.", "SOME BOARD"), true),
    ] {
        let mut chip = SioChip::ite(id, 0xA40);
        chip.global.insert(0x22, version);
        chip.hm.insert(0x06, 0x00);
        let mut rig = Rig::new(&s, Some(chip), None);
        rig.board = board;
        let board = Arc::new(Mutex::new(rig.open()));
        assert_eq!(lock(&board).chips.len(), 1, "readings stay");
        let made = LpcBackend::new(Arc::clone(&board), 0, rig.opener());
        assert_eq!(made.is_ok(), controlled, "{id:04X} version {version}");
        if !controlled {
            let e = made.err().unwrap();
            assert!(
                e.contains("no fan control: taking over its headers isn't confirmed on Gigabyte boards; readings only"),
                "{e}"
            );
        }
    }
}

#[test]
fn on_those_chips_an_older_versions_record_is_handed_back_by_its_saved_bytes_only() {
    let s = Scratch::new("gigabyte-rescue");
    let mut chip = SioChip::ite(0x8689, 0xA40);
    chip.hm.insert(0x06, 0x00);
    chip.hm.insert(0x15, 0x00);
    chip.hm.insert(0x63, 0x80);
    let mut rig = Rig::new(&s, Some(chip), None);
    rig.board = gigabyte("X570 AORUS MASTER");
    let file = RecordFile::new(rig.records.clone());
    file.put(ite_record("IT8689E", 0x8689, 1, 0x80)).unwrap();
    let board = rig.open();
    assert_eq!(board.recovered, ["IT8689E header 1: handed back to the board"]);
    assert_eq!(rig.chip(0, |c| (c.hm[&0x15], c.hm[&0x63])), (0x80, 0x33));
    assert!(rig.records().is_empty());
    // One whose hand-back doesn't hold: tried for 10 s, never set to full speed.
    let mut chip = SioChip::ite(0x8689, 0xA40);
    chip.hm.insert(0x06, 0x00);
    chip.hm.insert(0x15, 0x00);
    chip.hm.insert(0x63, 0x80);
    chip.ignores.push(0x63);
    let mut rig = Rig::new(&s, Some(chip), None);
    rig.board = gigabyte("X570 AORUS MASTER");
    let file = RecordFile::new(rig.records.clone());
    file.put(ite_record("IT8689E", 0x8689, 1, 0x80)).unwrap();
    let board = rig.open();
    assert_eq!(board.attention.len(), 1, "{:?}", board.recovered);
    assert!(board.attention[0].contains("full speed couldn't be set either"), "{:?}", board.attention);
    assert!(
        !ite_data(&rig.take()).iter().any(|w| w == "pio_outb [A46, FF]"),
        "no full speed"
    );
    assert_eq!(rig.records().len(), 1);
}

// Open question 42 (the rest is in golden.rs and control.rs).

#[test]
fn a_crash_recovery_whose_write_doesnt_read_back_is_retried_then_ends_at_full_speed() {
    let s = Scratch::new("rescue-readback");
    let mut chip = SioChip::nuvoton(0xD802, 0x290);
    chip.hm.insert(0x202, 0x02);
    chip.hm.insert(0x209, 0x80);
    chip.ignores.push(0x202);
    let rig = Rig::new(&s, Some(chip), None);
    let file = RecordFile::new(rig.records.clone());
    file.put(Record {
        chip: "NCT6799D".into(),
        id: 0xD802,
        base: 0x290,
        header: 2,
        saved: Saved::Nuvoton {
            mode: 0x42,
            duty: 0x66,
        },
        bios: true,
        lowest: 0,
        device: None,
        slot: Some(0),
        board: None,
    })
    .unwrap();
    rig.take();
    let done = rescue::recover_on(&mut rig.platform(), &file);
    let j = rig.take();
    assert_eq!(j.iter().filter(|l| *l == "sleep 1000ms").count(), 10, "{j:?}");
    assert!(done[0].restart);
    assert!(done[0].text.contains("read 0x02 back after Candela wrote 0x42"), "{}", done[0].text);
    assert!(done[0].text.contains("it now runs at full speed"), "{}", done[0].text);
    assert!(done[0].text.ends_with(RESTART), "{}", done[0].text);
    assert_eq!(rig.chip(0, |c| c.hm[&0x209]), 0xFF);
    assert_eq!(rig.records().len(), 1);
}

// Open question 44.

#[test]
fn configuration_mode_at_0x4e_is_left_after_candelas_key_unless_the_id_names_a_bridge() {
    let s = Scratch::new("leave-4e");
    for (id, leave) in [(0x8689u16, true), (0x8628, true), (0x8695, false), (0x8790, false)] {
        let rig = Rig::new(&s, None, Some(SioChip::ite(id, 0xA60)));
        rig.open();
        let j = rig.take();
        let slot1 = hold(&j, 1);
        assert!(slot1.iter().any(|l| l == "pio_outb [4E, AA]"), "{id:04X}: {slot1:?}");
        assert_eq!(
            slot1.iter().any(|l| l == "superio_outb [02, 02]"),
            leave,
            "{id:04X}: {slot1:?}"
        );
        assert_eq!(rig.chip(1, |c| c.entered), !leave, "{id:04X}");
    }
    // The bridge (0x8883 after the key): left open, nothing written.
    let mut bridge = SioChip::ite(0x8689, 0xA60);
    bridge.bridge_on_key = true;
    let rig = Rig::new(&s, None, Some(bridge));
    rig.open();
    let j = rig.take();
    assert!(!hold(&j, 1).iter().any(|l| l == "superio_outb [02, 02]"), "{j:?}");
    // A chip found open at 0x4E is never keyed or locked (as before).
    let mut open = SioChip::ite(0x8689, 0xA60);
    open.always_unlocked = true;
    let rig = Rig::new(&s, None, Some(open));
    rig.open();
    let j = rig.take();
    assert!(
        writes(&hold(&j, 1))
            .iter()
            .all(|w| !w.starts_with("pio_outb [4E") && !w.starts_with("superio_outb [02")),
        "{j:?}"
    );
}

// Open question 45.

#[test]
fn the_crash_recovery_proves_the_chip_at_the_records_port_pair() {
    let s = Scratch::new("rescue-proof");
    let mut chip = SioChip::nuvoton(0xD802, 0x290);
    chip.hm.insert(0x202, 0x02);
    chip.hm.insert(0x209, 0x80);
    let rig = Rig::new(&s, Some(chip), None);
    let file = RecordFile::new(rig.records.clone());
    let rec = |slot: Option<u8>, id: u16| Record {
        chip: "NCT6799D".into(),
        id,
        base: 0x290,
        header: 2,
        saved: Saved::Nuvoton {
            mode: 0x42,
            duty: 0x66,
        },
        bios: true,
        lowest: 0,
        device: None,
        slot,
        board: None,
    };
    // Another chip at the record's port pair: nothing written, a restart asked.
    file.put(rec(Some(0), 0xD428)).unwrap();
    rig.take();
    let done = rescue::recover_on(&mut rig.platform(), &file);
    assert!(done[0].restart, "{}", done[0].text);
    assert!(done[0].text.contains("not the one its setting was saved from"), "{}", done[0].text);
    assert!(writes(&rig.take()).iter().all(|w| !w.starts_with("pio_outb [296")));
    assert_eq!(header_2(&rig), (0x02, 0x80));
    // At the record's own port pair only: the chip at 0x2E isn't looked for at
    // 0x4E.
    file.remove(&rec(Some(0), 0xD428)).unwrap();
    file.put(rec(Some(1), 0xD802)).unwrap();
    let done = rescue::recover_on(&mut rig.platform(), &file);
    assert!(done[0].text.contains("no such chip at 0x0290 now"), "{}", done[0].text);
    assert!(done[0].restart);
    assert_eq!(header_2(&rig), (0x02, 0x80));
    // The right one: handed back, the record gone.
    file.remove(&rec(Some(1), 0xD802)).unwrap();
    file.put(rec(Some(0), 0xD802)).unwrap();
    let done = rescue::recover_on(&mut rig.platform(), &file);
    assert_eq!(done[0].text, "NCT6799D header 2: handed back to the board");
    assert_eq!(header_2(&rig), (0x42, 0x66));
    assert!(rig.records().is_empty());
}

fn header_2(rig: &Rig) -> (u8, u8) {
    rig.chip(0, |c| (c.hm[&0x202], c.hm[&0x209]))
}

#[test]
fn the_crash_recovery_never_clears_a_set_lock() {
    let s = Scratch::new("rescue-lock");
    let mut chip = SioChip::nuvoton(0xD802, 0x290);
    chip.global.insert(0x28, 0x10);
    chip.hm.insert(0x202, 0x02);
    chip.hm.insert(0x209, 0x80);
    let rig = Rig::new(&s, Some(chip), None);
    let file = RecordFile::new(rig.records.clone());
    file.put(Record {
        chip: "NCT6799D".into(),
        id: 0xD802,
        base: 0x290,
        header: 2,
        saved: Saved::Nuvoton {
            mode: 0x42,
            duty: 0x66,
        },
        bios: true,
        lowest: 0,
        device: None,
        slot: Some(0),
        board: None,
    })
    .unwrap();
    rig.take();
    let done = rescue::recover_on(&mut rig.platform(), &file);
    let j = rig.take();
    assert!(done[0].restart, "{}", done[0].text);
    assert!(done[0].text.contains("nothing was written"), "{}", done[0].text);
    assert!(
        writes(&j)
            .iter()
            .all(|w| !w.starts_with("superio_outb [28") && !w.starts_with("pio_outb [296")),
        "{j:?}"
    );
    assert_eq!(rig.chip(0, |c| c.global[&0x28]), 0x10);
    assert_eq!(rig.records().len(), 1);
}

#[test]
fn a_records_file_that_cant_be_read_asks_for_a_restart() {
    let s = Scratch::new("rescue-bad-file");
    let rig = Rig::new(&s, Some(SioChip::nuvoton(0xD802, 0x290)), None);
    std::fs::write(&rig.records, "{ not json").unwrap();
    rig.take();
    let done = rescue::recover_on(&mut rig.platform(), &RecordFile::new(rig.records.clone()));
    assert_eq!(done.len(), 1);
    assert!(done[0].restart);
    assert!(done[0].text.contains("nothing was handed back"), "{}", done[0].text);
    assert!(done[0].text.ends_with(RESTART), "{}", done[0].text);
    assert!(writes(&rig.take()).is_empty());
}

// Open question 43.

#[test]
fn the_details_say_where_headers_6_and_7_show_their_speed_is_unproven() {
    let s = Scratch::new("headers-6-7");
    for (id, name, shown) in [(0xD802u16, "NCT6799D", false), (0xD42A, "NCT6796D-R", true), (0xD806, "NCT6701D", true)] {
        let rig = Rig::new(&s, Some(SioChip::nuvoton(id, 0x290)), None);
        let board = rig.open();
        let chip = &board.chips[0];
        assert_eq!(chip.found.chip.name, name);
        let has_6_7 = chip.headers.iter().any(|h| h.n == 6 || h.n == 7);
        assert!(has_6_7 || !shown, "{name}: {:?}", chip.presence);
        assert_eq!(
            chip.details().iter().any(|d| d.starts_with("Headers 6 and 7: the sources disagree")),
            shown,
            "{name}"
        );
    }
}
