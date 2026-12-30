//! The order of a board's own keys. Which function has which number differs between
//! boards, sometimes between two firmwares of one, and the board can't be asked. But
//! Keychron's maps put these keys in the same places on nearly every board, so the map as
//! it was delivered shows which order it is (section 4.9 of
//! `docs/protocols/via-keymaps.md`).

use super::boards::{Board, Own, Role};
use super::does::Numbers;
use super::{Cell, Map};

/// The first two of a board's own keys on its first wired keyboards, which newer firmware
/// no longer has: it uses the standard numbers for them.
const STANDARD: [(Own, u16); 2] = [(Own::MISSION_CONTROL, 0xC1), (Own::LAUNCHPAD, 0xC2)];

/// What each of the board's own keys does, in order; [`Own`] 0 for one that isn't known,
/// and nothing at all where the map fits none of the board's lists. `map`: as it was
/// delivered, as far as there is a copy of that.
pub fn order(board: &Board, numbers: Numbers, map: &Map) -> Vec<Own> {
    let first = numbers.own_keys();
    let index = |n: u16| n.checked_sub(first).filter(|i| *i < 0x40).map(usize::from);
    // A firmware without any may not have them.
    if !map.keys.iter().any(|n| index(*n).is_some()) {
        return Vec::new();
    }
    let seen: Vec<(usize, Own)> = usual_places(board, map)
        .into_iter()
        .filter_map(|(layer, cell, own)| Some((index(map.key(layer, cell)?)?, own)))
        .collect();
    // How many of the keys in their usual places a list explains, and how many it doesn't.
    let fits = |list: &[Own]| {
        let same = seen.iter().filter(|(i, own)| list.get(*i) == Some(own)).count();
        let other = seen.iter().filter(|(i, own)| list.get(*i).is_none_or(|o| o != own && o.0 != 0)).count();
        (same, other)
    };
    let good = |(same, other): (usize, usize)| if board.own.confirmed { same >= other } else { same > other };
    let best = board.own.lists.iter().map(|l| fits(l)).filter(|f| good(*f)).map(|(same, _)| same).max();
    let lists: Vec<&Vec<Own>> = board.own.lists.iter().filter(|l| good(fits(l)) && Some(fits(l).0) == best).collect();
    let Some(longest) = lists.iter().map(|l| l.len()).max() else { return Vec::new() };
    // Where two lists fit as well as each other, what both say.
    let agreed = |i: usize| {
        let first = lists[0].get(i).copied().unwrap_or(Own(0));
        if lists.iter().all(|l| l.get(i) == Some(&first)) { first } else { Own(0) }
    };
    let mut own: Vec<Own> = (0..longest).map(agreed).collect();
    for (i, (key, standard)) in STANDARD.iter().enumerate() {
        if own.get(i) == Some(key) && map.keys.contains(standard) && !map.keys.contains(&(first + i as u16)) {
            own[i] = Own(0);
        }
    }
    own
}

/// Where Keychron's maps have which of a board's own keys: layer, cell, function.
fn usual_places(board: &Board, map: &Map) -> Vec<(u8, Cell, Own)> {
    let layer = |role: Role| board.roles.iter().position(|r| *r == role).map(|i| i as u8);
    let (Some(mac), Some(windows)) = (layer(Role::Mac), layer(Role::Windows)) else { return Vec::new() };
    let (mac_fn, windows_fn, second_fn) = (layer(Role::MacFn), layer(Role::WindowsFn), layer(Role::Fn));
    let mut all = Vec::new();
    let mut add = |layer: Option<u8>, cell: Option<Cell>, own: Own| {
        if let (Some(layer), Some(cell)) = (layer, cell) {
            all.push((layer, cell, own));
        }
    };
    // The cell that types a key on the Windows layer.
    let types = |n: u16| board.cells().find(|c| map.key(windows, *c) == Some(n));
    let row_of = |cell: Cell| {
        let mut row: Vec<_> = board.keys.iter().filter(|k| k.cell.row == cell.row).collect();
        row.sort_by(|a, b| a.x.total_cmp(&b.x));
        row.into_iter().map(|k| k.cell).collect::<Vec<_>>()
    };
    // Beside the space bar: Option and Command on its left; Command and Option on its right.
    if let (Some(ctrl), Some(space)) = (types(0xE0), types(0x2C)) {
        let row = row_of(space);
        let place = |cell: Cell| row.iter().position(|c| *c == cell);
        if let (Some(ctrl), Some(space)) = (place(ctrl), place(space))
            && ctrl < space
        {
            let is_own = |c: &&Cell| map.key(mac, **c).is_some_and(|n| (0x7E00..=0x7F3F).contains(&n));
            let left: Vec<&Cell> = row[ctrl + 1..space].iter().filter(is_own).collect();
            let right: Vec<&Cell> = row[space + 1..].iter().filter(is_own).collect();
            // One alone could be either.
            if let [option, command] = left[..] {
                add(Some(mac), Some(*option), Own::OPTION_LEFT);
                add(Some(mac), Some(*command), Own::COMMAND_LEFT);
            }
            if let [command, option, ..] = right[..] {
                add(Some(mac), Some(*command), Own::COMMAND_RIGHT);
                add(Some(mac), Some(*option), Own::OPTION_RIGHT);
            }
        }
    }
    let digits = [types(0x1E), types(0x1F), types(0x20), types(0x21)];
    let (f3, f4) = (types(0x3C), types(0x3D));
    let wireless = |add: &mut dyn FnMut(Option<u8>, Option<Cell>, Own), keys: [Option<Cell>; 4]| {
        for (cell, own) in keys.into_iter().zip([Own::BLUETOOTH_1, Own::BLUETOOTH_2, Own::BLUETOOTH_3, Own::RECEIVER]) {
            add(mac_fn, cell, own);
            add(windows_fn, cell, own);
        }
    };
    if f3.is_some() {
        add(Some(mac), f3, Own::MISSION_CONTROL);
        add(Some(mac), f4, Own::LAUNCHPAD);
        add(windows_fn, f3, Own::TASK_VIEW);
        add(windows_fn, f4, Own::FILE_EXPLORER);
        let print = types(0x46);
        let beside = print.and_then(|p| {
            let row = row_of(p);
            row.iter().position(|c| *c == p).and_then(|i| row.get(i + 1).copied())
        });
        add(Some(mac), print, Own::SCREENSHOT);
        add(Some(mac), beside, Own::SIRI);
        add(Some(windows), beside, Own::CORTANA);
        wireless(&mut add, digits);
        add(mac_fn, types(0x05), Own::BATTERY);
        add(windows_fn, types(0x05), Own::BATTERY);
    } else {
        add(mac_fn, digits[2], Own::MISSION_CONTROL);
        add(mac_fn, digits[3], Own::LAUNCHPAD);
        add(windows_fn, digits[2], Own::TASK_VIEW);
        add(windows_fn, digits[3], Own::FILE_EXPLORER);
        add(mac_fn, types(0x0F), Own::SCREENSHOT);
        wireless(&mut add, [types(0x14), types(0x1A), types(0x08), types(0x15)]);
        add(second_fn, types(0x05), Own::BATTERY);
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keymap::boards::OwnKeys;
    use crate::keymap::demo::DemoKeys;
    use crate::keymap::{KeepsKeys, Spot};

    /// The Q6 HE 8K with its map as delivered.
    fn delivered() -> (Board, Map) {
        let mut kb = DemoKeys::q6_he_8k();
        (kb.board().clone(), kb.read_keys().unwrap().map)
    }

    fn put(map: &mut Map, layer: u8, cell: &str, n: u16) {
        map.set(Spot::Key { layer, cell: cell.parse().unwrap() }, n);
    }

    #[test]
    fn the_map_as_delivered_confirms_the_boards_list() {
        let (board, map) = delivered();
        let own = order(&board, Numbers::Twelve, &map);
        assert_eq!(own, board.own.lists[0]);
        assert!(usual_places(&board, &map).len() >= 9);
    }

    #[test]
    fn a_map_that_contradicts_the_list_leaves_its_keys_unnamed() {
        let (board, mut map) = delivered();
        // Another firmware: Mission Control and Launchpad first, everything after them moved.
        for (layer, cell, n) in [
            (0, "5.1", 0x7E02), (0, "5.2", 0x7E04), (0, "5.10", 0x7E05), (0, "5.11", 0x7E03), (0, "0.3", 0x7E00), (0, "0.4", 0x7E01),
        ] {
            put(&mut map, layer, cell, n);
        }
        assert_eq!(order(&board, Numbers::Twelve, &map), []);
        // Two lists: the one that fits is it.
        let mut two = board.clone();
        let mut moved = board.own.lists[0].clone();
        moved.rotate_left(4);
        let other = [vec![Own::MISSION_CONTROL, Own::LAUNCHPAD], board.own.lists[0][..4].to_vec(), board.own.lists[0][6..].to_vec()].concat();
        two.own = OwnKeys { lists: vec![board.own.lists[0].clone(), other.clone()], confirmed: false };
        assert_eq!(order(&two, Numbers::Twelve, &map), other);
        two.own.lists = vec![moved];
        assert_eq!(order(&two, Numbers::Twelve, &map), []);
    }

    #[test]
    fn two_lists_that_fit_as_well_give_what_both_say() {
        let (mut board, map) = delivered();
        let list = board.own.lists[0].clone();
        let mut longer = list.clone();
        *longer.last_mut().unwrap() = Own::BATTERY;
        longer.push(Own(20));
        board.own.lists = vec![list.clone(), longer];
        let own = order(&board, Numbers::Twelve, &map);
        assert_eq!(own[..list.len() - 1], list[..list.len() - 1]);
        assert_eq!(own[list.len() - 1..], [Own(0), Own(0)]);
    }

    #[test]
    fn a_firmware_without_own_keys_has_none() {
        let (board, mut map) = delivered();
        map.keys.iter_mut().filter(|n| (0x7E00..0x7E40).contains(*n)).for_each(|n| *n = 0);
        assert_eq!(order(&board, Numbers::Twelve, &map), []);
    }

    #[test]
    fn newer_firmware_of_the_first_boards_has_no_first_two() {
        let (mut board, mut map) = delivered();
        board.own = OwnKeys { lists: vec![[vec![Own::MISSION_CONTROL, Own::LAUNCHPAD], board.own.lists[0][..4].to_vec()].concat()], confirmed: true };
        for (cell, n) in [("5.1", 0x7E02), ("5.2", 0x7E04), ("5.10", 0x7E05), ("5.11", 0x7E03), ("0.3", 0xC1), ("0.4", 0xC2), ("0.14", 0), ("0.15", 0)] {
            put(&mut map, 0, cell, n);
        }
        [(2, "0.15"), (3, "0.3"), (3, "0.4")].iter().for_each(|(layer, cell)| put(&mut map, *layer, cell, 1));
        assert_eq!(order(&board, Numbers::Twelve, &map), [Own(0), Own(0), Own::OPTION_LEFT, Own::OPTION_RIGHT, Own::COMMAND_LEFT, Own::COMMAND_RIGHT]);
    }

    #[test]
    fn a_key_moved_since_doesnt_unname_a_confirmed_list() {
        let (mut board, mut map) = delivered();
        board.own.confirmed = true;
        // The user swapped Option and Command on both sides.
        for (cell, n) in [("5.1", 0x7E02), ("5.2", 0x7E00), ("5.10", 0x7E01), ("5.11", 0x7E03)] {
            put(&mut map, 0, cell, n);
        }
        assert_eq!(order(&board, Numbers::Twelve, &map), board.own.lists[0]);
    }
}
