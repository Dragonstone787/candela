//! The devices whose numbered buttons can be hotkeys: sticks, throttles, pedals, gamepads
//! and button boxes of any maker ([`candela_drivers::controllers`]), and Stream Decks. The
//! presence check says which are plugged in; none is opened before someone wants to hear
//! of its buttons, except once for a page that draws them ([`view`]).
//!
//! A Stream Deck counts only while Candela shows its pictures on it. Otherwise it is the
//! Stream Deck app's, which gives its keys something to do, and one press would do two
//! things. The Pedal has no screen, so it always counts.

use super::heard::{Source, Who};
use crate::lcd::{LcdSnapshot, LcdState};
use crate::state::AppState;
use candela_core::heard::{DeviceTag, HeardKey, HearsKeys};
use candela_lcd::drivers::elgato_stream_deck;
use serde_json::{Value, json};
use std::sync::Arc;

/// One of them.
pub(crate) struct ButtonDevice {
    pub tag: DeviceTag,
    /// As it calls itself.
    pub name: String,
    /// `stick`, `gamepad`, `controller`, `deck` or `pedals`.
    pub kind: &'static str,
    /// How many of its buttons stand side by side; 0: Candela can't tell.
    pub columns: usize,
    /// Where it is in memory, which tells two with the same tag apart.
    place: usize,
    keys: Arc<dyn HearsKeys>,
}

impl ButtonDevice {
    fn of<T: HearsKeys + 'static>(it: &Arc<T>, tag: DeviceTag, name: &str, kind: &'static str) -> ButtonDevice {
        let place = Arc::as_ptr(it).cast::<()>() as usize;
        ButtonDevice { tag, name: name.to_string(), kind, columns: 0, place, keys: Arc::clone(it) as Arc<dyn HearsKeys> }
    }

    fn of_deck(deck: &Arc<elgato_stream_deck::keys::DeckKeys>, kind: &'static str) -> ButtonDevice {
        ButtonDevice { columns: deck.columns(), ..ButtonDevice::of(deck, deck.tag, &deck.name, kind) }
    }

    pub(super) fn source(self) -> Source {
        (Who::Device(self.tag, self.place), self.keys)
    }
}

/// Whether other programs see its buttons too: all but a Stream Deck's, whose app has none
/// of them while Candela does.
pub(super) fn shared(tag: DeviceTag) -> bool {
    tag.vid != elgato_stream_deck::keys::ELGATO
}

/// Whether it is a Stream Deck that Candela has a picture on.
pub(crate) fn shows_on(s: &LcdSnapshot) -> bool {
    s.info.driver == elgato_stream_deck::DRIVER && s.status.state == LcdState::Running
}

/// Those plugged in now.
pub(crate) fn plugged_in(state: &AppState) -> Vec<ButtonDevice> {
    #[cfg(test)]
    if let plugged @ [_, ..] = &**crate::state::lock(&state.hotkeys.plugged) {
        return plugged.iter().map(tests::Plugged::device).collect();
    }
    let there = state.devices.with_buttons();
    let mut out: Vec<ButtonDevice> = there.controllers.iter().map(|c| ButtonDevice::of(c, c.tag, &c.name, c.kind.id())).collect();
    if there.decks.is_empty() {
        return out;
    }
    // By their HID path.
    let shown: Vec<String> = state.lcds.snapshot().into_iter().filter(shows_on).map(|s| s.info.location).collect();
    for deck in &there.decks {
        if deck.is_pedal() {
            out.push(ButtonDevice::of_deck(deck, "pedals"));
        } else if shown.iter().any(|path| *path == deck.path()) {
            out.push(ButtonDevice::of_deck(deck, "deck"));
        }
    }
    out
}

/// Whether the device with this tag is a stick or a button box (throttles too), whose
/// switches may stay on: a held button of one doesn't repeat for long.
pub(super) fn may_stay_on(state: &AppState, tag: DeviceTag) -> bool {
    plugged_in(state).iter().any(|d| d.tag == tag && matches!(d.kind, "stick" | "controller"))
}

/// What the device with this tag calls itself, if it is there.
pub(super) fn name_of(state: &AppState, tag: DeviceTag) -> Option<String> {
    plugged_in(state).into_iter().find(|d| d.tag == tag).map(|d| d.name)
}

/// The devices for a page that draws their buttons: `id` (its tag), `name`, `kind`, `keys`,
/// the names of its buttons, and `columns`, how many stand side by side, where Candela
/// knows (a Stream Deck's). One without buttons, such as pedals that are only
/// axes, isn't among them. Blocking: one that wasn't read before is opened for it.
pub(crate) fn view(state: &AppState) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    for d in plugged_in(state) {
        let keys: Vec<&str> = d.keys.keys().iter().map(|k: &HeardKey| k.name()).collect();
        let id = d.tag.to_string();
        // Two of a kind without serial numbers are one to a hotkey.
        if !keys.is_empty() && !out.iter().any(|v| v["id"] == id.as_str()) {
            let mut v = json!({ "id": id, "name": d.name, "kind": d.kind, "keys": keys });
            if d.columns > 0 {
                v["columns"] = json!(d.columns);
            }
            out.push(v);
        }
    }
    out
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::tests::{config, service, states, until};
    use super::super::{Bound, checked, device_of, heard, look_at_keys, press, put, settings_changed};
    use super::*;
    use crate::devices::testing::OwnKeys;
    use crate::hotkeys::keyboards::tests::German;
    use crate::state::lock;
    use crate::web::ApiJson;
    use axum::Json;
    use axum::extract::State;
    use serde_json::json;
    use std::sync::atomic::Ordering;

    /// A device a test plugs in.
    pub struct Plugged {
        pub tag: DeviceTag,
        pub name: &'static str,
        pub keys: Arc<OwnKeys>,
    }

    impl Plugged {
        pub fn device(&self) -> ButtonDevice {
            ButtonDevice::of(&self.keys, self.tag, self.name, "stick")
        }
    }

    fn tag(text: &str) -> DeviceTag {
        DeviceTag::read(text).unwrap()
    }

    #[test]
    fn a_button_of_a_stick_works_while_that_stick_is_plugged_in() {
        let brighter = |id: &str, key: &str| json!({ "id": id, "key": key, "device": "Alpha Stick", "do": { "action": "brightness_up" } });
        let state = service("stick", json!({ "brightness": 0.2, "hotkeys": [
            brighter("k1", "Button5@3344-0194"), brighter("k2", "Button5@3344-0195"), brighter("k3", "Hat1Up@3344-0194"), brighter("k4", "Button6@3344-0194"),
        ] }));
        let (left, press_left) = OwnKeys::new("Button5 Hat1Up");
        let (right, press_right) = OwnKeys::new("Button5 Button6");
        *lock(&state.hotkeys.plugged) = vec![
            Plugged { tag: tag("3344-0194"), name: "Alpha Stick", keys: Arc::clone(&left) },
            Plugged { tag: tag("3344-0999"), name: "Throttle", keys: Arc::clone(&right) },
        ];
        settings_changed(&state);
        // Only the first one has both the button and its device here.
        assert_eq!(states(&state)[1..], ["k1 works", "k2 no_device", "k3 works", "k4 no_device"]);

        let presses = press::start(&state).unwrap();
        let running = heard::start(&state, &presses).unwrap();
        until("it listens", || left.open.load(Ordering::SeqCst) == 1);
        // Nobody wants to hear of the other one.
        assert_eq!(right.open.load(Ordering::SeqCst), 0);
        let brightness = || (lock(&state.config).brightness * 100.0).round() as i32;
        let button = |n: u32| HeardKey::button(n).unwrap();
        press_left.send((button(5), true)).unwrap();
        press_left.send((button(5), false)).unwrap();
        until("one step", || brightness() == 30);

        // A page looks: every device is listened to, and a press still does what it is for.
        let shown = state.hotkeys.heard.page_looks(std::time::Duration::from_secs(5));
        until("it listens to both", || right.open.load(Ordering::SeqCst) == 1);
        press_right.send((button(5), true)).unwrap();
        press_left.send((button(5), true)).unwrap();
        until("both are down", || shown.borrow().down.len() == 2);
        let down: Vec<String> = shown.borrow().down.iter().map(ToString::to_string).collect();
        assert_eq!(down, ["Button5@3344-0194", "Button5@3344-0999"]);
        until("a second step", || brightness() == 40);
        press_left.send((button(5), false)).unwrap();
        running.stop(&state);
        presses.close();
    }

    #[test]
    fn a_switch_of_a_stick_that_stays_on_stops_at_the_end_and_doesnt_save_again_and_again() {
        let state = service("stick-stays-on", json!({ "brightness": 0.8, "hotkeys": [
            { "id": "k1", "key": "Button5@3344-0194", "device": "Alpha Stick", "do": { "action": "brightness_up" } },
        ] }));
        let (keys, press_it) = OwnKeys::new("Button5");
        *lock(&state.hotkeys.plugged) = vec![Plugged { tag: tag("3344-0194"), name: "Alpha Stick", keys: Arc::clone(&keys) }];
        settings_changed(&state);
        let presses = press::start(&state).unwrap();
        let running = heard::start(&state, &presses).unwrap();
        until("it listens", || keys.open.load(Ordering::SeqCst) == 1);
        let brightness = || (lock(&state.config).brightness * 100.0).round() as i32;
        press_it.send((HeardKey::button(5).unwrap(), true)).unwrap();
        until("at the end", || brightness() == 100);
        std::thread::sleep(std::time::Duration::from_millis(200));
        let _ = std::fs::remove_file(&state.config_path);
        std::thread::sleep(std::time::Duration::from_millis(600));
        assert!(!state.config_path.exists(), "it ends at the end of the scale");
        crate::quick::run(&state, &crate::quick::Action::BrightnessUp).unwrap();
        assert!(!state.config_path.exists(), "an unchanged brightness isn't saved");
        press_it.send((HeardKey::button(5).unwrap(), false)).unwrap();
        running.stop(&state);
        presses.close();
    }

    #[test]
    fn hold_to_talk_whose_stick_is_gone_leaves_the_microphone_muted_and_says_so() {
        // Not in the demo, which has no microphones.
        let state = super::super::tests::service_in("stick-talk", json!({ "hotkeys": [
            { "id": "k1", "key": "Button5@3344-0194", "device": "Alpha Stick", "do": { "action": "microphone_talk" } },
        ] }), false);
        let (keys, press_it) = OwnKeys::new("Button5");
        *lock(&state.hotkeys.plugged) = vec![Plugged { tag: tag("3344-0194"), name: "Alpha Stick", keys: Arc::clone(&keys) }];
        settings_changed(&state);
        let presses = press::start(&state).unwrap();
        let running = heard::start(&state, &presses).unwrap();
        until("it listens", || keys.open.load(Ordering::SeqCst) == 1);
        let button = HeardKey::button(5).unwrap();
        press_it.send((button, true)).unwrap();
        until("it is open", || state.microphone.holding() && !state.microphone.muted_by_hold());
        press_it.send((button, false)).unwrap();
        until("it is muted", || state.microphone.muted_by_hold());
        let without = || super::super::talk_without_key(&state, &heard::within_reach(&state));
        assert!(!without());
        // Unplugged: still muted, and the page is told.
        *lock(&state.hotkeys.plugged) = vec![Plugged { tag: tag("3344-0999"), name: "Throttle", keys: OwnKeys::new("Button1").0 }];
        state.hotkeys.heard.look_again();
        until("it is told", || state.hotkeys.heard.told_talk.load(Ordering::SeqCst));
        assert!(without() && state.microphone.muted_by_hold());
        // The page's button.
        crate::quick::run(&state, &crate::quick::Action::MicrophoneToggle).unwrap();
        assert!(!without());
        running.stop(&state);
        presses.close();
    }

    #[test]
    fn a_page_draws_the_buttons_there_are_and_a_hotkey_keeps_its_devices_name() {
        let state = service("stick-page", json!({}));
        let plug = |keys: &str, name| Plugged { tag: tag("3344-0194"), name, keys: OwnKeys::new(keys).0 };
        *lock(&state.hotkeys.plugged) = vec![plug("Button1 Hat1Up", "Alpha Stick"), plug("Button1", "The same again")];
        assert_eq!(view(&state), [json!({ "id": "3344-0194", "name": "Alpha Stick", "kind": "stick", "keys": ["Button1", "Hat1Up"] })]);

        let check = |key: &str| checked(&state, &serde_json::from_value(json!({ "key": key })).unwrap(), &German).unwrap();
        let v = check("Button1@3344-0194");
        assert_eq!((&v["heard"], &v["device"], &v["problem"]), (&json!(true), &json!("Alpha Stick"), &Value::Null));
        assert_eq!((&v["shared"], &check("Button1@0fd9-0080")["shared"]), (&json!(true), &json!(false)));
        let v = check("Button1@046d-c21d");
        assert_eq!((&v["heard"], &v["device"]), (&json!(false), &Value::Null));

        // Unplugged, a hotkey that is changed keeps the name; one for another device doesn't.
        let was = |key: &str| Bound { id: "k1".into(), key: key.into(), device: Some("Alpha Stick".into()), action: crate::quick::Action::ProfileNext, on: true };
        assert_eq!(device_of(&state, "Button1@3344-0194", None).as_deref(), Some("Alpha Stick"));
        lock(&state.hotkeys.plugged).clear();
        assert_eq!(device_of(&state, "Button2@3344-0194", Some(&was("Button1@3344-0194"))).as_deref(), Some("Alpha Stick"));
        assert_eq!(device_of(&state, "Button1@046d-c21d", Some(&was("Button1@3344-0194"))), None);
        assert_eq!(device_of(&state, "Ctrl+Alt+L", Some(&was("Button1@3344-0194"))), None);
    }

    #[test]
    fn a_turn_of_a_decks_dial_cannot_be_held_to_talk() {
        let mut cfg = config(json!({}));
        let bound = |key: &str| Bound { id: "k1".into(), key: key.into(), device: None, action: crate::quick::Action::MicrophoneTalk, on: true };
        assert!(put(&mut cfg, bound("Dial1Left@0fd9-0084"), false).is_err());
        assert!(put(&mut cfg, bound("Dial1Press@0fd9-0084"), false).is_ok());
    }

    #[tokio::test]
    async fn a_page_that_shows_the_buttons_misses_nothing() {
        let state = service("stick-look", json!({}));
        let (keys, press) = OwnKeys::new("Button1 Button2");
        *lock(&state.hotkeys.plugged) = vec![Plugged { tag: tag("3344-0194"), name: "Alpha Stick", keys: Arc::clone(&keys) }];
        let presses = press::start(&state).unwrap();
        let running = heard::start(&state, &presses).unwrap();
        let look = |asked: Value| {
            let this_pc = axum::Extension(axum::extract::ConnectInfo(([127, 0, 0, 1], 50000).into()));
            let answer = look_at_keys(State(Arc::clone(&state)), Some(this_pc), ApiJson(asked));
            async { answer.await.map(|Json(v)| v).map_err(|e| e.message().to_string()).unwrap() }
        };
        // Nothing yet: it opens the devices.
        assert_eq!(look(json!({ "seconds": 0 })).await, json!({ "count": 0, "last": null, "down": [] }));
        while keys.open.load(Ordering::SeqCst) != 1 {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        let one = HeardKey::button(1).unwrap();
        let ((), told) = tokio::join!(async { press.send((one, true)).unwrap() }, look(json!({ "seconds": 20, "after": 0 })));
        assert_eq!(told, json!({ "count": 1, "last": "Button1@3344-0194", "down": ["Button1@3344-0194"] }));
        // Pressed and let go between two questions.
        press.send((one, false)).unwrap();
        press.send((HeardKey::button(2).unwrap(), true)).unwrap();
        press.send((HeardKey::button(2).unwrap(), false)).unwrap();
        let mut last = json!(null);
        while last["count"] != 4 {
            last = look(json!({ "seconds": 20, "after": last["count"].as_u64().unwrap_or(1) })).await;
        }
        assert_eq!(last, json!({ "count": 4, "last": "Button2@3344-0194", "down": [] }));
        running.stop(&state);
        presses.close();
    }
}
