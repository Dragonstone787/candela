//! The keys Windows has given Candela, kept in line with the ones the settings ask for.

use super::Wanted;
use candela_osd::Hotkey;
use std::collections::{BTreeMap, BTreeSet};

/// Registers keys with the system: Windows, or a pretend one in tests.
pub(crate) trait Keys {
    /// Whether it gave the key. `repeat`: holding the key goes on pressing it.
    fn register(&mut self, number: i32, key: &Hotkey, repeat: bool) -> bool;
    fn unregister(&mut self, number: i32);
}

/// The keys registered now, by the number Windows knows each by.
#[derive(Default)]
pub(crate) struct Registered(BTreeMap<i32, Wanted>);

/// Whether Windows has to be asked again for `b` when it gave the key for `a`.
fn same_key(a: &Wanted, b: &Wanted) -> bool {
    a.id == b.id && a.key == b.key && a.action.repeats() == b.action.repeats()
}

impl Registered {
    /// Registers what `wanted` has and isn't registered yet, a key that was refused before
    /// too. Keys that changed or went are let go first, so one that moved to another
    /// hotkey is free for it. Returns the ids of the hotkeys whose key was refused.
    pub(crate) fn sync(&mut self, wanted: &[Wanted], keys: &mut dyn Keys) -> BTreeSet<String> {
        self.0.retain(|number, now| {
            let next = wanted.iter().find(|w| same_key(w, now));
            match next {
                Some(next) => now.action = next.action.clone(),
                None => keys.unregister(*number),
            }
            next.is_some()
        });
        let mut refused = BTreeSet::new();
        for want in wanted {
            if self.0.values().any(|now| same_key(now, want)) {
                continue;
            }
            let number = (1..).find(|n| !self.0.contains_key(n)).unwrap_or(1);
            if keys.register(number, &want.key, want.action.repeats()) {
                self.0.insert(number, want.clone());
            } else {
                refused.insert(want.id.clone());
            }
        }
        refused
    }

    /// What the key with this number is for.
    pub(crate) fn get(&self, number: i32) -> Option<&Wanted> {
        self.0.get(&number)
    }

    /// The hotkeys that have their key.
    pub(crate) fn ids(&self) -> BTreeSet<String> {
        self.0.values().map(|w| w.id.clone()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quick::Action;

    /// Gives every key but those in `taken`, and notes what it was asked.
    #[derive(Default)]
    struct Fake {
        taken: Vec<Hotkey>,
        on: BTreeMap<i32, Hotkey>,
        log: Vec<String>,
    }

    impl Keys for Fake {
        fn register(&mut self, number: i32, key: &Hotkey, repeat: bool) -> bool {
            self.log.push(format!("+{number} {key}{}", if repeat { " repeat" } else { "" }));
            let free = !self.taken.contains(key) && !self.on.values().any(|k| k == key);
            if free {
                self.on.insert(number, *key);
            }
            free
        }
        fn unregister(&mut self, number: i32) {
            self.log.push(format!("-{number}"));
            self.on.remove(&number);
        }
    }

    fn want(id: &str, key: &str, action: Action) -> Wanted {
        Wanted { id: id.into(), key: Hotkey::parse(key).unwrap().unwrap(), action }
    }

    #[test]
    fn keys_are_registered_moved_and_let_go() {
        let (mut fake, mut now) = (Fake::default(), Registered::default());
        let two = [want("k1", "Ctrl+Alt+L", Action::LightingToggle), want("k2", "Ctrl+Alt+Up", Action::BrightnessUp)];
        assert!(now.sync(&two, &mut fake).is_empty());
        assert_eq!(fake.log, ["+1 Ctrl+Alt+L", "+2 Ctrl+Alt+Up repeat"]);
        assert_eq!(now.get(1).map(|w| w.id.as_str()), Some("k1"));
        // The same key for another hotkey: let go first, then taken again.
        fake.log.clear();
        let moved = [want("k3", "Ctrl+Alt+L", Action::ProfileNext)];
        assert!(now.sync(&moved, &mut fake).is_empty());
        assert_eq!(fake.log, ["-1", "-2", "+1 Ctrl+Alt+L"]);
        // Unchanged keys aren't touched, only what they do.
        fake.log.clear();
        now.sync(&[want("k3", "Ctrl+Alt+L", Action::CoolingCycle)], &mut fake);
        assert!(fake.log.is_empty());
        assert_eq!(now.get(1).map(|w| &w.action), Some(&Action::CoolingCycle));
        // Holding it repeats from now on, which Windows has to know.
        now.sync(&[want("k3", "Ctrl+Alt+L", Action::BrightnessDown)], &mut fake);
        assert_eq!(fake.log, ["-1", "+1 Ctrl+Alt+L repeat"]);
        now.sync(&[], &mut fake);
        assert!(fake.on.is_empty() && now.ids().is_empty());
    }

    #[test]
    fn a_key_another_program_has_is_tried_again() {
        let two = [want("k1", "Ctrl+Alt+L", Action::LightingToggle), want("k2", "Ctrl+Alt+C", Action::CoolingCycle)];
        let (mut fake, mut now) = (Fake { taken: vec![two[0].key], ..Fake::default() }, Registered::default());
        assert_eq!(now.sync(&two, &mut fake), ["k1".to_string()].into());
        assert_eq!(now.ids(), ["k2".to_string()].into());
        // The other program closed.
        fake.taken.clear();
        assert!(now.sync(&two, &mut fake).is_empty());
        assert_eq!(now.ids().len(), 2);
    }
}
