//! "Press a key": a hotkey that presses other keys, as if they were pressed on the
//! keyboard ([`crate::quick::Action::KeyPress`]). They are down for as long as the hotkey's
//! own key is, so that a stick's button can be a key in a game.
//!
//! - **Only a key that somebody presses does it.** Not the website, `candela do`, the
//!   Stream Deck plugin or Home Assistant: the service may have an administrator's rights,
//!   and what it types reaches every window ([`crate::quick::ONLY_A_KEY_PRESSES`]).
//! - **One key with its modifiers**, never a row of them, and nothing repeats by itself.
//! - **The modifiers of the hotkey itself are lifted.** With Ctrl+Alt+K for F5 the program
//!   in front would get Ctrl+Alt+F5 otherwise. They aren't put back: whether they are still
//!   held can't be told then, and a modifier that stays down for good is worse than one
//!   that has to be pressed again. Any other that is held stays: with a stick's button
//!   alone as the hotkey, Shift is what somebody runs with in a game.
//! - **None of Candela's own hotkeys** is pressed: two that press each other would never
//!   end. Nor does a key Candela presses set one off with what the user holds besides
//!   ([`from_candela`]).
//! - **Candela counts the keys it holds** ([`Holding`]): two hotkeys that press the same key,
//!   or share Shift, let go of it with the last one. The count is asked before Windows is:
//!   Windows can't tell Candela's Shift from the user's.
//! - **A key-up Windows couldn't take** (the permission prompt or the lock screen was in
//!   front) is sent again once Candela's desktop is back, if the key is still down.

use super::{Wanted, lock};
use crate::quick::{Action, Done, Refused};
use crate::state::AppState;
use candela_osd::Hotkey;
use std::collections::BTreeMap;
use std::sync::Mutex;
use std::sync::atomic::Ordering;
use std::time::Duration;

/// Down for at least this long: a game that looks once a frame has to see it.
const AT_LEAST: Duration = Duration::from_millis(40);
/// How often it is looked whether the hotkey's key is still down.
const LOOK: Duration = Duration::from_millis(10);

/// The keys can't be pressed: one of Candela's own hotkeys.
pub(crate) const OWN: &str = "That key is a hotkey of Candela's, so Candela can't press it";
/// Windows didn't take them.
pub(crate) const NOT_TAKEN: &str = "Windows didn't take the key press";

/// Windows' codes of the modifiers, the left one of each first.
pub(super) const CTRL: [u32; 2] = [0xA2, 0xA3];
pub(super) const ALT: [u32; 2] = [0xA4, 0xA5];
pub(super) const SHIFT: [u32; 2] = [0xA0, 0xA1];
pub(super) const WIN: [u32; 2] = [0x5B, 0x5C];
/// A code no key has. Pressed before Alt or Win is lifted, it keeps the window's menu and
/// the start menu from opening: they do when nothing came in between.
const NOBODYS: u32 = 0xE8;

/// A key that goes down (`true`) or up.
pub(super) type Step = (u32, bool);

/// What presses keys: Windows, or a pretend in tests.
pub(super) trait Typist: Send + Sync {
    /// Those of the modifiers' codes that are down now.
    fn held(&self) -> Vec<u32>;
    /// Does the steps in one go; whether they were taken.
    fn send(&self, steps: &[Step]) -> bool;
    /// Whether the desktop in front is the user's own, not the permission prompt's or the
    /// lock screen's, where Windows takes no key from Candela.
    fn own_desktop(&self) -> bool;
    /// Whether the key with this code is down now.
    fn is_down(&self, code: u32) -> bool;
}

/// The keys Candela holds down, each with how many hotkeys hold it.
#[derive(Default)]
pub(crate) struct Holding(Mutex<BTreeMap<u32, usize>>);

impl Holding {
    /// Counts the keys `steps` press. One that another hotkey holds already isn't pressed
    /// again.
    fn down(counts: &mut BTreeMap<u32, usize>, steps: Vec<Step>) -> Vec<Step> {
        let pressed = |&(code, down): &Step| {
            !down || {
                let count = counts.entry(code).or_default();
                *count += 1;
                *count == 1
            }
        };
        steps.into_iter().filter(pressed).collect()
    }

    /// Counts the keys `steps` let go of. One that another hotkey still holds stays down.
    fn up(counts: &mut BTreeMap<u32, usize>, steps: Vec<Step>) -> Vec<Step> {
        let let_go = |&(code, down): &Step| match counts.get_mut(&code) {
            Some(count) if !down => {
                *count -= 1;
                let last = *count == 0;
                if last {
                    counts.remove(&code);
                }
                last
            }
            _ => true,
        };
        steps.into_iter().filter(let_go).collect()
    }
}

/// Whether `key` would be set off by a key Candela holds down itself, with what the user
/// holds besides: Shift+F5 while a stick's button presses F5.
#[cfg_attr(not(windows), allow(dead_code))]
pub(super) fn from_candela(state: &AppState, key: &Hotkey) -> bool {
    key.heard().is_none() && lock(&state.hotkeys.holding.0).contains_key(&key.vk)
}

/// A key's place on the keyboard (its scan code) as `SendInput` wants it, and whether it is
/// one of the extended keys, from its code `vk` and what Windows' layout maps it to
/// (`MAPVK_VK_TO_VSC_EX`, 0xE0 or 0xE1 in front for an extended one). Windows gives the
/// numeric pad's places for the arrows, Insert, Delete, Home, End, Page Up and Page Down,
/// without the mark, and wrong ones for Print Screen, Pause and Num Lock: games that go by
/// the place would get Num 8 for Up. Those have their fixed places here.
#[cfg_attr(not(windows), allow(dead_code))]
pub(super) fn place(vk: u32, mapped: u32) -> (u16, bool) {
    let fixed = match vk {
        0x21 => Some((0x49, true)), // Page Up
        0x22 => Some((0x51, true)), // Page Down
        0x23 => Some((0x4F, true)), // End
        0x24 => Some((0x47, true)), // Home
        0x25 => Some((0x4B, true)), // Left
        0x26 => Some((0x48, true)), // Up
        0x27 => Some((0x4D, true)), // Right
        0x28 => Some((0x50, true)), // Down
        0x2C => Some((0x37, true)), // Print Screen
        0x2D => Some((0x52, true)), // Insert
        0x2E => Some((0x53, true)), // Delete
        0x13 => Some((0x45, false)), // Pause
        0x90 => Some((0x45, true)), // Num Lock
        _ => None,
    };
    fixed.unwrap_or_else(|| (u16::try_from(mapped & 0xFF).unwrap_or(0), matches!(mapped >> 8, 0xE0 | 0xE1)))
}

/// The keys an action is about, if they can be pressed.
pub(crate) fn readable(keys: &str) -> Result<Hotkey, String> {
    let key = Hotkey::read_to_press(keys)?.ok_or("keys: which keys?")?;
    // Windows takes Ctrl+Alt+Delete and Win+L from the keyboard only.
    let kept = matches!(key, Hotkey { ctrl: true, alt: true, vk: 0x2E, .. } | Hotkey { win: true, ctrl: false, alt: false, shift: false, vk: 0x4C, .. });
    if key.heard().is_some() || key.is_mouse() || kept {
        return Err(format!("{key} is no key of a keyboard that Candela could press"));
    }
    Ok(key)
}

/// The steps that press `keys` for `hotkey` while the modifiers `held` are down, and those
/// that let go.
fn steps(keys: &Hotkey, hotkey: &Hotkey, held: &[u32]) -> (Vec<Step>, Vec<Step>) {
    let (mut press, mut release) = (Vec::new(), Vec::new());
    let groups = [(keys.ctrl, CTRL), (keys.alt, ALT), (keys.shift, SHIFT), (keys.win, WIN)];
    let own = [hotkey.ctrl, hotkey.alt, hotkey.shift, hotkey.win];
    let to_lift = groups.iter().zip(own).filter(|((wanted, _), own)| *own && !wanted);
    let lifted: Vec<u32> = to_lift.flat_map(|((_, codes), _)| codes).copied().filter(|c| held.contains(c)).collect();
    if lifted.iter().any(|c| ALT.contains(c) || WIN.contains(c)) {
        press.extend([(NOBODYS, true), (NOBODYS, false)]);
    }
    press.extend(lifted.iter().map(|code| (*code, false)));
    for (wanted, codes) in groups {
        // One that is held already stays so, before and after.
        if wanted && !codes.iter().any(|c| held.contains(c)) {
            press.push((codes[0], true));
            release.push((codes[0], false));
        }
    }
    // Shift alone while somebody holds Shift: letting go of it would take theirs.
    if lifted.contains(&keys.vk) || !held.contains(&keys.vk) {
        press.push((keys.vk, true));
        release.push((keys.vk, false));
    }
    release.reverse();
    (press, release)
}

/// Presses the keys `press` is for, and holds them while `held` says so.
pub(super) fn run(state: &AppState, press: &Wanted, held: &dyn Fn() -> bool) -> Result<Done, Refused> {
    let Action::KeyPress { keys } = &press.action else {
        return Err(Refused::Invalid("no key to press".into()));
    };
    let keys = readable(keys).map_err(Refused::Invalid)?;
    if lock(&state.hotkeys.asked).wanted.iter().any(|w| w.key == keys) {
        return Err(Refused::Unavailable(OWN.into()));
    }
    let (typist, holding) = (&state.hotkeys.typist, &state.hotkeys.holding);
    let (taken, up) = {
        let mut counts = lock(&holding.0);
        // What Candela holds itself is no key of the user's.
        let theirs: Vec<u32> = typist.held().into_iter().filter(|code| !counts.contains_key(code)).collect();
        let (down, up) = steps(&keys, &press.key, &theirs);
        let down = Holding::down(&mut counts, down);
        (typist.send(&down), up)
    };
    if taken {
        std::thread::sleep(AT_LEAST);
        while held() && !state.shutdown.load(Ordering::Relaxed) {
            std::thread::sleep(LOOK);
        }
    }
    let (up, let_go) = {
        let mut counts = lock(&holding.0);
        // Some of them may have gone down, if they weren't taken.
        let up = Holding::up(&mut counts, up);
        let let_go = typist.send(&up);
        (up, let_go)
    };
    if !typist.own_desktop() {
        let_go_again(state, &up);
    }
    match (taken, let_go) {
        (true, true) => Ok(Done::Key),
        _ => Err(Refused::Unavailable(NOT_TAKEN.into())),
    }
}

/// Waits until Candela's own desktop is back, and lets go again of the keys of `up` that
/// are still down: Windows takes no key-up while the permission prompt or the lock screen
/// is in front, and says nothing of it.
fn let_go_again(state: &AppState, up: &[Step]) {
    const AGAIN: Duration = Duration::from_millis(100);
    let typist = &state.hotkeys.typist;
    while !typist.own_desktop() {
        if state.shutdown.load(Ordering::Relaxed) {
            return;
        }
        std::thread::sleep(AGAIN);
    }
    let counts = lock(&state.hotkeys.holding.0);
    let still: Vec<Step> = up.iter().copied().filter(|(code, _)| !counts.contains_key(code) && typist.is_down(*code)).collect();
    if !still.is_empty() && !typist.send(&still) {
        tracing::info!("hotkeys: a key Candela pressed may still be down");
    }
}

/// Elsewhere than on Windows there are no hotkeys, and nobody to press a key.
#[cfg(not(windows))]
#[derive(Default)]
#[cfg_attr(test, allow(dead_code))]
pub(super) struct Nobody;

#[cfg(not(windows))]
impl Typist for Nobody {
    fn held(&self) -> Vec<u32> {
        Vec::new()
    }
    fn send(&self, _: &[Step]) -> bool {
        false
    }
    fn own_desktop(&self) -> bool {
        true
    }
    fn is_down(&self, _: u32) -> bool {
        false
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::tests::{service, until};
    use super::super::{press, settings_changed};
    use super::*;
    use serde_json::json;
    use std::sync::atomic::AtomicBool;
    use std::sync::{Arc, Mutex};

    /// Writes down what it is to press, and keeps what is down. While `away` (the lock
    /// screen), Windows takes nothing.
    #[derive(Default)]
    pub struct Fake {
        pub held: Mutex<Vec<u32>>,
        pub sent: Mutex<Vec<Step>>,
        pub refuses: AtomicBool,
        pub away: AtomicBool,
        pub down: Mutex<Vec<u32>>,
    }

    impl Typist for Arc<Fake> {
        fn held(&self) -> Vec<u32> {
            lock(&self.held).clone()
        }
        fn send(&self, steps: &[Step]) -> bool {
            lock(&self.sent).extend(steps);
            if self.away.load(Ordering::SeqCst) {
                return true;
            }
            let mut now = lock(&self.down);
            for &(code, down) in steps {
                now.retain(|c| *c != code);
                if down {
                    now.push(code);
                }
            }
            !self.refuses.load(Ordering::SeqCst)
        }
        fn own_desktop(&self) -> bool {
            !self.away.load(Ordering::SeqCst)
        }
        fn is_down(&self, code: u32) -> bool {
            lock(&self.down).contains(&code)
        }
    }

    fn key(text: &str) -> Hotkey {
        readable(text).unwrap()
    }

    #[test]
    fn keys_go_down_with_their_modifiers_and_come_up_the_other_way_round() {
        let k = 0x4B;
        let steps = |keys: &str, hotkey: &str, held: &[u32]| steps(&key(keys), &Hotkey::read(hotkey).unwrap().unwrap(), held);
        assert_eq!(steps("K", "F13", &[]), (vec![(k, true)], vec![(k, false)]));
        assert_eq!(
            steps("Ctrl+Shift+K", "F13", &[]),
            (vec![(0xA2, true), (0xA0, true), (k, true)], vec![(k, false), (0xA0, false), (0xA2, false)])
        );
        // Ctrl is held anyway: it stays as it is.
        assert_eq!(steps("Ctrl+K", "Ctrl+F13", &[0xA3]), (vec![(k, true)], vec![(k, false)]));
        // Held for the hotkey, not for these keys: lifted, and no menu opens for it.
        assert_eq!(steps("K", "Ctrl+F13", &[0xA3]).0, [(0xA3, false), (k, true)]);
        assert_eq!(steps("Shift+K", "Ctrl+Alt+F13", &[0xA2, 0xA5]).0, [(NOBODYS, true), (NOBODYS, false), (0xA2, false), (0xA5, false), (0xA0, true), (k, true)]);
        // Held for something else, as somebody runs in a game: it stays down.
        assert_eq!(steps("K", "Button5@3344-0194", &[0xA0]), (vec![(k, true)], vec![(k, false)]));
        // Shift alone, for a game.
        assert_eq!(steps("ShiftLeft", "Button5@3344-0194", &[]), (vec![(0xA0, true)], vec![(0xA0, false)]));
        assert_eq!(steps("ShiftLeft", "Ctrl+F13", &[0xA2]).0, [(0xA2, false), (0xA0, true)]);
        assert_eq!(steps("ShiftLeft", "Button5@3344-0194", &[0xA0]), (vec![], vec![]), "it is held already");
        assert_eq!(steps("ShiftLeft", "Shift+F13", &[0xA0]).0, [(0xA0, false), (0xA0, true)]);
    }

    #[test]
    fn the_arrows_and_their_neighbours_go_out_at_their_own_places_not_the_number_pads() {
        // What Windows maps them to: the number pad's places, without the mark.
        assert_eq!(place(0x26, 0x48), (0x48, true), "Up");
        assert_eq!(place(0x2E, 0x53), (0x53, true), "Delete");
        assert_eq!(place(0x21, 0x49), (0x49, true), "Page Up");
        assert_eq!(place(0x2C, 0x54), (0x37, true), "Print Screen");
        assert_eq!(place(0x13, 0xE11D), (0x45, false), "Pause");
        assert_eq!(place(0x90, 0x45), (0x45, true), "Num Lock");
        // The number pad's own keys stay without it, the right Ctrl keeps Windows' mark.
        assert_eq!(place(0x68, 0x48), (0x48, false), "Num 8");
        assert_eq!(place(0xA3, 0xE01D), (0x1D, true), "right Ctrl");
        assert_eq!(place(0x4B, 0x25), (0x25, false), "K");
        for vk in (0x21..=0x28).chain([0x2D, 0x2E]) {
            assert!(place(vk, 0).1, "{vk:#x}");
        }
    }

    #[test]
    fn two_hotkeys_that_share_a_key_let_go_of_it_with_the_last_one() {
        let state = service("press-shared", json!({ "hotkeys": [
            { "id": "k1", "key": "F13", "do": { "action": "key_press", "keys": "Shift+K" } },
            { "id": "k2", "key": "F14", "do": { "action": "key_press", "keys": "ShiftLeft" } },
        ] }));
        settings_changed(&state);
        let typist = state.hotkeys.typist.clone();
        let presses = press::start(&state).unwrap();
        let want = |id: &str| lock(&state.hotkeys.asked).wanted.iter().find(|w| w.id == id).unwrap().clone();
        static ONE: AtomicBool = AtomicBool::new(true);
        static TWO: AtomicBool = AtomicBool::new(true);
        press::pressed(&state, &presses, want("k1"), |_, _| ONE.load(Ordering::SeqCst));
        until("it is down", || lock(&typist.sent).len() == 2);
        // Windows says Shift is down: it is Candela's, and the second one counts it.
        lock(&typist.held).push(0xA0);
        press::pressed(&state, &presses, want("k2"), |_, _| TWO.load(Ordering::SeqCst));
        std::thread::sleep(AT_LEAST * 2);
        ONE.store(false, Ordering::SeqCst);
        until("K is up", || lock(&typist.sent).contains(&(0x4B, false)));
        std::thread::sleep(AT_LEAST);
        assert_eq!(*lock(&typist.down), [0xA0], "Shift stays for the other one");
        TWO.store(false, Ordering::SeqCst);
        until("Shift is up", || lock(&typist.down).is_empty());
        assert_eq!(lock(&typist.sent).iter().filter(|s| **s == (0xA0, true)).count(), 1);
        presses.close();
    }

    #[test]
    fn a_key_candela_holds_sets_off_no_other_hotkey() {
        let state = service("press-own", json!({ "hotkeys": [
            { "id": "k1", "key": "F13", "do": { "action": "key_press", "keys": "F5" } },
        ] }));
        settings_changed(&state);
        let presses = press::start(&state).unwrap();
        let want = lock(&state.hotkeys.asked).wanted[0].clone();
        static DOWN: AtomicBool = AtomicBool::new(true);
        let shift_f5 = Hotkey::read("Shift+F5").unwrap().unwrap();
        assert!(!from_candela(&state, &shift_f5));
        press::pressed(&state, &presses, want, |_, _| DOWN.load(Ordering::SeqCst));
        until("F5 is down", || from_candela(&state, &shift_f5));
        DOWN.store(false, Ordering::SeqCst);
        until("F5 is up", || !from_candela(&state, &shift_f5));
        presses.close();
    }

    #[test]
    fn a_key_let_go_of_behind_the_lock_screen_is_let_go_of_again_when_it_is_gone() {
        let state = service("press-locked", json!({ "hotkeys": [
            { "id": "k1", "key": "F13", "do": { "action": "key_press", "keys": "Shift+F5" } },
        ] }));
        settings_changed(&state);
        let typist = state.hotkeys.typist.clone();
        let presses = press::start(&state).unwrap();
        let want = lock(&state.hotkeys.asked).wanted[0].clone();
        static DOWN: AtomicBool = AtomicBool::new(true);
        press::pressed(&state, &presses, want, |_, _| DOWN.load(Ordering::SeqCst));
        until("it is down", || lock(&typist.down).len() == 2);
        typist.away.store(true, Ordering::SeqCst);
        DOWN.store(false, Ordering::SeqCst);
        until("the key-up went out", || lock(&typist.sent).len() == 4);
        std::thread::sleep(AT_LEAST * 3);
        assert_eq!(lock(&typist.down).len(), 2, "Windows didn't take it");
        typist.away.store(false, Ordering::SeqCst);
        until("let go of again", || lock(&typist.down).is_empty());
        presses.close();
    }

    #[test]
    fn only_keys_of_a_keyboard_can_be_pressed() {
        for ok in ["K", "F5", "Ctrl+C", "Shift+Up", "VolumeUp", "F13", "Alt+F4", "Win+Shift+S", "Win+D", "Escape", "ShiftLeft"] {
            assert!(readable(ok).is_ok(), "{ok}");
        }
        for bad in ["", "G1", "MouseBack", "Button5@3344-0194", "Ctrl", "Banana", "K+L", "Ctrl+Alt+Delete", "Win+L"] {
            assert!(readable(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_hotkey_holds_its_key_for_as_long_as_it_is_held() {
        let state = service("press-key", json!({ "hotkeys": [
            { "id": "k1", "key": "F13", "do": { "action": "key_press", "keys": "Shift+F5" } },
            { "id": "k2", "key": "F14", "do": { "action": "key_press", "keys": "F13" } },
        ] }));
        settings_changed(&state);
        let typist = state.hotkeys.typist.clone();
        let presses = press::start(&state).unwrap();
        let want = |id: &str| lock(&state.hotkeys.asked).wanted.iter().find(|w| w.id == id).unwrap().clone();
        static DOWN: AtomicBool = AtomicBool::new(true);
        let down: &[Step] = &[(0xA0, true), (0x74, true)];
        press::pressed(&state, &presses, want("k1"), |_, _| DOWN.load(Ordering::SeqCst));
        until("it is down", || lock(&typist.sent).as_slice() == down);
        // Pressed again meanwhile, which can't be: it is held once.
        press::pressed(&state, &presses, want("k1"), |_, _| DOWN.load(Ordering::SeqCst));
        std::thread::sleep(AT_LEAST * 3);
        assert_eq!(*lock(&typist.sent), down, "as long as the hotkey's own key is");
        DOWN.store(false, Ordering::SeqCst);
        until("it is up", || lock(&typist.sent).len() == 4);
        assert_eq!(lock(&typist.sent)[2..], [(0x74, false), (0xA0, false)]);
        let done = |id: &str| lock(&state.hotkeys.lasts).get(id).map(|l| l.done.clone());
        until("it is noted", || done("k1") == Some(Ok(Done::Key)));
        // One of Candela's own hotkeys is never pressed.
        press::pressed(&state, &presses, want("k2"), |_, _| false);
        until("it is refused", || done("k2") == Some(Err(Refused::Unavailable(OWN.into()))));
        assert_eq!(lock(&typist.sent).len(), 4);
        // What Windows doesn't take is let go of all the same.
        typist.refuses.store(true, Ordering::SeqCst);
        press::pressed(&state, &presses, want("k1"), |_, _| false);
        until("it is refused", || done("k1") == Some(Err(Refused::Unavailable(NOT_TAKEN.into()))));
        assert_eq!(lock(&typist.sent).len(), 8);
        presses.close();
    }
}
