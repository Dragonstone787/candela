//! `GET /api/keyboards`: what the Keybinds page draws the user's own keyboard from; and
//! what a keyboard's keys do, read, changed and put back.

use super::TestApp;
use axum::http::StatusCode;
use candela_core::virtual_device::VirtualDevice;
use serde_json::{Value, json};
use std::path::PathBuf;

#[tokio::test]
async fn a_connected_keyboard_says_its_size_and_what_it_has_besides() {
    let app = TestApp::new("keyboards");
    let v = app.get("/api/keyboards").await;
    let keyboards = v["keyboards"].as_array().unwrap();
    let demo = keyboards.iter().find(|k| k["id"] == "virtual:keyboard").unwrap();
    assert_eq!((demo["size"].as_str(), demo["iso"].as_bool(), demo["has_fn"].as_bool()), (Some("100"), Some(false), Some(false)));
    let extras: Vec<_> = demo["extras"].as_array().unwrap().iter().map(|e| e["name"].as_str().unwrap()).collect();
    assert_eq!(extras, ["F13", "F14", "F15", "F16"]);
    assert!(!keyboards.iter().any(|k| k["id"] == "virtual:mouse"), "no other device");
}

#[tokio::test]
async fn the_keys_only_the_keyboard_tells_of_are_among_the_extra_ones() {
    use crate::devices::testing::{OwnKeys, WithOwnKeys};
    let app = TestApp::new("keyboards-own");
    let adopt = |device: VirtualDevice, keys: &str| {
        app.state.devices.adopt(Box::new(WithOwnKeys(device, OwnKeys::new(keys).0)), &Default::default());
    };
    adopt(VirtualDevice::keyboard("k100", "K100"), "G1 Profile DialPress KeyboardPlay DialLeft DialRight");
    // A receiver goes by the first device behind it: a mouse, with a keyboard after it.
    adopt(VirtualDevice::mouse("receiver", "Receiver"), "G1 MacroRecord");
    let v = app.get("/api/keyboards").await;
    let extras = |id: &str| v["keyboards"].as_array().unwrap().iter().find(|k| k["id"] == id).unwrap()["extras"].clone();
    assert_eq!(extras("virtual:k100"), json!([
        { "name": "G1", "side": "left", "key": "G1" },
        { "name": "Profile", "side": "top_right", "key": "Profile" },
        { "name": "Dial", "side": "top_right", "key": "DialPress", "turns": ["DialLeft", "DialRight"] },
        { "name": "KeyboardPlay", "side": "top_right", "key": "KeyboardPlay", "code": "MediaPlayPause" },
        { "name": "F13", "side": "top_right", "code": "F13" },
        { "name": "F14", "side": "top_right", "code": "F14" },
        { "name": "F15", "side": "top_right", "code": "F15" },
        { "name": "F16", "side": "top_right", "code": "F16" },
    ]));
    assert_eq!(extras("virtual:receiver"), json!([
        { "name": "G1", "side": "left", "key": "G1" },
        { "name": "MacroRecord", "side": "top_right", "key": "MacroRecord" },
    ]));
}

#[tokio::test]
async fn the_mice_are_named_each_once_whichever_way_it_is_connected() {
    use crate::devices::testing::OneMouse;
    let app = TestApp::new("keyboards-mice");
    let v = app.get("/api/keyboards").await;
    // The demo's: it has settings of its own, on its page.
    assert_eq!(v["mice"], json!([{ "id": "virtual:mouse", "itself": "virtual:mouse", "name": "ROG Harpe II Extreme Edition 20", "connected": true, "settings": true }]));
    assert_eq!(v["stream_decks"], json!([]));
    assert!(!v["keyboards"].as_array().unwrap().iter().any(|k| k["id"] == "virtual:mouse"));
    let adopt = |id: &str, itself: &'static str, away: bool| {
        let device = OneMouse { device: VirtualDevice::mouse(id, "Harpe"), itself, away };
        app.state.devices.adopt(Box::new(device), &Default::default());
    };
    // One mouse on its cable, unplugged, and through its receiver: the connected one stands.
    adopt("cable", "harpe", true);
    adopt("receiver", "harpe", false);
    // Another one, away both ways: still one row.
    adopt("other-cable", "other", true);
    adopt("other-receiver", "other", true);
    let away = |id: &str| {
        let id = format!("virtual:{id}");
        app.state.devices.snapshot().iter().any(|d| d.info.id == id && d.status.health != crate::devices::Health::Connected)
    };
    for id in ["cable", "other-cable", "other-receiver"] {
        let start = std::time::Instant::now();
        while !away(id) {
            assert!(start.elapsed() < std::time::Duration::from_secs(30), "{id} is still connected");
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    }
    let v = app.get("/api/keyboards").await;
    let rows: Vec<(&str, &str, bool)> = v["mice"].as_array().unwrap().iter()
        .map(|m| (m["id"].as_str().unwrap(), m["itself"].as_str().unwrap(), m["connected"].as_bool().unwrap())).collect();
    assert_eq!(rows, [("virtual:mouse", "virtual:mouse", true), ("virtual:receiver", "harpe", true), ("virtual:other-cable", "other", false)]);
}

#[tokio::test]
async fn every_place_says_which_key_is_there() {
    let app = TestApp::new("keyboards-keys");
    let keys = app.get("/api/keyboards").await["keys"].clone();
    // Tests have an American keyboard.
    assert_eq!(keys["KeyY"], json!({ "key": "Y" }));
    assert_eq!(keys["Semicolon"], json!({ "key": "Oem1", "sign": ";" }));
    assert_eq!(keys["NumpadAdd"], json!({ "key": "NumpadPlus" }));
    assert_eq!(keys["F13"], json!({ "key": "F13" }));
    for alone in ["ShiftLeft", "CapsLock", "NumLock", "Escape"] {
        assert_eq!(keys[alone], Value::Null, "{alone} is no hotkey");
    }
}

const KEYS: &str = "/api/keyboards/virtual:keyboard/keys";
/// The demo's keyboard, an American Q6 HE 8K: Windows' layer, and Y, Z and the knob on it.
const WINDOWS: usize = 2;
const Y: &str = "2.6";
const Z: &str = "4.2";

fn at(cell: &str) -> Value {
    json!({ "layer": WINDOWS, "cell": cell })
}

/// Y and Z changed over: what a German keyboard with the US layout wants.
fn swap() -> Value {
    json!({ "changes": [{ "at": at(Y), "was": 0x1C, "to": 0x1D }, { "at": at(Z), "was": 0x1D, "to": 0x1C }] })
}

/// The number of a key on Windows' layer.
fn key(view: &Value, cell: &str) -> u64 {
    view["map"][cell][WINDOWS].as_u64().unwrap()
}

/// The answer to a change that is made.
async fn done(app: &TestApp, method: &str, uri: &str, body: Value) -> Value {
    let (status, v) = app.send(method, uri, body).await;
    assert_eq!(status, StatusCode::OK, "{method} {uri}: {v}");
    v
}

/// The files with copies of keyboards' keys.
fn copies(app: &TestApp) -> Vec<PathBuf> {
    let folder = app.state.config_path.parent().unwrap().join("keyboards");
    std::fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path()).collect()
}

#[tokio::test]
async fn a_keyboard_that_keeps_its_keys_says_what_each_does() {
    let app = TestApp::new("keyboard-keys");
    let all = app.get("/api/keyboards").await;
    let keeps: Vec<_> = all["keyboards"].as_array().unwrap().iter().map(|k| (k["id"].as_str().unwrap(), k["keeps_keys"].as_bool())).collect();
    assert!(keeps.contains(&("virtual:keyboard", Some(true))), "{keeps:?}");
    assert!(all["keyboards"].as_array().unwrap().iter().all(|k| k["connected"] == true), "{all}");

    let v = app.get(KEYS).await;
    assert_eq!((v["name"].as_str(), v["in_use"].as_u64()), (Some("Keychron Q6 HE 8K ANSI knob"), Some(2)));
    assert_eq!(v["layers"], json!([{ "role": "mac" }, { "role": "mac_fn" }, { "role": "windows" }, { "role": "windows_fn" }]));
    let board = &v["board"];
    assert_eq!((board["keys"].as_array().unwrap().len(), board["knobs"].as_array().unwrap().len()), (108, 1));
    assert_eq!(v["map"].as_object().unwrap().len(), 109, "the knob is pressed too");
    assert_eq!((key(&v, Y), key(&v, Z)), (0x1C, 0x1D));
    // One knob, on each of four layers: turned left, turned right.
    assert_eq!(v["turns"], json!([[[0xAA, 0xA9], [0x7828, 0x7827], [0xAA, 0xA9], [0x7828, 0x7827]]]));
    // Every number has a meaning: those in the map and those there are to choose from.
    let numbers = v["numbers"].as_object().unwrap();
    assert_eq!(numbers["28"], json!({ "is": "key", "code": "KeyY" }));
    let used = v["map"].as_object().unwrap().values().chain(v["offered"].as_array().unwrap().iter().map(|g| &g["numbers"]));
    assert!(used.flat_map(|l| l.as_array().unwrap()).all(|n| numbers[&n.to_string()]["is"] != "unknown"));
    assert_eq!((&v["copy"], &v["changed"], &v["elsewhere"]), (&Value::Null, &json!([]), &json!(0)));
    assert!(copies(&app).is_empty(), "looking keeps no copy");

    let (status, _) = app.call("GET", "/api/keyboards/nope/keys", None, &[]).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, v) = app.call("GET", "/api/keyboards/virtual:mouse/keys", None, &[]).await;
    assert_eq!((status, v["error"].as_str()), (StatusCode::BAD_REQUEST, Some("Candela can't change what this device's keys do")));
}

#[tokio::test]
async fn two_keys_change_places_and_go_back() {
    let app = TestApp::new("keyboard-keys-swap");
    let v = done(&app, "PATCH", KEYS, swap()).await;
    assert_eq!(v["result"], json!({ "written": 2, "error": null }));
    assert_eq!((key(&v, Y), key(&v, Z)), (0x1D, 0x1C));
    assert_eq!(v["changed"], json!([{ "at": at(Y), "first": 0x1C }, { "at": at(Z), "first": 0x1D }]));
    assert!(v["copy"]["at"].as_u64().is_some());
    assert_eq!(v["elsewhere"], 0);
    // The other layers have what they had.
    assert_eq!((&v["map"][Y][0], &v["map"][Z][0]), (&json!(0x1C), &json!(0x1D)));
    let again = app.get(KEYS).await;
    assert_eq!((&again["map"], &again["changed"]), (&v["map"], &v["changed"]));

    // A further change leaves the first copy as it was.
    let caps = json!({ "changes": [{ "at": at("3.0"), "was": 0x39, "to": 0x29 }] });
    let more = done(&app, "PATCH", KEYS, caps).await;
    assert_eq!((more["changed"].as_array().unwrap().len(), &more["copy"]), (3, &v["copy"]));
    assert_eq!(copies(&app).len(), 1);

    let back = done(&app, "POST", &format!("{KEYS}/restore"), json!({ "to": "first" })).await;
    assert_eq!(back["result"], json!({ "written": 3, "error": null }));
    assert_eq!((key(&back, Y), key(&back, Z), key(&back, "3.0")), (0x1C, 0x1D, 0x39));
    assert_eq!((&back["changed"], &back["elsewhere"]), (&json!([]), &json!(0)));
}

#[tokio::test]
async fn a_key_gets_a_shortcut_and_the_knob_other_turns() {
    let app = TestApp::new("keyboard-keys-more");
    let changes = json!([
        { "at": at("0.15"), "was": 0x7E09, "to": 0x06, "with": ["Ctrl"] },
        { "at": { "layer": WINDOWS, "knob": 0, "turn": "right" }, "was": 0xA9, "to": 0x4E },
    ]);
    let v = done(&app, "PATCH", KEYS, json!({ "changes": changes })).await;
    assert_eq!(v["result"]["written"], 2);
    assert_eq!(v["numbers"][key(&v, "0.15").to_string()], json!({ "is": "key", "code": "KeyC", "with": ["Ctrl"] }));
    assert_eq!(v["turns"][0][WINDOWS], json!([0xAA, 0x4E]));
    assert_eq!(v["changed"][1], json!({ "at": { "layer": WINDOWS, "knob": 0, "turn": "right" }, "first": 0xA9 }));
}

#[tokio::test]
async fn what_has_consequences_is_asked_about_first() {
    let app = TestApp::new("keyboard-keys-ask");
    // The Fn key is the only way to its layer.
    let fn_key = json!({ "at": at("5.12"), "was": 0x5223, "to": 0xE4 });
    let (status, v) = app.call("PATCH", KEYS, Some(json!({ "changes": [fn_key] })), &[]).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(v["warnings"], json!([{ "why": "no_way", "layer": 3 }]));
    assert!(copies(&app).is_empty());
    let v = done(&app, "PATCH", KEYS, json!({ "changes": [fn_key], "sure": true })).await;
    assert_eq!((key(&v, "5.12"), v["result"]["written"].as_u64()), (0xE4, Some(1)));
}

#[tokio::test]
async fn nothing_is_written_that_the_keyboard_or_the_rules_dont_have() {
    let app = TestApp::new("keyboard-keys-no");
    let one = |change: Value| json!({ "changes": [change] });
    for (body, status) in [
        (json!({ "changes": [] }), StatusCode::BAD_REQUEST),
        // The bootloader, a cell without a key, a layer too many, a knob too many.
        (one(json!({ "at": at(Y), "was": 0x1C, "to": 0x7C00 })), StatusCode::BAD_REQUEST),
        (one(json!({ "at": at("5.3"), "was": 0, "to": 4 })), StatusCode::BAD_REQUEST),
        (one(json!({ "at": { "layer": 4, "cell": Y }, "was": 0, "to": 4 })), StatusCode::BAD_REQUEST),
        (one(json!({ "at": { "layer": 0, "knob": 1, "turn": "left" }, "was": 0, "to": 4 })), StatusCode::BAD_REQUEST),
        // Modifiers it doesn't know, or for something that isn't a plain key.
        (one(json!({ "at": at(Y), "was": 0x1C, "to": 4, "with": ["Fn"] })), StatusCode::BAD_REQUEST),
        (one(json!({ "at": at(Y), "was": 0x1C, "to": 0x7820, "with": ["Ctrl"] })), StatusCode::BAD_REQUEST),
        // Twice the same key, and one that does something else by now.
        (json!({ "changes": [{ "at": at(Y), "was": 0x1C, "to": 4 }, { "at": at(Y), "was": 0x1C, "to": 5 }] }), StatusCode::BAD_REQUEST),
        (one(json!({ "at": at(Y), "was": 0x1D, "to": 4 })), StatusCode::CONFLICT),
        (one(json!({ "at": "2.6", "was": 0x1C, "to": 4 })), StatusCode::UNPROCESSABLE_ENTITY),
    ] {
        let (got, v) = app.call("PATCH", KEYS, Some(body.clone()), &[]).await;
        assert_eq!(got, status, "{body}: {v}");
        assert!(v["warnings"].is_null(), "{body}: {v}");
    }
    let (status, _) = app.call("POST", &format!("{KEYS}/restore"), Some(json!({ "to": "first" })), &[]).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "no copy yet");
    let v = app.get(KEYS).await;
    assert_eq!((&v["changed"], &v["copy"]), (&json!([]), &Value::Null));
    assert!(copies(&app).is_empty());
}

#[tokio::test]
async fn keys_changed_elsewhere_are_noticed_and_kept_or_put_back() {
    let app = TestApp::new("keyboard-keys-elsewhere");
    done(&app, "PATCH", KEYS, swap()).await;
    // As after a firmware update: the copy says Candela left it otherwise.
    let file = copies(&app).pop().unwrap();
    let edit = |left: &dyn Fn(&mut Value)| {
        let mut copy: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        left(&mut copy);
        std::fs::write(&file, serde_json::to_vec(&copy).unwrap()).unwrap();
    };
    let caps = (WINDOWS * 6 + 3) * 22;
    edit(&|copy| copy["last"]["map"]["keys"][caps] = json!(0x29));
    let v = app.get(KEYS).await;
    assert_eq!((&v["elsewhere"], v["changed"].as_array().unwrap().len()), (&json!(1), 2));
    let back = done(&app, "POST", &format!("{KEYS}/restore"), json!({ "to": "last" })).await;
    assert_eq!((key(&back, "3.0"), key(&back, Y), &back["elsewhere"]), (0x29, 0x1D, &json!(0)));

    edit(&|copy| copy["last"]["map"]["keys"][caps] = json!(0x39));
    assert_eq!(app.get(KEYS).await["elsewhere"], 1);
    // Another key changed meanwhile: the one changed elsewhere is still noticed.
    let other = done(&app, "PATCH", KEYS, json!({ "changes": [{ "at": at(Y), "was": 0x1D, "to": 4 }] })).await;
    assert_eq!((key(&other, Y), &other["elsewhere"]), (4, &json!(1)));
    let other = done(&app, "PATCH", KEYS, json!({ "changes": [{ "at": at(Y), "was": 4, "to": 0x1D }] })).await;
    assert_eq!(other["elsewhere"], 1, "only Keep it this way drops it");
    let kept = done(&app, "POST", &format!("{KEYS}/keep"), json!({})).await;
    assert_eq!((key(&kept, "3.0"), &kept["elsewhere"]), (0x29, &json!(0)));

    // A file that is no copy of this keyboard isn't written over, and nothing is changed.
    edit(&|copy| copy["first"]["pid"] = json!(1));
    let (status, v) = app.call("PATCH", KEYS, Some(json!({ "changes": [{ "at": at(Y), "was": 0x1D, "to": 4 }] })), &[]).await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    assert!(v["error"].as_str().unwrap().contains("another keyboard"), "{v}");
    assert_eq!(key(&app.get(KEYS).await, Y), 0x1D);
}

#[tokio::test]
async fn a_keyboard_without_a_serial_number_is_known_in_another_port() {
    let app = TestApp::new("keyboard-keys-port");
    done(&app, "PATCH", KEYS, swap()).await;
    let file = copies(&app).pop().unwrap();
    let elsewhere = file.with_file_name("keychron_qmk_3434_1060_usb-1-12-4x6x22x1.json");
    std::fs::rename(&file, &elsewhere).unwrap();
    let v = app.get(KEYS).await;
    assert_eq!((v["changed"].as_array().unwrap().len(), &v["elsewhere"]), (2, &json!(0)));
    let back = done(&app, "POST", &format!("{KEYS}/restore"), json!({ "to": "first" })).await;
    assert_eq!((key(&back, Y), copies(&app).len()), (0x1C, 2));
    // With other keys than Candela left there it could be another keyboard of the same kind.
    std::fs::remove_file(&file).unwrap();
    assert_eq!(app.get(KEYS).await["copy"], Value::Null);
}

#[tokio::test]
async fn a_keyboard_that_isnt_driven_now_is_left_alone() {
    let app = TestApp::new("keyboard-keys-off");
    done(&app, "PATCH", "/api/devices/virtual:keyboard", json!({ "enabled": false })).await;
    let (status, v) = app.call("GET", KEYS, None, &[]).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
    assert!(v["error"].as_str().unwrap().contains("not running"), "{v}");
    // It stays in the list, as one that isn't there now.
    let all = app.get("/api/keyboards").await;
    let there: Vec<_> = all["keyboards"].as_array().unwrap().iter().filter(|k| k["id"] == "virtual:keyboard").map(|k| &k["connected"]).collect();
    assert_eq!(there, [false]);
}

/// The demo's keyboard, held off while `.1` is set: as the VIA driver holds a keyboard's
/// keys off while another program talks to it.
struct HeldOff(VirtualDevice, std::sync::Arc<std::sync::atomic::AtomicBool>);

struct Held<'a>(Box<dyn candela_core::keymap::KeepsKeys + 'a>, bool);

const OTHER_PROGRAM: &str = "another program is talking to this keyboard: close VIA or Vial first";

impl candela_core::keymap::KeepsKeys for Held<'_> {
    fn ids(&self) -> (u16, u16) {
        self.0.ids()
    }
    fn board(&self) -> &candela_core::keymap::Board {
        self.0.board()
    }
    fn read_keys(&mut self) -> candela_core::DeviceResult<candela_core::keymap::Keys> {
        assert!(!self.1, "asked although held off");
        self.0.read_keys()
    }
    fn write_key(&mut self, change: &candela_core::keymap::Change, saved: &candela_core::keymap::Saved) -> Result<(), candela_core::keymap::NotWritten> {
        assert!(!self.1, "written although held off");
        self.0.write_key(change, saved)
    }
    fn held_off(&self) -> Option<String> {
        self.1.then(|| OTHER_PROGRAM.to_string())
    }
}

impl candela_core::Device for HeldOff {
    fn info(&self) -> &candela_core::DeviceInfo {
        self.0.info()
    }
    fn zones(&self) -> &[candela_core::ZoneInfo] {
        self.0.zones()
    }
    fn capabilities(&self) -> candela_core::Capabilities {
        self.0.capabilities()
    }
    fn start(&mut self) -> candela_core::DeviceResult<()> {
        self.0.start()
    }
    fn write_frame(&mut self, colors: &[candela_core::Rgb]) -> candela_core::DeviceResult<()> {
        self.0.write_frame(colors)
    }
    fn stop(&mut self) -> candela_core::DeviceResult<()> {
        self.0.stop()
    }
    fn keeps_keys(&mut self) -> Option<Box<dyn candela_core::keymap::KeepsKeys + '_>> {
        let held = self.1.load(std::sync::atomic::Ordering::SeqCst);
        self.0.keeps_keys().map(|keys| Box::new(Held(keys, held)) as Box<dyn candela_core::keymap::KeepsKeys + '_>)
    }
}

#[tokio::test]
async fn nothing_is_read_or_written_while_another_program_talks_to_the_keyboard() {
    let app = TestApp::new("keyboard-keys-held");
    let held = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let device = HeldOff(VirtualDevice::keyboard("held", "Held"), std::sync::Arc::clone(&held));
    app.state.devices.adopt(Box::new(device), &Default::default());
    const HELD: &str = "/api/keyboards/virtual:held/keys";
    // Reading, changing keys and putting a copy back all refuse, with the reason.
    for (method, uri, body) in [
        ("GET", HELD.to_string(), None),
        ("PATCH", HELD.to_string(), Some(swap())),
        ("POST", format!("{HELD}/restore"), Some(json!({ "to": "first" }))),
    ] {
        let (status, v) = app.call(method, &uri, body, &[]).await;
        assert_eq!((status, v["error"].as_str()), (StatusCode::BAD_GATEWAY, Some(OTHER_PROGRAM)), "{method} {uri}");
    }
    assert!(copies(&app).is_empty(), "no copy was kept either");
    // Once the other program is quiet, they work again.
    held.store(false, std::sync::atomic::Ordering::SeqCst);
    let v = done(&app, "PATCH", HELD, swap()).await;
    assert_eq!((key(&v, Y), key(&v, Z), v["result"]["written"].as_u64()), (0x1D, 0x1C, Some(2)));
}

/// A keyboard another program begins to talk to while its second key is written: that
/// key goes out, but neither its reading back nor the whole read after it do. The
/// number counts the writes.
struct BusyMidway(VirtualDevice, std::sync::Arc<std::sync::atomic::AtomicUsize>);

struct Midway<'a>(Box<dyn candela_core::keymap::KeepsKeys + 'a>, std::sync::Arc<std::sync::atomic::AtomicUsize>);

impl Midway<'_> {
    fn busy(&self) -> bool {
        self.1.load(std::sync::atomic::Ordering::SeqCst) >= 2
    }
}

impl candela_core::keymap::KeepsKeys for Midway<'_> {
    fn ids(&self) -> (u16, u16) {
        self.0.ids()
    }
    fn board(&self) -> &candela_core::keymap::Board {
        self.0.board()
    }
    fn read_keys(&mut self) -> candela_core::DeviceResult<candela_core::keymap::Keys> {
        if self.busy() {
            return Err(candela_core::DeviceError::Protocol("another program is using this keyboard".into()));
        }
        self.0.read_keys()
    }
    fn write_key(&mut self, change: &candela_core::keymap::Change, saved: &candela_core::keymap::Saved) -> Result<(), candela_core::keymap::NotWritten> {
        assert!(!self.busy(), "written although held off");
        let r = self.0.write_key(change, saved);
        if self.1.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 1 {
            r?;
            return Err(candela_core::keymap::NotWritten::Unchecked);
        }
        r
    }
    fn held_off(&self) -> Option<String> {
        self.busy().then(|| OTHER_PROGRAM.to_string())
    }
}

impl candela_core::Device for BusyMidway {
    fn info(&self) -> &candela_core::DeviceInfo {
        self.0.info()
    }
    fn zones(&self) -> &[candela_core::ZoneInfo] {
        self.0.zones()
    }
    fn capabilities(&self) -> candela_core::Capabilities {
        self.0.capabilities()
    }
    fn start(&mut self) -> candela_core::DeviceResult<()> {
        self.0.start()
    }
    fn write_frame(&mut self, colors: &[candela_core::Rgb]) -> candela_core::DeviceResult<()> {
        self.0.write_frame(colors)
    }
    fn stop(&mut self) -> candela_core::DeviceResult<()> {
        self.0.stop()
    }
    fn keeps_keys(&mut self) -> Option<Box<dyn candela_core::keymap::KeepsKeys + '_>> {
        let writes = std::sync::Arc::clone(&self.1);
        self.0.keeps_keys().map(|keys| Box::new(Midway(keys, writes)) as Box<dyn candela_core::keymap::KeepsKeys + '_>)
    }
}

#[tokio::test]
async fn a_key_written_as_another_program_begins_is_reported_written_with_its_check_owed() {
    let app = TestApp::new("keyboard-keys-midway");
    let writes = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let device = BusyMidway(VirtualDevice::keyboard("midway", "Midway"), std::sync::Arc::clone(&writes));
    app.state.devices.adopt(Box::new(device), &Default::default());
    // Both went out, the second unchecked, and nothing was read after: the keyboard has
    // what it had, with both. No error of the keyboard's: what is true, and why.
    let v = done(&app, "PATCH", "/api/keyboards/virtual:midway/keys", swap()).await;
    assert_eq!((key(&v, Y), key(&v, Z), v["result"]["written"].as_u64()), (0x1D, 0x1C, Some(2)));
    assert_eq!(v["result"]["error"]["code"].as_str(), Some("unchecked"));
    assert_eq!(
        v["result"]["error"]["text"].as_str(),
        Some("it went out, but another program began to use the keyboard before Candela could read it back")
    );
    assert_eq!(writes.load(std::sync::atomic::Ordering::SeqCst), 2);
}
