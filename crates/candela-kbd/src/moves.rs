//! Changing keys over. A move is always a [`Swap`] of two places, so no key ever gets
//! lost: whatever was at the place a letter goes to takes the place it came from.

use crate::layout::Layout;
use crate::places::{self, Place};
use std::collections::BTreeMap;
use std::fmt;

/// Two places that change keys, by scan code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Swap(pub u8, pub u8);

/// Why two places can't change keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CantMove {
    /// No character key sits there: only those can move, never Shift or Enter.
    NotACharacterKey(u8),
    /// The layout has no key at that place.
    NoKey(Place),
}

impl fmt::Display for CantMove {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            CantMove::NotACharacterKey(scan) => write!(f, "only keys that type a character can move, and {scan:02x} isn't one"),
            CantMove::NoKey(place) => write!(f, "this layout has no key at {}", place.code),
        }
    }
}

impl std::error::Error for CantMove {}

impl Layout {
    /// Changes two keys over. A place changed with itself stays as it is.
    pub fn swap(&mut self, Swap(a, b): Swap) -> Result<(), CantMove> {
        for scan in [a, b] {
            let place = places::by_scan(scan).ok_or(CantMove::NotACharacterKey(scan))?;
            self.key_at(scan).ok_or(CantMove::NoKey(place))?;
        }
        self.keys.swap(usize::from(a), usize::from(b));
        Ok(())
    }

    /// Changes several pairs over, one after the other. Nothing moves when one of them
    /// can't.
    pub fn swap_all(&mut self, swaps: &[Swap]) -> Result<(), CantMove> {
        let mut moved = self.clone();
        for swap in swaps {
            moved.swap(*swap)?;
        }
        *self = moved;
        Ok(())
    }

    /// The swaps that put every letter where `other` has it: none when they are there
    /// already. Letters are the keys A to Z, so a layout whose own letters aren't Latin
    /// (Russian, Greek) moves by the Latin letter each key stands for in shortcuts.
    pub fn letters_as(&self, other: &Layout) -> Vec<Swap> {
        let mut moved = self.clone();
        let mut swaps = Vec::new();
        for letter in b'A'..=b'Z' {
            // A letter goes to its place once and never leaves it again: later letters
            // go to other places, and what they push away was not there to stay.
            if let (Some(from), Some(to)) = (moved.place_of(letter), other.place_of(letter))
                && from != to
                && moved.swap(Swap(from, to)).is_ok()
            {
                swaps.push(Swap(from, to));
            }
        }
        swaps
    }

    /// The place of a key by its virtual-key code, among the places with character keys.
    pub fn place_of(&self, key: u8) -> Option<u8> {
        places::PLACES.iter().map(|p| p.scan).find(|scan| self.key_at(*scan) == Some(key))
    }
}

/// Where the keys end up: for each place that gets another key, the place that key came
/// from. Swaps that cancel out leave nothing.
pub fn result(swaps: &[Swap]) -> BTreeMap<u8, u8> {
    let mut from = BTreeMap::new();
    for Swap(a, b) in swaps {
        let (at_a, at_b) = (from.get(a).copied().unwrap_or(*a), from.get(b).copied().unwrap_or(*b));
        from.insert(*a, at_b);
        from.insert(*b, at_a);
    }
    from.retain(|to, from| to != from);
    from
}

/// The fewest swaps that end the same way, and always the same ones for the same end:
/// what is kept of a layout doesn't depend on the way there.
pub fn tidy(swaps: &[Swap]) -> Vec<Swap> {
    let wanted = result(swaps);
    // The key at each place so far, named by the place it came from.
    let mut now: BTreeMap<u8, u8> = wanted.keys().map(|place| (*place, *place)).collect();
    let mut out = Vec::new();
    for (place, key) in &wanted {
        // The keys that move only change places among each other, so it is one of these.
        let Some(at) = now.iter().find(|(_, k)| *k == key).map(|(at, _)| *at) else { continue };
        if at != *place {
            let other = now.insert(*place, *key).unwrap_or(*place);
            now.insert(at, other);
            out.push(Swap(*place, at));
        }
    }
    out
}
