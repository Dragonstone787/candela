//! Which numbers may be given to a key (section 4.8.7 of
//! `docs/protocols/via-keymaps.md`): some never, whoever asks; some only after a question.

use super::boards::{Board, Own, Role};
use super::does::{Does, How, NOTHING, Numbers, does};
use super::{Change, Keys, Map, Saved, Spot};
use serde::Serialize;

/// What to ask before a change.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "why", rename_all = "snake_case")]
pub enum Warning {
    /// It changes a setting the keyboard keeps, and typing looks broken afterwards.
    Typing,
    /// Some old computers don't see the keyboard with full rollover.
    Rollover,
    /// The keyboard can stay on a layer without a way back.
    Stuck,
    /// The keyboard leaves its cable, and Candela can't reach it.
    Leaves,
    /// The whole keyboard changes to the Mac's or Windows' layers, and stays so.
    System,
    /// It switches the computer off or puts it to sleep.
    Power,
    /// Win with F13 to F24: Windows does things of its own with these.
    Windows,
    /// "As on the layer below" with nothing below: the key is dead.
    Dead,
    /// "As on the layer below" where the layer below is the other system's.
    OtherSystem,
    /// The last way to `layer` goes.
    NoWay { layer: u8 },
}

/// A number's own rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rule {
    Free,
    Ask(Warning),
    Never,
}

/// The rule for giving a key number `n`, on a board with these numbers, own keys and room
/// for this many macros. What Candela doesn't know is never given to a key.
pub fn rule(n: u16, numbers: Numbers, own: &[Own], macros: u8) -> Rule {
    // The bootloader, a restart, debug output, wiping the settings, a command for firmware
    // authors; which side of a split keyboard this is; the firmware's own lock.
    if matches!(n, 0x7C00..=0x7C04 | 0x701E..=0x701F | 0x7C60..=0x7C63) {
        return Rule::Never;
    }
    match does(n, numbers, own) {
        Does::Unknown => Rule::Never,
        Does::Macro { n } if n >= u16::from(macros) => Rule::Never,
        Does::Layer { how: How::Toggle | How::Switch | How::Default | How::DefaultKept, .. } => Rule::Ask(Warning::Stuck),
        Does::Key { .. } if n & 0x0800 != 0 && matches!(n & 0xFF, 0x68..=0x73) => Rule::Ask(Warning::Windows),
        _ => match n {
            0x7C7B => Rule::Ask(Warning::Stuck),
            0x7011..=0x7013 => Rule::Ask(Warning::Rollover),
            0x7000..=0x7022 => Rule::Ask(Warning::Typing),
            0xA5..=0xA7 => Rule::Ask(Warning::Power),
            _ => match own_key(n, numbers, own) {
                Some(o) if o.connects() => Rule::Ask(Warning::Leaves),
                Some(o) if o.changes_system() => Rule::Ask(Warning::System),
                _ => Rule::Free,
            },
        },
    }
}

fn own_key(n: u16, numbers: Numbers, own: &[Own]) -> Option<Own> {
    own.get(usize::from(n.checked_sub(numbers.own_keys())?)).copied()
}

/// Whether `change` may go to the keyboard that answered `keys`: only with a copy of its
/// map, only where it has a key or a knob, and only a number [`rule`] doesn't forbid, or
/// the one the copy has at this very spot. `Err` says why not.
pub fn may_write(change: &Change, ids: (u16, u16), board: &Board, keys: &Keys, own: &[Own], saved: &Saved) -> Result<(), String> {
    if !saved.fits(ids, keys) {
        return Err("there is no copy of this keyboard's keys to put back".into());
    }
    let there = match change.at {
        Spot::Key { cell, .. } => board.has(cell),
        Spot::Knob { knob, .. } => usize::from(knob) < board.knobs.len(),
    };
    if !there || keys.map.get(change.at).is_none() {
        return Err(format!("this keyboard has no {}", change.at));
    }
    let Some(numbers) = Numbers::of(keys.protocol) else {
        return Err(format!("protocol {} isn't one Candela changes keys with", keys.protocol));
    };
    if saved.map.get(change.at) == Some(change.to) || rule(change.to, numbers, own, keys.macros) != Rule::Never {
        return Ok(());
    }
    Err(match change.to {
        0x7C00..=0x7C04 | 0x701E..=0x701F | 0x7C60..=0x7C63 => {
            format!("{:04X} can leave the keyboard without its keys: Candela never gives it to one", change.to)
        }
        n => format!("Candela doesn't know what {n:04X} does on this keyboard, so it doesn't give it to a key"),
    })
}

/// The layers a key leads to.
fn leads_to(d: Does) -> Vec<u8> {
    match d {
        Does::Layer { layer, .. } | Does::TapLayer { layer, .. } => vec![layer],
        // Both held lead to layer 3.
        Does::FnPair { layer } => vec![layer, 3],
        _ => Vec::new(),
    }
}

/// The layers keys lead to from `base`, over other layers too.
fn reached(map: &Map, board: &Board, base: u8, numbers: Numbers) -> Vec<u8> {
    let mut found = vec![base];
    let mut at = 0;
    while let Some(&layer) = found.get(at) {
        at += 1;
        for cell in board.cells() {
            let n = map.key(layer, cell).unwrap_or(NOTHING);
            for to in leads_to(does(n, numbers, &[])) {
                if to < map.layers && !found.contains(&to) {
                    found.push(to);
                }
            }
        }
    }
    found
}

/// What to ask before `changes`, each thing once: what their numbers bring with them, and
/// a layer no key leads to any more. Putting a key back to what `saved` has is asked
/// nothing for its number.
pub fn warnings(changes: &[Change], board: &Board, keys: &Keys, own: &[Own], saved: Option<&Saved>) -> Vec<Warning> {
    let Some(numbers) = Numbers::of(keys.protocol) else { return Vec::new() };
    let mut found: Vec<Warning> = Vec::new();
    let mut add = |w: Warning| {
        if !found.contains(&w) {
            found.push(w);
        }
    };
    let role = |layer: u8| board.roles.get(usize::from(layer)).copied();
    let mut after = keys.map.clone();
    for c in changes {
        after.set(c.at, c.to);
        if saved.is_some_and(|s| s.map.get(c.at) == Some(c.to)) {
            continue;
        }
        if let Rule::Ask(w) = rule(c.to, numbers, own, keys.macros) {
            add(w);
        }
        if does(c.to, numbers, own) == Does::Below {
            if c.at.layer() == 0 {
                add(Warning::Dead);
            } else if role(c.at.layer()).is_some_and(Role::is_base) {
                add(Warning::OtherSystem);
            }
        }
    }
    // The layers keys work on without a layer key: where nobody knows, the one in use.
    let mut bases: Vec<u8> = (0..keys.map.layers).filter(|l| role(*l).is_some_and(Role::is_base)).collect();
    if bases.is_empty() {
        bases.push(keys.base.unwrap_or(0));
    }
    for base in bases {
        let now = reached(&after, board, base, numbers);
        for layer in reached(&keys.map, board, base, numbers) {
            if !now.contains(&layer) {
                add(Warning::NoWay { layer });
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keymap::demo::DemoKeys;
    use crate::keymap::{Cell, KeepsKeys, Turn};

    const OWN: [Own; 5] = [Own::OPTION_LEFT, Own::TASK_VIEW, Own::BLUETOOTH_1, Own(20), Own(0)];

    #[test]
    fn what_could_cost_the_keyboard_its_keys_is_never_given_to_one() {
        let rule = |n| rule(n, Numbers::Twelve, &OWN, 16);
        // 4.8.7: bootloader, wipe, restart, debug, a command; the split side; the lock.
        for n in [0x7C00, 0x7C03, 0x7C01, 0x7C02, 0x7C04, 0x701E, 0x701F, 0x7C60, 0x7C61, 0x7C62, 0x7C63] {
            assert_eq!(rule(n), Rule::Never, "{n:04X}");
        }
        // Without a meaning: keys of the map's author, macros past the last, tap dance,
        // firmware modules, own keys without an entry, the reserved ones, characters.
        for n in [0x7E40, 0x7FFF, 0x7710, 0x777F, 0x5700, 0x57FF, 0x77C0, 0x7E04, 0x7E05, 0x7E3F, 0x7790, 0x7100, 0x7C30, 0x8000, 0xFFFF] {
            assert_eq!(rule(n), Rule::Never, "{n:04X}");
        }
        for (n, why) in [
            (0x7009, Warning::Typing),
            (0x7013, Warning::Rollover),
            (0x5201, Warning::Stuck),
            (0x5241, Warning::Stuck),
            (0x5261, Warning::Stuck),
            (0x52E1, Warning::Stuck),
            (0x7C7B, Warning::Stuck),
            (0x7E02, Warning::Leaves),
            (0x7E03, Warning::System),
            (0x00A5, Warning::Power),
            (0x00A6, Warning::Power),
            (0x00A7, Warning::Power),
            (0x0868, Warning::Windows),
            (0x1973, Warning::Windows),
        ] {
            assert_eq!(rule(n), Rule::Ask(why), "{n:04X}");
        }
        for n in [0x0000, 0x0001, 0x001D, 0x0106, 0x0168, 0x0806, 0x00A9, 0x5221, 0x5281, 0x7821, 0x770F, 0x7E01] {
            assert_eq!(rule(n), Rule::Free, "{n:04X}");
        }
    }

    /// The demo's keyboard with a copy of its keys.
    fn keyboard() -> (DemoKeys, Keys, Saved) {
        let mut kb = DemoKeys::q6_he_8k();
        let keys = kb.read_keys().unwrap();
        let saved = Saved { vid: kb.ids().0, pid: kb.ids().1, protocol: keys.protocol, at: 1, map: keys.map.clone() };
        (kb, keys, saved)
    }

    fn at(layer: u8, cell: &str) -> Spot {
        Spot::Key { layer, cell: cell.parse().unwrap() }
    }

    #[test]
    fn nothing_goes_out_without_a_copy_of_this_keyboard() {
        let (kb, keys, saved) = keyboard();
        let may = |change: Change, saved: &Saved| may_write(&change, kb.ids(), kb.board(), &keys, &[], saved);
        let swap = Change { at: at(2, "2.6"), was: 0x1C, to: 0x1D };
        assert_eq!(may(swap, &saved), Ok(()));
        assert!(may(swap, &Saved { pid: 0x1061, ..saved.clone() }).is_err());
        assert!(may(swap, &Saved { map: Map::empty(3, 6, 22, 1), ..saved.clone() }).is_err());
        // A cell without a key, a layer and a knob it doesn't have.
        for nowhere in [at(2, "5.3"), at(4, "2.6"), at(0, "9.0"), Spot::Knob { layer: 0, knob: 1, turn: Turn::Left }] {
            assert!(may(Change { at: nowhere, ..swap }, &saved).unwrap_err().contains("no "), "{nowhere}");
        }
        assert!(may(Change { to: 0x7C00, ..swap }, &saved).unwrap_err().contains("never"));
        assert!(may(Change { to: 0x7E0A, ..swap }, &saved).unwrap_err().contains("doesn't know"));
        // The one exception: what the copy has at this very spot.
        let mut odd = saved.clone();
        odd.map.set(at(2, "2.6"), 0x7C03);
        assert_eq!(may(Change { to: 0x7C03, ..swap }, &odd), Ok(()));
        assert!(may(Change { at: at(2, "2.7"), was: 0x18, to: 0x7C03 }, &odd).is_err());
    }

    #[test]
    fn the_last_way_to_a_layer_is_asked_about() {
        let (kb, keys, saved) = keyboard();
        let ask = |changes: &[Change]| warnings(changes, kb.board(), &keys, &[], Some(&saved));
        // The Fn key of the Windows layer leads to layer 3, that of the Mac's to layer 1.
        let fn_key = Change { at: at(2, "5.12"), was: 0x5223, to: 0x65 };
        assert_eq!(ask(&[fn_key]), [Warning::NoWay { layer: 3 }]);
        assert_eq!(ask(&[Change { at: at(0, "5.12"), was: 0x5221, to: 0x65 }]), [Warning::NoWay { layer: 1 }]);
        // Another key leads there.
        assert_eq!(ask(&[fn_key, Change { at: at(2, "3.0"), was: 0x39, to: 0x5223 }]), []);
        assert_eq!(ask(&[Change { at: at(2, "2.6"), was: 0x1C, to: 0x1D }]), []);
    }

    #[test]
    fn a_change_that_surprises_is_asked_about() {
        let (kb, keys, mut saved) = keyboard();
        let one = |layer, to| Change { at: at(layer, "2.6"), was: 0x1C, to };
        let ask = |changes: &[Change], saved: &Saved| warnings(changes, kb.board(), &keys, &[], Some(saved));
        assert_eq!(ask(&[one(0, 1)], &saved), [Warning::Dead]);
        assert_eq!(ask(&[one(2, 1)], &saved), [Warning::OtherSystem]);
        assert_eq!(ask(&[one(3, 1)], &saved), [], "that is what a Fn layer is for");
        assert_eq!(ask(&[one(2, 0x5263), one(3, 0x5263)], &saved), [Warning::Stuck], "once");
        // Putting back what was there is no surprise.
        saved.map.set(at(2, "2.6"), 0x5263);
        assert_eq!(ask(&[one(2, 0x5263)], &saved), []);
        let cell = Cell { row: 2, col: 6 };
        assert_eq!(keys.map.key(2, cell), Some(0x1C));
    }
}
