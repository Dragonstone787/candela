//! The allow-list: every configuration register, every key byte, every window
//! offset and every value is tried, and only what `gate`'s header lists gets
//! through. Then the same through the fake bus: a refused write never reaches the
//! module, and a whole session leaves the chip as it found it.

use super::super::chips::{self, Chip};
use super::super::gate::{Armed, BANKS, EC_PAGES, FileArmed, FileGate, Gate};
use super::super::headers::PUMP_FLOOR;
use super::super::lpc::LpcError;
use super::super::regs::{self, floor_byte, nct};
use super::{Rig, Scratch, SioChip};
use std::collections::BTreeSet;
use std::path::Path;

fn chip(name: &str) -> Chip {
    chips::NUVOTON_CHIPS
        .iter()
        .chain(chips::ITE_CHIPS)
        .chain(chips::FINTEK_CHIPS)
        .find(|c| c.name == name)
        .copied()
        .unwrap()
}

/// A gate at the start of a hold, with `chip` identified (as after detection).
fn gate(slot: u8, chip: Option<Chip>, found_unlocked: bool) -> Gate {
    let mut g = Gate::new(slot);
    g.allow_lock_clearing(true);
    g.begin_hold();
    if let Some(c) = chip {
        g.identify(c, found_unlocked);
    }
    g
}

/// Every (register, value) the gate takes from its present state.
fn config_allowed(gate: &Gate) -> BTreeSet<(u8, u8)> {
    let mut out = BTreeSet::new();
    for reg in 0..=255u8 {
        for value in 0..=255u8 {
            if gate.clone().config(reg, value).is_ok() {
                out.insert((reg, value));
            }
        }
    }
    out
}

/// The bytes the index port takes next.
fn next_key_bytes(gate: &Gate) -> BTreeSet<u8> {
    (0..=255u8)
        .filter(|b| gate.clone().port(gate.index_port(), *b).is_ok())
        .collect()
}

/// Every (offset, value) the window at `base` takes from the present state.
fn offsets_allowed(gate: &Gate, base: u16) -> BTreeSet<(u16, u8)> {
    let mut out = BTreeSet::new();
    for offset in 0..8u16 {
        for value in 0..=255u8 {
            if gate.clone().port(base + offset, value).is_ok() {
                out.insert((offset, value));
            }
        }
    }
    out
}

/// Every (bank, register, value) a classic chip's data port takes, each bank and
/// register selected first.
fn nuvoton_data_allowed(gate: &Gate, base: u16) -> BTreeSet<(u8, u8, u8)> {
    let mut out = BTreeSet::new();
    for bank in BANKS {
        let mut g = gate.clone();
        g.port(base + 5, 0x4E).unwrap();
        g.port(base + 6, bank).unwrap();
        for index in 0..=255u8 {
            let mut gi = g.clone();
            gi.port(base + 5, index).unwrap();
            for value in 0..=255u8 {
                if gi.clone().port(base + 6, value).is_ok() {
                    out.insert((bank, index, value));
                }
            }
        }
    }
    out
}

/// Every (register, value) an ITE chip's data port takes, each register selected
/// first.
fn ite_data_allowed(gate: &Gate, base: u16) -> BTreeSet<(u8, u8)> {
    let mut out = BTreeSet::new();
    for index in 0..=255u8 {
        let mut g = gate.clone();
        g.port(base + 5, index).unwrap();
        for value in 0..=255u8 {
            if g.clone().port(base + 6, value).is_ok() {
                out.insert((index, value));
            }
        }
    }
    out
}

fn bank_selections() -> BTreeSet<(u8, u8, u8)> {
    BANKS
        .iter()
        .flat_map(|b| BANKS.iter().map(move |v| (*b, 0x4E, *v)))
        .collect()
}

#[test]
fn a_classic_chip_takes_only_its_device_selections_in_configuration_space() {
    let g = gate(0, Some(chip("NCT6799D")), false);
    assert_eq!(
        config_allowed(&g),
        BTreeSet::from([(0x07, 0x0B), (0x07, 0x12)])
    );
}

#[test]
fn the_lock_bit_is_cleared_only_from_the_value_just_read_set() {
    let g = gate(0, Some(chip("NCT6799D")), false);
    let device = BTreeSet::from([(0x07, 0x0B), (0x07, 0x12)]);
    // Read set with the monitor's device selected: bit 4 cleared from that value
    // is the one more write, and only once.
    let mut set = g.clone();
    set.config(0x07, 0x0B).unwrap();
    set.saw_config_byte(0x28, 0x35);
    let mut want = device.clone();
    want.insert((0x28, 0x25));
    assert_eq!(config_allowed(&set), want);
    set.config(0x28, 0x25).unwrap();
    assert!(
        set.config(0x28, 0x25).is_err(),
        "a second write needs a new read"
    );
    // Read clear: nothing to write.
    let mut clear = g.clone();
    clear.config(0x07, 0x0B).unwrap();
    clear.saw_config_byte(0x28, 0x25);
    assert_eq!(config_allowed(&clear), device);
    // Read with the pin device selected: not the monitor's register.
    let mut pins = g.clone();
    pins.config(0x07, 0x12).unwrap();
    pins.saw_config_byte(0x28, 0x10);
    assert_eq!(config_allowed(&pins), device);
    // A device selection in between forgets the read.
    let mut reselected = g.clone();
    reselected.config(0x07, 0x0B).unwrap();
    reselected.saw_config_byte(0x28, 0x10);
    reselected.config(0x07, 0x0B).unwrap();
    assert_eq!(config_allowed(&reselected), device);
    // Where the decision doesn't apply (Linux has no port access at all; the
    // gate's own switch is off): never.
    let mut off = g.clone();
    off.allow_lock_clearing(false);
    off.config(0x07, 0x0B).unwrap();
    off.saw_config_byte(0x28, 0x10);
    assert_eq!(config_allowed(&off), device);
}

#[test]
fn the_lock_bit_is_left_alone_before_the_nct6791d_and_on_other_layouts() {
    for (name, want) in [
        ("NCT6779D", vec![(0x07, 0x0B), (0x07, 0x12)]),
        ("NCT6687D", vec![(0x07, 0x0B)]),
        ("IT8689E", vec![(0x07, 0x04)]),
        ("F71889F", vec![(0x07, 0x04)]),
    ] {
        let c = chip(name);
        let mut g = gate(0, Some(c), false);
        g.config(0x07, c.device).unwrap();
        g.saw_config_byte(0x28, 0xFF);
        assert_eq!(
            config_allowed(&g),
            want.into_iter().collect::<BTreeSet<_>>(),
            "{name}"
        );
    }
}

#[test]
fn the_lock_bit_of_a_chip_found_unlocked_is_left_alone() {
    let mut g = gate(0, Some(chip("NCT6799D")), true);
    g.config(0x07, 0x0B).unwrap();
    g.saw_config_byte(0x28, 0x10);
    assert!(config_allowed(&g).iter().all(|(r, _)| *r == 0x07));
}

#[test]
fn the_ite_lock_goes_out_only_after_the_ite_key_and_at_0x4e_only_to_a_chip_it_found() {
    let c = chip("IT8689E");
    let mut g = gate(0, Some(c), false);
    assert_eq!(config_allowed(&g), BTreeSet::from([(0x07, 0x04)]));
    for b in [0x87, 0x01, 0x55, 0x55] {
        g.port(0x2E, b).unwrap();
    }
    assert_eq!(
        config_allowed(&g),
        BTreeSet::from([(0x02, 0x02), (0x07, 0x04)])
    );
    // Once.
    g.config(0x02, 0x02).unwrap();
    assert!(g.config(0x02, 0x02).is_err());
    // At 0x4E, where the second chip lives: only after Candela's own key and an
    // id read after it that is none of 0x8790, 0x8733, 0x8695, 0x8883 and 0xFFFF
    // (the Linux drivers, open question 44). This part of the test used to say
    // never at 0x4E.
    let keyed_at_4e = |id: Option<u16>| {
        let mut g = gate(1, Some(c), false);
        g.saw_config_word(0x20, 0xFFFF);
        for b in [0x87, 0x01, 0x55, 0xAA] {
            g.port(0x4E, b).unwrap();
        }
        if let Some(id) = id {
            g.saw_config_word(0x20, id);
        }
        g
    };
    assert_eq!(
        config_allowed(&keyed_at_4e(None)),
        BTreeSet::from([(0x07, 0x04)]),
        "no id read after the key"
    );
    for id in [0x8790, 0x8733, 0x8695, 0x8883, 0xFFFF] {
        assert_eq!(
            config_allowed(&keyed_at_4e(Some(id))),
            BTreeSet::from([(0x07, 0x04)]),
            "{id:04X}"
        );
    }
    let mut leave = keyed_at_4e(Some(0x8689));
    assert_eq!(
        config_allowed(&leave),
        BTreeSet::from([(0x02, 0x02), (0x07, 0x04)])
    );
    leave.config(0x02, 0x02).unwrap();
    assert!(leave.config(0x02, 0x02).is_err(), "once");
    // A chip found unlocked: never.
    let unlocked = gate(0, Some(c), true);
    assert_eq!(config_allowed(&unlocked), BTreeSet::from([(0x07, 0x04)]));
}

#[test]
fn before_a_chip_is_known_only_the_ite_lock_after_the_ite_key_goes_out() {
    let g = gate(0, None, false);
    assert!(config_allowed(&g).is_empty());
    let mut keyed = gate(0, None, false);
    for b in [0x87, 0x01, 0x55, 0x55] {
        keyed.port(0x2E, b).unwrap();
    }
    assert_eq!(config_allowed(&keyed), BTreeSet::from([(0x02, 0x02)]));
    // At 0x4E: after the key and an id read after it that names no bridge (open
    // question 44).
    for (id, leave) in [(0x8689u16, true), (0x8883, false), (0x8790, false), (0xFFFF, false)] {
        let mut g = gate(1, None, false);
        g.saw_config_word(0x20, 0xFFFF);
        for b in [0x87, 0x01, 0x55, 0xAA] {
            g.port(0x4E, b).unwrap();
        }
        assert!(config_allowed(&g).is_empty(), "no id read yet");
        g.saw_config_word(0x20, id);
        assert_eq!(
            config_allowed(&g),
            if leave { BTreeSet::from([(0x02, 0x02)]) } else { BTreeSet::new() },
            "{id:04X}"
        );
    }
}

#[test]
fn the_index_port_takes_the_keys_of_3_2_in_order_and_nothing_else() {
    let mut g = gate(0, Some(chip("NCT6799D")), false);
    assert_eq!(next_key_bytes(&g), BTreeSet::from([0x87, 0xAA]));
    g.port(0x2E, 0x87).unwrap();
    assert_eq!(next_key_bytes(&g), BTreeSet::from([0x01, 0x87]));
    g.port(0x2E, 0x01).unwrap();
    assert_eq!(next_key_bytes(&g), BTreeSet::from([0x55]));
    g.port(0x2E, 0x55).unwrap();
    assert_eq!(next_key_bytes(&g), BTreeSet::from([0x55]));
    g.port(0x2E, 0x55).unwrap();
    assert_eq!(next_key_bytes(&g), BTreeSet::from([0x87, 0xAA]));
    // The data port never takes a byte from pio_outb.
    assert!((0..=255u8).all(|b| g.clone().port(0x2F, b).is_err()));
    assert!((0..=255u8).all(|b| gate(1, None, false).port(0x4F, b).is_err()));
}

#[test]
fn the_ite_key_goes_to_0x4e_only_after_the_id_read_0xffff_without_a_key() {
    for (keyless, ite) in [
        (Some(0xFFFF), true),
        (Some(0x8695), false),
        (Some(0x0000), false),
        (None, false),
    ] {
        let mut g = gate(1, None, false);
        if let Some(word) = keyless {
            g.saw_config_word(0x20, word);
        }
        g.port(0x4E, 0x87).unwrap();
        assert_eq!(next_key_bytes(&g).contains(&0x01), ite, "{keyless:?}");
        if ite {
            g.port(0x4E, 0x01).unwrap();
            g.port(0x4E, 0x55).unwrap();
            assert_eq!(next_key_bytes(&g), BTreeSet::from([0xAA]));
        }
    }
    // An id read after a key doesn't count as keyless.
    let mut g = gate(1, None, false);
    g.port(0x4E, 0x87).unwrap();
    g.port(0x4E, 0x87).unwrap();
    g.saw_config_word(0x20, 0xFFFF);
    g.port(0x4E, 0x87).unwrap();
    assert!(!next_key_bytes(&g).contains(&0x01));
}

#[test]
fn a_chip_found_unlocked_gets_no_key_and_no_lock() {
    let g = gate(1, Some(chip("IT87952E")), true);
    assert!(next_key_bytes(&g).is_empty());
    let g = gate(0, Some(chip("IT8689E")), true);
    assert!(next_key_bytes(&g).is_empty());
}

#[test]
fn nothing_goes_to_the_it8883_bridge() {
    let mut g = gate(1, Some(chip("IT8689E")), false);
    g.set_window(0xA40);
    g.set_bridge();
    assert!(config_allowed(&g).is_empty());
    assert!(next_key_bytes(&g).is_empty());
    assert!(offsets_allowed(&g, 0xA40).is_empty());
}

#[test]
fn ports_outside_the_window_and_the_index_port_are_refused() {
    let mut g = gate(0, Some(chip("NCT6799D")), false);
    g.set_window(0x290);
    for port in 0..=0xFFFFu16 {
        let window = (0x290..0x298).contains(&port);
        if port == 0x2E || window {
            continue;
        }
        assert!(g.clone().port(port, 0x00).is_err(), "0x{port:04X}");
        assert!(g.clone().port(port, 0xFF).is_err(), "0x{port:04X}");
    }
    // Without a known window, nothing but keys.
    let bare = gate(0, Some(chip("NCT6799D")), false);
    assert!(offsets_allowed(&bare, 0x290).is_empty());
}

#[test]
fn a_classic_window_takes_index_and_bank_selections_and_nothing_else() {
    let mut g = gate(0, Some(chip("NCT6799D")), false);
    g.set_window(0x290);
    let fresh: BTreeSet<(u16, u8)> = (0..=255u8).map(|v| (5, v)).collect();
    assert_eq!(
        offsets_allowed(&g, 0x290),
        fresh,
        "no data write without a register selected"
    );
    assert_eq!(nuvoton_data_allowed(&g, 0x290), bank_selections());
    // A register selected but no bank in this hold: nothing.
    let mut nobank = g.clone();
    nobank.port(0x295, 0x02).unwrap();
    assert!((0..=255u8).all(|v| nobank.clone().port(0x296, v).is_err()));
}

#[test]
fn a_handed_over_classic_header_takes_its_two_registers_with_their_values_only() {
    let lowest = floor_byte(PUMP_FLOOR);
    assert_eq!(lowest, 0x80);
    let mut g = gate(0, Some(chip("NCT6799D")), false);
    g.set_window(0x290);
    g.arm(Armed::Nuvoton {
        header: 2,
        mode: nct::MODE[1],
        duty: nct::DUTY[1],
        manual: 0x02,
        saved_mode: 0x42,
        saved_duty: 0x66,
        lowest,
    });
    let mut want = bank_selections();
    want.insert((2, 0x02, 0x02));
    want.insert((2, 0x02, 0x42));
    want.insert((2, 0x09, 0x66));
    for v in lowest..=255 {
        want.insert((2, 0x09, v));
    }
    assert_eq!(nuvoton_data_allowed(&g, 0x290), want);
    // A new hold selects its bank again before writing.
    let mut held = g.clone();
    held.port(0x295, 0x4E).unwrap();
    held.port(0x296, 0x02).unwrap();
    held.port(0x295, 0x09).unwrap();
    held.clone().port(0x296, 0x90).unwrap();
    held.begin_hold();
    held.port(0x295, 0x09).unwrap();
    assert!(
        held.port(0x296, 0x90).is_err(),
        "no bank selected in this hold"
    );
    // Disarmed (handed back): only selections again.
    g.disarm(2);
    assert_eq!(nuvoton_data_allowed(&g, 0x290), bank_selections());
}

fn ite_armed(header: u8, lowest: u8) -> Armed {
    let i = usize::from(header - 1);
    Armed::Ite {
        header,
        control: [0x15, 0x16, 0x17, 0x7F, 0xA7, 0xAF][i],
        duty: chips::ITE_DUTY[i],
        manual: 0x00,
        saved_control: 0x80,
        saved_duty: 0x33,
        lowest,
        main_bit: (header <= 3).then_some(header - 1),
    }
}

#[test]
fn an_ite_window_takes_selections_the_bank_fix_and_a_handed_over_output_only() {
    let mut g = gate(0, Some(chip("IT8689E")), false);
    g.set_window(0xA40);
    let fresh: BTreeSet<(u16, u8)> = (0..=255u8).map(|v| (5, v)).collect();
    assert_eq!(offsets_allowed(&g, 0xA40), fresh);
    assert!(ite_data_allowed(&g, 0xA40).is_empty());
    // Bank 0 from the value just read, when its bank bits are set.
    let mut banked = g.clone();
    banked.port(0xA45, 0x06).unwrap();
    banked.saw_port(0xA46, 0x65);
    assert_eq!(
        ite_data_allowed(&banked, 0xA40),
        BTreeSet::from([(0x06, 0x05)])
    );
    let mut bank0 = g.clone();
    bank0.port(0xA45, 0x06).unwrap();
    bank0.saw_port(0xA46, 0x05);
    assert!(
        ite_data_allowed(&bank0, 0xA40).is_empty(),
        "bank 0 already: nothing to fix"
    );
    // Output 1 handed over (a pump's floor): its control and duty registers.
    g.arm(ite_armed(1, 0x80));
    let mut want: BTreeSet<(u8, u8)> = BTreeSet::from([(0x15, 0x00), (0x15, 0x80), (0x63, 0x33)]);
    want.extend((0x80..=255).map(|v| (0x63, v)));
    assert_eq!(ite_data_allowed(&g, 0xA40), want);
    // The IT8689E's 0x13 is never written (open question 40), whatever was read:
    // this part of the test used to show its bit flipped from the value just read.
    let mut main = g.clone();
    main.port(0xA45, 0x13).unwrap();
    main.saw_port(0xA46, 0x76);
    assert_eq!(ite_data_allowed(&main, 0xA40), want);
    // On a chip whose 0x13 Candela sets (the IT8628E): its bit, flipped from the
    // value just read; no other bit.
    let mut plain = gate(0, Some(chip("IT8628E")), false);
    plain.set_window(0xA40);
    plain.arm(ite_armed(1, 0x80));
    plain.port(0xA45, 0x13).unwrap();
    plain.saw_port(0xA46, 0x76);
    let mut with_main = want.clone();
    with_main.insert((0x13, 0x77));
    assert_eq!(ite_data_allowed(&plain, 0xA40), with_main);
    // Output 4 has no bit there.
    let mut four = gate(0, Some(chip("IT8628E")), false);
    four.set_window(0xA40);
    four.arm(ite_armed(4, 0));
    four.port(0xA45, 0x13).unwrap();
    four.saw_port(0xA46, 0x76);
    assert!(
        ite_data_allowed(&four, 0xA40)
            .iter()
            .all(|(r, _)| *r != 0x13)
    );
}

#[test]
fn the_it8613e_takes_outputs_2_and_3_only_and_never_0x13() {
    // Open question 39.
    let c = chip("IT8613E");
    let g = gate(0, Some(c), false);
    // Device 0x07 (its GPIO registers 0x27 and 0x29) may be selected to be read.
    assert_eq!(
        config_allowed(&g),
        BTreeSet::from([(0x07, 0x04), (0x07, 0x07)])
    );
    assert_eq!(
        config_allowed(&gate(0, Some(chip("IT8689E")), false)),
        BTreeSet::from([(0x07, 0x04)]),
        "other chips: their own device only"
    );
    // Armed however (even with a bit in 0x13), outputs 1, 4, 5 and 6 and
    // registers 0x13, 0x1E and 0x1F take nothing.
    for header in [1, 4, 5, 6] {
        let mut g = gate(0, Some(c), false);
        g.set_window(0xA40);
        g.arm(ite_armed(header, 0));
        assert!(ite_data_allowed(&g, 0xA40).is_empty(), "output {header}");
    }
    let mut g = gate(0, Some(c), false);
    g.set_window(0xA40);
    g.arm(ite_armed(2, 0));
    g.arm(ite_armed(3, 0));
    g.port(0xA45, 0x13).unwrap();
    g.saw_port(0xA46, 0x70);
    let allowed = ite_data_allowed(&g, 0xA40);
    let registers: BTreeSet<u8> = allowed.iter().map(|(r, _)| *r).collect();
    assert_eq!(registers, BTreeSet::from([0x16, 0x17, 0x6B, 0x73]));
    for r in [0x13, 0x15, 0x63, 0x7F, 0x7B, 0xA7, 0xA3, 0xAF, 0xAB, 0x1E, 0x1F] {
        assert!((0..=255u8).all(|v| {
            let mut w = g.clone();
            w.port(0xA45, r).unwrap();
            w.port(0xA46, v).is_err()
        }), "{r:02X}");
    }
}

#[test]
fn the_chips_the_out_of_tree_driver_names_never_take_0x13() {
    // Open question 40: whatever is armed and whatever was read.
    for name in [
        "IT8625E", "IT8655E", "IT8665E", "IT8686E", "IT8688E", "IT8689E", "IT8696E", "IT8698E",
    ] {
        let mut g = gate(0, Some(chip(name)), false);
        g.set_window(0xA40);
        for header in 1..=3 {
            g.arm(ite_armed(header, 0));
        }
        for read in [0x70, 0x76, 0x77] {
            let mut r = g.clone();
            r.port(0xA45, 0x13).unwrap();
            r.saw_port(0xA46, read);
            assert!(
                (0..=255u8).all(|v| r.clone().port(0xA46, v).is_err()),
                "{name} {read:02X}"
            );
        }
    }
}

#[test]
fn a_chip_that_failed_the_polarity_test_takes_no_header_write() {
    // Open question 38: armed (a record handed back), still nothing but
    // selections and the bank fix.
    let mut ite = gate(0, Some(chip("IT8628E")), false);
    ite.set_window(0xA40);
    ite.arm(ite_armed(1, 0));
    ite.set_writes(super::super::gate::Writes::None);
    ite.port(0xA45, 0x13).unwrap();
    ite.saw_port(0xA46, 0x76);
    assert!(ite_data_allowed(&ite, 0xA40).is_empty());
}

#[test]
fn a_restore_only_chip_takes_its_saved_bytes_only() {
    // Open question 41: Gigabyte's IT8689E and IT8688E from version 2 hand back
    // what an older Candela took, by the saved bytes; nothing else.
    use super::super::gate::Writes;
    let mut ite = gate(0, Some(chip("IT8689E")), false);
    ite.set_window(0xA40);
    ite.arm(ite_armed(1, 0));
    ite.set_writes(Writes::RestoreOnly);
    assert_eq!(
        ite_data_allowed(&ite, 0xA40),
        BTreeSet::from([(0x15, 0x80), (0x63, 0x33)])
    );
    let mut nct = gate(0, Some(chip("NCT6799D")), false);
    nct.set_window(0x290);
    nct.arm(Armed::Nuvoton {
        header: 2,
        mode: nct::MODE[1],
        duty: nct::DUTY[1],
        manual: 0x02,
        saved_mode: 0x42,
        saved_duty: 0x66,
        lowest: 0,
    });
    nct.set_writes(Writes::RestoreOnly);
    let mut want = bank_selections();
    want.insert((2, 0x02, 0x42));
    want.insert((2, 0x09, 0x66));
    assert_eq!(nuvoton_data_allowed(&nct, 0x290), want);
    // And a chip that failed the polarity test: selections only.
    nct.set_writes(Writes::None);
    assert_eq!(nuvoton_data_allowed(&nct, 0x290), bank_selections());
}

#[test]
fn an_unbanked_ite_chip_never_writes_the_bank_register() {
    let mut g = gate(0, Some(chip("IT8628E")), false);
    g.set_window(0xA40);
    g.port(0xA45, 0x06).unwrap();
    g.saw_port(0xA46, 0x65);
    assert!(ite_data_allowed(&g, 0xA40).is_empty());
}

#[test]
fn the_ec_layout_and_fintek_take_selections_only() {
    let mut ec = gate(0, Some(chip("NCT6687D")), false);
    ec.set_window(0xA20);
    let mut want: BTreeSet<(u16, u8)> = (0..=255u8).map(|v| (5, v)).collect();
    want.insert((4, 0xFF));
    want.extend(EC_PAGES.iter().map(|p| (4, *p)));
    assert_eq!(offsets_allowed(&ec, 0xA20), want);
    for index in 0..=255u8 {
        let mut g = ec.clone();
        g.port(0xA25, index).unwrap();
        assert!((0..=255u8).all(|v| g.clone().port(0xA26, v).is_err()));
    }
    let mut fintek = gate(0, Some(chip("F71889F")), false);
    fintek.set_window(0xA00);
    let want: BTreeSet<(u16, u8)> = (0..=255u8).map(|v| (5, v)).collect();
    assert_eq!(offsets_allowed(&fintek, 0xA00), want);
    for index in 0..=255u8 {
        let mut g = fintek.clone();
        g.port(0xA05, index).unwrap();
        assert!((0..=255u8).all(|v| g.clone().port(0xA06, v).is_err()));
    }
}

#[test]
fn a_refused_write_never_reaches_the_module() {
    let s = Scratch::new("refused");
    let rig = Rig::new(&s, Some(SioChip::nuvoton(0xD802, 0x290)), None);
    let mut board = rig.open();
    rig.take();
    // Header 2's mode register without a take-over.
    let r = board.hold(0, |io| {
        regs::nct_bank(io, 0x290, 2)?;
        regs::nct_put(io, 0x290, 0x02, 0x02)
    });
    assert!(matches!(r, Err(LpcError::Refused(_))), "{r:?}");
    let j = rig.take();
    assert_eq!(
        j,
        super::lines(
            "
            lock Clean
            pio_outb [295, 4E]
            pio_outb [296, 02]
            pio_outb [295, 02]
            unlock
            "
        )
    );
    assert_eq!(rig.chip(0, |c| c.hm[&0x202]), 0x42);
    // A configuration register of section 11.
    let r = board.hold(0, |io| {
        io.key(&[0x87, 0x87])?;
        let r = io.set_config(0x2A, 0x00);
        io.key(&[0xAA])?;
        r
    });
    assert!(matches!(r, Err(LpcError::Refused(_))), "{r:?}");
    assert!(
        super::writes(&rig.take())
            .iter()
            .all(|w| !w.starts_with("superio_outb"))
    );
}

#[test]
fn a_whole_session_leaves_the_chip_as_it_found_it() {
    for (chip, header, duty_reg, mode_reg) in [
        (
            SioChip::nuvoton(0xD802, 0x290),
            2u8,
            nct::DUTY[1],
            nct::MODE[1],
        ),
        (
            // An ITE chip whose 0x13 Candela sets (the IT8628E; the IT8689E this
            // used to be has its 0x13 left alone now: open question 40).
            {
                let mut c = SioChip::ite(0x8628, 0xA40);
                c.hm.insert(0x13, 0x70);
                c
            },
            1,
            0x63,
            0x15,
        ),
    ] {
        let s = Scratch::new("session");
        let family = chip.family;
        let (global, ldn, hm) = (chip.global.clone(), chip.ldn.clone(), chip.hm.clone());
        let rig = Rig::new(&s, Some(chip), None);
        let mut board = rig.open();
        // Configuration space: nothing written but the device selection.
        assert_eq!(
            rig.chip(0, |c| (c.global.clone(), c.ldn.clone())),
            (global.clone(), ldn.clone())
        );
        board.refresh(0, std::time::Duration::ZERO);
        board.take_over(0, header, 0xB3, 0).unwrap();
        rig.clock.advance(std::time::Duration::from_secs(2));
        board.set_duty(0, header, 0xC0).unwrap();
        board.refresh(0, std::time::Duration::ZERO);
        let during = rig.chip(0, |c| c.hm.clone());
        let mut changed: Vec<u16> = during
            .iter()
            .filter(|(k, v)| hm.get(k) != Some(v))
            .map(|(k, _)| *k)
            .filter(|k| !nct::DUTY_NOW.contains(k) || family != super::Family::Nuvoton)
            .collect();
        changed.sort_unstable();
        let mut want = vec![mode_reg, duty_reg];
        if family == super::Family::Ite {
            want.push(0x13);
        }
        want.sort_unstable();
        assert_eq!(changed, want, "{family:?}");
        board.hand_back(0, header, true).unwrap();
        let after = rig.chip(0, |c| c.hm.clone());
        for (k, v) in &hm {
            assert_eq!(after.get(k), Some(v), "{family:?} register 0x{k:03X}");
        }
        assert_eq!(
            rig.chip(0, |c| (c.global.clone(), c.ldn.clone())),
            (global, ldn)
        );
        assert!(rig.records().is_empty());
    }
}

#[test]
fn file_gate_lets_through_only_pwm_and_pwm_enable_of_a_handed_over_header() {
    let dir = Path::new("/sys/class/hwmon/hwmon3");
    let mut g = FileGate::new(dir);
    for f in ["pwm2", "pwm2_enable", "fan2_input", "pwm2_mode"] {
        assert!(g.check(&dir.join(f), "1").is_err(), "{f}");
    }
    g.arm(FileArmed {
        header: 2,
        saved_enable: 5,
        saved_pwm: 60,
        lowest: 128,
    });
    let ok = |g: &FileGate, f: &str, v: &str| g.check(&dir.join(f), v).is_ok();
    let pwm: Vec<u16> = (0..=300u16)
        .filter(|v| ok(&g, "pwm2", &v.to_string()))
        .collect();
    let mut want = vec![60u16];
    want.extend(128..=255);
    assert_eq!(pwm, want);
    let enable: Vec<i64> = (-2..=10)
        .filter(|v| ok(&g, "pwm2_enable", &v.to_string()))
        .collect();
    assert_eq!(enable, vec![1, 5]);
    for bad in ["", "abc", "1.5", " 0", "0\n", "-0"] {
        assert!(!ok(&g, "pwm2_enable", bad), "{bad:?}");
    }
    for f in [
        "pwm1",
        "pwm1_enable",
        "pwm2_mode",
        "pwm2_auto_point1_pwm",
        "pwm2_target",
        "pwm2_step",
        "fan2_min",
        "temp1_max",
        "name",
        "pwm2_enable_",
        "pwm22",
    ] {
        assert!(!ok(&g, f, "200"), "{f}");
    }
    assert!(
        g.check(Path::new("/sys/class/hwmon/hwmon4/pwm2"), "200")
            .is_err()
    );
    assert!(g.check(&dir.join("../hwmon4/pwm2"), "200").is_err());
    assert!(g.check(&dir.join("device/pwm2"), "200").is_err());
    g.disarm(2);
    assert!(!ok(&g, "pwm2", "200") && !ok(&g, "pwm2_enable", "1"));
    // Manual before Candela: only 1.
    g.arm(FileArmed {
        header: 2,
        saved_enable: 1,
        saved_pwm: 200,
        lowest: 0,
    });
    let enable: Vec<i64> = (-2..=10)
        .filter(|v| ok(&g, "pwm2_enable", &v.to_string()))
        .collect();
    assert_eq!(enable, vec![1]);
}
