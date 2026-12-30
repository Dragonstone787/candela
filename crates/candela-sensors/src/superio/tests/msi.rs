//! Fan control on MSI boards with the NCT6687D (7.3.3.1, open questions 47 to
//! 52): the golden sequences W1 to W7 byte for byte, the rejection of W6, a lost
//! phase, a request that never opens a phase (question 49), a phase found open
//! (question 50), the identity rows, the pump floor on channel 1, a crash between
//! request and done, the wake after a sleep, and the gate's allowed writes counted
//! one by one with section 11's forbidden rows tried. The expected bytes are the
//! description's, in its notation ("r A v": read A → v, "w A v": write A ← v).

use super::super::Clock;
use super::super::board::LpcBackend;
use super::super::chips::{self, BoardName, EcMap};
use super::super::device::BoardFans;
use super::super::gate::{Armed, EC_PAGES, Gate};
use super::super::lpc::{Engine, LpcError};
use super::super::records::{Record, RecordFile, Saved};
use super::super::regs::ec;
use super::{Rig, Scratch, SioChip, ec_data_writes, hold, lock};
use candela_core::{Device, DeviceError, FanSet};
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const BASE: u16 = 0xA20;

fn msi(product: &str) -> BoardName {
    BoardName::new("Micro-Star International Co., Ltd.", product)
}

/// An 800-series board (W2: "the board name holds X870").
fn x870() -> BoardName {
    msi("MAG X870 TOMAHAWK WIFI (MS-7E51)")
}

/// An NCT6687D-R with customer id 0x020D: CPU Fan, Pump Fan and System Fan 1
/// present, every header automatic with command 0x99.
fn r_chip() -> SioChip {
    let mut c = SioChip::ec(0xD592, BASE);
    c.hm.insert(0x603, 0x0D);
    c.hm.insert(0x1D0, 0x80);
    c.hm.insert(0x1D1, 0x80);
    c.hm.insert(0x1CF, 0x80);
    for reg in [0xA28u16, 0xA29, 0x265] {
        c.hm.insert(reg, 0x99);
    }
    c
}

fn r_rig(s: &Scratch, chip: SioChip) -> Rig {
    let mut rig = Rig::new(s, Some(chip), None);
    rig.board = x870();
    rig
}

/// The description's notation in the journal's, at base 0xA20 (G11).
fn spelled(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for l in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let parts: Vec<&str> = l.split_whitespace().collect();
        match parts.as_slice() {
            [rw @ ("r" | "w"), a, v] => {
                let a = u16::from_str_radix(a, 16).unwrap();
                out.push("pio_inb [A24] = [FF]".to_string());
                out.push(format!("pio_outb [A24, {:02X}]", a >> 8));
                out.push(format!("pio_outb [A25, {:02X}]", a & 0xFF));
                if *rw == "r" {
                    out.push(format!("pio_inb [A26] = [{v}]"));
                } else {
                    out.push(format!("pio_outb [A26, {v}]"));
                }
                out.push("pio_outb [A24, FF]".to_string());
            }
            _ => out.push(l.to_string()),
        }
    }
    out
}

/// Steps 4 to 7 of W2: no phase open, idle, the request, the phase open.
const OPEN: &str = "
    r CF8 60
    r CF8 60
    r A01 00
    r A01 00
    w A01 80
    sleep 10ms
    r CF8 08
";

/// Steps 10 to 12 of W2: still open, done, accepted.
const DONE: &str = "
    r CF8 08
    r A01 00
    w A01 40
    sleep 10ms
    r CF8 60
";

/// The hold's lines without the "records on disk" mark, and where the mark was.
fn unmarked(lines: Vec<String>) -> (Vec<String>, Option<usize>) {
    let at = lines.iter().position(|l| l == "records on disk");
    (
        lines.into_iter().filter(|l| l != "records on disk").collect(),
        at,
    )
}

fn count(j: &[String], write: (u16, u8)) -> usize {
    ec_data_writes(j, BASE)
        .iter()
        .filter(|w| **w == write)
        .count()
}

#[test]
fn w2_takes_over_the_cpu_fan_of_an_nct6687d_r_and_w1_spells_the_request() {
    let s = Scratch::new("w2");
    let rig = r_rig(&s, r_chip());
    let mut board = rig.open();
    assert_eq!(board.chips[0].found.chip.name, "NCT6687D-R");
    assert_eq!(board.chips[0].ec_map, Some(EcMap::R));
    board.refresh(0, Duration::ZERO);
    rig.take();
    let r = board.take_over(0, 1, 0x66, 0x4D).unwrap();
    assert_eq!((r.now, r.manual, r.read_back), (Some(0x66), Some(true), None));
    let (lines, mark) = unmarked(hold(&rig.take(), 0));
    let want = spelled(&format!(
        "
        r 602 02
        r 603 0D
        r 1D0 80
        r A00 00
        r A28 99
        {OPEN}
        w A28 66
        r A00 00
        w A00 01
        {DONE}
        r A00 01
        r A28 66
        "
    ));
    assert_eq!(lines, want);
    // Saved on disk after step 3's reads and before the first write.
    let mark = mark.expect("the record went to disk");
    let read_command = want.iter().position(|l| l == "pio_inb [A26] = [99]").unwrap();
    let first_write = want.iter().position(|l| l.starts_with("pio_outb [A26")).unwrap();
    assert!(read_command < mark && mark <= first_write, "{mark}");
    // W1: the request, spelled out.
    let w1 = spelled("w A01 80");
    assert_eq!(
        w1,
        [
            "pio_inb [A24] = [FF]",
            "pio_outb [A24, 0A]",
            "pio_outb [A25, 01]",
            "pio_outb [A26, 80]",
            "pio_outb [A24, FF]",
        ]
    );
    assert!(lines.windows(5).any(|w| w == w1.as_slice()));
    let rec = &rig.records()[0];
    assert_eq!(
        (rec.chip.as_str(), rec.id, rec.base, rec.header, rec.lowest),
        ("NCT6687D-R", 0xD592, BASE, 1, 0x4D)
    );
    assert_eq!(
        rec.saved,
        Saved::Ec {
            map: EcMap::R,
            channel: 0,
            manual: false,
            command: 0x99,
            customer: 0x020D,
        }
    );
    assert_eq!(rec.board, Some(x870()));
}

#[test]
fn w3_w4_w5_system_fan_1_taken_set_and_handed_back() {
    let s = Scratch::new("w3");
    let rig = r_rig(&s, r_chip());
    let mut board = rig.open();
    board.refresh(0, Duration::ZERO);
    rig.take();
    // W3: System Fan 1 is channel 15, header 16.
    board.take_over(0, 16, 0x80, 0).unwrap();
    let (lines, _) = unmarked(hold(&rig.take(), 0));
    assert_eq!(
        lines,
        spelled(&format!(
            "
            r 602 02
            r 603 0D
            r 1CF 80
            r 80F 00
            r 265 99
            {OPEN}
            w 265 80
            r 80F 00
            w 80F 80
            {DONE}
            r 80F 80
            r 265 80
            "
        ))
    );
    // W4, after a round that read 0x80F bit 7 set.
    board.refresh(0, Duration::ZERO);
    let round = &board.chips[0].last.as_ref().unwrap().1;
    let o = round.outputs.iter().find(|o| o.n == 16).unwrap();
    assert_eq!((o.manual, o.command), (Some(true), Some(0x80)));
    rig.take();
    board.set_duty(0, 16, 0x4D).unwrap();
    assert_eq!(
        hold(&rig.take(), 0),
        spelled(&format!(
            "
            r 80F 80
            {OPEN}
            w 265 4D
            r 80F 80
            w 80F 80
            {DONE}
            r 80F 80
            r 265 4D
            "
        ))
    );
    // W5: only the bit is read back; the record goes.
    board.hand_back(0, 16, true).unwrap();
    assert_eq!(
        hold(&rig.take(), 0),
        spelled(&format!(
            "
            {OPEN}
            w 265 99
            r 80F 80
            w 80F 00
            {DONE}
            r 80F 00
            "
        ))
    );
    assert!(rig.records().is_empty());
    assert!(!board.gate(0).is_armed(16));
}

#[test]
fn w6_a_rejected_take_over_is_tried_three_times_then_handed_back() {
    let s = Scratch::new("w6");
    let mut chip = r_chip();
    chip.engine.rejects = 3;
    let rig = r_rig(&s, chip);
    let (_board, mut dev) = rig.device();
    rig.take();
    let e = dev.set_fan("header16", FanSet::Duty(50.0)).unwrap_err();
    let text = e.to_string();
    assert!(text.contains("the board refused manual control of this header"), "{text}");
    assert!(text.contains("handed it back"), "{text}");
    let j = rig.take();
    // A reading round, the take-over, the hand-back.
    let take = hold(&j, 1);
    assert_eq!(count(&take, (0xA01, 0x80)), 3, "three attempts");
    assert_eq!(count(&take, (0xA01, 0x40)), 3);
    assert_eq!(
        take.iter()
            .filter(|l| l.as_str() == "pio_inb [A26] = [F4]")
            .count(),
        3 + 2 * 2,
        "each rejection, then step 1 and step 2 of the next attempt read 0xF4"
    );
    // Each new attempt starts at step 4 of W2 (step 1 of the transaction).
    let after_first = spelled("
        w 80F 80
        r CF8 08
        r A01 00
        w A01 40
        sleep 10ms
        r CF8 F4
        r CF8 F4
    ");
    assert!(take
        .windows(after_first.len())
        .any(|w| w == after_first.as_slice()));
    // W5 followed.
    let back = hold(&j, 2);
    assert_eq!(
        ec_data_writes(&back, BASE),
        [(0xA01, 0x80), (0x265, 0x99), (0x80F, 0x00), (0xA01, 0x40)]
    );
    assert_eq!(rig.chip(0, |c| (c.hm[&0x80F], c.hm[&0x265])), (0x00, 0x99));
    assert!(rig.records().is_empty());
}

#[test]
fn a_new_duty_rejected_three_times_is_handed_back_as_a_take_over_is() {
    // The lead's decision on a rejected configuration holds for W4 too: three
    // attempts, then the header goes back to the board and the user is told (the
    // firmware would hold every fan at a fixed duty).
    let s = Scratch::new("w4-rejected");
    let rig = r_rig(&s, r_chip());
    let (_board, mut dev) = rig.device();
    dev.set_fan("header16", FanSet::Duty(50.0)).unwrap();
    rig.clock.advance(Duration::from_secs(1));
    dev.fan_readings();
    rig.chip(0, |c| c.engine.rejects = 3);
    rig.take();
    let e = dev.set_fan("header16", FanSet::Duty(80.0)).unwrap_err();
    let text = e.to_string();
    assert!(text.contains("the board refused manual control of this header"), "{text}");
    assert!(text.contains("handed it back"), "{text}");
    let j = rig.take();
    // Three requests for the duty, one for the hand-back (W5).
    assert_eq!(count(&j, (0xA01, 0x80)), 4);
    assert_eq!(count(&j, (0x80F, 0x00)), 1);
    assert_eq!(rig.chip(0, |c| (c.hm[&0x80F], c.hm[&0x265])), (0x00, 0x99));
    assert!(rig.records().is_empty());
}

/// The values of the fake bus's `fail_in` that fail one port call from the first
/// data write of `reg` to the end of that hold.
fn after_first_write(j: &[String], reg: u16) -> std::ops::Range<usize> {
    let select = [
        format!("pio_outb [A24, {:02X}]", reg >> 8),
        format!("pio_outb [A25, {:02X}]", reg & 0xFF),
    ];
    let (mut n, mut from) = (0, None);
    let mut last = ["", ""];
    for l in j {
        if let (Some(from), "unlock") = (from, l.as_str()) {
            return from..n;
        }
        if !l.starts_with("pio_") {
            continue;
        }
        if from.is_none() && l.starts_with("pio_outb [A26, ") && last == select {
            from = Some(n);
        }
        last = [last[1], l.as_str()];
        n += 1;
    }
    panic!("no write of 0x{reg:03X}")
}

/// Review point 1: from step 4's first write on, a failed port call leaves a
/// header that may have changed, so the header goes back to the board (W5) as
/// after a setting that didn't hold; it is never left manual with its slot free.
fn ends_in_the_hand_back(name: &str, prepare: impl Fn(&Rig, &mut BoardFans), duty: f32) {
    let run = |fail: Option<usize>| {
        let s = Scratch::new(name);
        let rig = r_rig(&s, r_chip());
        let (_board, mut dev) = rig.device();
        prepare(&rig, &mut dev);
        rig.take();
        lock(&rig.bus).fail_in = fail;
        let r = dev.set_fan("header16", FanSet::Duty(duty));
        let state = rig.chip(0, |c| (c.hm[&0x80F], c.hm[&0x265]));
        (r.map_err(|e| e.to_string()), rig.take(), state, rig.records().len())
    };
    let (ok, j, _, _) = run(None);
    assert!(ok.is_ok(), "{ok:?}");
    let calls = after_first_write(&j, 0x265);
    assert!(calls.len() > 20, "{calls:?}");
    for k in calls {
        let (r, j, state, records) = run(Some(k));
        let text = r.expect_err(&format!("call {k}"));
        assert!(text.contains("handed it back"), "call {k}: {text}");
        assert!(j.iter().any(|l| l.ends_with("= failed")), "call {k}");
        assert_eq!(state, (0x00, 0x99), "call {k}: {text}");
        assert_eq!(records, 0, "call {k}");
    }
}

#[test]
fn a_port_failure_after_a_take_overs_first_write_ends_in_the_hand_back() {
    ends_in_the_hand_back("take-fail", |_, _| {}, 50.0);
}

#[test]
fn a_port_failure_after_a_new_dutys_first_write_ends_in_the_hand_back() {
    ends_in_the_hand_back(
        "duty-fail",
        |rig, dev| {
            dev.set_fan("header16", FanSet::Duty(50.0)).unwrap();
            rig.clock.advance(Duration::from_secs(1));
            dev.fan_readings();
        },
        80.0,
    );
}

#[test]
fn w7_the_plain_nct6687d_takes_system_fan_1_on_channel_2() {
    let s = Scratch::new("w7");
    let mut chip = SioChip::ec(0xD592, BASE);
    chip.hm.insert(0x603, 0x07);
    chip.hm.insert(0x1D2, 0x80);
    chip.hm.insert(0xA2A, 0x80);
    let mut rig = Rig::new(&s, Some(chip), None);
    rig.board = msi("PRO X670-P WIFI (MS-7E27)");
    let mut board = rig.open();
    assert_eq!(board.chips[0].found.chip.name, "NCT6687D");
    assert_eq!(board.chips[0].ec_map, Some(EcMap::Plain));
    let names: Vec<_> = board.chips[0].headers.iter().map(|h| h.name.as_str()).collect();
    assert_eq!(names, ["System Fan 1"]);
    board.refresh(0, Duration::ZERO);
    rig.take();
    board.take_over(0, 3, 0x80, 0).unwrap();
    let (lines, _) = unmarked(hold(&rig.take(), 0));
    assert_eq!(
        lines,
        spelled(&format!(
            "
            r 602 02
            r 603 07
            r 1D2 80
            r A00 00
            r A2A 80
            {OPEN}
            w A2A 80
            r A00 00
            w A00 04
            {DONE}
            r A00 04
            r A2A 80
            "
        ))
    );
    // The duty now is read at 0x162 in the rounds.
    rig.chip(0, |c| c.hm.insert(0x162, 0x7A));
    board.refresh(0, Duration::ZERO);
    let o = &board.chips[0].last.as_ref().unwrap().1.outputs[0];
    assert_eq!((o.n, o.now, o.command), (3, Some(0x7A), Some(0x80)));
}

#[test]
fn a_lost_phase_is_tried_again_from_step_1() {
    let s = Scratch::new("lost");
    let mut chip = r_chip();
    chip.engine.loses = 1;
    let rig = r_rig(&s, chip);
    let mut board = rig.open();
    board.refresh(0, Duration::ZERO);
    rig.take();
    board.take_over(0, 1, 0x66, 0x4D).unwrap();
    let (lines, _) = unmarked(hold(&rig.take(), 0));
    assert_eq!(
        lines,
        spelled(&format!(
            "
            r 602 02
            r 603 0D
            r 1D0 80
            r A00 00
            r A28 99
            {OPEN}
            w A28 66
            r A00 00
            w A00 01
            r CF8 60
            {OPEN}
            w A28 66
            r A00 01
            w A00 01
            {DONE}
            r A00 01
            r A28 66
            "
        ))
    );
}

#[test]
fn a_request_that_never_opens_a_phase_is_the_last_one_sent() {
    // Question 49 (a): the request stays set, nothing withdraws it, and the fan
    // engine gets nothing more but hand-backs this session.
    let s = Scratch::new("no-phase");
    let mut chip = r_chip();
    chip.engine.opens = false;
    let rig = r_rig(&s, chip);
    let mut board = rig.open();
    board.refresh(0, Duration::ZERO);
    rig.take();
    let e = board.take_over(0, 1, 0x66, 0x4D).unwrap_err();
    assert_eq!(
        e,
        LpcError::Engine {
            what: Engine::NoPhase,
            written: false
        }
    );
    let j = rig.take();
    assert_eq!(ec_data_writes(&j, BASE), [(0xA01, 0x80)]);
    // Polled for 1 s after the 10 ms.
    assert_eq!(j.iter().filter(|l| *l == "sleep 1ms").count(), 1000);
    // The request stays set and the manual-mode register was never written.
    assert_eq!(
        rig.chip(0, |c| (c.hm[&0xA01], c.hm.get(&0xA00).copied())),
        (0x80, None)
    );
    // The channel wasn't changed: its record is gone and it isn't armed.
    assert!(rig.records().is_empty());
    assert!(!board.gate(0).is_armed(1));
    let details = board.details(0);
    assert!(
        details.iter().any(|d| d.contains("didn't answer Candela's request")
            && d.contains("a sleep and wake gives the headers back")),
        "{details:?}"
    );
    // Nothing reaches the chip for another take-over or a new duty.
    assert!(matches!(
        board.take_over(0, 2, 0x80, 0x80),
        Err(LpcError::NotDriven(_))
    ));
    assert!(matches!(
        board.set_duty(0, 1, 0x80),
        Err(LpcError::NotDriven(_))
    ));
    assert!(rig.take().is_empty());
}

#[test]
fn a_parked_header_whose_take_over_writes_nothing_can_still_be_handed_back() {
    // Released while manual: the record is kept and the channel stays armed. The
    // next take-over finds another program's phase (0xCF8 bits 3 and 6: not open,
    // not idle) and writes nothing; the channel must stay armed, or its hand-back
    // couldn't go out (the gate refuses every write to a channel not handed over).
    let s = Scratch::new("parked-busy");
    let rig = r_rig(&s, r_chip());
    let (_board, mut dev) = rig.device();
    dev.set_fan("header1", FanSet::Duty(50.0)).unwrap();
    dev.set_fan("header1", FanSet::Release).unwrap();
    assert_eq!(rig.records().len(), 1);
    rig.chip(0, |c| c.hm.insert(0xCF8, 0x48));
    rig.take();
    let e = dev.set_fan("header1", FanSet::Duty(60.0)).unwrap_err();
    assert!(e.to_string().contains("stayed busy for 1 s"), "{e}");
    assert!(ec_data_writes(&rig.take(), BASE).is_empty());
    assert_eq!(rig.records().len(), 1);
    // The engine is at rest again: the saved command and bit go back.
    rig.chip(0, |c| c.hm.insert(0xCF8, 0x60));
    dev.set_fan("header1", FanSet::Hardware).unwrap();
    assert_eq!(
        ec_data_writes(&rig.take(), BASE),
        [(0xA01, 0x80), (0xA28, 0x99), (0xA00, 0x00), (0xA01, 0x40)]
    );
    assert!(rig.records().is_empty());
}

#[test]
fn a_parked_header_the_board_took_back_is_let_go_when_its_take_over_writes_nothing() {
    // Review point 5, as the lead decided: released while manual, then the board
    // takes the bit back. The next take-over saves what it reads (the bit clear,
    // Candela's leftover command: the BIOS's command is gone from that record)
    // and writes nothing. The board holds the header, so the record goes, the
    // header is disarmed and its slot is free: a later Hardware sends nothing. A
    // W5 there would go to a header the board holds without reading its bit first,
    // and undo another program's choice had it set the bit in between (7.8).
    let s = Scratch::new("parked-taken-back");
    let rig = r_rig(&s, r_chip());
    let (board, mut dev) = rig.device();
    dev.set_fan("header1", FanSet::Duty(50.0)).unwrap();
    dev.set_fan("header1", FanSet::Release).unwrap();
    rig.chip(0, |c| {
        c.hm.insert(0xA00, 0x00);
        c.hm.insert(0xCF8, 0x48);
    });
    rig.take();
    let e = dev.set_fan("header1", FanSet::Duty(60.0)).unwrap_err();
    assert!(e.to_string().contains("stayed busy for 1 s"), "{e}");
    assert!(ec_data_writes(&rig.take(), BASE).is_empty());
    assert!(rig.records().is_empty());
    assert!(!lock(&board).gate(0).is_armed(1));
    rig.chip(0, |c| c.hm.insert(0xCF8, 0x60));
    dev.set_fan("header1", FanSet::Hardware).unwrap();
    assert!(rig.take().iter().all(|l| !l.starts_with("lock")), "nothing sent");
    assert_eq!(rig.chip(0, |c| (c.hm[&0xA00], c.hm[&0xA28])), (0x00, 0x80));
}

#[test]
fn an_open_phase_at_step_1_is_used_only_after_a_second_of_staying_open() {
    // Question 50: nobody finishes it, so Candela goes on as the sources do.
    let s = Scratch::new("open-stays");
    let rig = r_rig(&s, r_chip());
    let mut board = rig.open();
    board.refresh(0, Duration::ZERO);
    rig.chip(0, |c| c.open_phase(None));
    rig.take();
    board.take_over(0, 1, 0x66, 0x4D).unwrap();
    let j = hold(&rig.take(), 0);
    assert_eq!(j.iter().filter(|l| *l == "sleep 1ms").count(), 1000);
    assert_eq!(
        ec_data_writes(&j, BASE),
        [(0xA28, 0x66), (0xA00, 0x01), (0xA01, 0x40)],
        "no request"
    );
}

#[test]
fn an_open_phase_that_closes_while_watched_is_left_and_candela_starts_at_step_2() {
    let s = Scratch::new("open-closes");
    let rig = r_rig(&s, r_chip());
    let mut board = rig.open();
    board.refresh(0, Duration::ZERO);
    rig.chip(0, |c| c.open_phase(Some(5)));
    rig.take();
    board.take_over(0, 1, 0x66, 0x4D).unwrap();
    let j = hold(&rig.take(), 0);
    assert_eq!(j.iter().filter(|l| *l == "sleep 1ms").count(), 5);
    assert_eq!(
        ec_data_writes(&j, BASE),
        [(0xA01, 0x80), (0xA28, 0x66), (0xA00, 0x01), (0xA01, 0x40)]
    );
}

#[test]
fn each_identity_row_of_question_47_gives_its_map_or_readings_only() {
    let nct6687 = chips::nuvoton(0xD5, 0x92).unwrap();
    let nct6686 = chips::nuvoton(0xD4, 0x40).unwrap();
    let nct6683 = chips::nuvoton(0xC7, 0x32).unwrap();
    let plain = msi("PRO X670-P WIFI (MS-7E27)");
    let asrock = BoardName::new("ASRock", "B850 Steel Legend WiFi");
    let map = |chip, id, customer, board: &BoardName| chips::ec_map(chip, id, customer, board);
    assert_eq!(map(nct6687, 0xD592, Some(0x020D), &x870()), Ok(EcMap::R));
    for c in [0x0200, 0x0201, 0x0207] {
        assert_eq!(map(nct6687, 0xD592, Some(c), &plain), Ok(EcMap::Plain));
    }
    for b in ["B840", "B850", "B860", "X870E", "Z890"] {
        assert_eq!(
            map(nct6687, 0xD592, Some(0x020D), &msi(&format!("PRO {b}-P WIFI"))),
            Ok(EcMap::R),
            "{b}"
        );
    }
    let readings_only = [
        // The id and the name give different maps.
        (nct6687, 0xD592, Some(0x020D), plain.clone()),
        (nct6687, 0xD592, Some(0x0207), x870()),
        // A customer id outside the four, or none.
        (nct6687, 0xD592, Some(0x0805), plain.clone()),
        (nct6687, 0xD592, Some(0x162B), x870()),
        (nct6687, 0xD592, None, x870()),
        // Another maker, or none.
        (nct6687, 0xD592, Some(0x020D), BoardName::new("ASRock", "X870 Steel Legend")),
        (nct6687, 0xD592, Some(0x0207), BoardName::default()),
        // A made-up maker with the letters inside another word (review point 8).
        (nct6687, 0xD592, Some(0x020D), BoardName::new("Atomsi Boards", "X870 GAMING")),
        (nct6687, 0xD592, Some(0x0207), BoardName::new("Cosmic Micro-Star Ltd.", "PRO B650")),
        // Another chip id.
        (nct6687, 0xD593, Some(0x020D), x870()),
        // The NCT6686D, the kernel's tested board included, and the NCT6683D.
        (nct6686, 0xD440, Some(0x164A), asrock),
        (nct6686, 0xD440, Some(0x020D), x870()),
        (nct6683, 0xC732, Some(0x0201), plain.clone()),
    ];
    for (chip, id, customer, board) in readings_only {
        let e = map(chip, id, customer, &board).unwrap_err();
        assert!(e.contains("isn't one the public drivers control"), "{e}");
    }
    // Through the bus: an 800-series name with a plain customer id gets no fan
    // device, and nothing but selections goes to the chip.
    let s = Scratch::new("identity");
    let mut chip = r_chip();
    chip.hm.insert(0x603, 0x07);
    let rig = r_rig(&s, chip);
    let board = Arc::new(Mutex::new(rig.open()));
    assert!(lock(&board).chips[0].ec_map.is_none());
    let e = LpcBackend::new(Arc::clone(&board), 0, rig.opener()).err().unwrap();
    assert!(e.contains("isn't one the public drivers control"), "{e}");
    let r = lock(&board).take_over(0, 1, 0x80, 0x4D);
    assert!(matches!(r, Err(LpcError::NotDriven(_))), "{r:?}");
    lock(&board).refresh(0, Duration::ZERO);
    let j = rig.take();
    assert!(ec_data_writes(&j, BASE).is_empty());
    // The NCT6686D stays read only whatever its board.
    let s = Scratch::new("identity-6686");
    let mut chip = SioChip::ec(0xD440, BASE);
    chip.hm.insert(0x602, 0x16);
    chip.hm.insert(0x603, 0x4A);
    let mut rig = Rig::new(&s, Some(chip), None);
    rig.board = BoardName::new("ASRock", "B850 Steel Legend WiFi");
    let board = Arc::new(Mutex::new(rig.open()));
    assert_eq!(lock(&board).chips.len(), 1, "0x164A is read (question 53)");
    let e = LpcBackend::new(board, 0, rig.opener()).err().unwrap();
    assert!(e.contains("NCT6686D is left out for now"), "{e}");
}

#[test]
fn only_msi_itself_is_an_msi_board() {
    // Review point 8: the maker equals "MSI" or starts with "Micro-Star".
    for (maker, is) in [
        ("Micro-Star International Co., Ltd.", true),
        ("MICRO-STAR INTERNATIONAL CO.,LTD", true),
        ("MSI", true),
        ("  msi ", true),
        ("Atomsi Boards", false),
        ("Cosmic Micro-Star Ltd.", false),
        ("", false),
    ] {
        assert_eq!(BoardName::new(maker, "X870").is_msi(), is, "{maker:?}");
    }
}

#[test]
fn no_duty_below_the_pump_floor_reaches_channel_1() {
    let s = Scratch::new("pump");
    let rig = r_rig(&s, r_chip());
    let (_board, mut dev) = rig.device();
    let pump = dev
        .fan_channels()
        .into_iter()
        .find(|c| c.id == "header2")
        .unwrap();
    assert_eq!(pump.name, "Pump Fan");
    rig.take();
    dev.set_fan("header2", FanSet::Duty(0.0)).unwrap();
    rig.clock.advance(Duration::from_secs(2));
    dev.set_fan("header2", FanSet::Duty(10.0)).unwrap();
    dev.fan_readings();
    let commands: Vec<u8> = ec_data_writes(&rig.take(), BASE)
        .into_iter()
        .filter(|(a, _)| *a == 0xA29)
        .map(|(_, v)| v)
        .collect();
    assert!(!commands.is_empty());
    assert!(commands.iter().all(|&v| v >= 0x80), "{commands:02X?}");
    // The gate refuses it even if the code asked: lowest 128 (50 %).
    let mut g = gate_in_phase(1, false, 0x99, 0x80);
    assert!(!try_write(&mut g, 0xA29, 0x7F));
    let mut g = gate_in_phase(1, false, 0x99, 0x80);
    assert!(try_write(&mut g, 0xA29, 0x80));
}

#[test]
fn a_crash_between_request_and_done_leaves_the_request_and_the_record() {
    // The next start finds 0xA01 bit 7 set: nothing is written, the record stays
    // and the user is told (question 49 (a)).
    let s = Scratch::new("crash-request");
    let mut chip = r_chip();
    chip.hm.insert(0xA00, 0x01);
    chip.hm.insert(0xA28, 0x66);
    chip.hm.insert(0xA01, 0x80);
    let rig = r_rig(&s, chip);
    RecordFile::new(rig.records.clone())
        .put(Record {
            chip: "NCT6687D-R".into(),
            id: 0xD592,
            base: BASE,
            header: 1,
            saved: Saved::Ec {
                map: EcMap::R,
                channel: 0,
                manual: false,
                command: 0x99,
                customer: 0x020D,
            },
            bios: true,
            lowest: 0x4D,
            device: None,
            slot: Some(0),
            board: Some(x870()),
        })
        .unwrap();
    let board = rig.open();
    let j = rig.take();
    assert!(ec_data_writes(&j, BASE).is_empty(), "{:?}", ec_data_writes(&j, BASE));
    assert_eq!(rig.records().len(), 1);
    assert_eq!(rig.chip(0, |c| (c.hm[&0xA01], c.hm[&0xA00])), (0x80, 0x01));
    assert!(
        board.attention.iter().any(|t| t.contains("a change pending")
            && t.contains("its saved setting is kept")
            && t.contains("a sleep and wake gives the headers back")),
        "{:?}",
        board.attention
    );
}

#[test]
fn the_crash_recovery_hands_back_an_ec_header_and_proves_the_board_first() {
    let record = |board: BoardName| Record {
        chip: "NCT6687D-R".into(),
        id: 0xD592,
        base: BASE,
        header: 16,
        saved: Saved::Ec {
            map: EcMap::R,
            channel: 15,
            manual: false,
            command: 0x99,
            customer: 0x020D,
        },
        bios: true,
        lowest: 0,
        device: None,
        slot: Some(0),
        board: Some(board),
    };
    let crashed = || {
        let mut chip = r_chip();
        chip.hm.insert(0x80F, 0x80);
        chip.hm.insert(0x265, 0x80);
        chip
    };
    // The same board: W5, the record goes.
    let s = Scratch::new("crash-ec");
    let rig = r_rig(&s, crashed());
    RecordFile::new(rig.records.clone()).put(record(x870())).unwrap();
    let board = rig.open();
    assert!(board.attention.is_empty(), "{:?}", board.attention);
    let j = rig.take();
    assert_eq!(
        ec_data_writes(&j, BASE),
        [(0xA01, 0x80), (0x265, 0x99), (0x80F, 0x00), (0xA01, 0x40)]
    );
    assert!(rig.records().is_empty());
    // Another board's name in the record: nothing written, the record kept.
    let s = Scratch::new("crash-ec-other");
    let rig = r_rig(&s, crashed());
    RecordFile::new(rig.records.clone())
        .put(record(msi("MPG X870E CARBON WIFI (MS-7E49)")))
        .unwrap();
    let board = rig.open();
    assert!(ec_data_writes(&rig.take(), BASE).is_empty());
    assert_eq!(rig.records().len(), 1);
    assert_eq!(board.attention.len(), 1);
    // Automatic already: the record goes, nothing written.
    let s = Scratch::new("crash-ec-auto");
    let rig = r_rig(&s, r_chip());
    RecordFile::new(rig.records.clone()).put(record(x870())).unwrap();
    let board = rig.open();
    assert!(ec_data_writes(&rig.take(), BASE).is_empty());
    assert!(rig.records().is_empty());
    assert!(board.attention.is_empty());
}

#[test]
fn after_a_wake_a_header_is_taken_again_only_after_a_reading_round() {
    let s = Scratch::new("wake");
    let rig = r_rig(&s, r_chip());
    let (_board, mut dev) = rig.device();
    dev.set_fan("header1", FanSet::Duty(50.0)).unwrap();
    assert_eq!(rig.chip(0, |c| c.hm[&0xA00]), 0x01);
    // The PC sleeps before the hand-back reached the board, and the firmware takes
    // the channel back at resume (7.3.3.1, NCT6687D-R).
    dev.stop().unwrap();
    assert_eq!(rig.records().len(), 1);
    rig.chip(0, |c| c.hm.insert(0xA00, 0x00));
    rig.take();
    dev.start().unwrap();
    let j = rig.take();
    assert!(j.contains(&"sleep 3000ms".to_string()));
    // The bit read clear: the record goes, nothing is written.
    assert!(ec_data_writes(&j, BASE).is_empty());
    assert!(rig.records().is_empty());
    dev.set_fan("header1", FanSet::Duty(50.0)).unwrap();
    let j = rig.take();
    // First a reading round (fan 1's speed, the manual bits), then the take-over.
    let round = hold(&j, 0);
    assert!(ec_data_writes(&round, BASE).is_empty());
    assert!(round.windows(2).any(|w| w == ["pio_outb [A24, 01]", "pio_outb [A25, 40]"]));
    assert!(round.windows(2).any(|w| w == ["pio_outb [A24, 0A]", "pio_outb [A25, 00]"]));
    let take = hold(&j, 1);
    assert_eq!(
        ec_data_writes(&take, BASE),
        [(0xA01, 0x80), (0xA28, 0x80), (0xA00, 0x01), (0xA01, 0x40)]
    );
    assert_eq!(rig.records().len(), 1);
}

#[test]
fn the_firmware_taking_a_header_back_is_another_programs_change() {
    // Question 48: in later rounds a bit read clear, or a command changed without
    // Candela, stops Candela writing the header; it isn't handed back.
    let s = Scratch::new("taken-back");
    let rig = r_rig(&s, r_chip());
    let (_board, mut dev) = rig.device();
    dev.set_fan("header16", FanSet::Duty(50.0)).unwrap();
    rig.chip(0, |c| c.hm.insert(0x265, 0x40));
    // Two rounds in a row see it (one wrong read doesn't count).
    for _ in 0..2 {
        rig.clock.advance(Duration::from_secs(1));
        dev.fan_readings();
    }
    rig.take();
    let e = dev.set_fan("header16", FanSet::Duty(60.0)).unwrap_err();
    assert!(e.to_string().contains("took this header back"), "{e}");
    assert!(ec_data_writes(&rig.take(), BASE).is_empty());
    assert_eq!(rig.records().len(), 1);
}

#[test]
fn a_bit_read_clear_before_a_new_dutys_request_writes_nothing_and_stands_down() {
    // Review point 2: W4 reads the manual bit first, in the same hold.
    let s = Scratch::new("taken-before");
    let rig = r_rig(&s, r_chip());
    let (_board, mut dev) = rig.device();
    dev.set_fan("header16", FanSet::Duty(50.0)).unwrap();
    // The board takes System Fan 1 back, with no reading round in between.
    rig.chip(0, |c| c.hm.insert(0x80F, 0x00));
    rig.clock.advance(Duration::from_secs(1));
    rig.take();
    let e = dev.set_fan("header16", FanSet::Duty(60.0)).unwrap_err();
    assert!(e.to_string().contains("took this header back"), "{e}");
    let j = rig.take();
    assert!(ec_data_writes(&j, BASE).is_empty(), "{j:?}");
    assert!(j.contains(&"pio_outb [A25, 0F]".to_string()), "the bit was read");
    assert_eq!(rig.records().len(), 1);
    // A round reads it clear too: Candela stops writing the header, so a later
    // duty sends nothing.
    rig.clock.advance(Duration::from_secs(1));
    dev.fan_readings();
    rig.clock.advance(Duration::from_secs(1));
    assert!(dev.set_fan("header16", FanSet::Duty(70.0)).is_err());
    assert!(ec_data_writes(&rig.take(), BASE).is_empty());
}

#[test]
fn a_manual_bit_read_clear_once_before_a_new_duty_doesnt_end_control() {
    let s = Scratch::new("taken-misread");
    let rig = r_rig(&s, r_chip());
    let (_board, mut dev) = rig.device();
    dev.set_fan("header16", FanSet::Duty(50.0)).unwrap();
    rig.clock.advance(Duration::from_secs(1));
    rig.chip(0, |c| c.misreads.push((0x80F, 0x00)));
    assert!(dev.set_fan("header16", FanSet::Duty(60.0)).is_err());
    // The next round reads the bit set: the duty goes out with it.
    rig.clock.advance(Duration::from_secs(1));
    dev.fan_readings();
    assert_eq!(rig.chip(0, |c| c.hm[&0x265]), 0x99);
    rig.clock.advance(Duration::from_secs(1));
    dev.set_fan("header16", FanSet::Duty(80.0)).unwrap();
    assert_eq!(rig.chip(0, |c| c.hm[&0x265]), 0xCC);
}

#[test]
fn a_bit_cleared_only_inside_the_phase_ends_the_duty_as_before() {
    // Review point 2: inside the phase the behaviour stays: the command goes out,
    // the manual bit isn't set again, done ends the phase.
    let s = Scratch::new("taken-inside");
    let rig = r_rig(&s, r_chip());
    let (_board, mut dev) = rig.device();
    dev.set_fan("header16", FanSet::Duty(50.0)).unwrap();
    rig.clock.advance(Duration::from_secs(1));
    rig.chip(0, |c| c.engine.on_open = Some((0x80F, 0x00)));
    rig.take();
    let e = dev.set_fan("header16", FanSet::Duty(80.0)).unwrap_err();
    assert!(e.to_string().contains("took this header back"), "{e}");
    assert_eq!(
        ec_data_writes(&rig.take(), BASE),
        [(0xA01, 0x80), (0x265, 0xCC), (0xA01, 0x40)]
    );
    assert_eq!(rig.chip(0, |c| c.hm[&0x80F]), 0x00);
    assert_eq!(rig.records().len(), 1);
}

#[test]
fn a_silent_fan_engine_stays_silent_for_a_reopened_board_until_a_sleep() {
    // Review point 3: the engine's silence is kept for the session, not per board.
    let s = Scratch::new("silent-session");
    let mut chip = r_chip();
    chip.engine.opens = false;
    let rig = r_rig(&s, chip);
    let mut board = rig.open();
    board.refresh(0, Duration::ZERO);
    assert!(board.take_over(0, 1, 0x66, 0x4D).is_err());
    assert!(board.chips[0].engine_note.is_some());
    // Nothing was written and no header is held: nobody needs telling.
    assert!(board.attention.is_empty(), "{:?}", board.attention);
    // A re-scan opens a fresh board, and a wake would reopen it in place: both
    // keep the note, and nothing is sent.
    let mut again = rig.open();
    again.reopen();
    let note = again.chips[0].engine_note.clone().expect("kept");
    assert!(note.contains("didn't answer Candela's request"), "{note}");
    again.refresh(0, Duration::ZERO);
    rig.take();
    let e = again.take_over(0, 1, 0x66, 0x4D).unwrap_err();
    assert_eq!(e.to_string(), note);
    assert!(ec_data_writes(&rig.take(), BASE).is_empty());
    // A sleep: the rounds pause, and the firmware starts its engine again.
    rig.clock.advance(Duration::from_secs(11));
    rig.chip(0, |c| {
        c.engine.opens = true;
        c.hm.insert(0xA01, 0x00);
    });
    again.reopen();
    assert_eq!(again.chips[0].engine_note, None);
    again.refresh(0, Duration::ZERO);
    let r = again.take_over(0, 1, 0x66, 0x4D).unwrap();
    assert_eq!(r.read_back, None);
}

#[test]
fn a_pause_in_the_rounds_ends_the_silence_on_a_board_kept_open() {
    // Review point 3: the same board, read again after a pause longer than 10 s.
    let s = Scratch::new("silent-pause");
    let mut chip = r_chip();
    chip.engine.opens = false;
    let rig = r_rig(&s, chip);
    let mut board = rig.open();
    board.refresh(0, Duration::ZERO);
    assert!(board.take_over(0, 1, 0x66, 0x4D).is_err());
    rig.clock.advance(Duration::from_secs(5));
    board.refresh(0, Duration::ZERO);
    assert!(board.chips[0].engine_note.is_some(), "rounds a second apart keep it");
    rig.clock.advance(Duration::from_secs(11));
    rig.chip(0, |c| {
        c.engine.opens = true;
        c.hm.insert(0xA01, 0x00);
    });
    board.refresh(0, Duration::ZERO);
    assert_eq!(board.chips[0].engine_note, None);
}

const SILENT_HELD: &str = "The board's fan engine stopped answering: CPU Fan and System Fan 1 stay at their last speed. Put the PC to sleep and wake it, or restart it, to give them back to the board.";

#[test]
fn an_engine_silent_while_headers_are_held_is_told_once_naming_them() {
    // Review point 4.
    let s = Scratch::new("silent-held");
    let rig = r_rig(&s, r_chip());
    let (board, mut dev) = rig.device();
    dev.set_fan("header1", FanSet::Duty(50.0)).unwrap();
    dev.set_fan("header16", FanSet::Duty(50.0)).unwrap();
    rig.clock.advance(Duration::from_secs(1));
    dev.fan_readings();
    rig.chip(0, |c| c.engine.opens = false);
    assert!(dev.set_fan("header16", FanSet::Duty(80.0)).is_err());
    // Rounds and new duties go on: refused at once, nothing sent, told once.
    for d in [60.0, 70.0, 90.0] {
        rig.clock.advance(Duration::from_secs(1));
        rig.take();
        let e = dev.set_fan("header1", FanSet::Duty(d)).unwrap_err();
        assert!(matches!(e, DeviceError::Unsupported(_)), "{e:?}");
        dev.fan_readings();
        assert!(ec_data_writes(&rig.take(), BASE).is_empty());
    }
    let told = |texts: &[String]| texts.iter().filter(|t| t.contains("stopped answering:")).cloned().collect::<Vec<_>>();
    assert_eq!(told(&lock(&board).attention), [SILENT_HELD]);
    assert_eq!(told(&dev.capabilities().notes), [SILENT_HELD]);
    // Each header's refusal is one line of the device's notes, however many rounds.
    let refused = dev.capabilities().notes.iter().filter(|n| n.contains("its speed couldn't be set")).count();
    assert!(refused <= 2, "{refused}");
    // A re-scan's fresh board shows it again (the session keeps it).
    drop((board, dev));
    let again = rig.open();
    assert_eq!(told(&again.attention), [SILENT_HELD]);
}

#[test]
fn after_the_engine_stops_answering_each_hand_back_is_tried_once() {
    // Review point 10: at a stop or a sleep the service hands every header back;
    // a pending request no program finishes holds each try at step 2 for 1 s,
    // and 7.5's 10 s of retries would hold the stop for 10 s per header.
    let s = Scratch::new("silent-stop");
    let rig = r_rig(&s, r_chip());
    let (board, mut dev) = rig.device();
    for h in ["header1", "header2", "header16"] {
        dev.set_fan(h, FanSet::Duty(70.0)).unwrap();
    }
    rig.chip(0, |c| {
        c.hm.insert(0xA01, 0x80);
        c.engine.opens = false;
    });
    rig.take();
    let started = rig.clock.now();
    for h in ["header1", "header2", "header16"] {
        let e = dev.set_fan(h, FanSet::Hardware).unwrap_err();
        assert!(e.to_string().contains("full speed couldn't be set either"), "{e}");
    }
    let j = rig.take();
    let holds = j.iter().filter(|l| l.starts_with("lock")).count();
    assert_eq!(holds, 3, "one try per header");
    assert!(!j.iter().any(|l| l == "sleep 1000ms"), "no retry");
    assert!(ec_data_writes(&j, BASE).is_empty(), "the request stays Candela's last write");
    assert!(rig.clock.now().duration_since(started) < Duration::from_secs(4));
    assert_eq!(rig.records().len(), 3, "kept for the next start's rescue");
    let told: Vec<String> = lock(&board)
        .attention
        .iter()
        .filter(|t| t.contains("stopped answering:"))
        .cloned()
        .collect();
    assert_eq!(
        told,
        ["The board's fan engine stopped answering: CPU Fan, Pump Fan and System Fan 1 stay at their last speed. Put the PC to sleep and wake it, or restart it, to give them back to the board."]
    );
}

/// System Fan 1 taken over at 50 %, a reading round a second later; then the
/// fan engine stops answering done.
fn taken_then_no_answer(name: &str) -> (Scratch, Rig, Arc<Mutex<super::super::board::Board>>, BoardFans) {
    let s = Scratch::new(name);
    let rig = r_rig(&s, r_chip());
    let (board, mut dev) = rig.device();
    dev.set_fan("header16", FanSet::Duty(50.0)).unwrap();
    rig.clock.advance(Duration::from_secs(1));
    dev.fan_readings();
    rig.chip(0, |c| c.engine.answers = false);
    rig.take();
    (s, rig, board, dev)
}

/// After no answer to done: the hand-back was tried once, full speed wasn't sent,
/// the record stays for the next start's rescue and the user was told once.
fn kept_after_no_answer(rig: &Rig, board: &Mutex<super::super::board::Board>, text: &str) {
    assert!(text.contains("full speed couldn't be set either"), "{text}");
    assert_eq!(rig.records().len(), 1);
    let told: Vec<String> = lock(board)
        .attention
        .iter()
        .filter(|t| t.contains("stopped answering:"))
        .cloned()
        .collect();
    assert_eq!(
        told,
        ["The board's fan engine stopped answering: System Fan 1 stay at their last speed. Put the PC to sleep and wake it, or restart it, to give them back to the board."]
    );
}

#[test]
fn no_answer_to_a_take_overs_done_keeps_the_record_and_tells_the_user() {
    let s = Scratch::new("no-answer-take");
    let mut chip = r_chip();
    chip.engine.answers = false;
    let rig = r_rig(&s, chip);
    let (board, mut dev) = rig.device();
    rig.take();
    let e = dev.set_fan("header16", FanSet::Duty(50.0)).unwrap_err().to_string();
    assert!(e.contains("didn't confirm the change within 1 s"), "{e}");
    kept_after_no_answer(&rig, &board, &e);
    // The take-over and one hand-back, in the phase it left open (question 50).
    let j = rig.take();
    assert_eq!(count(&j, (0xA01, 0x80)), 1);
    assert_eq!(count(&j, (0x265, 0x99)), 1, "one hand-back");
}

#[test]
fn no_answer_to_a_new_dutys_done_keeps_the_record_and_tells_the_user() {
    let (_s, rig, board, mut dev) = taken_then_no_answer("no-answer-duty");
    let e = dev.set_fan("header16", FanSet::Duty(80.0)).unwrap_err().to_string();
    assert!(e.contains("didn't confirm the change within 1 s"), "{e}");
    kept_after_no_answer(&rig, &board, &e);
    let j = rig.take();
    assert_eq!(count(&j, (0x265, 0xCC)), 1);
    assert_eq!(count(&j, (0x265, 0x99)), 1, "one hand-back");
}

#[test]
fn no_answer_to_a_hand_backs_done_keeps_the_record_and_tells_the_user() {
    let (_s, rig, board, mut dev) = taken_then_no_answer("no-answer-back");
    let e = dev.set_fan("header16", FanSet::Hardware).unwrap_err().to_string();
    assert!(e.contains("didn't confirm the change within 1 s"), "{e}");
    kept_after_no_answer(&rig, &board, &e);
    let j = rig.take();
    assert_eq!(j.iter().filter(|l| l.starts_with("lock")).count(), 1, "tried once");
    // Nothing more goes to the header afterwards.
    rig.clock.advance(Duration::from_secs(1));
    assert!(dev.set_fan("header16", FanSet::Duty(60.0)).is_err());
    assert!(ec_data_writes(&rig.take(), BASE).is_empty());
}

#[test]
fn a_rejected_hand_back_is_tried_again_and_ends_at_full_speed_if_it_stays_rejected() {
    // Rejected three times, then accepted at the next try (7.5's retries).
    let s = Scratch::new("back-rejected");
    let rig = r_rig(&s, r_chip());
    let (_board, mut dev) = rig.device();
    dev.set_fan("header16", FanSet::Duty(50.0)).unwrap();
    rig.chip(0, |c| c.engine.rejects = 3);
    rig.take();
    dev.set_fan("header16", FanSet::Hardware).unwrap();
    let j = rig.take();
    assert_eq!(count(&j, (0xA01, 0x80)), 4);
    assert!(j.iter().any(|l| l == "sleep 1000ms"), "a second try");
    assert_eq!(rig.chip(0, |c| (c.hm[&0x80F], c.hm[&0x265])), (0x00, 0x99));
    assert!(rig.records().is_empty());
    // Rejected for good: 10 s of tries, then full speed, rejected too.
    let s = Scratch::new("back-rejected-always");
    let rig = r_rig(&s, r_chip());
    let (_board, mut dev) = rig.device();
    dev.set_fan("header16", FanSet::Duty(50.0)).unwrap();
    rig.chip(0, |c| c.engine.rejects = u32::MAX);
    let e = dev.set_fan("header16", FanSet::Hardware).unwrap_err().to_string();
    assert!(e.contains("the board refused manual control of this header"), "{e}");
    assert!(e.contains("full speed couldn't be set either"), "{e}");
    assert_eq!(rig.records().len(), 1);
}

#[test]
fn the_crash_recovery_sets_full_speed_when_an_ec_hand_back_doesnt_hold() {
    // 7.5's failure path in the rescue: the manual bit doesn't read back clear
    // for 10 s of tries, so manual 255 goes out (a transaction), read back.
    let s = Scratch::new("crash-ec-full");
    let mut chip = r_chip();
    chip.hm.insert(0x80F, 0x80);
    chip.hm.insert(0x265, 0x80);
    chip.ignores.push(0x80F);
    let rig = r_rig(&s, chip);
    RecordFile::new(rig.records.clone())
        .put(Record {
            chip: "NCT6687D-R".into(),
            id: 0xD592,
            base: BASE,
            header: 16,
            saved: Saved::Ec {
                map: EcMap::R,
                channel: 15,
                manual: false,
                command: 0x99,
                customer: 0x020D,
            },
            bios: true,
            lowest: 0,
            device: None,
            slot: Some(0),
            board: Some(x870()),
        })
        .unwrap();
    let board = rig.open();
    assert_eq!(board.attention.len(), 1, "{:?}", board.attention);
    assert!(board.attention[0].contains("it now runs at full speed"), "{}", board.attention[0]);
    let writes = ec_data_writes(&rig.take(), BASE);
    assert_eq!(writes[writes.len() - 4..], [(0xA01, 0x80), (0x265, 0xFF), (0x80F, 0x80), (0xA01, 0x40)]);
    assert!(count_of(&writes, (0x265, 0x99)) > 1, "the hand-back was tried again");
    assert_eq!(rig.chip(0, |c| c.hm[&0x265]), 0xFF);
    assert_eq!(rig.records().len(), 1, "kept for the next start");
}

fn count_of(writes: &[(u16, u8)], w: (u16, u8)) -> usize {
    writes.iter().filter(|x| **x == w).count()
}

/// System Fan 1 and the CPU Fan taken over; then a new CPU Fan duty finds no
/// phase (the request stays set), so the fan engine's note is set for the session.
fn noted(name: &str) -> (Scratch, Rig, Arc<Mutex<super::super::board::Board>>, BoardFans) {
    let s = Scratch::new(name);
    let rig = r_rig(&s, r_chip());
    let (board, mut dev) = rig.device();
    dev.set_fan("header16", FanSet::Duty(50.0)).unwrap();
    dev.set_fan("header1", FanSet::Duty(50.0)).unwrap();
    rig.clock.advance(Duration::from_secs(1));
    dev.fan_readings();
    rig.chip(0, |c| c.engine.opens = false);
    assert!(dev.set_fan("header1", FanSet::Duty(80.0)).is_err());
    assert!(lock(&board).chips[0].engine_note.is_some());
    (s, rig, board, dev)
}

#[test]
fn with_the_engine_noted_a_busy_mutex_is_still_waited_for_10_s() {
    // Second review, point 2: only a try's own silent-engine error ends the
    // retries early.
    let (_s, rig, _board, mut dev) = noted("noted-busy");
    rig.take();
    rig.mutex.set_outcome(None);
    let e = dev.set_fan("header16", FanSet::Hardware).unwrap_err().to_string();
    let j = rig.take();
    // 11 tries a second apart; full speed isn't sent to a silent engine.
    assert_eq!(j.iter().filter(|l| l.starts_with("lock timed out")).count(), 11);
    assert_eq!(j.iter().filter(|l| *l == "sleep 1000ms").count(), 10);
    assert!(e.contains("full speed couldn't be set either"), "{e}");
    assert_eq!(rig.records().len(), 2);
}

#[test]
fn with_the_engine_noted_a_rejected_hand_back_is_tried_again() {
    // Second review, point 2: the firmware answers again (it finished the pending
    // request) but rejects the first try; the second goes through.
    let (_s, rig, _board, mut dev) = noted("noted-rejected");
    rig.chip(0, |c| {
        c.engine.opens = true;
        c.hm.insert(0xA01, 0x00);
        c.engine.rejects = 3;
    });
    rig.take();
    dev.set_fan("header16", FanSet::Hardware).unwrap();
    let j = rig.take();
    assert_eq!(count(&j, (0xA01, 0x80)), 4);
    assert_eq!(j.iter().filter(|l| *l == "sleep 1000ms").count(), 1);
    assert_eq!(rig.chip(0, |c| (c.hm[&0x80F], c.hm[&0x265])), (0x00, 0x99));
    assert_eq!(rig.records().len(), 1, "only the CPU Fan's");
}

/// System Fan 1 taken over at 50 %, a second later a new duty of 80 % (0xCC)
/// whose accepted change the firmware follows with `after`.
fn new_duty_then(name: &str, after: &[(u16, u8)]) -> (Scratch, Rig, Arc<Mutex<super::super::board::Board>>, String) {
    let s = Scratch::new(name);
    let rig = r_rig(&s, r_chip());
    let (board, mut dev) = rig.device();
    dev.set_fan("header16", FanSet::Duty(50.0)).unwrap();
    rig.clock.advance(Duration::from_secs(1));
    dev.fan_readings();
    rig.chip(0, |c| c.engine.on_done = after.to_vec());
    rig.take();
    let e = dev.set_fan("header16", FanSet::Duty(80.0)).unwrap_err().to_string();
    // Later steps of the device send nothing more to the header.
    rig.clock.advance(Duration::from_secs(1));
    dev.fan_readings();
    let _ = dev.set_fan("header16", FanSet::Hardware);
    (s, rig, board, e)
}

#[test]
fn a_new_command_that_reads_back_different_is_handed_back_at_once() {
    // Second review, point 4 (the lead's decision): the bit still set, the
    // command another value right after Candela's accepted change.
    let (_s, rig, _board, e) = new_duty_then("duty-readback", &[(0x265, 0x40)]);
    assert!(e.contains("register 0x265 read 0x40 back after Candela wrote 0xCC"), "{e}");
    assert!(e.contains("handed it back"), "{e}");
    let writes = ec_data_writes(&rig.take(), BASE);
    assert_eq!(
        writes,
        [
            (0xA01, 0x80), (0x265, 0xCC), (0x80F, 0x80), (0xA01, 0x40),
            (0xA01, 0x80), (0x265, 0x99), (0x80F, 0x00), (0xA01, 0x40),
        ]
    );
    // The BIOS's bit and command; the record gone.
    assert_eq!(rig.chip(0, |c| (c.hm[&0x80F], c.hm[&0x265])), (0x00, 0x99));
    assert!(rig.records().is_empty());
}

#[test]
fn a_new_dutys_bit_read_back_clear_is_the_boards_and_candela_stands_down() {
    // Second review, point 4: the bit read back clear is the board's or another
    // program's choice (7.8): not handed back, the record kept.
    let (_s, rig, _board, e) = new_duty_then("duty-bit-clear", &[(0x80F, 0x00)]);
    assert!(e.contains("took this header back"), "{e}");
    assert_eq!(
        ec_data_writes(&rig.take(), BASE),
        [(0xA01, 0x80), (0x265, 0xCC), (0x80F, 0x80), (0xA01, 0x40)]
    );
    assert_eq!(rig.chip(0, |c| (c.hm[&0x80F], c.hm[&0x265])), (0x00, 0xCC));
    assert_eq!(rig.records().len(), 1);
}

#[test]
fn a_new_command_read_back_different_whose_hand_back_fails_keeps_the_record() {
    // Second review, point 4, with a request left pending after the change: the
    // hand-back meets a silent engine, is tried once, full speed isn't sent, the
    // record stays and the user is told once (as point 1 of the first review).
    let (_s, rig, board, e) =
        new_duty_then("duty-readback-silent", &[(0x265, 0x40), (0xA01, 0x80)]);
    assert!(e.contains("register 0x265 read 0x40 back"), "{e}");
    assert!(e.contains("full speed couldn't be set either"), "{e}");
    assert_eq!(
        ec_data_writes(&rig.take(), BASE),
        [(0xA01, 0x80), (0x265, 0xCC), (0x80F, 0x80), (0xA01, 0x40)]
    );
    assert_eq!(rig.chip(0, |c| (c.hm[&0x80F], c.hm[&0x265])), (0x80, 0x40));
    assert_eq!(rig.records().len(), 1);
    let told: Vec<String> = lock(&board)
        .attention
        .iter()
        .filter(|t| t.contains("stopped answering:"))
        .cloned()
        .collect();
    assert_eq!(
        told,
        ["The board's fan engine stopped answering: System Fan 1 stay at their last speed. Put the PC to sleep and wake it, or restart it, to give them back to the board."]
    );
}

#[test]
fn an_ec_port_error_before_step_4_leaves_no_record_and_nothing_armed() {
    // Second review, point 5: the first page selection of the transaction (step
    // 1's status read) fails after the record went to disk and the channel was
    // armed; nothing was written, so the record goes and the channel is disarmed.
    let baseline = {
        let s = Scratch::new("ec-before-write-0");
        let rig = r_rig(&s, r_chip());
        let (board, mut dev) = rig.device();
        lock(&board).refresh(0, Duration::ZERO);
        rig.take();
        dev.set_fan("header16", FanSet::Duty(50.0)).unwrap();
        let j = rig.take();
        let at = j.iter().position(|l| l == "records on disk").expect("saved");
        j[..at].iter().filter(|l| l.starts_with("pio_")).count()
    };
    let s = Scratch::new("ec-before-write");
    let rig = r_rig(&s, r_chip());
    let (board, mut dev) = rig.device();
    lock(&board).refresh(0, Duration::ZERO);
    rig.take();
    lock(&rig.bus).fail_in = Some(baseline);
    let e = dev.set_fan("header16", FanSet::Duty(50.0)).unwrap_err().to_string();
    assert!(e.contains("the LpcIO module failed"), "{e}");
    let j = rig.take();
    assert!(j.contains(&"pio_outb [A24] = failed".to_string()), "{j:?}");
    assert!(ec_data_writes(&j, BASE).is_empty());
    assert_eq!(rig.chip(0, |c| (c.hm.get(&0x80F).copied(), c.hm[&0x265])), (None, 0x99));
    assert!(rig.records().is_empty());
    assert!(!lock(&board).gate(0).is_armed(16));
    dev.set_fan("header16", FanSet::Hardware).unwrap();
    assert!(rig.take().iter().all(|l| !l.starts_with("lock")), "nothing sent");
}

#[test]
fn the_devices_details_mark_the_board_experimental_and_other_programs_headers() {
    let s = Scratch::new("details");
    let mut chip = r_chip();
    // System Fan 6 (channel 10) is present and another program has it manual.
    chip.hm.insert(0x1CA, 0x80);
    chip.hm.insert(0x80F, 0x04);
    let rig = r_rig(&s, chip);
    let (board, dev) = rig.device();
    let notes = dev.capabilities().notes;
    assert!(notes.iter().any(|n| n
        == "Fan control on this board is experimental. MSI Center's fan control and other fan programs must not run at the same time."));
    assert!(notes.iter().any(|n| n.starts_with("Experimental:")));
    let ids: Vec<String> = dev.fan_channels().into_iter().map(|c| c.name).collect();
    assert_eq!(ids, ["CPU Fan", "Pump Fan", "System Fan 6", "System Fan 1"]);
    // A reading round (the sensor source's) shows the manual bit.
    lock(&board).refresh(0, Duration::ZERO);
    let notes = dev.capabilities().notes;
    assert!(
        notes.iter().any(|n| n == "System Fan 6: set by another program"),
        "{notes:?}"
    );
}

// ---- The gate (section 11) ----

fn r_gate(map: Option<EcMap>) -> Gate {
    let chip = chips::on_board(chips::nuvoton(0xD5, 0x92).unwrap(), &x870());
    let mut g = Gate::new(0);
    g.begin_hold();
    g.identify(chip, false);
    g.set_window(BASE);
    g.set_ec_map(map);
    g
}

fn read(g: &mut Gate, a: u16, v: u8) {
    g.port(BASE + 4, (a >> 8) as u8).unwrap();
    g.port(BASE + 5, a as u8).unwrap();
    g.saw_port(BASE + 6, v);
    g.port(BASE + 4, 0xFF).unwrap();
}

/// Whether the data write goes out (the page selected first, if it can be).
fn try_write(g: &mut Gate, a: u16, v: u8) -> bool {
    if g.port(BASE + 4, (a >> 8) as u8).is_err() {
        return false;
    }
    g.port(BASE + 5, a as u8).unwrap();
    let ok = g.port(BASE + 6, v).is_ok();
    g.port(BASE + 4, 0xFF).unwrap();
    ok
}

fn write(g: &mut Gate, a: u16, v: u8) {
    assert!(try_write(g, a, v), "0x{a:03X} <- 0x{v:02X}");
}

/// Every EC data write (address, value) the gate takes from its present state.
fn allowed(g: &Gate) -> BTreeSet<(u16, u8)> {
    let mut out = BTreeSet::new();
    for page in EC_PAGES {
        let mut gp = g.clone();
        gp.port(BASE + 4, page).unwrap();
        for index in 0..=255u8 {
            let mut gi = gp.clone();
            gi.port(BASE + 5, index).unwrap();
            for value in 0..=255u8 {
                if gi.clone().port(BASE + 6, value).is_ok() {
                    out.insert((u16::from(page) << 8 | u16::from(index), value));
                }
            }
        }
    }
    out
}

fn arm(g: &mut Gate, channel: u8, saved_manual: bool, saved_command: u8, lowest: u8) {
    g.arm_ec(Armed::Ec {
        channel,
        saved_manual,
        saved_command,
        lowest,
    })
    .unwrap();
}

/// An R board's gate with `channel` armed, inside an open phase Candela opened.
fn gate_in_phase(channel: u8, saved_manual: bool, saved_command: u8, lowest: u8) -> Gate {
    let mut g = r_gate(Some(EcMap::R));
    read(&mut g, ec::presence_of(EcMap::R, channel).unwrap(), 0x80);
    arm(&mut g, channel, saved_manual, saved_command, lowest);
    read(&mut g, 0xCF8, 0x60);
    read(&mut g, 0xA01, 0x00);
    write(&mut g, 0xA01, 0x80);
    read(&mut g, 0xCF8, 0x08);
    g
}

#[test]
fn the_gate_takes_w2s_writes_one_at_a_time_and_nothing_else() {
    let set = |v: &[(u16, u8)]| v.iter().copied().collect::<BTreeSet<_>>();
    let mut g = r_gate(Some(EcMap::R));
    read(&mut g, 0x1D0, 0x80);
    assert!(allowed(&g).is_empty(), "nothing handed over");
    arm(&mut g, 0, false, 0x99, 0x4D);
    read(&mut g, 0xA00, 0x00);
    read(&mut g, 0xA28, 0x99);
    assert!(allowed(&g).is_empty(), "no status read yet");
    read(&mut g, 0xCF8, 0x60);
    read(&mut g, 0xCF8, 0x60);
    read(&mut g, 0xA01, 0x00);
    read(&mut g, 0xA01, 0x00);
    assert_eq!(allowed(&g), set(&[(0xA01, 0x80)]), "the request alone");
    write(&mut g, 0xA01, 0x80);
    assert!(allowed(&g).is_empty());
    read(&mut g, 0xCF8, 0x08);
    let commands: BTreeSet<_> = (0x4Du8..=0xFF).map(|v| (0xA28, v)).collect();
    assert_eq!(allowed(&g), commands, "one command, at or above the lowest");
    write(&mut g, 0xA28, 0x66);
    assert!(allowed(&g).is_empty(), "one command per phase");
    read(&mut g, 0xA00, 0x00);
    assert_eq!(
        allowed(&g),
        set(&[(0xA00, 0x01), (0xA00, 0x00)]),
        "its own bit set, or as saved, every other bit as read"
    );
    write(&mut g, 0xA00, 0x01);
    assert!(allowed(&g).is_empty());
    read(&mut g, 0xCF8, 0x08);
    assert!(allowed(&g).is_empty());
    read(&mut g, 0xA01, 0x00);
    assert_eq!(allowed(&g), set(&[(0xA01, 0x40)]), "done alone");
    write(&mut g, 0xA01, 0x40);
    read(&mut g, 0xCF8, 0x60);
    read(&mut g, 0xA00, 0x01);
    read(&mut g, 0xA28, 0x66);
    assert!(allowed(&g).is_empty());
}

#[test]
fn the_gate_takes_done_only_after_this_phases_command() {
    // Review point 6.
    let mut g = gate_in_phase(0, false, 0x99, 0x4D);
    read(&mut g, 0xA01, 0x00);
    assert!(!try_write(&mut g, 0xA01, 0x40), "done with no command in this phase");
    write(&mut g, 0xA28, 0x66);
    read(&mut g, 0xCF8, 0x08);
    read(&mut g, 0xA01, 0x00);
    write(&mut g, 0xA01, 0x40);
    // The next phase starts without a command again.
    read(&mut g, 0xCF8, 0x60);
    read(&mut g, 0xA01, 0x00);
    write(&mut g, 0xA01, 0x80);
    read(&mut g, 0xCF8, 0x08);
    read(&mut g, 0xA01, 0x00);
    assert!(!try_write(&mut g, 0xA01, 0x40), "done with the last phase's command only");
}

#[test]
fn the_gate_takes_one_manual_register_write_per_phase() {
    // Review point 6.
    let mut g = gate_in_phase(0, false, 0x99, 0x4D);
    write(&mut g, 0xA28, 0x66);
    read(&mut g, 0xA00, 0x00);
    write(&mut g, 0xA00, 0x01);
    for v in [0x01, 0x00] {
        read(&mut g, 0xA00, 0x01);
        assert!(!try_write(&mut g, 0xA00, v), "a second write, 0x{v:02X}");
    }
    read(&mut g, 0xCF8, 0x08);
    read(&mut g, 0xA01, 0x00);
    write(&mut g, 0xA01, 0x40);
}

#[test]
fn the_gate_refuses_section_11s_rows_on_the_ec_layout() {
    // Inside an open phase with channel 0 handed over.
    let g = gate_in_phase(0, false, 0x99, 0x4D);
    for (a, v) in [
        (0x180u16, 0x80u8), // monitoring start
        (0x1BB, 0x61),      // voltage sources 0x1BB to 0x1BF
        (0x1BF, 0x65),
        (0xCF8, 0x60), // the status
        (0xA08, 0x00), // curve mode
        (0x240, 0x00),
        (0xB00, 0x20), // a curve block
        (0xC70, 0x80), // nct6687d's "command" of System Fan 1: a curve point
        (0x910, 0x00), // a curve's temperature source
        (0x81A, 0x05), // a step time
        (0x8E9, 0x80), // System Fan 7's command
        (0xA2A, 0x80), // Chipset Fan's command
        (0x265, 0x80), // a channel not handed over
    ] {
        assert!(!try_write(&mut g.clone(), a, v), "0x{a:03X} <- 0x{v:02X}");
    }
    // Page 4 (the firmware's SMBus controller) and the curves' pages can't even be
    // selected; configuration register 0x30 stays as it is.
    for page in [0x04u8, 0x09, 0x0B] {
        assert!(g.clone().port(BASE + 4, page).is_err(), "page {page:02X}");
    }
    assert!(g.clone().config(0x30, 0x01).is_err());
    // Another bit of the manual-mode register.
    let mut m = g.clone();
    write(&mut m, 0xA28, 0x66);
    read(&mut m, 0xA00, 0x00);
    for v in [0x03u8, 0x04, 0xFF, 0x02] {
        assert!(!try_write(&mut m.clone(), 0xA00, v), "0xA00 <- 0x{v:02X}");
    }
    // 0xA01 cleared, as a whole byte, or outside a transaction.
    let mut r = r_gate(Some(EcMap::R));
    read(&mut r, 0x1D0, 0x80);
    arm(&mut r, 0, false, 0x99, 0x4D);
    read(&mut r, 0xCF8, 0x60);
    read(&mut r, 0xA01, 0x80);
    assert!(allowed(&r).is_empty(), "a request left set is never withdrawn");
    read(&mut r, 0xA01, 0x04);
    assert_eq!(
        allowed(&r),
        BTreeSet::from([(0xA01, 0x84)]),
        "not 0x80 as a whole byte"
    );
    let mut none = r_gate(Some(EcMap::R));
    read(&mut none, 0xCF8, 0x60);
    read(&mut none, 0xA01, 0x00);
    assert!(allowed(&none).is_empty(), "no channel handed over: no transaction");
    // At most three requests in one step.
    let mut three = gate_in_phase(0, false, 0x99, 0x4D);
    for _ in 0..2 {
        read(&mut three, 0xCF8, 0x60);
        read(&mut three, 0xA01, 0x00);
        write(&mut three, 0xA01, 0x80);
    }
    read(&mut three, 0xCF8, 0x60);
    read(&mut three, 0xA01, 0x00);
    assert!(allowed(&three).is_empty());
    // Channels the map doesn't drive, channels not read present, boards outside
    // question 47: never armed.
    let mut c = r_gate(Some(EcMap::R));
    for (reg, channel) in [(0x1D2u16, 2u8), (0x1D3, 3), (0x1C9, 9)] {
        read(&mut c, reg, 0x80);
        assert!(
            c.arm_ec(Armed::Ec {
                channel,
                saved_manual: false,
                saved_command: 0x99,
                lowest: 0
            })
            .is_err(),
            "channel {channel}"
        );
    }
    let mut absent = r_gate(Some(EcMap::R));
    read(&mut absent, 0x1CF, 0x00);
    assert!(absent
        .arm_ec(Armed::Ec {
            channel: 15,
            saved_manual: false,
            saved_command: 0x99,
            lowest: 0
        })
        .is_err());
    let mut outside = r_gate(None);
    read(&mut outside, 0x1D0, 0x80);
    assert!(outside
        .arm_ec(Armed::Ec {
            channel: 0,
            saved_manual: false,
            saved_command: 0x99,
            lowest: 0
        })
        .is_err());
    read(&mut outside, 0xCF8, 0x60);
    read(&mut outside, 0xA01, 0x00);
    assert!(allowed(&outside).is_empty());
}

#[test]
fn a_saved_command_below_the_floor_goes_out_only_with_the_saved_bit() {
    // A pump whose BIOS command (0x40) is below its floor: the hand-back may write
    // it, and then only the saved (clear) bit, before done.
    let mut g = gate_in_phase(1, false, 0x40, 0x80);
    write(&mut g, 0xA29, 0x40);
    read(&mut g, 0xA00, 0x02);
    assert_eq!(allowed(&g), BTreeSet::from([(0xA00, 0x00)]));
    // Without the bit, done doesn't go out.
    let mut skip = g.clone();
    read(&mut skip, 0xCF8, 0x08);
    read(&mut skip, 0xA01, 0x00);
    assert!(allowed(&skip).is_empty());
    write(&mut g, 0xA00, 0x00);
    read(&mut g, 0xCF8, 0x08);
    read(&mut g, 0xA01, 0x00);
    assert_eq!(allowed(&g), BTreeSet::from([(0xA01, 0x40)]));
}
