//! What a key can be given, in groups for a list to choose from. Only what the keyboard's
//! firmware is known to have (section 4.8 of `docs/protocols/via-keymaps.md`): a number
//! whose part isn't built in does nothing.

use super::boards::{Board, Own, Role};
use super::does::{BELOW, HELD_LAYER, NEXT_KEY_LAYER, NOTHING, Numbers, TOGGLED_LAYER};
use super::rules::{Rule, rule};
use super::Keys;
use serde::Serialize;

/// A group of numbers, by a name the website has words for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Group {
    pub group: &'static str,
    pub numbers: Vec<u16>,
}

/// What a key of this keyboard can be given: nothing [`rule`] forbids.
pub fn offered(board: &Board, keys: &Keys, own: &[Own]) -> Vec<Group> {
    let Some(numbers) = Numbers::of(keys.protocol) else { return Vec::new() };
    let has = |n: u16| keys.map.keys.contains(&n);
    let mut typing: Vec<u16> = (0x04..=0x1D).chain(0x1E..=0x27).collect();
    typing.extend([0x2D, 0x2E, 0x2F, 0x30]);
    // Left of Enter: European boards have a number of their own for it; Windows sees one key.
    typing.push(if has(0x32) { 0x32 } else { 0x31 });
    typing.extend([0x33, 0x34, 0x35, 0x36, 0x37, 0x38, 0x64]);
    typing.extend([0x87, 0x88, 0x89, 0x8A, 0x8B].into_iter().filter(|n| has(*n)));
    let editing = vec![
        0x28, 0x2C, 0x2A, 0x2B, 0x29, 0x39, 0x4C, 0x49, 0x4A, 0x4D, 0x4B, 0x4E, 0x52, 0x51, 0x50, 0x4F, 0x46, 0x47, 0x48, 0x65,
    ];
    let numpad = vec![0x62, 0x59, 0x5A, 0x5B, 0x5C, 0x5D, 0x5E, 0x5F, 0x60, 0x61, 0x63, 0x54, 0x55, 0x56, 0x57, 0x58, 0x53];
    let media = vec![0xA9, 0xAA, 0xA8, 0xAE, 0xAB, 0xAC, 0xAD, 0xBD, 0xBE];
    let programs = vec![0xB2, 0xB3, 0xB1, 0xAF, 0xB5, 0xB6, 0xB7, 0xB9, 0xB4, 0xBA];
    let mouse = vec![0xD1, 0xD2, 0xD3, 0xD4, 0xD5, 0xD9, 0xDA, 0xDB, 0xDC, 0xCD, 0xCE, 0xCF, 0xD0];
    // The numbers the board's own map has: those of white or red lights, or those of all colours.
    let one_colour = keys.map.keys.iter().any(|n| (0x7800..=0x7806).contains(n)) && !keys.map.keys.iter().any(|n| (0x7820..=0x782A).contains(n));
    let lights = if one_colour { vec![0x7802, 0x7805, 0x7804, 0x7803] } else { (0x7820..=0x782A).collect() };
    // The layers that aren't there from the start.
    let above: Vec<u16> = (0..keys.map.layers)
        .filter(|l| match board.roles.get(usize::from(*l)) {
            Some(role) => !role.is_base() && *role != Role::Empty,
            None => *l > 0,
        })
        .map(u16::from)
        .collect();
    let layers = [HELD_LAYER, NEXT_KEY_LAYER, TOGGLED_LAYER].iter().flat_map(|first| above.iter().map(move |l| first + l)).collect();
    // Option and Command are the modifiers under another name. A board nobody confirmed the
    // list of may have a switch for its profiles instead of these keys.
    let plain = [Own::OPTION_LEFT, Own::OPTION_RIGHT, Own::COMMAND_LEFT, Own::COMMAND_RIGHT];
    let offer = |o: &Own| !plain.contains(o) && (board.own.confirmed || !o.is_profile());
    let own_keys = own.iter().enumerate().filter(|(_, o)| offer(o)).map(|(i, _)| numbers.own_keys() + i as u16).collect();
    let all = [
        ("typing", typing),
        ("editing", editing),
        ("modifiers", (0xE0..=0xE7).collect()),
        ("f_keys", (0x3A..=0x45).chain(0x68..=0x73).collect()),
        ("numpad", numpad),
        ("media", media),
        ("programs", programs),
        ("mouse", mouse),
        ("lights", lights),
        ("layers", layers),
        ("own", own_keys),
        ("system", vec![0xA6, 0xA7, 0xA5, 0x7C16]),
        ("none", vec![NOTHING, BELOW]),
    ];
    all.into_iter()
        .map(|(group, list)| Group { group, numbers: list.into_iter().filter(|n| rule(*n, numbers, own, keys.macros) != Rule::Never).collect() })
        .filter(|g| !g.numbers.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keymap::demo::DemoKeys;
    use crate::keymap::does::{Does, does};
    use crate::keymap::own::order;
    use crate::keymap::{KeepsKeys, Spot};

    fn of(groups: &[Group], name: &str) -> Vec<u16> {
        groups.iter().find(|g| g.group == name).map(|g| g.numbers.clone()).unwrap_or_default()
    }

    #[test]
    fn everything_offered_is_known_and_allowed_and_there_once() {
        let mut kb = DemoKeys::q6_he_8k();
        let keys = kb.read_keys().unwrap();
        let own = order(kb.board(), Numbers::Twelve, &keys.map);
        let groups = offered(kb.board(), &keys, &own);
        let mut all: Vec<u16> = groups.iter().flat_map(|g| g.numbers.clone()).collect();
        for n in &all {
            assert_ne!(does(*n, Numbers::Twelve, &own), Does::Unknown, "{n:04X}");
        }
        let n = all.len();
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), n);
        // Y and Z, the "<" key an American board lacks, the Fn layers of both systems.
        assert!([0x1C, 0x1D, 0x64].iter().all(|n| of(&groups, "typing").contains(n)));
        assert_eq!(of(&groups, "layers"), [0x5221, 0x5223, 0x5281, 0x5283, 0x5261, 0x5263]);
        // Its own keys without the modifiers and the profiles its switch chooses.
        assert_eq!(of(&groups, "own"), [0x7E04, 0x7E05, 0x7E06, 0x7E07, 0x7E08, 0x7E09, 0x7E0A]);
        assert_eq!(of(&groups, "lights").len(), 11);
    }

    #[test]
    fn a_board_without_known_layers_or_own_keys_offers_none_of_them() {
        let mut kb = DemoKeys::q6_he_8k();
        let mut keys = kb.read_keys().unwrap();
        let mut board = kb.board().clone();
        board.roles.clear();
        // White lights, and the European number for the key left of Enter.
        keys.map.keys.iter_mut().filter(|n| (0x7820..=0x782A).contains(*n)).for_each(|n| *n = 0x7805);
        keys.map.set(Spot::Key { layer: 0, cell: "3.12".parse().unwrap() }, 0x32);
        let groups = offered(&board, &keys, &[]);
        assert!(of(&groups, "own").is_empty());
        assert_eq!(of(&groups, "layers")[..3], [0x5221, 0x5222, 0x5223]);
        assert_eq!(of(&groups, "lights"), [0x7802, 0x7805, 0x7804, 0x7803]);
        assert!(of(&groups, "typing").contains(&0x32) && !of(&groups, "typing").contains(&0x31));
        keys.protocol = 9;
        assert_eq!(offered(&board, &keys, &[]), []);
    }
}
