//! The keys Windows has given Candela, kept in line with the ones the settings ask for.
//!
//! A digit of the number pad is a different key to Windows while Num Lock is off
//! (Numpad1 is End then), so a hotkey on one also registers that key with the same
//! modifiers, its twin, but only while Num Lock is off: Ctrl+Numpad4 mustn't take Ctrl+Left
//! from every program the rest of the time. A twin another hotkey has stays that one's: the
//! digit then works with Num Lock on only.

use super::Wanted;
use candela_osd::Hotkey;
use std::collections::{BTreeMap, BTreeSet};

/// Registers keys with the system: Windows, or a pretend one in tests.
pub(crate) trait Keys {
    /// Whether it gave the key. `repeat`: holding the key goes on pressing it.
    fn register(&mut self, number: i32, key: &Hotkey, repeat: bool) -> bool;
    fn unregister(&mut self, number: i32);
    /// Whether Num Lock is on, so that the number pad's digits send digits.
    fn num_lock(&self) -> bool;
}

/// The keys registered now, by the number Windows knows each by; and the number pad's
/// twins, each as its hotkey with the twin's key.
#[derive(Default)]
pub(crate) struct Registered(BTreeMap<i32, Wanted>, BTreeMap<i32, Wanted>);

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
        // The twins, while Num Lock is off: a digit's key then, where no hotkey has that key.
        let off = !keys.num_lock();
        let twins: Vec<Wanted> = wanted
            .iter()
            .filter(|_| off)
            .filter_map(|w| {
                let twin = w.key.numpad_twin()?;
                (!wanted.iter().any(|o| o.key == twin)).then(|| Wanted { key: twin, ..w.clone() })
            })
            .collect();
        self.1.retain(|number, now| {
            let next = twins.iter().find(|w| same_key(w, now));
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
            let number = self.free();
            if keys.register(number, &want.key, want.action.repeats()) {
                self.0.insert(number, want.clone());
            } else {
                refused.insert(want.id.clone());
            }
        }
        // A twin another program has is no refusal: the digit works with Num Lock on.
        for twin in twins {
            if self.1.values().any(|now| same_key(now, &twin)) || !self.0.values().any(|now| now.id == twin.id) {
                continue;
            }
            let number = self.free();
            if keys.register(number, &twin.key, twin.action.repeats()) {
                self.1.insert(number, twin);
            }
        }
        refused
    }

    /// The lowest number neither a key nor a twin has.
    fn free(&self) -> i32 {
        (1..).find(|n| !self.0.contains_key(n) && !self.1.contains_key(n)).unwrap_or(1)
    }

    /// What the key with this number is for (a twin: its hotkey, with the twin's key).
    pub(crate) fn get(&self, number: i32) -> Option<&Wanted> {
        self.0.get(&number).or_else(|| self.1.get(&number))
    }

    /// Whether a digit of the number pad is among the keys: then Num Lock matters.
    pub(crate) fn has_digit(&self) -> bool {
        self.0.values().any(|now| now.key.numpad_twin().is_some())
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
        num_lock: bool,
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
        fn num_lock(&self) -> bool {
            self.num_lock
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
    fn a_number_pad_digit_registers_its_key_with_num_lock_off_too_unless_a_hotkey_has_it() {
        let (mut fake, mut now) = (Fake::default(), Registered::default());
        let one = [want("k1", "Ctrl+Numpad1", Action::LightingToggle)];
        assert!(now.sync(&one, &mut fake).is_empty());
        assert_eq!(fake.log, ["+1 Ctrl+Numpad1", "+2 Ctrl+End"]);
        // A press of either is the hotkey's; the twin's has its own key, to look whether it is down.
        assert_eq!((now.get(1).map(|w| w.id.as_str()), now.get(2).map(|w| w.id.as_str())), (Some("k1"), Some("k1")));
        assert_eq!(now.get(2).map(|w| w.key.to_string()).as_deref(), Some("Ctrl+End"));
        assert_eq!(now.ids(), ["k1".to_string()].into());
        // Another hotkey on Ctrl+End: it has that key, and the digit works with Num Lock on only.
        fake.log.clear();
        let both = [one[0].clone(), want("k2", "Ctrl+End", Action::ProfileNext)];
        assert!(now.sync(&both, &mut fake).is_empty());
        assert_eq!(fake.log, ["-2", "+2 Ctrl+End"]);
        assert_eq!(now.get(2).map(|w| w.id.as_str()), Some("k2"));
        // Gone, both go.
        now.sync(&[], &mut fake);
        assert!(fake.on.is_empty());
    }

    #[test]
    fn the_key_a_digit_sends_with_num_lock_off_is_other_programs_while_num_lock_is_on() {
        let (mut fake, mut now) = (Fake { num_lock: true, ..Fake::default() }, Registered::default());
        let one = [want("k1", "Ctrl+Numpad4", Action::LightingToggle)];
        assert!(!now.has_digit());
        now.sync(&one, &mut fake);
        assert_eq!(fake.log, ["+1 Ctrl+Numpad4"], "Ctrl+Left goes on moving by words");
        assert!(now.has_digit(), "Num Lock is looked at");
        // Num Lock off: taken too. On again: given back.
        fake.log.clear();
        fake.num_lock = false;
        now.sync(&one, &mut fake);
        fake.num_lock = true;
        now.sync(&one, &mut fake);
        assert_eq!(fake.log, ["+2 Ctrl+Left", "-2"]);
        now.sync(&[want("k2", "Ctrl+Alt+L", Action::ProfileNext)], &mut fake);
        assert!(!now.has_digit());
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
