//! Hotkeys on a button of the mouse: the wheel's press, back and forward
//! ([`Hotkey::is_mouse`]). `RegisterHotKey` takes keys only, so Candela looks itself
//! whether one of the three buttons is down, about every 10 ms, and only while a hotkey
//! has one of them: otherwise the thread waits until it is told, and looks at nothing.
//!
//! - **No hook, no raw input.** A low-level mouse hook sits in the path of every movement,
//!   Windows removes one that is slow, and games' cheat protection watches for them. Raw
//!   input costs with every report the mouse sends, thousands a second on a gaming mouse.
//!   Asking for three buttons a hundred times a second costs nothing one could measure,
//!   and nothing of what the mouse does goes through Candela.
//! - **The program in front gets the click too.** Nothing is taken from it.
//! - **A press is the change from up to down**, or a click that came and went between two
//!   looks, as Windows says. The modifiers are read at that moment; the hotkey whose key is
//!   exactly that button with exactly those modifiers gets the press, on the same way a
//!   key's does ([`press::pressed`]). A held button doesn't repeat.
//! - **The thread never waits for an action.** It hands the press on and looks again; of
//!   one hotkey one press at most waits to be taken ([`press`]), so presses can't pile up
//!   behind an action that hangs.
//! - **Hold to talk** is open only while these looks see the button down: it opens on a
//!   press they saw, and ends when the button is up, the hotkey goes, the hotkeys pause or
//!   the service stops. A key that the button presses is held as long. Over an administrator's window Windows says nothing to a Candela
//!   without those rights: nothing is pressed there, and nothing opens.
//! - While the hotkeys pause (the page records a key), a press does nothing.
//!
//! What is Windows' is in `hotkeys/win.rs` ([`Buttons`]); the rule is here.

use super::press::{self, Presses};
use super::{Asked, Wanted};
use crate::quick::Action;
use crate::state::{AppState, lock};
use candela_osd::Hotkey;
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// How often the buttons are looked at while a hotkey has one.
pub(super) const LOOK: Duration = Duration::from_millis(10);

/// The three buttons by Windows' codes (`VK_MBUTTON`, `VK_XBUTTON1`, `VK_XBUTTON2`), in
/// the order a look gives them.
pub(super) const BUTTONS: [u32; 3] = [0x04, 0x05, 0x06];

/// The same three as the games' keys name them ([`candela_games::keys::MOUSE_BUTTONS`]).
/// Windows' fourth button (`XBUTTON1`) is back, its fifth forward.
const IN_GAMES: [&str; 3] = ["middle", "back", "forward"];

/// The button of a hotkey's code as the games' keys name it; `None` for a key.
pub(super) fn in_games(vk: u32) -> Option<&'static str> {
    BUTTONS.iter().position(|button| *button == vk).map(|i| IN_GAMES[i])
}

/// One button at one look.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Button {
    /// It is down now.
    pub down: bool,
    /// It was pressed since the last look: a click shorter than the time between two.
    pub since: bool,
}

/// Where the buttons are read: Windows, or a pretend in tests.
pub(crate) trait Buttons {
    /// The three buttons now, in the order of [`BUTTONS`].
    fn buttons(&mut self) -> [Button; 3];
    /// The modifiers held now, as a key with no key (`vk` 0).
    fn modifiers(&mut self) -> Hotkey;
}

/// What the thread knows, and what it is asked.
#[derive(Default)]
pub(crate) struct Mouse {
    /// The buttons that were down at the last look; none while it doesn't look.
    down: Mutex<[bool; 3]>,
    told: Mutex<Told>,
    asked: Condvar,
}

/// What the thread is told.
#[derive(Default)]
struct Told {
    /// Look again whether it is needed.
    now: bool,
    stop: bool,
}

impl Mouse {
    /// Whether it is needed may have changed.
    pub(super) fn look_again(&self) {
        lock(&self.told).now = true;
        self.asked.notify_all();
    }

    /// Waits until it is told something; whether it goes on.
    fn wait(&self) -> bool {
        let mut told = lock(&self.told);
        while !told.now && !told.stop {
            told = self.asked.wait(told).unwrap_or_else(PoisonError::into_inner);
        }
        told.now = false;
        !told.stop
    }

    fn stopping(&self) -> bool {
        lock(&self.told).stop
    }
}

/// Whether the hotkeys pause now.
fn paused(asked: &Asked) -> bool {
    asked.paused.is_some_and(|until| until > Instant::now())
}

/// Whether a hotkey has a button of the mouse: only then is it looked at.
pub(super) fn wanted(asked: &Asked) -> bool {
    asked.wanted.iter().any(|w| w.key.is_mouse())
}

/// The buttons pressed between the look before (`was`, what was down then) and `now`.
pub(super) fn pressed_now(was: [bool; 3], now: [Button; 3]) -> impl Iterator<Item = u32> {
    (0..3).filter(move |&i| now[i].since || (now[i].down && !was[i])).map(|i| BUTTONS[i])
}

/// The hotkey a press is for: exactly that button with exactly those modifiers. A button
/// with Shift held does nothing when only the button alone is a hotkey; the program in
/// front has the click anyway.
pub(super) fn meant<'a>(wanted: &'a [Wanted], pressed: &Hotkey) -> Option<&'a Wanted> {
    wanted.iter().find(|w| w.key == *pressed)
}

/// Whether the button is held down, for what goes on as long as it is (hold to talk, and a
/// key that is pressed): only these looks say so, and only while the hotkey is still for
/// one of them on that button and the hotkeys don't pause.
pub(super) fn is_down(state: &AppState, key: &Hotkey) -> bool {
    let Some(at) = BUTTONS.iter().position(|b| *b == key.vk) else { return false };
    if !lock(&state.hotkeys.mouse.down)[at] {
        return false;
    }
    let asked = lock(&state.hotkeys.asked);
    let holds = |action: &Action| matches!(action, Action::MicrophoneTalk | Action::KeyPress { .. });
    !paused(&asked) && asked.wanted.iter().any(|w| w.key == *key && holds(&w.action))
}

/// The thread, until it is stopped.
pub(super) struct Running(JoinHandle<()>);

/// Waits for a tick, about [`LOOK`]: a timer of the thread's own where there is one.
pub(super) type Tick = Box<dyn FnMut()>;

/// Starts the thread. `tick` makes what waits between two looks, on that thread.
pub(super) fn start(
    state: &Arc<AppState>,
    presses: &Arc<Presses>,
    mut buttons: impl Buttons + Send + 'static,
    tick: fn() -> Tick,
) -> std::io::Result<Running> {
    let (state, presses) = (Arc::clone(state), Arc::clone(presses));
    let thread = std::thread::Builder::new().name("hotkeys-mouse".into()).spawn(move || {
        lock(&state.hotkeys.status).mouse = true;
        run(&state, &presses, &mut buttons, tick);
    })?;
    Ok(Running(thread))
}

impl Running {
    /// Ends the thread and waits for it.
    pub(super) fn stop(self, state: &AppState) {
        lock(&state.hotkeys.mouse.told).stop = true;
        state.hotkeys.mouse.asked.notify_all();
        let _ = self.0.join();
        lock(&state.hotkeys.status).mouse = false;
    }
}

/// Looks while a hotkey has a button, waits while none has, until it is stopped.
fn run(state: &Arc<AppState>, presses: &Arc<Presses>, buttons: &mut dyn Buttons, tick: fn() -> Tick) {
    let mouse = &state.hotkeys.mouse;
    loop {
        if wanted(&lock(&state.hotkeys.asked)) {
            look(state, presses, buttons, tick());
        }
        if !mouse.wait() {
            return;
        }
    }
}

/// Looks every tick for as long as a hotkey has a button.
fn look(state: &Arc<AppState>, presses: &Arc<Presses>, buttons: &mut dyn Buttons, mut tick: Tick) {
    let mouse = &state.hotkeys.mouse;
    // What is down when it starts was pressed before: no press.
    let mut was = buttons.buttons().map(|b| b.down);
    *lock(&mouse.down) = was;
    loop {
        tick();
        if mouse.stopping() {
            break;
        }
        let now = buttons.buttons();
        *lock(&mouse.down) = now.map(|b| b.down);
        let pressed: Vec<u32> = pressed_now(was, now).collect();
        was = now.map(|b| b.down);
        // Read once per look, and held only for as long as that.
        let (still, hotkeys) = {
            let asked = lock(&state.hotkeys.asked);
            let hotkeys = if pressed.is_empty() || paused(&asked) { Vec::new() } else { asked.wanted.clone() };
            (wanted(&asked), hotkeys)
        };
        if !still {
            break;
        }
        if hotkeys.is_empty() {
            continue;
        }
        let with = buttons.modifiers();
        for vk in pressed {
            if let Some(hotkey) = meant(&hotkeys, &Hotkey { vk, ..with }) {
                press::pressed(state, presses, hotkey.clone(), is_down);
            }
        }
    }
    *lock(&mouse.down) = [false; 3];
}

#[cfg(test)]
mod tests {
    use super::super::tests::{service, until};
    use super::super::{Asked, settings_changed};
    use super::*;
    use serde_json::{Value, json};
    use std::collections::VecDeque;
    use std::sync::atomic::Ordering;

    const MIDDLE: u32 = 0x04;
    const BACK: u32 = 0x05;

    /// Buttons the test presses: each look takes the next of the looks queued, or stays as
    /// the last one. Counts how often it was asked.
    #[derive(Clone, Default)]
    struct Pretend(Arc<Mutex<PretendState>>);

    #[derive(Default)]
    struct PretendState {
        queued: VecDeque<[Button; 3]>,
        now: [Button; 3],
        with: (bool, bool, bool, bool),
        looks: usize,
    }

    impl Buttons for Pretend {
        fn buttons(&mut self) -> [Button; 3] {
            let mut p = lock(&self.0);
            p.looks += 1;
            if let Some(next) = p.queued.pop_front() {
                p.now = next;
            }
            let now = p.now;
            // A click between two looks is told once.
            p.now = now.map(|b| Button { since: false, ..b });
            now
        }
        fn modifiers(&mut self) -> Hotkey {
            let (ctrl, alt, shift, win) = lock(&self.0).with;
            Hotkey { ctrl, alt, shift, win, ..Hotkey::NONE }
        }
    }

    impl Pretend {
        /// From the next look on: these buttons down (by code).
        fn hold(&self, down: &[u32]) {
            let now = BUTTONS.map(|b| Button { down: down.contains(&b), since: false });
            lock(&self.0).queued.push_back(now);
        }
        /// A click that came and went between two looks.
        fn click(&self, vk: u32) {
            let now = BUTTONS.map(|b| Button { down: false, since: b == vk });
            lock(&self.0).queued.push_back(now);
        }
        fn with(&self, ctrl: bool, shift: bool) {
            lock(&self.0).with = (ctrl, false, shift, false);
        }
        fn looks(&self) -> usize {
            lock(&self.0).looks
        }
        /// Waits until every queued look was taken.
        fn taken(&self) {
            until("the looks are taken", || lock(&self.0).queued.is_empty());
            // And the look after it, so that what it found was handed on.
            let then = self.looks();
            until("one more look", || self.looks() > then + 1);
        }
    }

    fn quick() -> Tick {
        Box::new(|| std::thread::sleep(Duration::from_millis(1)))
    }

    struct Rig {
        state: Arc<AppState>,
        buttons: Pretend,
        presses: Arc<Presses>,
        running: Option<Running>,
    }

    impl Drop for Rig {
        fn drop(&mut self) {
            if let Some(running) = self.running.take() {
                running.stop(&self.state);
            }
            self.presses.close();
        }
    }

    impl Rig {
        fn brightness(&self) -> i32 {
            (lock(&self.state.config).brightness * 100.0).round() as i32
        }
        fn set(&self, hotkeys: Value) {
            lock(&self.state.config).hotkeys = serde_json::from_value(hotkeys).unwrap();
            settings_changed(&self.state);
        }
    }

    fn rig_in(state: Arc<AppState>) -> Rig {
        settings_changed(&state);
        let presses = press::start(&state).unwrap();
        let buttons = Pretend::default();
        let running = start(&state, &presses, buttons.clone(), quick).unwrap();
        Rig { state, buttons, presses, running: Some(running) }
    }

    fn rig(name: &str, hotkeys: Value) -> Rig {
        rig_in(service(name, json!({ "brightness": 0.2, "hotkeys": hotkeys })))
    }

    fn up(key: &str) -> Value {
        json!([{ "id": "k1", "key": key, "do": { "action": "brightness_up" } }])
    }

    #[test]
    fn a_press_is_a_button_going_down_or_a_click_between_two_looks() {
        let none = [Button::default(); 3];
        let down = |i: usize| {
            let mut b = none;
            b[i].down = true;
            b
        };
        let press = |was: [bool; 3], now: [Button; 3]| pressed_now(was, now).collect::<Vec<_>>();
        assert_eq!(press([false; 3], down(1)), [BACK]);
        // Held: no press; let go: none either.
        assert!(press([false, true, false], down(1)).is_empty());
        assert!(press([false, true, false], none).is_empty());
        // Down and up again between two looks.
        let mut click = none;
        click[0].since = true;
        assert_eq!(press([false; 3], click), [MIDDLE]);
        // Up and down again while it looked away: a second press.
        let mut again = down(2);
        again[2].since = true;
        assert_eq!(press([false, false, true], again), [0x06]);
        // Two at once.
        let mut two = down(0);
        two[1].down = true;
        assert_eq!(press([false; 3], two), [MIDDLE, BACK]);
    }

    #[test]
    fn a_press_is_for_the_hotkey_with_exactly_its_modifiers() {
        let want = |id: &str, key: &str| Wanted { id: id.into(), key: Hotkey::parse(key).unwrap().unwrap(), action: Action::ProfileNext };
        let asked = Asked { wanted: vec![want("k1", "MouseBack"), want("k2", "Ctrl+MouseBack"), want("k3", "Ctrl+B")], ..Asked::default() };
        let id = |pressed: &str| meant(&asked.wanted, &Hotkey::read(pressed).unwrap().unwrap()).map(|w| w.id.as_str());
        assert_eq!((id("MouseBack"), id("Ctrl+MouseBack")), (Some("k1"), Some("k2")));
        assert_eq!((id("Shift+MouseBack"), id("Ctrl+Shift+MouseBack"), id("MouseForward")), (None, None, None));
        assert!(wanted(&asked));
        assert!(!wanted(&Asked { wanted: vec![want("k3", "Ctrl+B"), want("k4", "G1")], ..Asked::default() }));
    }

    #[test]
    fn it_looks_only_while_a_hotkey_has_a_button() {
        let rig = rig("mouse-looks", up("Ctrl+Alt+Up"));
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(rig.buttons.looks(), 0, "no hotkey has a button: nothing is asked");
        rig.set(up("MouseBack"));
        until("it looks", || rig.buttons.looks() > 3);
        rig.set(up("F13"));
        let stopped = || {
            let then = rig.buttons.looks();
            std::thread::sleep(Duration::from_millis(30));
            rig.buttons.looks() == then
        };
        until("it stops looking", stopped);
        assert_eq!(*lock(&rig.state.hotkeys.mouse.down), [false; 3]);
        assert!(lock(&rig.state.hotkeys.status).mouse, "the thread is there, and waits");
    }

    #[test]
    fn a_press_does_what_its_hotkey_is_for_once_and_a_held_button_does_not_repeat() {
        let rig = rig("mouse-press", up("MouseBack"));
        until("it looks", || rig.buttons.looks() > 0);
        rig.buttons.hold(&[BACK]);
        until("one step", || rig.brightness() == 30);
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(rig.brightness(), 30, "held, it doesn't go on");
        rig.buttons.hold(&[]);
        rig.buttons.click(BACK);
        until("a short click counts", || rig.brightness() == 40);
        // Another button, and the same one with Shift held: nothing.
        rig.buttons.with(false, true);
        rig.buttons.hold(&[BACK]);
        rig.buttons.hold(&[MIDDLE]);
        rig.buttons.taken();
        assert_eq!(rig.brightness(), 40);
    }

    #[test]
    fn a_button_held_when_it_starts_looking_was_pressed_before() {
        let rig = rig("mouse-held", up("F13"));
        rig.buttons.hold(&[BACK]);
        rig.set(up("MouseBack"));
        rig.buttons.taken();
        assert_eq!(rig.brightness(), 20);
        rig.buttons.hold(&[]);
        rig.buttons.hold(&[BACK]);
        until("the next press counts", || rig.brightness() == 30);
    }

    #[test]
    fn with_modifiers_the_hotkey_with_exactly_those_gets_it() {
        let rig = rig("mouse-mods", json!([
            { "id": "k1", "key": "MouseMiddle", "do": { "action": "brightness_up" } },
            { "id": "k2", "key": "Ctrl+MouseMiddle", "do": { "action": "brightness_down" } },
        ]));
        until("it looks", || rig.buttons.looks() > 0);
        rig.buttons.with(true, false);
        rig.buttons.hold(&[MIDDLE]);
        until("down by the one with Ctrl", || rig.brightness() == 10);
        rig.buttons.with(false, false);
        rig.buttons.hold(&[]);
        rig.buttons.hold(&[MIDDLE]);
        until("up by the one alone", || rig.brightness() == 20);
    }

    #[test]
    fn while_the_hotkeys_pause_a_press_does_nothing() {
        let rig = rig("mouse-pause", up("MouseBack"));
        until("it looks", || rig.buttons.looks() > 0);
        lock(&rig.state.hotkeys.asked).paused = Some(Instant::now() + Duration::from_secs(20));
        rig.buttons.hold(&[BACK]);
        rig.buttons.hold(&[]);
        rig.buttons.click(BACK);
        rig.buttons.taken();
        assert_eq!(rig.brightness(), 20);
        // The page has its key: the next press counts.
        lock(&rig.state.hotkeys.asked).paused = None;
        rig.buttons.hold(&[BACK]);
        until("a press after the pause", || rig.brightness() == 30);
    }

    #[test]
    fn of_one_hotkey_one_press_waits_however_long_its_action_takes() {
        // Nobody takes the presses: as if an action hung.
        let state = service("mouse-pile", json!({ "hotkeys": up("MouseBack") }));
        settings_changed(&state);
        let presses = Arc::new(Presses::default());
        let buttons = Pretend::default();
        let running = start(&state, &presses, buttons.clone(), quick).unwrap();
        until("it looks", || buttons.looks() > 0);
        for _ in 0..20 {
            buttons.hold(&[BACK]);
            buttons.hold(&[]);
        }
        buttons.taken();
        assert_eq!(presses.waiting_ids(), ["k1"], "the looks went on, and one press waits");
        running.stop(&state);
        presses.close();
    }

    #[test]
    fn stopped_it_ends_while_it_looks() {
        let rig = rig("mouse-stop", up("MouseBack"));
        until("it looks", || rig.buttons.looks() > 0);
        let mut rig = rig;
        let start = Instant::now();
        rig.running.take().unwrap().stop(&rig.state);
        assert!(start.elapsed() < Duration::from_secs(1));
        assert!(!lock(&rig.state.hotkeys.status).mouse);
    }

    /// Hold to talk on a button, with the microphone of a service that isn't the demo's.
    fn talking(name: &str) -> Rig {
        let settings = json!({ "hotkeys": [{ "id": "k1", "key": "MouseBack", "do": { "action": "microphone_talk" } }] });
        let rig = rig_in(super::super::tests::service_in(name, settings, false));
        until("it looks", || rig.buttons.looks() > 0);
        rig
    }

    fn talked(rig: &Rig) -> bool {
        lock(&rig.state.hotkeys.lasts).contains_key("k1")
    }

    #[test]
    fn hold_to_talk_is_open_while_the_button_is_down_and_shut_when_it_is_up() {
        let rig = talking("mouse-talk");
        let key = Hotkey::parse("MouseBack").unwrap().unwrap();
        rig.buttons.hold(&[BACK]);
        until("it is down", || is_down(&rig.state, &key));
        assert!(!talked(&rig), "open while it is held");
        rig.buttons.hold(&[]);
        until("closed once it is up", || talked(&rig));
        assert!(rig.state.microphone.holding(), "and muted from now on");
        assert!(!is_down(&rig.state, &key));
    }

    #[test]
    fn a_key_it_presses_is_down_for_as_long_as_the_button_is() {
        let rig = rig("mouse-key", json!([{ "id": "k1", "key": "MouseMiddle", "do": { "action": "key_press", "keys": "F6" } }]));
        let typist = rig.state.hotkeys.typist.clone();
        let sent = || lock(&typist.sent).clone();
        until("it looks", || rig.buttons.looks() > 0);
        rig.buttons.hold(&[MIDDLE]);
        until("the key is down", || sent() == [(0x75, true)]);
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(sent(), [(0x75, true)], "the button is held still");
        rig.buttons.hold(&[]);
        until("the key is up", || sent() == [(0x75, true), (0x75, false)]);
        // The hotkeys pause while it is held: no key stays down.
        rig.buttons.hold(&[MIDDLE]);
        until("down again", || sent().len() == 3);
        lock(&rig.state.hotkeys.asked).paused = Some(Instant::now() + Duration::from_secs(20));
        until("up in the pause", || sent().len() == 4);
    }

    #[test]
    fn hold_to_talk_never_down_changes_nothing() {
        let rig = talking("mouse-talk-never");
        rig.buttons.hold(&[MIDDLE]);
        rig.buttons.hold(&[]);
        rig.buttons.taken();
        assert!(!talked(&rig) && !rig.state.microphone.holding());
    }

    #[test]
    fn hold_to_talk_ends_when_its_hotkey_goes_while_the_button_is_down() {
        let rig = talking("mouse-talk-gone");
        let key = Hotkey::parse("MouseBack").unwrap().unwrap();
        rig.buttons.hold(&[BACK]);
        until("it is down", || is_down(&rig.state, &key));
        rig.set(json!([{ "id": "k1", "key": "MouseBack", "do": { "action": "lighting_toggle" } }]));
        until("closed though the button is still down", || talked(&rig));
        assert_eq!(*lock(&rig.state.hotkeys.mouse.down), [false, true, false], "it is held still");
        assert!(!is_down(&rig.state, &key));
    }

    #[test]
    fn hold_to_talk_ends_when_the_hotkeys_pause_or_the_service_stops() {
        let rig = talking("mouse-talk-pause");
        let key = Hotkey::parse("MouseBack").unwrap().unwrap();
        rig.buttons.hold(&[BACK]);
        until("it is down", || is_down(&rig.state, &key));
        lock(&rig.state.hotkeys.asked).paused = Some(Instant::now() + Duration::from_secs(20));
        until("closed while they pause", || talked(&rig));

        let rig = talking("mouse-talk-stop");
        rig.buttons.hold(&[BACK]);
        until("it is down", || is_down(&rig.state, &key));
        rig.state.shutdown.store(true, Ordering::SeqCst);
        until("closed as the service stops", || talked(&rig));
    }
}
