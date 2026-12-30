//! Section 13's golden packets, byte for byte. Where Candela sends more than a
//! table shows, the test says so and the extra lines are spelled out:
//!
//! - G1: the id is read as a word without a key, as G2, G7 and 7.1 step 2.1 do
//!   (G1's table reads a byte; open question 13); the pin configuration of 10.2
//!   is read in step 4 (7.1 step 3), which G1 leaves out (open question 28).
//! - G9, G10: the bank check of 3.3 comes first (open question 27), and every
//!   index write is followed by its echo, as G9's note says.
//! - G5, G6, G9, G10: every mode, control and duty write is followed by its
//!   register selected again (bank and index) and read back, inside the same hold
//!   (open question 42; the tables don't show these reads).
//! - G10: the IT8689E's register 0x13 isn't read at the hand-back, because Candela
//!   never writes it on that chip (the lead's decision on open question 40); G10's
//!   steps 5 and 6 read it only to find that nothing needs writing.
//! - The 1 ms between the two base reads shows as `sleep 1ms`.

use super::super::chips;
use super::super::control;
use super::super::records::Saved;
use super::super::regs::{self, nct};
use super::{Family, Rig, Scratch, SioChip, hold, lines};

fn nct6799() -> SioChip {
    SioChip::nuvoton(0xD802, 0x290)
}

fn it8689() -> SioChip {
    let mut c = SioChip::ite(0x8689, 0xA40);
    c.hm.insert(0x06, 0x00);
    c
}

#[test]
fn g1_detects_a_nct6799d_at_0x2e() {
    let s = Scratch::new("g1");
    let rig = Rig::new(&s, Some(nct6799()), None);
    let board = rig.open();
    assert_eq!(board.chips.len(), 1);
    assert_eq!(board.chips[0].found.chip.name, "NCT6799D");
    let j = rig.take();
    let expected = lines(
        "
        select_slot [0]
        superio_inw [20] = [FFFF]
        pio_outb [2E, 87]
        pio_outb [2E, 87]
        superio_inb [20] = [D8]
        superio_inb [21] = [02]
        superio_outb [07, 0B]
        superio_inb [30] = [01]
        superio_inw [60] = [290]
        sleep 1ms
        superio_inw [60] = [290]
        superio_inb [28] = [00]
        superio_inb [1A] = [00]
        superio_inb [1B] = [00]
        superio_inb [1C] = [00]
        superio_inb [1D] = [00]
        superio_inb [2A] = [00]
        superio_inb [2B] = [00]
        superio_inb [2D] = [00]
        superio_inb [2F] = [00]
        superio_inb [E6] = [00]
        superio_outb [07, 12]
        superio_inb [E0] = [00]
        superio_inb [EB] = [00]
        superio_inb [ED] = [00]
        superio_outb [07, 0B]
        find_bars
        superio_outb [07, 0B]
        pio_outb [2E, AA]
        ",
    );
    assert_eq!(hold(&j, 0), expected);
    // Step 3: the identity check outside configuration mode is G3.
    assert_eq!(
        hold(&j, 1),
        lines(
            "
            pio_outb [295, 4E]
            pio_outb [296, 80]
            pio_outb [295, 4F]
            pio_inb [296] = [5C]
            pio_outb [295, 4E]
            pio_outb [296, 00]
            pio_outb [295, 4F]
            pio_inb [296] = [A3]
            "
        )
    );
}

#[test]
fn g2_detects_an_it87952e_already_unlocked_and_never_locks_it() {
    let s = Scratch::new("g2");
    let mut chip = SioChip::ite(0x8695, 0xA60);
    chip.always_unlocked = true;
    let rig = Rig::new(&s, None, Some(chip));
    let board = rig.open();
    assert_eq!(board.chips[0].found.chip.name, "IT87952E");
    assert!(board.chips[0].found.found_unlocked);
    let j = rig.take();
    // Hold 0 is slot 0 (nothing there); hold 1 is slot 1.
    assert_eq!(
        hold(&j, 1),
        lines(
            "
            select_slot [1]
            superio_inw [20] = [8695]
            superio_inb [22] = [01]
            superio_outb [07, 04]
            superio_inb [30] = [01]
            superio_inw [60] = [A60]
            sleep 1ms
            superio_inw [60] = [A60]
            find_bars
            superio_outb [07, 04]
            "
        )
    );
    assert!(rig.chip(1, |c| c.always_unlocked && c.selected == 0x04));
}

#[test]
fn g2_the_bridge_at_0x4e_stops_the_slot() {
    let s = Scratch::new("g2b");
    let mut chip = SioChip::ite(0x8883, 0xA60);
    chip.always_unlocked = true;
    let rig = Rig::new(&s, None, Some(chip));
    let board = rig.open();
    assert!(board.chips.is_empty());
    assert!(
        board.notes.iter().any(|n| n.contains("IT8883 bridge")),
        "{:?}",
        board.notes
    );
    let j = rig.take();
    assert_eq!(
        hold(&j, 1),
        lines(
            "
            select_slot [1]
            superio_inw [20] = [8883]
            "
        )
    );
    // Nothing more goes to slot 1.
    assert!(
        !j.iter()
            .skip_while(|l| *l != "select_slot [1]")
            .any(|l| l.contains("outb"))
    );
}

#[test]
fn g3_reads_the_nuvoton_vendor_id() {
    let s = Scratch::new("g3");
    let rig = Rig::new(&s, Some(nct6799()), None);
    let mut board = rig.open();
    rig.take();
    let v = board.hold(0, |io| regs::nct_vendor(io, 0x290)).unwrap();
    assert_eq!(v, 0x5CA3);
    assert_eq!(
        hold(&rig.take(), 0),
        lines(
            "
            pio_outb [295, 4E]
            pio_outb [296, 80]
            pio_outb [295, 4F]
            pio_inb [296] = [5C]
            pio_outb [295, 4E]
            pio_outb [296, 00]
            pio_outb [295, 4F]
            pio_inb [296] = [A3]
            "
        )
    );
}

#[test]
fn g4_reads_fan_2_and_its_counts() {
    let s = Scratch::new("g4");
    let mut chip = nct6799();
    chip.hm.insert(0x4C2, 0x04);
    chip.hm.insert(0x4C3, 0xB3);
    let rig = Rig::new(&s, Some(chip), None);
    let mut board = rig.open();
    rig.take();
    let (hi, lo) = board
        .hold(0, |io| {
            Ok((
                regs::nct_read(io, 0x290, 0x4C2)?,
                regs::nct_read(io, 0x290, 0x4C3)?,
            ))
        })
        .unwrap();
    assert_eq!(regs::nct_speed(hi, lo), Some(1203));
    assert_eq!(
        hold(&rig.take(), 0),
        lines(
            "
            pio_outb [295, 4E]
            pio_outb [296, 04]
            pio_outb [295, C2]
            pio_inb [296] = [04]
            pio_outb [295, 4E]
            pio_outb [296, 04]
            pio_outb [295, C3]
            pio_inb [296] = [B3]
            "
        )
    );
    assert_eq!(regs::nct_count(0x23, 0x02), Some(1203));
    assert_eq!(regs::nct_count(0xFF, 0x1F), Some(0));
    assert_eq!(regs::nct_count(0x00, 0x14), None);
    // 0xFFFF in the speed registers: the counts are read instead.
    assert_eq!(regs::nct_speed(0xFF, 0xFF), None);
    assert_eq!(regs::nct_speed(0, 0), Some(0));
}

fn g5_lines() -> Vec<String> {
    lines(
        "
        pio_outb [295, 4E]
        pio_outb [296, 02]
        pio_outb [295, 02]
        pio_inb [296] = [42]
        pio_outb [295, 09]
        pio_inb [296] = [66]
        records on disk
        pio_outb [295, 4E]
        pio_outb [296, 02]
        pio_outb [295, 02]
        pio_outb [296, 02]
        pio_outb [295, 4E]
        pio_outb [296, 02]
        pio_outb [295, 02]
        pio_inb [296] = [02]
        pio_outb [295, 09]
        pio_outb [296, 80]
        pio_outb [295, 4E]
        pio_outb [296, 02]
        pio_outb [295, 09]
        pio_inb [296] = [80]
        pio_outb [295, 4E]
        pio_outb [296, 00]
        pio_outb [295, 03]
        pio_inb [296] = [80]
        ",
    )
}

#[test]
fn g5_takes_over_nuvoton_header_2_at_50_percent() {
    let s = Scratch::new("g5");
    let rig = Rig::new(&s, Some(nct6799()), None);
    let mut board = rig.open();
    rig.take();
    let r = board.take_over(0, 2, regs::duty_byte(50.0), 0).unwrap();
    assert!(r.bios);
    assert_eq!(r.now, Some(0x80));
    assert_eq!(hold(&rig.take(), 0), g5_lines());
    let rec = &rig.records()[0];
    assert_eq!(
        (rec.chip.as_str(), rec.id, rec.base, rec.header),
        ("NCT6799D", 0xD802, 0x290, 2)
    );
    assert_eq!(
        rec.saved,
        Saved::Nuvoton {
            mode: 0x42,
            duty: 0x66
        }
    );
}

#[test]
fn g6_hands_back_nuvoton_header_2() {
    let s = Scratch::new("g6");
    let rig = Rig::new(&s, Some(nct6799()), None);
    let mut board = rig.open();
    board.take_over(0, 2, 0x80, 0).unwrap();
    rig.take();
    board.hand_back(0, 2, true).unwrap();
    assert_eq!(
        hold(&rig.take(), 0),
        lines(
            "
            pio_outb [295, 4E]
            pio_outb [296, 02]
            pio_outb [295, 09]
            pio_outb [296, 66]
            pio_outb [295, 4E]
            pio_outb [296, 02]
            pio_outb [295, 09]
            pio_inb [296] = [66]
            pio_outb [295, 02]
            pio_outb [296, 42]
            pio_outb [295, 4E]
            pio_outb [296, 02]
            pio_outb [295, 02]
            pio_inb [296] = [42]
            "
        )
    );
    assert!(
        rig.records().is_empty(),
        "the record goes after a hand-back"
    );
    assert!(!rig.records.exists(), "an empty records file is removed");
    assert!(!board.gate(0).is_armed(2));
}

#[test]
fn g7_detects_an_it8689e_at_0x2e() {
    let s = Scratch::new("g7");
    let rig = Rig::new(&s, Some(it8689()), None);
    let board = rig.open();
    assert_eq!(board.chips[0].found.chip.name, "IT8689E");
    assert_eq!(board.chips[0].found.version, Some(1));
    assert_eq!(
        hold(&rig.take(), 0),
        lines(
            "
            select_slot [0]
            superio_inw [20] = [FFFF]
            pio_outb [2E, 87]
            pio_outb [2E, 87]
            superio_inb [20] = [FF]
            pio_outb [2E, AA]
            pio_outb [2E, 87]
            pio_outb [2E, 01]
            pio_outb [2E, 55]
            pio_outb [2E, 55]
            superio_inw [20] = [8689]
            superio_inb [22] = [01]
            superio_outb [07, 04]
            superio_inb [30] = [01]
            superio_inw [60] = [A40]
            sleep 1ms
            superio_inw [60] = [A40]
            find_bars
            superio_outb [07, 04]
            superio_outb [02, 02]
            "
        )
    );
    assert!(rig.chip(0, |c| !c.entered), "locked again");
}

#[test]
fn g8_reads_ite_fan_1() {
    let s = Scratch::new("g8");
    let mut chip = it8689();
    chip.hm.insert(0x0D, 0x1C);
    chip.hm.insert(0x18, 0x02);
    let rig = Rig::new(&s, Some(chip), None);
    let mut board = rig.open();
    rig.take();
    let parts = board.chips[0].found.chip.ite.unwrap();
    let (lo, hi) = board
        .hold(0, |io| {
            regs::ite_bank0(io, 0xA40, &parts)?;
            Ok((
                regs::ite_read(io, 0xA40, 0x0D, &parts)?,
                regs::ite_read(io, 0xA40, 0x18, &parts)?,
            ))
        })
        .unwrap();
    assert_eq!(regs::ite_rpm(hi, lo), Some(1250));
    assert_eq!(
        hold(&rig.take(), 0),
        lines(
            "
            pio_outb [A45, 06]
            pio_inb [A45] = [06]
            pio_inb [A46] = [00]
            pio_outb [A45, 0D]
            pio_inb [A45] = [0D]
            pio_inb [A46] = [1C]
            pio_outb [A45, 18]
            pio_inb [A45] = [18]
            pio_inb [A46] = [02]
            "
        )
    );
}

const BANK_CHECK: &str = "
    pio_outb [A45, 06]
    pio_inb [A45] = [06]
    pio_inb [A46] = [00]
";

#[test]
fn g9_takes_over_ite_output_1_at_50_percent() {
    let s = Scratch::new("g9");
    let rig = Rig::new(&s, Some(it8689()), None);
    let mut board = rig.open();
    rig.take();
    let r = board.take_over(0, 1, 0x80, 0).unwrap();
    assert_eq!(r.manual, Some(true));
    let mut expected = lines(BANK_CHECK);
    expected.extend(lines(
        "
        pio_outb [A45, 15]
        pio_inb [A45] = [15]
        pio_inb [A46] = [80]
        pio_outb [A45, 63]
        pio_inb [A45] = [63]
        pio_inb [A46] = [33]
        pio_outb [A45, 13]
        pio_inb [A45] = [13]
        pio_inb [A46] = [77]
        records on disk
        pio_outb [A45, 15]
        pio_inb [A45] = [15]
        pio_outb [A46, 00]
        pio_outb [A45, 15]
        pio_inb [A45] = [15]
        pio_inb [A46] = [00]
        pio_outb [A45, 63]
        pio_inb [A45] = [63]
        pio_outb [A46, 80]
        pio_outb [A45, 63]
        pio_inb [A45] = [63]
        pio_inb [A46] = [80]
        pio_outb [A45, 15]
        pio_inb [A45] = [15]
        pio_inb [A46] = [00]
        ",
    ));
    assert_eq!(hold(&rig.take(), 0), expected);
    assert_eq!(
        rig.records()[0].saved,
        Saved::Ite {
            control: 0x80,
            duty: 0x33,
            main_bit: Some(true)
        }
    );
}

#[test]
fn g9_sets_the_0x13_bit_when_it_is_clear() {
    // On a chip whose 0x13 Candela sets (the IT8628E; this test used the IT8689E,
    // whose 0x13 Candela no longer writes: open question 40, tested below).
    let s = Scratch::new("g9b");
    let mut chip = SioChip::ite(0x8628, 0xA40);
    chip.hm.insert(0x13, 0x76);
    let rig = Rig::new(&s, Some(chip), None);
    let mut board = rig.open();
    rig.take();
    board.take_over(0, 1, 0x80, 0).unwrap();
    let j = hold(&rig.take(), 0);
    let at = j.iter().position(|l| l == "records on disk").unwrap();
    assert_eq!(
        j[at + 1..at + 7].to_vec(),
        lines(
            "
            pio_outb [A45, 13]
            pio_inb [A45] = [13]
            pio_outb [A46, 77]
            pio_outb [A45, 13]
            pio_inb [A45] = [13]
            pio_inb [A46] = [77]
            "
        )
    );
    // Handed back, the bit goes back as it was.
    rig.take();
    board.hand_back(0, 1, true).unwrap();
    assert_eq!(rig.chip(0, |c| c.hm[&0x13]), 0x76);
}

#[test]
fn g9_on_an_it8689e_whose_0x13_bit_is_clear_the_output_isnt_taken_over() {
    // Open question 40, the lead's decision: 0x13 is never written on this chip,
    // and an output whose bit reads clear isn't driven.
    let s = Scratch::new("g9c");
    let mut chip = it8689();
    chip.hm.insert(0x13, 0x76);
    let rig = Rig::new(&s, Some(chip), None);
    let mut board = rig.open();
    assert_eq!(board.chips[0].presence.refused, [1]);
    assert!(
        board.chips[0].driven().iter().all(|h| h.n != 1),
        "no channel for output 1"
    );
    assert!(
        board.chips[0]
            .details()
            .iter()
            .any(|d| d.starts_with("Header 1: not controlled")),
        "{:?}",
        board.chips[0].details()
    );
    rig.take();
    let r = board.take_over(0, 1, 0x80, 0);
    assert!(
        matches!(r, Err(super::super::lpc::LpcError::NotDriven(_))),
        "{r:?}"
    );
    assert!(super::writes(&rig.take()).is_empty());
    assert!(rig.records().is_empty());
    // Read again inside the take-over's hold: a bit that went clear after the open
    // refuses the output too, before anything is saved or written.
    rig.chip(0, |c| c.hm.insert(0x13, 0x75));
    let r = board.take_over(0, 2, 0x80, 0);
    assert!(
        matches!(r, Err(super::super::lpc::LpcError::NotDriven(_))),
        "{r:?}"
    );
    let j = rig.take();
    assert!(
        super::writes(&j)
            .iter()
            .all(|w| w.starts_with("pio_outb [A45")),
        "{j:?}"
    );
    assert!(rig.records().is_empty());
    // Output 3's bit is set: taken over, and 0x13 is still never written.
    board.take_over(0, 3, 0x80, 0).unwrap();
    board.hand_back(0, 3, true).unwrap();
    let j = rig.take();
    assert!(super::ite_data_writes(&j, 0xA40, 0x13).is_empty(), "{j:?}");
    assert_eq!(rig.chip(0, |c| c.hm[&0x13]), 0x75);
}

#[test]
fn g10_hands_back_ite_output_1() {
    let s = Scratch::new("g10");
    let rig = Rig::new(&s, Some(it8689()), None);
    let mut board = rig.open();
    board.take_over(0, 1, 0x80, 0).unwrap();
    rig.take();
    board.hand_back(0, 1, true).unwrap();
    let mut expected = lines(BANK_CHECK);
    expected.extend(lines(
        "
        pio_outb [A45, 63]
        pio_inb [A45] = [63]
        pio_outb [A46, 33]
        pio_outb [A45, 63]
        pio_inb [A45] = [63]
        pio_inb [A46] = [33]
        pio_outb [A45, 15]
        pio_inb [A45] = [15]
        pio_outb [A46, 80]
        pio_outb [A45, 15]
        pio_inb [A45] = [15]
        pio_inb [A46] = [80]
        ",
    ));
    assert_eq!(hold(&rig.take(), 0), expected);
    assert!(rig.records().is_empty());
}

#[test]
fn g11_reads_the_cpu_fan_of_an_msi_nct6687d() {
    let s = Scratch::new("g11");
    let mut chip = SioChip::ec(0xD592, 0xA20);
    chip.hm.insert(0x140, 0x04);
    chip.hm.insert(0x141, 0xB0);
    chip.hm.insert(0x100, 0x2A);
    chip.hm.insert(0x101, 0x80);
    let rig = Rig::new(&s, Some(chip), None);
    let mut board = rig.open();
    assert_eq!(board.chips[0].found.chip.name, "NCT6687D");
    rig.take();
    let (hi, lo) = board.hold(0, |io| regs::ec_word(io, 0xA20, 0x140)).unwrap();
    assert_eq!(regs::ec_rpm(hi, lo), 1200);
    assert_eq!(
        hold(&rig.take(), 0),
        lines(
            "
            pio_inb [A24] = [FF]
            pio_outb [A24, 01]
            pio_outb [A25, 40]
            pio_inb [A26] = [04]
            pio_outb [A24, FF]
            pio_inb [A24] = [FF]
            pio_outb [A24, 01]
            pio_outb [A25, 41]
            pio_inb [A26] = [B0]
            pio_outb [A24, FF]
            "
        )
    );
    assert_eq!(regs::ec_temp(0x2A, 0x80), 42.5);
    assert_eq!(regs::ec_rpm(0xFF, 0xF8), 0);
}

#[test]
fn g14_decoding_examples() {
    assert_eq!(regs::nct_slot_temp(0x1E, true), 30.5);
    assert_eq!(regs::nct_slot_temp(0xF6, false), -10.0);
    assert_eq!(regs::signed(0x37), 55.0);
    assert!(regs::nct6701_none(0x80));
    assert!(regs::nct6701_none(0x00) && regs::nct6701_none(0xA0) && regs::nct6701_none(0x7E));
    assert!(!regs::nct6701_none(0x37));
    let volts = |i: usize, raw: u8| f64::from(raw) * nct::VOLTS[i].1 / 1000.0;
    assert!((volts(0, 0x96) - 1.200).abs() < 1e-9);
    assert!((volts(7, 0xCE) - 3.296).abs() < 1e-9);
    assert!((volts(8, 0xBE) - 3.040).abs() < 1e-9);
    let gain = chips::ite_chip_of(0x8689).unwrap().ite.unwrap().gain_mv;
    assert!((f64::from(0x64u8) * gain / 1000.0 - 1.200).abs() < 1e-9);
    assert_eq!(regs::signed(0x2D), 45.0);
    assert!((regs::ec_volts(0x4B, 0x00) - 1.200).abs() < 1e-9);
    assert_eq!(regs::fintek_rpm(0x04, 0xE2), Some(1200));
    assert_eq!(regs::fintek_rpm(0x0F, 0xFF), Some(0));
    assert_eq!(regs::fintek_rpm(0, 0), None);
    assert_eq!(regs::duty_byte(50.0), 0x80);
    assert_eq!(regs::ite_rpm(0xFF, 0xFF), Some(0));
    assert_eq!(regs::ite_rpm(0x00, 0x3F), None);
}

#[test]
fn g14_a_round_decodes_the_classic_layout() {
    let s = Scratch::new("g14");
    let mut chip = nct6799();
    chip.hm.insert(0x300, 0x01); // slot SYSTIN measures source 1
    chip.hm.insert(0x077, 0x1E);
    chip.hm.insert(0x078, 0x80);
    chip.hm.insert(0x4F4, 0x37); // calibrated PECI 0, direct
    chip.hm.insert(0x480, 0x96);
    chip.hm.insert(0x487, 0xCE);
    chip.hm.insert(0x488, 0xBE);
    chip.hm.insert(0x05D, 0x01);
    let rig = Rig::new(&s, Some(chip), None);
    let mut board = rig.open();
    board.refresh(0, std::time::Duration::ZERO);
    let (_, round) = board.chips[0].last.as_ref().unwrap();
    let temp = |k: &str| {
        round
            .temps
            .iter()
            .find(|t| t.key == k)
            .map(|t| (t.value, t.label.clone()))
    };
    assert_eq!(temp("systin"), Some((30.5, "SYSTIN".into())));
    assert_eq!(
        temp("peci0_calibrated"),
        Some((55.0, "Calibrated PECI 0".into()))
    );
    let volt = |k: &str| round.volts.iter().find(|t| t.key == k).map(|t| t.value);
    assert!((volt("in0").unwrap() - 1.2).abs() < 1e-9);
    assert!((volt("in7").unwrap() - 3.296).abs() < 1e-9);
    assert!((volt("in8").unwrap() - 3.04).abs() < 1e-9);
    assert_eq!(round.battery_live, Some(true));
    // Battery monitoring off: no battery reading, and the bit isn't set by Candela.
    rig.chip(0, |c| c.hm.insert(0x05D, 0x00));
    board.refresh(0, std::time::Duration::ZERO);
    let (_, round) = board.chips[0].last.as_ref().unwrap();
    assert!(round.volts.iter().all(|v| v.key != "in8"));
    assert_eq!(rig.chip(0, |c| c.hm[&0x05D]), 0x00);
}

#[test]
fn every_golden_read_sequence_writes_nothing_but_selections() {
    // A whole round of each readable family: the only writes are index, bank
    // and page selections (and the bank-0 fix on ITE).
    let s = Scratch::new("rounds");
    for chip in [
        nct6799(),
        it8689(),
        SioChip::ec(0xD592, 0xA20),
        SioChip::fintek(0x0723, 0xA00),
    ] {
        let family = chip.family;
        let rig = Rig::new(&s, Some(chip), None);
        let mut board = rig.open();
        assert_eq!(board.chips.len(), 1, "{family:?}: {:?}", board.notes);
        rig.take();
        board.refresh(0, std::time::Duration::ZERO);
        let base = board.chips[0].found.base;
        for w in super::writes(&rig.take()) {
            assert!(w.starts_with("pio_outb"), "{family:?}: {w}");
            let port = u16::from_str_radix(
                w.trim_start_matches("pio_outb [")
                    .split(',')
                    .next()
                    .unwrap(),
                16,
            )
            .unwrap();
            let offset = port - base;
            let value = u8::from_str_radix(w.split(", ").nth(1).unwrap().trim_end_matches(']'), 16)
                .unwrap();
            let ok = match (family, offset) {
                (_, 5) => true,
                (Family::Nuvoton, 6) => super::super::gate::BANKS.contains(&value),
                (Family::Ec, 4) => value == 0xFF || super::super::gate::EC_PAGES.contains(&value),
                _ => false,
            };
            assert!(ok, "{family:?}: {w}");
        }
    }
}

#[test]
fn g5_g6_through_the_control_functions_alone() {
    // The same bytes without the board: the control functions are the sequences.
    let s = Scratch::new("g5c");
    let rig = Rig::new(&s, Some(nct6799()), None);
    let mut board = rig.open();
    rig.take();
    let path = rig.records.clone();
    board
        .hold(0, |io| {
            let mut decide = |read: Saved, _manual: bool| -> Result<Saved, String> {
                std::fs::write(&path, "{}").unwrap();
                Ok(read)
            };
            control::nuvoton_take_over(io, 0x290, 2, 0x80, 0, &mut decide)
        })
        .unwrap();
    assert_eq!(hold(&rig.take(), 0), g5_lines());
}
