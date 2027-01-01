//! The fan device over the fake chip: take-over and hand-back order, the
//! read-backs, "don't fight" (7.8), the failure path (7.5), crash recovery (7.6),
//! sleep and wake (7.7), the lock decision, and what isn't driven.

use super::super::board::{LpcBackend, Opener};
use super::super::chips::BoardName;
use super::super::device::BoardFans;
use super::super::records::{Record, RecordFile, Saved};
use super::{Rig, Scratch, SioChip, hold, lines, lock, writes};
use candela_core::{Device, DeviceError, FanSet};
use candela_smbus::sysmutex::Acquired;
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn nct6799() -> SioChip {
    SioChip::nuvoton(0xD802, 0x290)
}

fn it8689() -> SioChip {
    let mut c = SioChip::ite(0x8689, 0xA40);
    c.hm.insert(0x06, 0x00);
    c
}

/// A second later, a reading of the device (a round when something is managed).
fn tick(rig: &Rig, dev: &mut BoardFans) {
    rig.clock.advance(Duration::from_secs(1));
    dev.fan_readings();
}

fn notes(dev: &BoardFans) -> Vec<String> {
    dev.capabilities().notes
}

fn has_note(dev: &BoardFans, text: &str) -> bool {
    notes(dev).iter().any(|n| n.contains(text))
}

fn header2(rig: &Rig) -> (u8, u8) {
    rig.chip(0, |c| (c.hm[&0x202], c.hm[&0x209]))
}

#[test]
fn the_device_has_the_boards_headers_as_channels() {
    let s = Scratch::new("channels");
    let mut rig = Rig::new(&s, Some(nct6799()), None);
    rig.board = BoardName::new("ASUSTeK COMPUTER INC.", "ROG CROSSHAIR X870E HERO");
    let (_board, dev) = rig.device();
    assert_eq!(dev.info().name, "Motherboard fans (NCT6799D)");
    assert_eq!(dev.info().id, "superio:0290");
    let channels = dev.fan_channels();
    let ids: Vec<(&str, &str)> = channels
        .iter()
        .map(|c| (c.id.as_str(), c.name.as_str()))
        .collect();
    // Pins all clear on the fake NCT6799D: outputs 1 to 5 and 7 (10.2).
    assert_eq!(
        ids,
        [
            ("header1", "Chassis 1"),
            ("header2", "CPU"),
            ("header3", "Chassis 2"),
            ("header4", "Chassis 3"),
            ("header5", "Chassis 4"),
            ("header7", "AIO Pump"),
        ]
    );
    let pump = channels.iter().find(|c| c.id == "header7").unwrap();
    assert_eq!(pump.floor, Some(50.0));
    assert!(channels.iter().all(|c| c.can_hand_back));
    assert!(
        channels
            .iter()
            .filter(|c| c.floor.is_none())
            .all(|c| c.fans == 0),
        "no fan seen yet"
    );
}

#[test]
fn a_fan_counts_once_it_showed_a_speed() {
    let s = Scratch::new("fans");
    let rig = Rig::new(&s, Some(nct6799()), None);
    let (board, mut dev) = rig.device();
    rig.chip(0, |c| {
        c.hm.insert(0x4C2, 0x04);
        c.hm.insert(0x4C3, 0xB3);
    });
    // The sensor source reads the shared board; the device uses its round.
    lock(&board).refresh(0, Duration::ZERO);
    let readings = dev.fan_readings();
    let r2 = readings.iter().find(|r| r.channel == "header2").unwrap();
    assert_eq!((r2.rpm, r2.duty), (Some(1203), None));
    let fans = |dev: &BoardFans, id: &str| {
        dev.fan_channels()
            .into_iter()
            .find(|c| c.id == id)
            .unwrap()
            .fans
    };
    assert_eq!(fans(&dev, "header2"), 1);
    assert_eq!(fans(&dev, "header1"), 0);
}

#[test]
fn headers_of_a_chip_without_pin_rules_show_once_they_do_something() {
    let s = Scratch::new("maybe");
    // The NCT6797D: no pin rules in the description (10.2).
    let rig = Rig::new(&s, Some(SioChip::nuvoton(0xD451, 0x290)), None);
    let (board, dev) = rig.device();
    let ids = |dev: &BoardFans| {
        dev.fan_channels()
            .into_iter()
            .map(|c| c.id)
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(&dev), ["header1", "header2"]);
    lock(&board).refresh(0, Duration::ZERO);
    // Fan 4 turns; output 5's duty moves.
    rig.chip(0, |c| {
        c.hm.insert(0x4C6, 0x03);
        c.hm.insert(0x4C7, 0x20);
        c.hm.insert(0x015, 0x40);
    });
    rig.clock.advance(Duration::from_secs(1));
    lock(&board).refresh(0, Duration::ZERO);
    assert_eq!(ids(&dev), ["header1", "header2", "header4", "header5"]);
}

#[test]
fn a_take_over_saves_the_bytes_before_its_first_write() {
    let s = Scratch::new("save-first");
    let rig = Rig::new(&s, Some(nct6799()), None);
    let (_board, mut dev) = rig.device();
    rig.take();
    dev.set_fan("header2", FanSet::Duty(50.0)).unwrap();
    let j = rig.take();
    let at = j
        .iter()
        .position(|l| l == "records on disk")
        .expect("saved");
    // Before it: only selections (the bank, then the registers read).
    assert_eq!(
        writes(&j[..at]),
        lines(
            "
            pio_outb [295, 4E]
            pio_outb [296, 02]
            pio_outb [295, 02]
            pio_outb [295, 09]
            "
        )
    );
    let rec = &rig.records()[0];
    assert!(rec.bios);
    assert_eq!(
        rec.saved,
        Saved::Nuvoton {
            mode: 0x42,
            duty: 0x66
        }
    );
    assert_eq!(header2(&rig), (0x02, 0x80));
    let r = dev.fan_readings();
    assert_eq!(
        r.iter().find(|r| r.channel == "header2").unwrap().duty,
        Some(50.2)
    );
}

/// The values of the fake bus's `fail_in` that fail one port call from the first
/// write of register `reg` (selected at `index`, written at `index + 1`) after the
/// bytes went to disk (if they went to disk in `j`), to the end of that hold.
fn after_first_write(j: &[String], index: u16, reg: u8) -> std::ops::Range<usize> {
    let select = format!("pio_outb [{index:X}, ");
    let data = format!("pio_outb [{:X}, ", index + 1);
    let saved = !j.iter().any(|l| l == "records on disk");
    let (mut n, mut from, mut saved, mut selected) = (0, None, saved, None);
    for l in j {
        saved |= l == "records on disk";
        if let (Some(from), "unlock") = (from, l.as_str()) {
            return from..n;
        }
        if !l.starts_with("pio_") {
            continue;
        }
        if let Some(v) = l.strip_prefix(&select) {
            selected = u8::from_str_radix(v.trim_end_matches(']'), 16).ok();
        } else if saved && from.is_none() && l.starts_with(&data) && selected == Some(reg) {
            from = Some(n);
        }
        n += 1;
    }
    panic!("no write of register 0x{reg:02X}")
}

/// Review point 1 for the Nuvoton and ITE take-over: after the first write, a
/// failed port call ends in the family's hand-back (the header back at its saved
/// bytes, the record gone), never in a header left manual with its slot free.
fn ends_in_the_hand_back(
    name: &str,
    chip: fn() -> SioChip,
    header: &str,
    (index, reg): (u16, u8),
    state: fn(&Rig) -> (u8, u8),
) {
    let run = |fail: Option<usize>| {
        let s = Scratch::new(name);
        let rig = Rig::new(&s, Some(chip()), None);
        let (_board, mut dev) = rig.device();
        let before = state(&rig);
        rig.take();
        lock(&rig.bus).fail_in = fail;
        let r = dev.set_fan(header, FanSet::Duty(50.0));
        (r.map_err(|e| e.to_string()), rig.take(), before, state(&rig), rig.records().len())
    };
    let (ok, j, _, _, _) = run(None);
    assert!(ok.is_ok(), "{ok:?}");
    let calls = after_first_write(&j, index, reg);
    assert!(calls.len() > 4, "{calls:?}");
    for k in calls {
        let (r, j, before, after, records) = run(Some(k));
        let text = r.expect_err(&format!("call {k}"));
        assert!(text.contains("handed it back"), "call {k}: {text}");
        assert!(j.iter().any(|l| l.ends_with("= failed")), "call {k}");
        assert_eq!(after, before, "call {k}: {text}");
        assert_eq!(records, 0, "call {k}");
    }
}

/// Second review, point 6: the same for a new duty (taken over at 50 % a second
/// before, then 80 %): after the duty's first write, a failed port call ends in
/// the family's hand-back.
fn a_new_duty_ends_in_the_hand_back(
    name: &str,
    chip: fn() -> SioChip,
    header: &str,
    (index, reg): (u16, u8),
    state: fn(&Rig) -> (u8, u8),
) {
    let run = |fail: Option<usize>| {
        let s = Scratch::new(name);
        let rig = Rig::new(&s, Some(chip()), None);
        let (_board, mut dev) = rig.device();
        let before = state(&rig);
        dev.set_fan(header, FanSet::Duty(50.0)).unwrap();
        tick(&rig, &mut dev);
        rig.take();
        lock(&rig.bus).fail_in = fail;
        let r = dev.set_fan(header, FanSet::Duty(80.0));
        (r.map_err(|e| e.to_string()), rig.take(), before, state(&rig), rig.records().len())
    };
    let (ok, j, _, _, _) = run(None);
    assert!(ok.is_ok(), "{ok:?}");
    let calls = after_first_write(&j, index, reg);
    assert!(calls.len() > 2, "{calls:?}");
    for k in calls {
        let (r, j, before, after, records) = run(Some(k));
        let text = r.expect_err(&format!("call {k}"));
        assert!(text.contains("handed it back"), "call {k}: {text}");
        assert!(j.iter().any(|l| l.ends_with("= failed")), "call {k}");
        assert_eq!(after, before, "call {k}: {text}");
        assert_eq!(records, 0, "call {k}");
    }
}

#[test]
fn a_port_failure_after_a_nuvoton_new_dutys_first_write_ends_in_the_hand_back() {
    a_new_duty_ends_in_the_hand_back("nct-duty-fail", nct6799, "header2", (0x295, 0x09), header2);
}

#[test]
fn a_port_failure_after_an_ite_new_dutys_first_write_ends_in_the_hand_back() {
    a_new_duty_ends_in_the_hand_back("ite-duty-fail", it8689, "header1", (0xA45, 0x63), |rig| {
        rig.chip(0, |c| (c.hm[&0x15], c.hm[&0x63]))
    });
}

#[test]
fn a_port_failure_after_a_nuvoton_take_overs_first_write_ends_in_the_hand_back() {
    ends_in_the_hand_back("nct-fail", nct6799, "header2", (0x295, 0x02), header2);
}

#[test]
fn a_port_failure_after_an_ite_take_overs_first_write_ends_in_the_hand_back() {
    ends_in_the_hand_back("ite-fail", it8689, "header1", (0xA45, 0x15), |rig| {
        rig.chip(0, |c| (c.hm[&0x15], c.hm[&0x63]))
    });
}

/// Second review, point 5: how many port calls a take-over of `header` makes
/// before its record is on disk (the fake bus's `fail_in` that fails the first
/// call after it).
fn calls_before_the_record(name: &str, chip: SioChip, header: &str) -> usize {
    let s = Scratch::new(name);
    let rig = Rig::new(&s, Some(chip), None);
    let (_board, mut dev) = rig.device();
    rig.take();
    dev.set_fan(header, FanSet::Duty(50.0)).unwrap();
    let j = rig.take();
    let at = j.iter().position(|l| l == "records on disk").expect("saved");
    j[..at].iter().filter(|l| l.starts_with("pio_")).count()
}

/// Nothing goes to the chip after the failed call.
fn nothing_after_the_failure(j: &[String]) {
    let at = j.iter().position(|l| l.ends_with("= failed")).expect("failed");
    assert!(j[at + 1..].iter().all(|l| !l.starts_with("pio_")), "{j:?}");
}

#[test]
fn a_nuvoton_port_error_before_the_first_write_leaves_no_record_and_nothing_armed() {
    // Second review, point 5: the bank select after the header was armed fails;
    // nothing was written, so the record goes and the header is disarmed.
    let n = calls_before_the_record("nct-before-write-0", nct6799(), "header2");
    let s = Scratch::new("nct-before-write");
    let rig = Rig::new(&s, Some(nct6799()), None);
    let (board, mut dev) = rig.device();
    let before = header2(&rig);
    rig.take();
    lock(&rig.bus).fail_in = Some(n);
    let e = dev.set_fan("header2", FanSet::Duty(50.0)).unwrap_err().to_string();
    assert!(e.contains("the LpcIO module failed"), "{e}");
    let j = rig.take();
    assert!(j.contains(&"pio_outb [295] = failed".to_string()), "{j:?}");
    nothing_after_the_failure(&j);
    assert_eq!(header2(&rig), before);
    assert!(rig.records().is_empty());
    assert!(!lock(&board).gate(0).is_armed(2));
    // The slot is free: Hardware sends nothing.
    dev.set_fan("header2", FanSet::Hardware).unwrap();
    assert!(rig.take().iter().all(|l| !l.starts_with("lock")));
}

#[test]
fn an_ite_port_error_right_after_the_record_ends_in_the_hand_back() {
    // Second review, point 5: on ITE the header is armed right before its first
    // write, with no port call in between, so an error there counts as written
    // (e984b82c) and the header is handed back: nothing is left either.
    let n = calls_before_the_record("ite-before-write-0", it8689(), "header1");
    let s = Scratch::new("ite-before-write");
    let rig = Rig::new(&s, Some(it8689()), None);
    let (board, mut dev) = rig.device();
    let state = |rig: &Rig| rig.chip(0, |c| (c.hm[&0x15], c.hm[&0x63]));
    let before = state(&rig);
    rig.take();
    lock(&rig.bus).fail_in = Some(n);
    let e = dev.set_fan("header1", FanSet::Duty(50.0)).unwrap_err().to_string();
    assert!(e.contains("handed it back"), "{e}");
    assert_eq!(state(&rig), before);
    assert!(rig.records().is_empty());
    assert!(!lock(&board).gate(0).is_armed(1));
}

#[test]
fn nothing_is_written_when_the_saved_bytes_cant_be_put_on_disk() {
    let s = Scratch::new("unsaved");
    let rig = Rig::new(&s, Some(nct6799()), None);
    // A folder where the file should go: it can't be written.
    std::fs::create_dir_all(&rig.records).unwrap();
    let (_board, mut dev) = rig.device();
    let before = rig.chip(0, |c| c.hm.clone());
    rig.take();
    let e = dev.set_fan("header2", FanSet::Duty(50.0)).unwrap_err();
    assert!(e.to_string().contains("nothing was written"), "{e}");
    assert_eq!(rig.chip(0, |c| c.hm.clone()), before);
    let j = rig.take();
    assert!(
        writes(&j).iter().all(|w| [
            "pio_outb [295, 4E]",
            "pio_outb [296, 02]",
            "pio_outb [295, 02]",
            "pio_outb [295, 09]"
        ]
        .contains(&w.as_str())),
        "{j:?}"
    );
}

#[test]
fn a_board_without_a_records_file_takes_nothing_over() {
    let s = Scratch::new("no-records");
    let rig = Rig::new(&s, Some(nct6799()), None);
    let mut board =
        super::super::board::Board::open(Box::new(rig.platform()), None, Arc::clone(&rig.session))
            .unwrap();
    rig.take();
    assert!(board.take_over(0, 2, 0x80, 0).is_err());
    assert!(writes(&rig.take()).is_empty());
}

#[test]
fn a_header_manual_before_candela_is_saved_as_found_and_noted() {
    let s = Scratch::new("manual");
    let mut chip = nct6799();
    chip.hm.insert(0x202, 0x01);
    chip.hm.insert(0x209, 0x99);
    let rig = Rig::new(&s, Some(chip), None);
    let (_board, mut dev) = rig.device();
    dev.set_fan("header2", FanSet::Duty(50.0)).unwrap();
    let rec = &rig.records()[0];
    assert!(!rec.bios);
    assert_eq!(
        rec.saved,
        Saved::Nuvoton {
            mode: 0x01,
            duty: 0x99
        }
    );
    assert!(has_note(&dev, "manual mode already"));
    dev.set_fan("header2", FanSet::Hardware).unwrap();
    assert_eq!(header2(&rig), (0x01, 0x99));
    assert!(rig.records().is_empty());
}

#[test]
fn released_and_set_again_a_header_keeps_the_bioss_bytes() {
    let s = Scratch::new("parked");
    let rig = Rig::new(&s, Some(nct6799()), None);
    let (_board, mut dev) = rig.device();
    dev.set_fan("header2", FanSet::Duty(50.0)).unwrap();
    rig.take();
    dev.set_fan("header2", FanSet::Release).unwrap();
    assert!(rig.take().is_empty(), "Release sends nothing");
    assert_eq!(rig.records().len(), 1);
    rig.clock.advance(Duration::from_secs(1));
    dev.set_fan("header2", FanSet::Duty(70.0)).unwrap();
    let rec = &rig.records()[0];
    assert!(rec.bios);
    assert_eq!(
        rec.saved,
        Saved::Nuvoton {
            mode: 0x42,
            duty: 0x66
        }
    );
    assert!(!has_note(&dev, "manual mode already"));
    dev.set_fan("header2", FanSet::Hardware).unwrap();
    assert_eq!(header2(&rig), (0x42, 0x66));
    assert!(rig.records().is_empty());
}

#[test]
fn updates_go_out_only_on_a_change_and_at_most_once_a_second() {
    let s = Scratch::new("updates");
    let rig = Rig::new(&s, Some(nct6799()), None);
    let (_board, mut dev) = rig.device();
    dev.set_fan("header2", FanSet::Duty(50.0)).unwrap();
    rig.take();
    dev.set_fan("header2", FanSet::Duty(50.0)).unwrap();
    dev.set_fan("header2", FanSet::Duty(60.0)).unwrap();
    assert!(writes(&rig.take()).is_empty());
    rig.clock.advance(Duration::from_secs(1));
    dev.set_fan("header2", FanSet::Duty(60.0)).unwrap();
    assert_eq!(
        hold(&rig.take(), 0),
        lines(
            "
            pio_outb [295, 4E]
            pio_outb [296, 02]
            pio_outb [295, 09]
            pio_outb [296, 99]
            pio_outb [295, 4E]
            pio_outb [296, 02]
            pio_outb [295, 09]
            pio_inb [296] = [99]
            "
        )
    );
}

#[test]
fn a_duty_that_doesnt_read_back_fails_the_update() {
    // Open question 42: read back inside the same hold; another value fails the
    // step, so the duty isn't taken as written.
    let s = Scratch::new("update-readback");
    let rig = Rig::new(&s, Some(nct6799()), None);
    let (board, mut dev) = rig.device();
    dev.set_fan("header2", FanSet::Duty(50.0)).unwrap();
    rig.clock.advance(Duration::from_secs(1));
    // Something else writes the manual duty register right after each write.
    rig.chip(0, |c| c.ignores.push(0x209));
    let e = dev.set_fan("header2", FanSet::Duty(60.0)).unwrap_err();
    assert!(e.to_string().contains("read 0x80 back after Candela wrote 0x99"), "{e}");
    let e = lock(&board).set_duty(0, 2, 0x99).unwrap_err();
    assert!(
        matches!(e, super::super::lpc::LpcError::ReadBack { register: 0x209, wrote: 0x99, read: 0x80 }),
        "{e:?}"
    );
}

#[test]
fn a_pump_header_never_gets_less_than_its_floor() {
    let s = Scratch::new("pump");
    let mut rig = Rig::new(&s, Some(nct6799()), None);
    rig.board = BoardName::new("ASUSTeK COMPUTER INC.", "ROG CROSSHAIR X870E HERO");
    let (_board, mut dev) = rig.device();
    dev.set_fan("header7", FanSet::Duty(10.0)).unwrap();
    assert_eq!(rig.chip(0, |c| c.hm[&0xB09]), 0x80);
    assert_eq!(rig.records()[0].lowest, 0x80);
    rig.clock.advance(Duration::from_secs(1));
    dev.set_fan("header7", FanSet::Duty(0.0)).unwrap();
    assert_eq!(rig.chip(0, |c| c.hm[&0xB09]), 0x80);
}

/// The CPU's headers and unnamed ones (which may be the CPU's) never go below
/// 30 %; a named chassis header may.
#[test]
fn cpu_and_unnamed_headers_never_get_less_than_30_percent() {
    let s = Scratch::new("cpu-floor");
    let mut rig = Rig::new(&s, Some(nct6799()), None);
    let (_board, mut unnamed) = rig.device();
    unnamed.set_fan("header1", FanSet::Duty(0.0)).unwrap();
    assert_eq!(rig.chip(0, |c| c.hm[&0x109]), 0x4D);
    unnamed.set_fan("header1", FanSet::Hardware).unwrap();
    drop(unnamed);
    rig.board = BoardName::new("ASUSTeK COMPUTER INC.", "ROG CROSSHAIR X870E HERO");
    let (_board, mut dev) = rig.device();
    let lowest = |id: &str| {
        let ch = dev.fan_channels();
        ch.iter().find(|c| c.id == id).unwrap().lowest_duty()
    };
    assert_eq!(
        (lowest("header1"), lowest("header2"), lowest("header7")),
        (0.0, 30.0, 50.0)
    );
    dev.set_fan("header2", FanSet::Duty(10.0)).unwrap();
    assert_eq!(header2(&rig).1, 0x4D);
    dev.set_fan("header1", FanSet::Duty(10.0)).unwrap();
    assert_eq!(rig.chip(0, |c| c.hm[&0x109]), 0x1A);
}

#[test]
fn a_header_another_program_took_is_left_to_it() {
    let s = Scratch::new("fight");
    let rig = Rig::new(&s, Some(nct6799()), None);
    let (_board, mut dev) = rig.device();
    dev.set_fan("header2", FanSet::Duty(50.0)).unwrap();
    tick(&rig, &mut dev);
    // Another program puts the header back on automatic: two rounds see it.
    rig.chip(0, |c| c.hm.insert(0x202, 0x42));
    tick(&rig, &mut dev);
    tick(&rig, &mut dev);
    rig.take();
    rig.clock.advance(Duration::from_secs(1));
    let e = dev.set_fan("header2", FanSet::Duty(70.0)).unwrap_err();
    assert!(matches!(e, DeviceError::Unsupported(_)), "{e}");
    dev.set_fan("header2", FanSet::Hardware).unwrap();
    assert!(
        writes(&rig.take()).is_empty(),
        "neither written nor handed back"
    );
    assert_eq!(rig.records().len(), 1, "its saved setting is kept");
    assert!(has_note(
        &dev,
        "another program or the board took this header back"
    ));
}

#[test]
fn an_ite_duty_another_program_changed_is_left_to_it() {
    let s = Scratch::new("fight-ite");
    let rig = Rig::new(&s, Some(it8689()), None);
    let (_board, mut dev) = rig.device();
    dev.set_fan("header1", FanSet::Duty(50.0)).unwrap();
    tick(&rig, &mut dev);
    rig.chip(0, |c| c.hm.insert(0x63, 0x40));
    tick(&rig, &mut dev);
    tick(&rig, &mut dev);
    rig.clock.advance(Duration::from_secs(1));
    rig.take();
    assert!(dev.set_fan("header1", FanSet::Duty(70.0)).is_err());
    assert!(writes(&rig.take()).is_empty());
    assert_eq!(rig.chip(0, |c| c.hm[&0x63]), 0x40);
    assert_eq!(rig.records().len(), 1);
    // A wake (stop and start) doesn't take it back, unlike a header only the board
    // put back to automatic.
    dev.stop().unwrap();
    dev.start().unwrap();
    rig.clock.advance(Duration::from_secs(1));
    assert!(dev.set_fan("header1", FanSet::Duty(70.0)).is_err());
    assert_eq!(rig.chip(0, |c| c.hm[&0x63]), 0x40);
}

#[test]
fn one_wrong_mode_read_doesnt_end_control_of_a_header() {
    let s = Scratch::new("misread-mode");
    let rig = Rig::new(&s, Some(nct6799()), None);
    let (_board, mut dev) = rig.device();
    dev.set_fan("header2", FanSet::Duty(50.0)).unwrap();
    tick(&rig, &mut dev);
    // One round reads the mode byte as automatic; the next one reads it right.
    rig.chip(0, |c| c.misreads.push((0x202, 0x42)));
    tick(&rig, &mut dev);
    tick(&rig, &mut dev);
    rig.clock.advance(Duration::from_secs(1));
    dev.set_fan("header2", FanSet::Duty(100.0)).unwrap();
    assert_eq!(header2(&rig), (0x02, 0xFF));
    assert!(!has_note(&dev, "another program or the board took this header back"));
}

#[test]
fn a_duty_held_back_by_one_doubtful_round_goes_out_after_the_next() {
    let s = Scratch::new("misread-hold");
    let rig = Rig::new(&s, Some(nct6799()), None);
    let (_board, mut dev) = rig.device();
    dev.set_fan("header2", FanSet::Duty(50.0)).unwrap();
    tick(&rig, &mut dev);
    rig.chip(0, |c| c.misreads.push((0x202, 0x42)));
    tick(&rig, &mut dev);
    // In doubt: not written yet, nor refused.
    rig.clock.advance(Duration::from_secs(1));
    dev.set_fan("header2", FanSet::Duty(60.0)).unwrap();
    assert_eq!(header2(&rig), (0x02, 0x80));
    tick(&rig, &mut dev);
    assert_eq!(header2(&rig), (0x02, 0x99));
}

#[test]
fn an_ite_duty_that_reads_back_wrong_once_is_still_taken() {
    let s = Scratch::new("misread-ite-once");
    let rig = Rig::new(&s, Some(it8689()), None);
    let (_board, mut dev) = rig.device();
    dev.set_fan("header1", FanSet::Duty(50.0)).unwrap();
    tick(&rig, &mut dev);
    rig.clock.advance(Duration::from_secs(1));
    rig.chip(0, |c| c.misreads.push((0x63, 0x80)));
    dev.set_fan("header1", FanSet::Duty(40.0)).unwrap();
    assert_eq!(rig.chip(0, |c| c.hm[&0x63]), 0x66);
}

#[test]
fn an_ite_duty_whose_read_back_failed_is_accepted_and_written_again() {
    let s = Scratch::new("misread-ite");
    let rig = Rig::new(&s, Some(it8689()), None);
    let (_board, mut dev) = rig.device();
    dev.set_fan("header1", FanSet::Duty(50.0)).unwrap();
    tick(&rig, &mut dev);
    rig.clock.advance(Duration::from_secs(1));
    // Both reads of the read-back give the old duty; the chip holds the new one.
    rig.chip(0, |c| c.misreads.extend([(0x63, 0x80), (0x63, 0x80)]));
    assert!(dev.set_fan("header1", FanSet::Duty(40.0)).is_err());
    assert_eq!(rig.chip(0, |c| c.hm[&0x63]), 0x66);
    rig.chip(0, |c| c.misreads.clear());
    rig.take();
    tick(&rig, &mut dev);
    assert_eq!(super::ite_data_writes(&rig.take(), 0xA40, 0x63), [0x66], "written again");
    for _ in 0..3 {
        tick(&rig, &mut dev);
    }
    rig.clock.advance(Duration::from_secs(1));
    dev.set_fan("header1", FanSet::Duty(100.0)).unwrap();
    assert_eq!(rig.chip(0, |c| c.hm[&0x63]), 0xFF);
    assert!(!has_note(&dev, "another program or the board took this header back"));
}

#[test]
fn the_old_duty_asked_again_after_a_failed_write_goes_out_again() {
    let s = Scratch::new("misread-back-again");
    let rig = Rig::new(&s, Some(it8689()), None);
    let (_board, mut dev) = rig.device();
    dev.set_fan("header1", FanSet::Duty(50.0)).unwrap();
    tick(&rig, &mut dev);
    rig.clock.advance(Duration::from_secs(1));
    rig.chip(0, |c| c.misreads.extend([(0x63, 0x80), (0x63, 0x80)]));
    assert!(dev.set_fan("header1", FanSet::Duty(40.0)).is_err());
    rig.chip(0, |c| c.misreads.clear());
    assert_eq!(rig.chip(0, |c| c.hm[&0x63]), 0x66);
    dev.set_fan("header1", FanSet::Duty(50.0)).unwrap();
    tick(&rig, &mut dev);
    assert_eq!(rig.chip(0, |c| c.hm[&0x63]), 0x80);
}

#[test]
fn an_ite_duty_read_wrong_in_one_round_doesnt_end_control() {
    let s = Scratch::new("misread-ite-round");
    let rig = Rig::new(&s, Some(it8689()), None);
    let (_board, mut dev) = rig.device();
    dev.set_fan("header1", FanSet::Duty(50.0)).unwrap();
    tick(&rig, &mut dev);
    rig.chip(0, |c| c.misreads.push((0x63, 0x40)));
    tick(&rig, &mut dev);
    tick(&rig, &mut dev);
    rig.clock.advance(Duration::from_secs(1));
    dev.set_fan("header1", FanSet::Duty(100.0)).unwrap();
    assert_eq!(rig.chip(0, |c| c.hm[&0x63]), 0xFF);
}

#[test]
fn a_board_that_keeps_control_gets_the_header_back() {
    let s = Scratch::new("keeps");
    let mut chip = nct6799();
    chip.board_keeps = true;
    let rig = Rig::new(&s, Some(chip), None);
    let (_board, mut dev) = rig.device();
    // The mode write's read-back inside the take-over's hold sees it (open
    // question 42); this test used to see it only in the next round.
    let e = dev.set_fan("header2", FanSet::Duty(50.0)).unwrap_err();
    assert!(e.to_string().contains("a setting didn't hold"), "{e}");
    assert_eq!(header2(&rig), (0x42, 0x66), "handed back");
    assert!(rig.records().is_empty());
    assert!(has_note(&dev, "register 0x202 read 0x42 back after Candela wrote 0x02"));
    rig.clock.advance(Duration::from_secs(1));
    assert!(dev.set_fan("header2", FanSet::Duty(50.0)).is_err());
}

#[test]
fn an_ite_output_whose_control_doesnt_stay_manual_is_handed_back_at_once() {
    let s = Scratch::new("keeps-ite");
    let mut chip = it8689();
    chip.board_keeps = true;
    let rig = Rig::new(&s, Some(chip), None);
    let (_board, mut dev) = rig.device();
    let e = dev.set_fan("header1", FanSet::Duty(50.0)).unwrap_err();
    // Seen by the control write's read-back now (open question 42), before the
    // duty is written; this test used to see it in the check at the end of G9.
    assert!(e.to_string().contains("a setting didn't hold"), "{e}");
    assert!(e.to_string().contains("register 0x015 read 0x80 back"), "{e}");
    assert_eq!(rig.chip(0, |c| (c.hm[&0x15], c.hm[&0x63])), (0x80, 0x33));
    assert!(rig.records().is_empty());
}

#[test]
fn a_duty_not_reached_within_2_s_is_handed_back() {
    let s = Scratch::new("not-reached");
    let mut chip = nct6799();
    chip.follows = false;
    let rig = Rig::new(&s, Some(chip), None);
    let (_board, mut dev) = rig.device();
    dev.set_fan("header2", FanSet::Duty(50.0)).unwrap();
    tick(&rig, &mut dev);
    assert_eq!(header2(&rig), (0x02, 0x80), "still waiting after 1 s");
    tick(&rig, &mut dev);
    assert_eq!(header2(&rig), (0x42, 0x66), "handed back after 2 s");
    assert!(rig.records().is_empty());
    assert!(has_note(
        &dev,
        "didn't take the duty Candela set within 2 s"
    ));
}

#[test]
fn a_duty_reached_in_a_later_round_is_confirmed() {
    let s = Scratch::new("reached");
    let mut chip = nct6799();
    chip.follows = false;
    let rig = Rig::new(&s, Some(chip), None);
    let (_board, mut dev) = rig.device();
    dev.set_fan("header2", FanSet::Duty(50.0)).unwrap();
    rig.chip(0, |c| c.hm.insert(0x003, 0x80));
    for _ in 0..4 {
        tick(&rig, &mut dev);
    }
    assert_eq!(header2(&rig), (0x02, 0x80));
    assert_eq!(rig.records().len(), 1);
}

#[test]
fn a_hand_back_without_the_mutex_is_retried_for_10_s() {
    let s = Scratch::new("busy");
    let rig = Rig::new(&s, Some(nct6799()), None);
    let (_board, mut dev) = rig.device();
    dev.set_fan("header2", FanSet::Duty(50.0)).unwrap();
    rig.take();
    rig.mutex.set_outcome(None);
    let e = dev.set_fan("header2", FanSet::Hardware).unwrap_err();
    let j = rig.take();
    // 11 tries a second apart, then the full-speed try.
    assert_eq!(
        j.iter().filter(|l| l.starts_with("lock timed out")).count(),
        12
    );
    assert_eq!(j.iter().filter(|l| *l == "sleep 1000ms").count(), 10);
    assert!(
        e.to_string().contains("full speed couldn't be set either"),
        "{e}"
    );
    assert!(e.to_string().contains("stays on disk"), "{e}");
    assert_eq!(rig.records().len(), 1);
    rig.mutex.set_outcome(Some(Acquired::Clean));
    assert!(
        dev.set_fan("header2", FanSet::Duty(30.0)).is_err(),
        "failed: not written again"
    );
}

#[test]
fn a_hand_back_that_failed_answers_with_an_error_and_is_tried_again() {
    let s = Scratch::new("busy-again");
    let rig = Rig::new(&s, Some(nct6799()), None);
    let (_board, mut dev) = rig.device();
    dev.set_fan("header2", FanSet::Duty(35.0)).unwrap();
    rig.mutex.set_outcome(None);
    let e = dev.set_fan("header2", FanSet::Hardware).unwrap_err();
    assert!(!matches!(e, DeviceError::Unsupported(_)), "{e}");
    rig.mutex.set_outcome(Some(Acquired::Clean));
    let e = dev.set_fan("header2", FanSet::Duty(100.0)).unwrap_err();
    assert!(!matches!(e, DeviceError::Unsupported(_)), "{e}");
    for _ in 0..6 {
        tick(&rig, &mut dev);
    }
    assert_eq!(header2(&rig), (0x42, 0x66), "handed back by the readings");
    assert!(rig.records().is_empty());
    dev.set_fan("header2", FanSet::Duty(50.0)).unwrap();
    assert_eq!(header2(&rig), (0x02, 0x80), "Candela's again");
}

/// As the worker does it when a game's rule pauses the device: the hand-back (or the exit
/// speed) fails, the device is stopped, and it is let go of again until that works.
#[test]
fn what_couldnt_be_let_go_of_before_a_stop_is_tried_again_after_it() {
    for exit in [FanSet::Hardware, FanSet::Duty(100.0)] {
        let s = Scratch::new("stuck-stop");
        let rig = Rig::new(&s, Some(nct6799()), None);
        let (board, mut dev) = rig.device();
        // (The sensors have let go of the board.)
        let open = Arc::downgrade(&board);
        drop(board);
        dev.set_fan("header2", FanSet::Duty(35.0)).unwrap();
        rig.clock.advance(Duration::from_secs(2));
        let leave = |dev: &mut BoardFans| dev.set_fan("header2", exit).and_then(|()| dev.set_fan("header2", FanSet::Release));
        rig.mutex.set_outcome(None);
        assert!(leave(&mut dev).is_err());
        dev.stop().unwrap();
        assert!(open.upgrade().is_some(), "{exit:?}: still open for another try");
        rig.mutex.set_outcome(Some(Acquired::Clean));
        leave(&mut dev).unwrap();
        dev.stop().unwrap();
        let (mode, duty) = header2(&rig);
        assert_eq!((mode, duty), if exit == FanSet::Hardware { (0x42, 0x66) } else { (0x02, 0xFF) });
        assert!(open.upgrade().is_none(), "{exit:?}: closed then");
    }
}

#[test]
fn hardware_after_a_hand_back_that_ended_at_full_speed_tries_again() {
    let s = Scratch::new("full-again");
    let rig = Rig::new(&s, Some(nct6799()), None);
    let (_board, mut dev) = rig.device();
    dev.set_fan("header2", FanSet::Duty(50.0)).unwrap();
    rig.chip(0, |c| c.board_keeps = true);
    assert!(dev.set_fan("header2", FanSet::Hardware).is_err());
    assert_eq!(header2(&rig), (0x02, 0xFF));
    rig.chip(0, |c| c.board_keeps = false);
    dev.set_fan("header2", FanSet::Hardware).unwrap();
    assert_eq!(header2(&rig), (0x42, 0x66));
    assert!(rig.records().is_empty());
}

#[test]
fn a_hand_back_doesnt_need_the_records_file_to_be_readable() {
    let s = Scratch::new("records-gone");
    let rig = Rig::new(&s, Some(nct6799()), None);
    let (_board, mut dev) = rig.device();
    dev.set_fan("header2", FanSet::Duty(35.0)).unwrap();
    // The file can't be read at that moment.
    std::fs::remove_file(&rig.records).unwrap();
    std::fs::create_dir(&rig.records).unwrap();
    dev.set_fan("header2", FanSet::Hardware).unwrap();
    assert_eq!(header2(&rig), (0x42, 0x66));
}

#[cfg(unix)]
#[test]
fn a_take_over_with_an_unreadable_records_file_writes_nothing_and_loses_no_record() {
    use std::os::unix::fs::PermissionsExt;
    let s = Scratch::new("records-locked");
    let rig = Rig::new(&s, Some(nct6799()), None);
    let (_board, mut dev) = rig.device();
    dev.set_fan("header2", FanSet::Duty(35.0)).unwrap();
    let mode = |m| std::fs::set_permissions(&rig.records, std::fs::Permissions::from_mode(m));
    mode(0o000).unwrap();
    rig.take();
    let e = dev.set_fan("header3", FanSet::Duty(50.0));
    mode(0o644).unwrap();
    assert!(e.is_err());
    assert!(writes(&rig.take()).is_empty());
    let left: Vec<u8> = rig.records().iter().map(|r| r.header).collect();
    assert_eq!(left, [2]);
}

#[test]
fn a_header_still_held_after_the_device_was_turned_off_and_on_goes_back_on_hardware() {
    let s = Scratch::new("off-on");
    let rig = Rig::new(&s, Some(nct6799()), None);
    let (board, mut dev) = rig.device();
    dev.set_fan("header2", FanSet::Duty(35.0)).unwrap();
    // Its exit setting keeps the speed; the sensors keep the board open.
    dev.set_fan("header2", FanSet::Release).unwrap();
    dev.stop().unwrap();
    drop(dev);
    let backend = LpcBackend::new(Arc::clone(&board), 0, rig.opener()).unwrap();
    let mut dev = BoardFans::new(Box::new(backend));
    dev.set_fan("header2", FanSet::Hardware).unwrap();
    assert_eq!(header2(&rig), (0x42, 0x66));
    assert!(rig.records().is_empty());
}

#[test]
fn a_hand_back_that_doesnt_read_back_ends_at_full_speed() {
    let s = Scratch::new("full");
    let rig = Rig::new(&s, Some(nct6799()), None);
    let (_board, mut dev) = rig.device();
    dev.set_fan("header2", FanSet::Duty(50.0)).unwrap();
    rig.chip(0, |c| c.board_keeps = true);
    let e = dev.set_fan("header2", FanSet::Hardware).unwrap_err();
    assert!(e.to_string().contains("it now runs at full speed"), "{e}");
    assert_eq!(header2(&rig), (0x02, 0xFF));
    assert_eq!(rig.records().len(), 1);
}

fn record(header: u8, saved: Saved, lowest: u8, base: u16) -> Record {
    Record {
        chip: "NCT6799D".into(),
        id: 0xD802,
        base,
        header,
        saved,
        bios: true,
        lowest,
        device: None,
        slot: None,
        board: None,
    }
}

#[test]
fn what_a_crash_left_is_handed_back_at_the_next_start() {
    let s = Scratch::new("crash");
    let mut chip = nct6799();
    // Header 2: manual at Candela's duty. Header 3: automatic again. Header 4:
    // manual below its lowest (another program's).
    chip.hm.insert(0x202, 0x02);
    chip.hm.insert(0x209, 0x80);
    chip.hm.insert(0x802, 0x01);
    chip.hm.insert(0x809, 0x40);
    let rig = Rig::new(&s, Some(chip), None);
    let file = RecordFile::new(rig.records.clone());
    let bios = Saved::Nuvoton {
        mode: 0x42,
        duty: 0x66,
    };
    file.put(record(2, bios, 0, 0x290)).unwrap();
    file.put(record(3, bios, 0, 0x290)).unwrap();
    file.put(record(4, bios, 0x80, 0x290)).unwrap();
    file.put(record(2, bios, 0, 0x300)).unwrap();
    let board = rig.open();
    assert_eq!(
        board.recovered,
        [
            "NCT6799D header 2: handed back to the board",
            "NCT6799D header 3: automatic already; its saved setting is dropped",
            "NCT6799D header 4: manual at a duty Candela doesn't write (another program's, 7.8); left alone, its saved setting kept",
            "NCT6799D header 2: no such chip at 0x0300 now; nothing was written, its saved setting is kept; restart the PC to give every header back to the board (its BIOS sets them all at every start)",
        ]
    );
    // A record that matches no chip: only a restart helps, and the user is told
    // (open question 45). This test used to expect the record kept quietly.
    assert_eq!(board.attention, [board.recovered[3].clone()]);
    assert_eq!(header2(&rig), (0x42, 0x66));
    assert_eq!(rig.chip(0, |c| (c.hm[&0x802], c.hm[&0x809])), (0x01, 0x40));
    let left: Vec<(u8, u16)> = rig.records().iter().map(|r| (r.header, r.base)).collect();
    assert_eq!(left, [(4, 0x290), (2, 0x300)]);
}

#[test]
fn an_ite_output_a_crash_left_is_handed_back() {
    // An ITE chip whose 0x13 Candela sets (the IT8628E): its bit goes back too.
    // This test used the IT8689E, whose 0x13 isn't written any more (open
    // question 40): see the next test.
    let s = Scratch::new("crash-ite");
    let mut chip = SioChip::ite(0x8628, 0xA40);
    chip.hm.insert(0x15, 0x00);
    chip.hm.insert(0x63, 0x80);
    chip.hm.insert(0x13, 0x77);
    let rig = Rig::new(&s, Some(chip), None);
    RecordFile::new(rig.records.clone())
        .put(Record {
            chip: "IT8628E".into(),
            id: 0x8628,
            base: 0xA40,
            header: 1,
            saved: Saved::Ite {
                control: 0x80,
                duty: 0x33,
                main_bit: Some(false),
            },
            bios: true,
            lowest: 0,
            device: None,
            slot: None,
            board: None,
        })
        .unwrap();
    let board = rig.open();
    assert_eq!(
        board.recovered,
        ["IT8628E header 1: handed back to the board"]
    );
    assert_eq!(
        rig.chip(0, |c| (c.hm[&0x15], c.hm[&0x63], c.hm[&0x13])),
        (0x80, 0x33, 0x76)
    );
    assert!(rig.records().is_empty());
}

#[test]
fn an_it8689e_output_a_crash_left_is_handed_back_without_touching_0x13() {
    // A record of an older version, which set the bit: the control and duty go
    // back, 0x13 is never written on this chip (the lead's decision on open
    // question 40).
    let s = Scratch::new("crash-8689");
    let mut chip = it8689();
    chip.hm.insert(0x15, 0x00);
    chip.hm.insert(0x63, 0x80);
    chip.hm.insert(0x13, 0x77);
    let rig = Rig::new(&s, Some(chip), None);
    RecordFile::new(rig.records.clone())
        .put(Record {
            chip: "IT8689E".into(),
            id: 0x8689,
            ..record(
                1,
                Saved::Ite {
                    control: 0x80,
                    duty: 0x33,
                    main_bit: Some(false),
                },
                0,
                0xA40,
            )
        })
        .unwrap();
    let board = rig.open();
    assert_eq!(board.recovered, ["IT8689E header 1: handed back to the board"]);
    assert_eq!(
        rig.chip(0, |c| (c.hm[&0x15], c.hm[&0x63], c.hm[&0x13])),
        (0x80, 0x33, 0x77)
    );
    assert!(super::ite_data_writes(&rig.take(), 0xA40, 0x13).is_empty());
    assert!(rig.records().is_empty());
}

#[test]
fn a_mode_read_once_as_automatic_doesnt_drop_a_crash_record() {
    let s = Scratch::new("crash-misread");
    let mut chip = nct6799();
    chip.hm.insert(0x202, 0x02);
    chip.hm.insert(0x209, 0x80);
    chip.misreads.push((0x202, 0x42));
    let rig = Rig::new(&s, Some(chip), None);
    let bios = Saved::Nuvoton {
        mode: 0x42,
        duty: 0x66,
    };
    RecordFile::new(rig.records.clone())
        .put(record(2, bios, 0, 0x290))
        .unwrap();
    let board = rig.open();
    assert_eq!(board.recovered, ["NCT6799D header 2: handed back to the board"]);
    assert_eq!(header2(&rig), (0x42, 0x66));
    assert!(rig.records().is_empty());
}

/// The exit setting comes right after the last duty of a ramp, within the one
/// second between writes: it is written all the same, on the release and on a
/// stop, and a duty that only waited is written with the next reading.
#[test]
fn an_exit_duty_within_a_second_of_the_last_write_still_lands() {
    let s = Scratch::new("exit-duty");
    let rig = Rig::new(&s, Some(nct6799()), None);
    let (_board, mut dev) = rig.device();
    dev.set_fan("header2", FanSet::Duty(40.0)).unwrap();
    assert_eq!(header2(&rig).1, 0x66);
    // Released at once: the exit duty first.
    rig.clock.advance(Duration::from_millis(200));
    dev.set_fan("header2", FanSet::Duty(100.0)).unwrap();
    assert_eq!(header2(&rig).1, 0x66, "at most one write a second");
    dev.set_fan("header2", FanSet::Release).unwrap();
    assert_eq!(header2(&rig).1, 0xFF, "the exit duty is written on release");
    rig.take();
    dev.set_fan("header2", FanSet::Release).unwrap();
    assert!(rig.take().is_empty(), "nothing waits: Release sends nothing");

    // Stopped without a release: the same.
    dev.set_fan("header2", FanSet::Duty(40.0)).unwrap();
    rig.clock.advance(Duration::from_millis(200));
    dev.set_fan("header2", FanSet::Duty(100.0)).unwrap();
    assert_eq!(header2(&rig).1, 0x66);
    dev.stop().unwrap();
    assert_eq!(header2(&rig).1, 0xFF, "and on stop");
}

#[test]
fn a_duty_that_came_too_soon_is_written_once_the_second_is_over() {
    let s = Scratch::new("late-duty");
    let rig = Rig::new(&s, Some(nct6799()), None);
    let (_board, mut dev) = rig.device();
    dev.set_fan("header2", FanSet::Duty(40.0)).unwrap();
    rig.clock.advance(Duration::from_millis(500));
    dev.set_fan("header2", FanSet::Duty(60.0)).unwrap();
    dev.fan_readings();
    assert_eq!(header2(&rig).1, 0x66, "not yet");
    rig.clock.advance(Duration::from_millis(600));
    dev.fan_readings();
    assert_eq!(header2(&rig).1, 0x99, "the newest duty, with the next reading");
}

#[test]
fn sleep_hands_over_and_wake_opens_the_chip_again_with_fresh_bytes() {
    let s = Scratch::new("sleep");
    let rig = Rig::new(&s, Some(nct6799()), None);
    let (_board, mut dev) = rig.device();
    dev.set_fan("header2", FanSet::Duty(50.0)).unwrap();
    // The service's suspend notice: an exit setting that keeps a speed, then
    // Release, then stop.
    dev.set_fan("header2", FanSet::Release).unwrap();
    dev.stop().unwrap();
    assert_eq!(rig.records().len(), 1);
    rig.take();
    dev.start().unwrap();
    let j = rig.take();
    assert_eq!(j[0], "sleep 3000ms");
    assert_eq!(hold(&j, 0)[0], "select_slot [0]", "7.1 again");
    // 7.6 on reopening: the header is the board's again.
    assert_eq!(header2(&rig), (0x42, 0x66));
    assert!(rig.records().is_empty());
    // Set again: a take-over with what the board has now.
    rig.chip(0, |c| c.hm.insert(0x209, 0x70));
    dev.set_fan("header2", FanSet::Duty(50.0)).unwrap();
    assert_eq!(
        rig.records()[0].saved,
        Saved::Nuvoton {
            mode: 0x42,
            duty: 0x70
        }
    );
}

#[test]
fn wake_with_the_board_still_shared_reopens_it_in_place() {
    let s = Scratch::new("sleep-shared");
    let rig = Rig::new(&s, Some(nct6799()), None);
    let board = Arc::new(Mutex::new(rig.open()));
    let shared = Arc::clone(&board);
    let opener: Opener = Box::new(move || Ok((Arc::clone(&shared), false)));
    let backend = LpcBackend::new(Arc::clone(&board), 0, opener).unwrap();
    let mut dev = BoardFans::new(Box::new(backend));
    dev.set_fan("header2", FanSet::Duty(50.0)).unwrap();
    dev.set_fan("header2", FanSet::Hardware).unwrap();
    dev.set_fan("header2", FanSet::Duty(60.0)).unwrap();
    dev.set_fan("header2", FanSet::Release).unwrap();
    dev.stop().unwrap();
    rig.take();
    dev.start().unwrap();
    let j = rig.take();
    assert_eq!(j[0], "sleep 3000ms");
    assert!(j.contains(&"select_slot [0]".to_string()));
    assert_eq!(header2(&rig), (0x42, 0x66));
    assert_eq!(
        lock(&board).recovered,
        ["NCT6799D header 2: handed back to the board"]
    );
}

#[test]
fn the_lock_found_set_is_cleared_once_and_shown() {
    let s = Scratch::new("lock");
    let mut chip = nct6799();
    chip.global.insert(0x28, 0x35);
    let rig = Rig::new(&s, Some(chip), None);
    let board = rig.open();
    let j = rig.take();
    let h = hold(&j, 0);
    let at = h
        .iter()
        .position(|l| l == "superio_inb [28] = [35]")
        .unwrap();
    assert_eq!(
        h[at + 1..at + 3],
        ["superio_outb [28, 25]", "superio_inb [28] = [25]"]
    );
    assert_eq!(
        writes(&h)
            .iter()
            .filter(|w| w.starts_with("superio_outb [28"))
            .count(),
        1
    );
    assert_eq!(rig.chip(0, |c| c.global[&0x28]), 0x25);
    assert!(
        board.chips[0]
            .details()
            .iter()
            .any(|d| d.contains("Candela unlocked it"))
    );
}

#[test]
fn a_lock_that_comes_back_is_cleared_twice_and_then_the_chip_is_left() {
    let s = Scratch::new("relock");
    let rig = Rig::new(&s, Some(nct6799()), None);
    let mut board = rig.open();
    rig.take();
    let relock = |rig: &Rig| rig.chip(0, |c| c.global.insert(0x28, 0x10));
    for n in 1..=2 {
        relock(&rig);
        rig.clock.advance(Duration::from_secs(1));
        board.refresh(0, Duration::ZERO);
        assert_eq!(rig.chip(0, |c| c.global[&0x28]), 0x00, "cleared ({n})");
        assert!(board.chips[0].stopped.is_none());
        let seq = board.chips[0].seq;
        board.refresh(0, Duration::ZERO);
        assert_eq!(board.chips[0].seq, seq + 1, "read again");
    }
    relock(&rig);
    board.refresh(0, Duration::ZERO);
    assert_eq!(
        rig.chip(0, |c| c.global[&0x28]),
        0x10,
        "not cleared a third time"
    );
    assert!(
        board.chips[0]
            .stopped
            .as_deref()
            .unwrap()
            .contains("keeps locking")
    );
    let details = board.chips[0].details();
    assert!(details.iter().any(|d| d.contains("(1 of 2 this session)")));
    assert!(details.iter().any(|d| d.contains("(2 of 2 this session)")));
    assert!(details.iter().any(|d| d.contains("No longer read")));
    let j = rig.take();
    assert_eq!(
        writes(&j)
            .iter()
            .filter(|w| w.starts_with("superio_outb [28"))
            .count(),
        2
    );
    // Not read again this session, and not unlocked again: not even after a resume.
    board.reopen();
    assert!(board.chips.is_empty());
    assert!(
        board
            .notes
            .iter()
            .any(|n| n.contains("not read again this session")),
        "{:?}",
        board.notes
    );
    assert!(
        writes(&rig.take())
            .iter()
            .all(|w| !w.starts_with("superio_outb [28"))
    );
    assert_eq!(rig.chip(0, |c| c.global[&0x28]), 0x10);
}

/// Giving up on a chip: the headers Candela set go back to the board, also when
/// the firmware has locked the monitor.
#[test]
fn giving_up_on_a_chip_hands_its_headers_back() {
    for lock_bit in [true, false] {
        let s = Scratch::new(if lock_bit { "stop-lock" } else { "stop-wrong" });
        let rig = Rig::new(&s, Some(nct6799()), None);
        let (board, mut dev) = rig.device();
        dev.set_fan("header2", FanSet::Duty(50.0)).unwrap();
        tick(&rig, &mut dev);
        for _ in 0..3 {
            rig.chip(0, |c| {
                if lock_bit {
                    c.global.insert(0x28, 0x10);
                } else {
                    c.hm.insert(0x804F, 0x12);
                }
            });
            assert_eq!(header2(&rig).0 & 0x70, 0, "still Candela's");
            rig.clock.advance(Duration::from_secs(1));
            lock(&board).refresh(0, Duration::ZERO);
        }
        assert!(lock(&board).chips[0].stopped.is_some());
        rig.chip(0, |c| c.hm.insert(0x804F, 0x5C));
        dev.fan_readings();
        assert_eq!(header2(&rig), (0x42, 0x66), "the board's setting again");
        assert!(rig.records().is_empty());
        assert!(
            has_note(&dev, "Candela handed it back to the board"),
            "{:?}",
            notes(&dev)
        );
        assert!(dev.set_fan("header2", FanSet::Duty(60.0)).is_err());
        assert_eq!(header2(&rig), (0x42, 0x66));
    }
}

/// Every wake finds the lock set again: that doesn't use up the two unlocks.
#[test]
fn sleeping_doesnt_use_up_the_unlocks() {
    let s = Scratch::new("relock-sleep");
    let rig = Rig::new(&s, Some(nct6799()), None);
    let mut board = rig.open();
    for _ in 0..5 {
        board.refresh(0, Duration::ZERO);
        rig.clock.advance(Duration::from_secs(3600));
        rig.chip(0, |c| c.global.insert(0x28, 0x10));
        rig.take();
        board.refresh(0, Duration::ZERO);
        assert!(rig.take().is_empty(), "the device opens the chip first");
        rig.clock.advance(Duration::from_secs(3));
        board.refresh(0, Duration::ZERO);
        assert_eq!(rig.chip(0, |c| c.global[&0x28]), 0x00);
        assert!(board.chips[0].stopped.is_none());
        rig.clock.advance(Duration::from_secs(1));
    }
}

/// Speeds of a chip that can't be read aren't shown as the present ones.
#[test]
fn old_speeds_arent_shown() {
    let s = Scratch::new("old-rpm");
    let rig = Rig::new(&s, Some(nct6799()), None);
    let (_board, mut dev) = rig.device();
    rig.chip(0, |c| {
        c.hm.insert(0x4C2, 0x04);
        c.hm.insert(0x4C3, 0xB3);
    });
    dev.set_fan("header2", FanSet::Duty(50.0)).unwrap();
    let mut rpm = |rig: &Rig| {
        tick(rig, &mut dev);
        let r = dev.fan_readings();
        r.iter().find(|r| r.channel == "header2").unwrap().rpm
    };
    assert_eq!(rpm(&rig), Some(1203));
    rig.mutex.set_outcome(None);
    assert_eq!(rpm(&rig), Some(1203), "one missed round");
    for _ in 0..3 {
        rpm(&rig);
    }
    assert_eq!(rpm(&rig), None);
    rig.mutex.set_outcome(Some(Acquired::Clean));
    assert_eq!(rpm(&rig), Some(1203));
}

#[test]
fn a_wrong_vendor_id_without_the_lock_stops_reading_after_three_rounds() {
    let s = Scratch::new("vendor");
    let rig = Rig::new(&s, Some(nct6799()), None);
    let mut board = rig.open();
    rig.chip(0, |c| c.hm.insert(0x804F, 0x12));
    board.refresh(0, Duration::ZERO);
    board.refresh(0, Duration::ZERO);
    // A good round in between starts the count again.
    rig.chip(0, |c| c.hm.insert(0x804F, 0x5C));
    board.refresh(0, Duration::ZERO);
    rig.chip(0, |c| c.hm.insert(0x804F, 0x12));
    board.refresh(0, Duration::ZERO);
    board.refresh(0, Duration::ZERO);
    assert!(board.chips[0].stopped.is_none());
    board.refresh(0, Duration::ZERO);
    assert!(
        board.chips[0]
            .stopped
            .as_deref()
            .unwrap()
            .contains("three rounds in a row")
    );
    assert!(
        writes(&rig.take())
            .iter()
            .all(|w| !w.starts_with("superio_outb [28"))
    );
}

#[test]
fn the_nct6779d_lock_is_never_touched() {
    let s = Scratch::new("6779");
    let mut chip = SioChip::nuvoton(0xC562, 0x290);
    chip.global.insert(0x28, 0x10);
    let rig = Rig::new(&s, Some(chip), None);
    let board = rig.open();
    assert!(board.chips.is_empty());
    assert!(
        board
            .notes
            .iter()
            .any(|n| n.contains("NCT6779D") && n.contains("0xFFFF")),
        "{:?}",
        board.notes
    );
    let j = rig.take();
    assert!(
        !j.iter()
            .any(|l| l.starts_with("superio_inb [28]") || l.starts_with("superio_outb [28"))
    );
}

#[test]
fn read_only_chips_get_no_fan_device() {
    let s = Scratch::new("read-only");
    let mut second = SioChip::ite(0x8695, 0xA60);
    second.always_unlocked = true;
    for (slot, chip, why) in [
        // Changed in wave 2 (open question 47): the NCT6687D is driven now, but
        // only on the MSI boards whose identity gives a map; this board names no
        // maker, so it stays read only, for that reason rather than open question 1.
        (
            0,
            SioChip::ec(0xD592, 0xA20),
            "isn't one the public drivers control",
        ),
        (
            0,
            SioChip::fintek(0x0723, 0xA00),
            "Fintek chips are read only",
        ),
        (1, second, "the second ITE chip is read only"),
        (0, SioChip::ite(0x8771, 0xA40), "no 8-bit duty registers"),
        (0, SioChip::ite(0x8705, 0xA40), "no 8-bit duty registers"),
    ] {
        let rig = if slot == 0 {
            Rig::new(&s, Some(chip), None)
        } else {
            Rig::new(&s, None, Some(chip))
        };
        let board = Arc::new(Mutex::new(rig.open()));
        assert_eq!(lock(&board).chips.len(), 1, "{:?}", lock(&board).notes);
        let e = LpcBackend::new(board, 0, rig.opener()).err().unwrap();
        assert!(e.contains(why), "{e}");
    }
}

#[test]
fn a_refused_port_says_what_it_means_and_who_runs_the_fans() {
    use crate::superio::lpc::{BOARD_KEEPS, DENIED};
    let s = Scratch::new("denied");
    let rig = Rig::new(&s, Some(nct6799()), None);
    lock(&rig.bus).deny = vec![0x296];
    let board = rig.open();
    assert!(board.chips.is_empty());
    let plain = format!("{DENIED}. {BOARD_KEEPS}");
    assert!(board.notes.contains(&plain), "{:?}", board.notes);
    assert!(!board.notes.iter().any(|n| n.contains("0.2.12") || n.contains("access denied")), "{:?}", board.notes);
    // Refused later, before Candela took a fan: the chip is no longer read, and the device says why.
    let rig = Rig::new(&s, Some(nct6799()), None);
    let (board, mut dev) = rig.device();
    lock(&rig.bus).deny = vec![0x296];
    lock(&board).refresh(0, Duration::ZERO);
    assert_eq!(lock(&board).chips[0].stopped.as_deref(), Some(plain.as_str()));
    assert!(lock(&board).chips[0].details().contains(&plain), "no \"No longer read\" in front");
    let e = dev.set_fan("header2", FanSet::Duty(50.0)).unwrap_err();
    assert!(e.to_string().contains(DENIED), "{e}");
}

#[test]
fn a_port_refused_after_candela_took_a_fan_doesnt_say_the_board_runs_them() {
    use crate::superio::lpc::{BOARD_KEEPS, DENIED};
    let s = Scratch::new("denied-taken");
    let rig = Rig::new(&s, Some(nct6799()), None);
    let (board, mut dev) = rig.device();
    dev.set_fan("header2", FanSet::Duty(50.0)).unwrap();
    lock(&board).refresh(0, Duration::ZERO);
    lock(&rig.bus).deny = vec![0x296];
    lock(&board).refresh(0, Duration::ZERO);
    let stopped = lock(&board).chips[0].stopped.clone().unwrap();
    assert!(stopped.starts_with(DENIED) && !stopped.contains(BOARD_KEEPS), "{stopped}");
}

#[test]
fn starting_one_chips_device_afresh_leaves_the_other_chips_headers_alone() {
    let s = Scratch::new("two-chips");
    let mut rig = Rig::new(&s, Some(nct6799()), Some(SioChip::nuvoton(0xD42A, 0x2A0)));
    rig.board = BoardName::new("ASRock", "X870E Nova WiFi");
    let board = Arc::new(Mutex::new(rig.open()));
    assert_eq!(lock(&board).chips.len(), 2);
    // As on Windows: the board is opened again only when no one else has it.
    let device = |ci| {
        let shared = Arc::clone(&board);
        let opener: Opener = Box::new(move || Ok((Arc::clone(&shared), false)));
        let backend = LpcBackend::new(Arc::clone(&board), ci, opener).unwrap();
        BoardFans::new(Box::new(backend))
    };
    let (mut first, mut second) = (device(0), device(1));
    first.set_fan("header2", FanSet::Duty(60.0)).unwrap();
    second.set_fan("header2", FanSet::Duty(60.0)).unwrap();
    second.stop().unwrap();
    second.start().unwrap();
    assert_eq!(header2(&rig), (0x02, 0x99), "the first chip's header is still Candela's");
    for _ in 0..3 {
        tick(&rig, &mut first);
    }
    rig.clock.advance(Duration::from_secs(1));
    first.set_fan("header2", FanSet::Duty(100.0)).unwrap();
    assert_eq!(header2(&rig), (0x02, 0xFF));
    let left: Vec<u16> = rig.records().iter().map(|r| r.id).collect();
    assert_eq!(left, [0xD802], "only the second chip's header was handed back");
}

#[test]
fn the_same_chip_at_0x4e_is_read_once() {
    let s = Scratch::new("twice");
    let rig = Rig::new(&s, Some(nct6799()), Some(nct6799()));
    let board = rig.open();
    assert_eq!(board.chips.len(), 1);
    assert!(
        board.notes.iter().any(|n| n.contains("read once")),
        "{:?}",
        board.notes
    );
}

#[test]
fn a_second_ite_chip_is_read_and_never_keyed_or_locked() {
    let s = Scratch::new("second");
    let mut second = SioChip::ite(0x8695, 0xA60);
    second.always_unlocked = true;
    let rig = Rig::new(&s, Some(it8689()), Some(second));
    let mut board = rig.open();
    assert_eq!(board.chips.len(), 2);
    board.refresh(1, Duration::ZERO);
    let j = rig.take();
    let at = j.iter().position(|l| l == "select_slot [1]").unwrap();
    assert!(
        writes(&j[at..])
            .iter()
            .all(|w| !w.starts_with("pio_outb [4E") && !w.starts_with("superio_outb [02")),
        "{j:?}"
    );
}
