use super::keyboards::tests::German;
use super::*;
use crate::config::Overrides;
use crate::devices::testing::{OwnKeys, WithOwnKeys};
use candela_core::virtual_device::VirtualDevice;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc;

/// Gives every key but those in `taken`.
#[derive(Default)]
struct Fake {
    taken: Vec<Hotkey>,
    on: BTreeMap<i32, Hotkey>,
}

impl Keys for Fake {
    fn register(&mut self, number: i32, key: &Hotkey, _: bool) -> bool {
        let free = !self.taken.contains(key);
        if free {
            self.on.insert(number, *key);
        }
        free
    }
    fn unregister(&mut self, number: i32) {
        self.on.remove(&number);
    }
    fn num_lock(&self) -> bool {
        true
    }
}

pub(super) fn config(v: Value) -> Config {
    serde_json::from_value(v).unwrap()
}

/// The service without devices, with these settings.
pub(super) fn service(name: &str, settings: Value) -> Arc<AppState> {
    service_in(name, settings, true)
}

pub(super) fn service_in(name: &str, settings: Value, demo: bool) -> Arc<AppState> {
    let dir = std::env::temp_dir().join(format!("candela-hotkeys-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut cfg = config(settings);
    cfg.ensure_profiles();
    AppState::new(cfg, dir.join("config.json"), Overrides { demo, no_hid: true, ..Default::default() })
}

fn change(state: &AppState, f: impl FnOnce(&mut Config)) {
    f(&mut lock(&state.config));
    settings_changed(state);
}

pub(super) fn until(what: &str, f: impl Fn() -> bool) {
    let start = Instant::now();
    while !f() {
        assert!(start.elapsed() < Duration::from_secs(30), "waited too long: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Each hotkey of the page with its state: `osd off`, `k1 works`.
pub(super) fn states(state: &AppState) -> Vec<String> {
    let (status, reach) = (lock(&state.hotkeys.status).clone(), heard::within_reach(state));
    // The same on every system.
    let one = |h: &Result<Wanted, Idle>| h.as_ref().map_or_else(|_| standing(h, &status, &reach), |want| of_key(want, &status, &reach));
    hotkeys(&lock(&state.config)).iter().map(|(id, h)| format!("{id} {}", one(h))).collect()
}

#[test]
fn hotkeys_of_older_settings_keep_their_order_and_what_they_do() {
    let file = migrate(json!({ "hotkeys": {
        "gpu_stock": "Pause", "cooling_quiet": "Ctrl+Alt+1", "lighting_toggle": "Ctrl+Alt+L",
        "cooling_cycle": "Ctrl+Alt+C", "profile_next": "", "from_the_future": "F13",
    } }));
    assert_eq!(file["hotkeys"], json!([
        { "id": "k1", "key": "Ctrl+Alt+L", "do": { "action": "lighting_toggle" } },
        { "id": "k2", "key": "Ctrl+Alt+1", "do": { "action": "cooling", "preset": "quiet" } },
        { "id": "k3", "key": "Ctrl+Alt+C", "do": { "action": "cooling_cycle" } },
        { "id": "k4", "key": "Pause", "do": { "action": "gpu_stock" } },
        { "id": "k5", "key": "F13", "do": { "action": "from_the_future" } },
    ]));
    // Every action there was is still one.
    for id in BEFORE {
        let file = migrate(json!({ "hotkeys": { id: "F13" } }));
        let one: Bound = serde_json::from_value(file["hotkeys"][0].clone()).unwrap();
        assert!(one.on && one.action.check().is_ok(), "{id}");
    }
    let (new, none) = (json!({ "hotkeys": [{ "id": "k7" }, "odd"] }), json!({ "fps": 60 }));
    assert_eq!((migrate(new.clone()), migrate(none.clone())), (new, none));
}

/// The settings of a file with this in it, as the service reads them.
fn loaded(name: &str, file: Value) -> Config {
    let dir = std::env::temp_dir().join(format!("candela-hotkeys-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.json");
    std::fs::write(&path, file.to_string()).unwrap();
    let cfg = Config::load(&path).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    cfg
}

/// How many alerts on fans Candela can't control, and layers for notifications, there
/// are: what came with format 4.
fn messages_of(cfg: &Config) -> (usize, usize) {
    let alerts = cfg.alerts.iter().filter(|a| a.when == crate::alerts::Condition::NoControl);
    let layers = cfg.osd.layers.iter().filter(|l| l.kind == crate::osd::LayerKind::Notifications);
    (alerts.count(), layers.count())
}

/// A file with neither.
fn without_messages(version: u32) -> Value {
    json!({ "version": version, "alerts": [], "osd": { "layers": [{ "id": "main", "kind": "metrics" }] } })
}

#[test]
fn a_file_with_the_old_hotkeys_loads_and_what_is_unknown_is_kept() {
    for (version, has) in [(3, (1, 1)), (4, (0, 0))] {
        let mut old = without_messages(version);
        old["hotkeys"] = json!({ "lighting_toggle": "Ctrl+Alt+L", "from_the_future": "F13" });
        let cfg = loaded(&format!("format-{version}"), old);
        assert_eq!(cfg.hotkeys, [Bound { id: "k1".into(), key: "Ctrl+Alt+L".into(), device: None, action: Action::LightingToggle, on: true }]);
        assert!(cfg.hotkey_note);
        assert_eq!(cfg.unreadable.len(), 1);
        assert_eq!(cfg.unreadable[0].value["do"]["action"], "from_the_future");
        // From 3 every step ran; who took the alert and the layer out in 4 doesn't get them again.
        assert_eq!(messages_of(&cfg), has, "format {version}");
    }
}

/// The Keybinds page's test versions had a format 4 of their own: the list of hotkeys, but
/// not the alert and the layer of the published one.
#[test]
fn a_file_of_a_test_version_keeps_its_list_and_gets_what_it_missed() {
    let mut file = without_messages(4);
    file["hotkey_note"] = json!(false);
    file["hotkeys"] = json!([
        { "id": "k3", "key": "F13", "do": { "action": "media_play" }, "on": false },
        { "id": "k1", "key": "Ctrl+Alt+G", "do": { "action": "profile", "name": "Gaming" } },
    ]);
    let cfg = loaded("test-version", file);
    assert!(cfg.unreadable.is_empty(), "{:?}", cfg.unreadable);
    assert_eq!(
        cfg.hotkeys,
        [
            Bound { id: "k3".into(), key: "F13".into(), device: None, action: Action::MediaPlayPause, on: false },
            Bound { id: "k1".into(), key: "Ctrl+Alt+G".into(), device: None, action: Action::Profile { name: "Gaming".into() }, on: true },
        ]
    );
    assert!(!cfg.hotkey_note);
    assert_eq!(messages_of(&cfg), (1, 1));
    // And without any hotkey.
    let mut none = without_messages(4);
    none["hotkey_note"] = json!(true);
    let cfg = loaded("test-version-none", none);
    assert_eq!((cfg.hotkeys.len(), cfg.unreadable.len(), messages_of(&cfg)), (0, 0, (1, 1)));
}

/// A version from before the list can't read it and keeps it aside, in a file of its own
/// format: the hotkeys are back with the update, unless that version was given others.
#[test]
fn hotkeys_an_older_version_set_aside_come_back() {
    let list = json!([{ "id": "k2", "key": "F13", "do": { "action": "gpu_stock" } }]);
    let kept = json!([{ "path": "/hotkeys", "value": list, "error": "invalid type: sequence, expected a map" }]);
    let back = loaded("older", json!({ "version": 4, "unreadable": kept }));
    assert_eq!(serde_json::to_value(&back.hotkeys).unwrap(), list);
    assert!(back.unreadable.is_empty());
    let others = loaded("older-changed", json!({ "version": 4, "unreadable": kept, "hotkeys": { "cooling_cycle": "F14" } }));
    assert_eq!(others.hotkeys.iter().map(|h| (h.key.as_str(), h.action.id())).collect::<Vec<_>>(), [("F14", "cooling_cycle")]);
    assert_eq!(others.unreadable.len(), 1, "and the list isn't lost");
}

#[test]
fn a_new_id_is_never_one_that_is_there() {
    let bound = |id: &str| Bound { id: id.into(), key: "F13".into(), device: None, action: Action::GpuStock, on: true };
    assert_eq!(next_id(&[]), "k1");
    assert_eq!(next_id(&[bound("k9"), bound("k2"), bound("mine")]), "k10");
}

#[test]
fn only_hotkeys_that_are_on_and_have_something_to_do_get_their_key() {
    let state = service("states", json!({
        "osd": { "hotkey": "Ctrl+Shift+O" },
        "profiles": { "Default": {}, "Gaming": {} },
        "hotkeys": [
            { "id": "k1", "key": "Ctrl+Alt+G", "do": { "action": "profile", "name": "Gaming" } },
            { "id": "k2", "key": "Ctrl+Alt+G", "do": { "action": "gpu_stock" } },
            { "id": "k3", "key": "Ctrl+Alt+L", "do": { "action": "lighting_toggle" }, "on": false },
            { "id": "k4", "key": "L", "do": { "action": "lighting_toggle" } },
            { "id": "k5", "key": "Ctrl+Alt+C", "do": { "action": "cooling_cycle" } },
        ],
    }));
    settings_changed(&state);
    let (mut fake, mut now) = (Fake::default(), Registered::default());
    fake.taken.push(read_key("Ctrl+Alt+C").unwrap());
    // The one another program has is tried again.
    assert_eq!(reload(&state, &mut now, &mut fake), Some(AGAIN));
    assert_eq!(states(&state), ["osd off", "k1 works", "k2 same_key", "k3 off", "k4 unreadable", "k5 taken"]);
    fake.taken.clear();
    assert_eq!(reload(&state, &mut now, &mut fake), None);
    assert_eq!(states(&state)[5], "k5 works");
    // The profile goes: its key is the next one's, until it is back.
    change(&state, |cfg| {
        cfg.profiles.remove("Gaming");
        cfg.osd.enabled = true;
    });
    reload(&state, &mut now, &mut fake);
    assert_eq!(states(&state)[..3], ["osd works", "k1 gone", "k2 works"]);
    assert_eq!(fake.on.len(), 3);
    change(&state, |cfg| {
        cfg.profiles.insert("Gaming".into(), Default::default());
    });
    reload(&state, &mut now, &mut fake);
    assert_eq!(states(&state)[..3], ["osd works", "k1 works", "k2 same_key"]);
}

#[test]
fn the_keys_are_asked_for_again_only_when_they_change() {
    let state = service("serial", json!({ "hotkeys": [{ "id": "k1", "key": "F13", "do": { "action": "gpu_stock" } }] }));
    let serial = || lock(&state.hotkeys.asked).serial;
    settings_changed(&state);
    let first = serial();
    change(&state, |cfg| cfg.brightness = 0.4);
    assert_eq!(serial(), first);
    change(&state, |cfg| cfg.hotkeys[0].on = false);
    assert_eq!(serial(), first + 1);
}

#[test]
fn while_the_page_waits_for_a_key_all_of_them_are_let_go() {
    let state = service("pause", json!({ "hotkeys": [{ "id": "k1", "key": "F13", "do": { "action": "gpu_stock" } }] }));
    settings_changed(&state);
    let (mut fake, mut now) = (Fake::default(), Registered::default());
    reload(&state, &mut now, &mut fake);
    let pause = |until: Option<Instant>| lock(&state.hotkeys.asked).paused = until;
    pause(Some(Instant::now() + Duration::from_secs(20)));
    let again = reload(&state, &mut now, &mut fake).unwrap();
    assert!(again <= Duration::from_secs(20) && again > Duration::from_secs(15));
    assert!(fake.on.is_empty());
    assert_eq!(states(&state)[1..], ["k1 works"], "the page goes on showing what works");
    // Over, by itself or because the page said so.
    pause(Some(Instant::now()));
    assert_eq!(reload(&state, &mut now, &mut fake), None);
    assert_eq!(fake.on.len(), 1);
}

#[test]
fn a_press_does_what_the_hotkey_is_for_and_the_page_says_so() {
    let state = service("press", json!({
        "brightness": 0.5,
        "profiles": { "Default": {}, "Gaming": {} },
        "hotkeys": [
            { "id": "k1", "key": "Ctrl+Alt+Up", "do": { "action": "brightness_up" } },
            { "id": "k2", "key": "Ctrl+Alt+G", "do": { "action": "profile", "name": "Gaming" } },
            { "id": "k3", "key": "Ctrl+Alt+Q", "do": { "action": "cooling", "preset": "quiet" } },
        ],
    }));
    let presses = press::start(&state).unwrap();
    let all: Vec<Wanted> = hotkeys(&lock(&state.config)).into_iter().filter_map(|(_, h)| h.ok()).collect();
    for want in &all {
        press::pressed(&state, &presses, want.clone(), |_, _| false);
    }
    until("all three are done", || lock(&state.hotkeys.lasts).len() == 3);
    presses.close();
    assert_eq!(state.active_profile(), "Gaming");
    let v = view(&state, Lang::De, &German);
    let said: Vec<(&Value, &Value)> = v["hotkeys"].as_array().unwrap().iter().map(|h| (&h["last"]["ok"], &h["last"]["text"])).collect();
    assert_eq!(said[..2], [(&json!(true), &json!("Helligkeit 60\u{a0}%")), (&json!(true), &json!("Profil: Gaming"))]);
    // Nothing to cool here: refused, in the page's language too.
    assert_eq!((said[2].0, said[2].1.as_str().unwrap().starts_with("Candela steuert noch keinen")), (&json!(false), true));
    // What the AltGr key would have typed.
    assert_eq!(v["hotkeys"][2]["types"], json!([{ "text": "@", "language": "de-DE" }]));
    // Another action: what the one before did is nothing to show for it.
    change(&state, |cfg| cfg.hotkeys[1].action = Action::GpuStock);
    assert_eq!(view(&state, Lang::En, &German)["hotkeys"][1]["last"], Value::Null);
}

#[test]
fn hold_to_talk_mutes_when_the_key_comes_up_and_gives_the_microphone_back() {
    /// The key is down for a few looks.
    static LOOKS: AtomicU32 = AtomicU32::new(0);
    let settings = json!({ "hotkeys": [{ "id": "k1", "key": "F13", "do": { "action": "microphone_talk" } }] });
    let state = service_in("talk", settings.clone(), false);
    let presses = press::start(&state).unwrap();
    settings_changed(&state);
    let (mut fake, mut now) = (Fake::default(), Registered::default());
    reload(&state, &mut now, &mut fake);
    assert!(!state.microphone.holding(), "setting the hotkey mutes nothing");
    let want = now.get(1).unwrap().clone();
    press::pressed(&state, &presses, want, |_, _| LOOKS.fetch_add(1, Ordering::SeqCst) < 3);
    until("the key came up", || lock(&state.hotkeys.lasts).contains_key("k1"));
    assert_eq!(LOOKS.load(Ordering::SeqCst), 4);
    assert!(state.microphone.holding());
    assert_eq!(view(&state, Lang::En, &German)["hotkeys"][0]["last"]["text"], "Microphone muted");
    // The hotkey is switched off: nothing could turn the microphone on again.
    change(&state, |cfg| cfg.hotkeys[0].on = false);
    reload(&state, &mut now, &mut fake);
    assert!(!state.microphone.holding());
    presses.close();

    // Demo mode opens none and mutes none.
    let state = service("talk-demo", settings);
    let presses = press::start(&state).unwrap();
    settings_changed(&state);
    let (mut fake, mut now) = (Fake::default(), Registered::default());
    reload(&state, &mut now, &mut fake);
    // (Its key is asked for as it is pressed, then nothing is held open.)
    press::pressed(&state, &presses, now.get(1).unwrap().clone(), |_, _| true);
    until("it was refused", || lock(&state.hotkeys.lasts).contains_key("k1"));
    assert_eq!(view(&state, Lang::En, &German)["hotkeys"][0]["last"]["ok"], false);
    assert!(!state.microphone.holding());
    presses.close();
}

#[test]
fn hold_to_talk_whose_key_reads_up_as_it_is_pressed_works_as_a_switch_and_says_so_once() {
    let settings = json!({ "hotkeys": [{ "id": "k1", "key": "F13", "do": { "action": "microphone_talk" } }] });
    let state = service_in("talk-switch", settings, false);
    let presses = press::start(&state).unwrap();
    settings_changed(&state);
    let (mut fake, mut now) = (Fake::default(), Registered::default());
    reload(&state, &mut now, &mut fake);
    let want = now.get(1).unwrap().clone();
    let last = || lock(&state.hotkeys.lasts).get("k1").map(|l| l.done.clone());
    // Hidden: the key reads up as it is pressed. The microphone is on and stays on.
    press::pressed(&state, &presses, want.clone(), |_, _| false);
    until("it is on", || last() == Some(Ok(Done::Microphone(true))));
    assert!(state.microphone.holding() && !state.microphone.muted_by_hold(), "on, not muted");
    std::thread::sleep(Duration::from_millis(60));
    assert!(!state.microphone.muted_by_hold(), "still on after the key is up");
    // The next press mutes it, whatever the key reads now.
    lock(&state.hotkeys.lasts).clear();
    press::pressed(&state, &presses, want.clone(), |_, _| true);
    until("it is muted", || last() == Some(Ok(Done::Microphone(false))));
    assert!(state.microphone.muted_by_hold());
    // Seen down as it is pressed: hold to talk as ever, muted once it comes up.
    static LOOKS: AtomicU32 = AtomicU32::new(0);
    lock(&state.hotkeys.lasts).clear();
    press::pressed(&state, &presses, want, |_, _| LOOKS.fetch_add(1, Ordering::SeqCst) < 4);
    until("muted when it came up", || last() == Some(Ok(Done::Microphone(false))));
    assert_eq!(LOOKS.load(Ordering::SeqCst), 5, "asked once as it was pressed, then while held");
    assert!(state.microphone.muted_by_hold());
    presses.close();
}

#[test]
fn the_microphones_hold_to_talk_muted_are_on_again_at_the_sessions_end_and_after_a_crash() {
    let settings = json!({ "hotkeys": [{ "id": "k1", "key": "F13", "do": { "action": "microphone_talk" } }] });
    let state = service_in("talk-end", settings.clone(), false);
    let journal = state.config_path.with_file_name(crate::quick::MicrophoneService::JOURNAL_FILE);
    state.microphone.open().unwrap();
    state.microphone.close().unwrap();
    assert!(state.microphone.holding() && journal.exists());
    crate::session_events::session_ending(&state);
    assert!(!state.microphone.holding() && !journal.exists());
    // The next start after a crash empties the journal.
    let state = service_in("talk-crash", settings, false);
    let journal = state.config_path.with_file_name(crate::quick::MicrophoneService::JOURNAL_FILE);
    std::fs::create_dir_all(journal.parent().unwrap()).unwrap();
    std::fs::write(&journal, r#"{ "version": 1, "microphones": ["calls"] }"#).unwrap();
    start(&state);
    let until = Instant::now() + Duration::from_secs(30);
    while journal.exists() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!journal.exists());
}

#[test]
fn a_pressed_key_is_named_by_the_layout_and_looked_at() {
    let state = service("check", json!({
        "osd": { "hotkey": "Ctrl+Shift+O" },
        "hotkeys": [{ "id": "k1", "key": "Ctrl+Alt+Z", "do": { "action": "lighting_toggle" } }],
    }));
    settings_changed(&state);
    let check = |pressed: Value| checked(&state, &serde_json::from_value(pressed).unwrap(), &German).map_err(|e| e.message().to_string());
    // The key beside T on a German keyboard.
    let v = check(json!({ "code": "KeyY", "ctrl": true, "alt": true })).unwrap();
    assert_eq!((&v["key"], &v["problem"], &v["taken"]), (&json!("Ctrl+Alt+Z"), &Value::Null, &json!(false)));
    assert_eq!(v["used_by"], json!({ "id": "k1", "do": { "action": "lighting_toggle" }, "name": "Lighting on/off", "what": null }));
    let v = check(json!({ "code": "KeyY", "ctrl": true, "alt": true, "except": "k1" })).unwrap();
    assert_eq!((&v["used_by"], &v["taken"]), (&Value::Null, &json!(false)), "its own key");
    // Its sign, and what AltGr types with it.
    let v = check(json!({ "code": "Semicolon", "ctrl": true, "shift": true })).unwrap();
    assert_eq!((&v["key"], &v["sign"]), (&json!("Ctrl+Shift+Oem3"), &json!("Ö")));
    let v = check(json!({ "code": "KeyQ", "ctrl": true, "alt": true })).unwrap();
    assert_eq!(v["types"], json!([{ "text": "@", "language": "de-DE" }]));
    // Another program's; Windows' own; one that types.
    assert_eq!(check(json!({ "code": "KeyK", "ctrl": true, "alt": true })).unwrap()["taken"], true);
    assert_eq!(check(json!({ "key": "Alt+F4" })).unwrap()["problem"], "windows");
    let v = check(json!({ "code": "KeyC" })).unwrap();
    assert_eq!((&v["problem"], &v["taken"]), (&json!("types"), &json!(false)));
    assert_eq!(check(json!({ "key": "Ctrl+C" })).unwrap()["common"], true);
    assert_eq!(check(json!({ "code": "Fn" })).unwrap(), json!({ "key": null, "problem": "unknown" }));
    assert_eq!(check(json!({ "key": "Ctrl+Shift+O" })).unwrap()["used_by"]["id"], "osd");
    for bad in [json!({}), json!({ "key": "" }), json!({ "key": "Ctrl+Banana" }), json!({ "key": "F13", "code": "F13" })] {
        assert!(check(bad.clone()).is_err(), "{bad}");
    }
}

#[test]
fn the_display_cannot_have_a_hotkeys_key() {
    let mut cfg = config(json!({ "hotkeys": [{ "id": "k1", "key": "Ctrl+Alt+L", "do": { "action": "lighting_toggle" } }] }));
    let why = free_for_display(&cfg, "Ctrl+Alt+L").unwrap_err();
    assert_eq!(why, "hotkey: Ctrl+Alt+L is the hotkey for Lighting on/off; choose another key");
    assert!(free_for_display(&cfg, "Ctrl+Alt+K").is_ok() && free_for_display(&cfg, "").is_ok());
    cfg.hotkeys[0].on = false;
    assert!(free_for_display(&cfg, "Ctrl+Alt+L").is_ok());
}

/// The service with a keyboard whose own keys the test presses.
fn with_own_keys(name: &str, settings: Value) -> (Arc<AppState>, Arc<OwnKeys>, mpsc::Sender<(HeardKey, bool)>) {
    let state = service(name, settings);
    let (keys, press) = OwnKeys::new("G1 G2 DialRight KeyboardPlay");
    let keyboard = WithOwnKeys(VirtualDevice::keyboard("test_keys", "K100"), Arc::clone(&keys));
    state.devices.adopt(Box::new(keyboard), &Default::default());
    until("the keyboard runs", || !state.devices.hearing().is_empty());
    settings_changed(&state);
    (state, keys, press)
}

#[test]
fn a_key_only_a_keyboard_tells_of_works_while_that_keyboard_runs() {
    let one = |id: &str, key: &str| json!({ "id": id, "key": key, "do": { "action": "gpu_stock" } });
    let (state, ..) = with_own_keys("own-keys", json!({ "hotkeys": [one("k1", "G1"), one("k2", "Ctrl+DialRight"), one("k3", "G9"), one("k4", "F13")] }));
    // Windows is asked for the last one only.
    let (mut fake, mut now) = (Fake::default(), Registered::default());
    assert_eq!(reload(&state, &mut now, &mut fake), None);
    assert_eq!(fake.on.values().map(Hotkey::to_string).collect::<Vec<_>>(), ["F13"]);
    assert_eq!(states(&state)[1..], ["k1 works", "k2 works", "k3 no_keyboard", "k4 works"]);
    let check = |key: &str| checked(&state, &Pressed { key: Some(key.into()), ..Default::default() }, &German).unwrap();
    let v = check("Shift+G2");
    assert_eq!((&v["key"], &v["problem"], &v["heard"], &v["taken"]), (&json!("Shift+G2"), &Value::Null, &json!(true), &json!(false)));
    assert_eq!((&v["types"], &v["common"], &v["sign"]), (&json!([]), &json!(false), &Value::Null));
    assert_eq!((&check("G9")["heard"], &check("F13")["heard"]), (&json!(false), &Value::Null));
    // Switched off or unplugged.
    state.devices.stop_all();
    assert_eq!(states(&state)[1..], ["k1 no_keyboard", "k2 no_keyboard", "k3 no_keyboard", "k4 works"]);
    assert_eq!(check("Shift+G2")["heard"], false);
}

#[test]
fn a_hotkey_presses_a_key_but_never_itself_and_nobody_else_presses_one() {
    let mut cfg = config(json!({}));
    let press = |key: &str, keys: &str| Bound { id: "k1".into(), key: key.into(), device: None, action: Action::KeyPress { keys: keys.into() }, on: true };
    put(&mut cfg, press("Button5@3344-0194", "shift+ctrl+f5"), false).unwrap();
    assert_eq!(cfg.hotkeys[0].action, Action::KeyPress { keys: "Ctrl+Shift+F5".into() }, "as Candela writes it");
    for (key, keys, why) in [("F13", "F13", "can't press itself"), ("F13", "G1", "no key of a keyboard"), ("F13", "", "which keys"), ("F13", "MouseBack", "no key of a keyboard")] {
        let e = put(&mut cfg, press(key, keys), false).unwrap_err();
        assert!(e.message().contains(why), "{keys}: {}", e.message());
    }
    // `candela do`, the website, the Stream Deck's plugin and Home Assistant ask here.
    let state = service("press-nobody", json!({}));
    let refused = crate::quick::run(&state, &Action::KeyPress { keys: "F5".into() });
    assert_eq!(refused, Err(crate::quick::Refused::Invalid(crate::quick::ONLY_A_KEY_PRESSES.into())));
}

#[test]
fn a_dial_that_turns_cannot_be_held_to_talk() {
    let mut cfg = config(json!({}));
    let bound = |key: &str, action: Action| Bound { id: "k1".into(), key: key.into(), device: None, action, on: true };
    let why = put(&mut cfg, bound("DialLeft", Action::MicrophoneTalk), false).unwrap_err();
    assert_eq!(why.message(), "DialLeft: a dial can't be held down while it turns, and hold to talk needs a key that can");
    assert!(put(&mut cfg, bound("DialLeft", Action::BrightnessDown), false).is_ok());
    assert!(put(&mut cfg, bound("DialPress", Action::MicrophoneTalk), false).is_ok());
}

#[tokio::test]
async fn a_page_that_waits_is_told_the_key() {
    let (state, keys, press) = with_own_keys("own-keys-page", json!({}));
    let presses = press::start(&state).unwrap();
    let running = heard::start(&state, &presses).unwrap();
    let wait = |seconds: u64| {
        let this_pc = axum::Extension(axum::extract::ConnectInfo(([127, 0, 0, 1], 50000).into()));
        let answer = wait_for_key(State(Arc::clone(&state)), Some(this_pc), ApiJson(json!({ "seconds": seconds })));
        async { answer.await.map(|Json(v)| v).map_err(|e| e.message().to_string()).unwrap() }
    };
    let is_open = |open: bool| {
        let keys = Arc::clone(&keys);
        async move {
            while (keys.open.load(Ordering::SeqCst) == 1) != open {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        }
    };
    let ((), told) = tokio::join!(
        async {
            is_open(true).await;
            press.send((HeardKey::named("G2"), true)).unwrap();
        },
        wait(20)
    );
    assert_eq!(told, json!({ "key": "G2" }));
    // Nobody pressed one in time.
    assert_eq!(wait(0).await, json!({ "key": null }));
    // The service stops: the page isn't kept waiting, nor one that comes too late.
    let start = Instant::now();
    let ((), told) = tokio::join!(
        async {
            state.shutdown.store(true, Ordering::SeqCst);
            state.shutdown_notify.notify_waiters();
        },
        wait(60)
    );
    assert_eq!((told, wait(60).await), (json!({ "key": null }), json!({ "key": null })));
    assert!(start.elapsed() < Duration::from_secs(20));
    // Nobody waits, and no hotkey has such a key: the keyboard is let go.
    is_open(false).await;
    running.stop(&state);
    presses.close();
}

#[test]
fn a_button_of_the_mouse_is_looked_at_not_registered_and_shared_with_the_program_in_front() {
    let one = |id: &str, key: &str| json!({ "id": id, "key": key, "do": { "action": "gpu_stock" } });
    let state = service("mouse-buttons", json!({
        "hotkeys": [one("k1", "MouseBack"), one("k2", "Ctrl+MouseMiddle"), one("k3", "Mouse4"), one("k4", "F13"), one("k5", "MouseLeft")],
    }));
    settings_changed(&state);
    // Windows is asked for the key only.
    let (mut fake, mut now) = (Fake::default(), Registered::default());
    assert_eq!(reload(&state, &mut now, &mut fake), None);
    assert_eq!(fake.on.values().map(Hotkey::to_string).collect::<Vec<_>>(), ["F13"]);
    // Works while the thread that looks at the buttons runs; the same button twice is
    // the second one's no more; nobody can name the left button.
    assert_eq!(states(&state)[1..], ["k1 starting", "k2 starting", "k3 same_key", "k4 works", "k5 unreadable"]);
    lock(&state.hotkeys.status).mouse = true;
    assert_eq!(states(&state)[1..3], ["k1 works", "k2 works"]);

    let check = |pressed: Value| checked(&state, &serde_json::from_value(pressed).unwrap(), &German).map_err(|e| e.message().to_string());
    let v = check(json!({ "key": "ctrl+mouse4" })).unwrap();
    assert_eq!(v, json!({
        "key": "Ctrl+MouseBack", "sign": null, "problem": null, "used_by": null, "types": [], "common": false, "taken": false,
        "heard": null, "device": null, "shared": true,
    }));
    let v = check(json!({ "key": "MouseBack", "except": "k2" })).unwrap();
    assert_eq!((&v["used_by"]["id"], &v["shared"]), (&json!("k1"), &json!(true)));
    assert_eq!(check(json!({ "key": "F13" })).unwrap()["shared"], false);
    let e = check(json!({ "key": "Shift+MouseRight" })).unwrap_err();
    assert!(e.contains("left and right mouse buttons"), "{e}");
    // A browser's place on a keyboard is never one.
    assert_eq!(check(json!({ "code": "MouseBack" })).unwrap(), json!({ "key": null, "problem": "unknown" }));
}

#[test]
fn hold_to_talk_and_the_display_can_have_a_button_of_the_mouse() {
    let mut cfg = config(json!({}));
    let bound = |key: &str, action: Action| Bound { id: "k1".into(), key: key.into(), device: None, action, on: true };
    put(&mut cfg, bound("Mouse5", Action::MicrophoneTalk), false).unwrap();
    assert_eq!(cfg.hotkeys[0].key, "MouseForward");
    let why = put(&mut cfg, bound("MouseLeft", Action::MicrophoneTalk), false).unwrap_err();
    assert!(why.message().contains("left and right mouse buttons"), "{}", why.message());

    let state = service("mouse-display", json!({ "osd": { "enabled": true, "hotkey": "Alt+MouseMiddle" } }));
    settings_changed(&state);
    assert_eq!(display_key(&state).registered, None, "until the buttons are looked at");
    lock(&state.hotkeys.status).mouse = true;
    let key = display_key(&state);
    assert_eq!((key.registered.as_deref(), key.error), (Some("Alt+MouseMiddle"), None));
}

/// A hotkey's key is text in the settings, so a version that doesn't know a name (as one
/// before the mouse's buttons doesn't know `MouseBack`) costs that one hotkey only: it is
/// kept as it was, says it can't be read, and works again with a version that knows it.
#[test]
fn a_key_name_from_a_newer_version_costs_that_hotkey_only_and_is_kept() {
    let file = json!({ "version": crate::config::CURRENT_VERSION, "hotkeys": [
        { "id": "k1", "key": "Ctrl+Alt+L", "do": { "action": "lighting_toggle" } },
        { "id": "k2", "key": "Ctrl+MouseTilt", "do": { "action": "gpu_stock" } },
        { "id": "k3", "key": "F13", "do": { "action": "cooling_cycle" } },
    ] });
    let cfg = loaded("newer-key", file.clone());
    assert!(cfg.unreadable.is_empty(), "nothing is set aside: {:?}", cfg.unreadable);
    assert_eq!(serde_json::to_value(&cfg.hotkeys).unwrap(), file["hotkeys"], "written back as it was");
    let state = service("newer-key-states", json!({ "hotkeys": file["hotkeys"] }));
    settings_changed(&state);
    let (mut fake, mut now) = (Fake::default(), Registered::default());
    reload(&state, &mut now, &mut fake);
    assert_eq!(states(&state)[1..], ["k1 works", "k2 unreadable", "k3 works"]);
}

#[test]
fn a_player_that_never_answers_keeps_neither_the_microphone_nor_a_countdown_waiting() {
    let state = service("player", json!({}));
    let presses = Arc::new(press::Presses::default());
    let key = Hotkey::parse("F13").unwrap().unwrap();
    let want = |id: &str, action: Action| Wanted { id: id.into(), key, action };
    let done = |id: &str| lock(&state.hotkeys.lasts).get(id).map(|l| l.done.clone());
    let (hang_up, hangs) = mpsc::channel::<()>();
    press::media(&state, &presses, want("play", Action::MediaPlayPause), move |_, _| {
        let _ = hangs.recv();
        Ok(Done::Media(candela_audio::MediaCommand::PlayPause))
    }, (Duration::from_millis(50), Duration::from_secs(60)));
    // The thread of the other keys isn't even there: these go by themselves.
    press::pressed(&state, &presses, want("mic", Action::MicrophoneToggle), |_, _| false);
    press::pressed(&state, &presses, want("cancel", Action::CancelShutdown), |_, _| false);
    until("the microphone and the countdown", || done("mic").is_some() && done("cancel").is_some());
    until("the player didn't answer", || done("play").is_some());
    assert_eq!(done("play"), Some(Err(Refused::Unavailable(crate::quick::NO_ANSWER.into()))));
    // A press while the player still waits is dropped.
    let asked = Arc::new(AtomicU32::new(0));
    let counted = Arc::clone(&asked);
    press::media(&state, &presses, want("next", Action::MediaNext), move |_, _| {
        counted.fetch_add(1, Ordering::SeqCst);
        Ok(Done::Media(candela_audio::MediaCommand::Next))
    }, (Duration::from_millis(50), Duration::from_secs(60)));
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(asked.load(Ordering::SeqCst), 0);
    assert_eq!(done("next"), None);
    // Once it answers, the next press goes.
    hang_up.send(()).unwrap();
    until("the late answer", || done("play").is_some_and(|d| d.is_ok()));
    let counted = Arc::clone(&asked);
    until("the next press", || {
        let counted = Arc::clone(&counted);
        press::media(&state, &presses, want("next", Action::MediaNext), move |_, _| {
            counted.fetch_add(1, Ordering::SeqCst);
            Ok(Done::Media(candela_audio::MediaCommand::Next))
        }, (Duration::from_secs(5), Duration::from_secs(5)));
        std::thread::sleep(Duration::from_millis(20));
        done("next").is_some()
    });
}

/// The media keys come back by themselves after a player that never answers, and no more
/// than a few threads wait for such players.
#[test]
fn a_player_that_never_answers_blocks_the_media_keys_for_some_seconds_only() {
    let state = service("player-hangs", json!({}));
    let presses = Arc::new(press::Presses::default());
    let key = Hotkey::parse("F13").unwrap().unwrap();
    let done = |id: &str| lock(&state.hotkeys.lasts).get(id).map(|l| l.done.clone());
    let short = (Duration::from_millis(10), Duration::from_millis(30));
    let asked = Arc::new(AtomicU32::new(0));
    let (hang_up, hangs) = mpsc::channel::<()>();
    let hangs = Arc::new(Mutex::new(hangs));
    // Presses until the player was asked once more, or said that it doesn't answer.
    for n in 1..=press::PLAYERS_ASKED as u32 {
        until("the next press asks again", || {
            let (counted, hangs) = (Arc::clone(&asked), Arc::clone(&hangs));
            press::media(&state, &presses, Wanted { id: "play".into(), key, action: Action::MediaPlayPause }, move |_, _| {
                counted.fetch_add(1, Ordering::SeqCst);
                let _ = lock(&hangs).recv();
                Ok(Done::Media(candela_audio::MediaCommand::PlayPause))
            }, short);
            std::thread::sleep(Duration::from_millis(20));
            asked.load(Ordering::SeqCst) >= n
        });
    }
    let next = |id: &str| {
        let counted = Arc::clone(&asked);
        press::media(&state, &presses, Wanted { id: id.into(), key, action: Action::MediaNext }, move |_, _| {
            counted.fetch_add(100, Ordering::SeqCst);
            Ok(Done::Media(candela_audio::MediaCommand::Next))
        }, short);
        std::thread::sleep(Duration::from_millis(20));
    };
    // As many wait as may: the press says so at once, and starts no thread.
    until("no more are asked", || {
        next("more");
        done("more").is_some()
    });
    assert_eq!(done("more"), Some(Err(Refused::Unavailable(crate::quick::NO_ANSWER.into()))));
    assert_eq!(asked.load(Ordering::SeqCst), press::PLAYERS_ASKED as u32);
    // One of them answers after all, too late to count: there is room for the next.
    hang_up.send(()).unwrap();
    until("the next press goes", || {
        next("later");
        done("later").is_some_and(|d| d.is_ok())
    });
    drop(hang_up);
}
