use super::*;
use crate::chroma::{ChromaHub, GameApp};
use candela_core::{ChromaDevice, ChromaFrame, LightingSdk, Rgb};
use serde_json::{Value, json};
use std::time::Instant;

const RED: Rgb = Rgb { r: 255, g: 0, b: 0 };
const GREEN: Rgb = Rgb { r: 0, g: 255, b: 0 };

/// A game's connection with a hub behind it.
struct Game {
    session: Session,
    hub: ChromaHub,
}

impl Game {
    fn new() -> Self {
        Self { session: Session::default(), hub: ChromaHub::new() }
    }

    /// Sends a request; returns the reply's text.
    fn ask(&mut self, request: &str) -> String {
        let answer = self.session.handle(request);
        if let Some(grids) = answer.show {
            let app = GameApp { source: LightingSdk::Corsair, pid: 4321, title: "", exe: "game.exe" };
            self.hub.show(&app, grids, Instant::now());
        }
        answer.reply
    }

    fn call(&mut self, method: &str, params: Value) -> Value {
        serde_json::from_str(&self.ask(&json!({ "method": method, "params": params }).to_string())).unwrap()
    }

    fn set(&mut self, colors: &str) {
        let v = self.call("CorsairSetLedsColors", json!({ "ledsColors": colors }));
        assert_eq!(v, json!({ "errorCode": 0, "result": true }), "{colors}");
    }

    fn frame(&self) -> ChromaFrame {
        self.hub.current(None, &|_| false).expect("the game lights something").as_ref().clone()
    }

    fn at(&self, device: ChromaDevice, row: usize, col: usize) -> Rgb {
        self.frame().grid(device).expect("a grid").at(row, col)
    }
}

/// The description's golden packets (section 13), byte for byte.
#[test]
fn golden_packets() {
    let greeting = b"\x0a\0\0\0:pid:4321\0";
    assert_eq!(wire::encode(":pid:4321"), greeting);
    assert_eq!(wire::body_len([0x0a, 0, 0, 0]), Ok(10));
    assert_eq!(wire::greeting(&wire::text(&greeting[4..])), Some(4321));

    let name = session_name(4321, 1);
    assert_eq!(wire::encode(&name), b"\x1b\0\0\0\\\\.\\pipe\\CandelaCue\\4321-1\0");

    let mut g = Game::new();
    let mut check = |request: &str, length: u8, reply: &str| {
        let bytes = wire::encode(&g.ask(request));
        assert_eq!(bytes[..4], [length, 0, 0, 0], "{request}");
        assert_eq!(std::str::from_utf8(&bytes[4..]).unwrap(), format!("{reply}\0"), "{request}");
    };
    check(
        r#"{"method":"CorsiarHandshakeMethod","params":{"sdkProtocolVersion":10}}"#,
        0x5d,
        r#"{"errorCode":0,"breakingChanges":false,"serverProtocolVersion":16,"serverVersion":"5.30.90"}"#,
    );
    check(r#"{"method":"CorsairGetDeviceCount","params":{}}"#, 0x1b, r#"{"errorCode":0,"result":3}"#);
    check(
        r#"{"method":"CorsairGetDeviceInfo","params":{"deviceIndex":1}}"#,
        0xa7,
        r#"{"errorCode":0,"result":{"type":1,"model":"Candela Mouse","physicalLayout":9,"logicalLayout":0,"capsMask":1,"ledsCount":4,"channels":[],"deviceId":"candela-mouse-0"}}"#,
    );
    check(
        r#"{"method":"CorsairSetLedsColors","params":{"ledsColors":"1,255,0,0#2,0,255,0#999,1,2,3"}}"#,
        0x1e,
        r#"{"errorCode":0,"result":true}"#,
    );
    check(
        r#"{"method":"CorsairSetLedsColorsFlushBuffer","params":{"ledsColorsByDeviceIndex":[{"deviceIndex":0,"ledColors":"1,10,20,30#2,10,20,30"}]}}"#,
        0x1e,
        r#"{"errorCode":0,"result":true}"#,
    );
    check(
        r#"{"method":"CorsairGetLedsColors","params":{"ledsColors":"1,0,0,0#2,0,0,0"}}"#,
        0x43,
        r#"{"errorCode":0,"result":true,"ledsColors":"1,10,20,30#2,10,20,30"}"#,
    );
    check(r#"{"method":"Nothing"}"#, 0x1f, r#"{"errorCode":4,"result":false}"#);
    check(
        r#"{"method":"CorsairGetDeviceInfo","params":{"deviceIndex":3}}"#,
        0x1f,
        r#"{"errorCode":5,"result":false}"#,
    );
}

/// Golden packet 6 shows the first two of the mouse's four LEDs.
#[test]
fn golden_positions() {
    let text = Game::new().ask(r#"{"method":"CorsairGetLedPositionsByDeviceIndex","params":{"deviceIndex":1}}"#);
    let two = r#"{"errorCode":0,"result":[{"ledId":148,"top":0,"left":0,"height":10,"width":10},{"ledId":149,"top":0,"left":10,"height":10,"width":10}"#;
    assert!(text.starts_with(two), "{text}");
    assert_eq!(wire::encode(&format!("{two}]}}"))[..4], [0x88, 0, 0, 0]);
}

/// What Diablo IV does, by the description: hello, devices, positions, then frames.
#[test]
fn a_game_from_start_to_end() {
    let mut g = Game::new();
    let v = g.call("CorsiarHandshakeMethod", json!({ "sdkProtocolVersion": 10 }));
    assert_eq!((&v["errorCode"], &v["breakingChanges"]), (&json!(0), &json!(false)));
    assert_eq!(g.session.library_version(), Some(10));
    // It is known, and lights nothing yet.
    let apps = g.hub.status(None, &|_| false, Instant::now());
    assert_eq!((apps.len(), apps[0].source, apps[0].pid), (1, Some(LightingSdk::Corsair), Some(4321)));
    assert!(apps[0].devices.is_empty() && !apps[0].active);

    assert_eq!(g.call("InternalAquireAccessMode", json!({ "accessMode": 0 }))["result"], true);
    let count = g.call("CorsairGetDeviceCount", json!({}))["result"].as_u64().unwrap();
    let mut colors = Vec::new();
    for i in 0..count {
        let info = g.call("CorsairGetDeviceInfo", json!({ "deviceIndex": i }))["result"].clone();
        let leds = g.call("CorsairGetLedPositionsByDeviceIndex", json!({ "deviceIndex": i }))["result"].clone();
        let leds = leds.as_array().unwrap();
        assert_eq!(info["ledsCount"], leds.len());
        colors.extend(leds.iter().map(|l| format!("{},0,0,40", l["ledId"])));
    }
    // One list for every device, with a key it always sends though no device has it.
    colors.extend(["64,9,9,9".into(), "33,255,0,0".into()]);
    g.set(&colors.join("#"));
    let blue = Rgb::new(0, 0, 40);
    assert_eq!(g.frame().source, LightingSdk::Corsair);
    assert_eq!(g.at(ChromaDevice::Keyboard, 0, 1), blue);
    assert_eq!(g.at(ChromaDevice::Keyboard, 2, 9), RED, "I, the later of two");
    assert_eq!(g.at(ChromaDevice::Mouse, 7, 3), blue);
    assert_eq!(g.at(ChromaDevice::Mousepad, 0, 14), blue);
    assert_eq!(g.frame().ambient(), Some(blue));

    // A frame names some LEDs; the others keep their colours.
    g.set("1,0,255,0");
    assert_eq!(g.at(ChromaDevice::Keyboard, 0, 1), GREEN);
    assert_eq!(g.at(ChromaDevice::Keyboard, 2, 9), RED);

    assert_eq!(g.call("CorsiarReleaseControlMethod", Value::Null)["result"], true);
    assert!(g.hub.current(None, &|_| false).is_none(), "the user's lighting is back");
    assert_eq!(g.call("CorsairGetLedsColors", json!({ "ledsColors": "1,7,7,7" }))["ledsColors"], "1,0,0,0");
    g.set("1,0,255,0");
    assert_eq!(g.at(ChromaDevice::Keyboard, 0, 1), GREEN);
    assert_eq!(g.at(ChromaDevice::Keyboard, 2, 9), Rgb::BLACK, "forgotten");
}

#[test]
fn a_flush_sets_each_device_s_own_leds() {
    let mut g = Game::new();
    let list = json!([
        { "deviceIndex": 0, "ledColors": "1,255,0,0#148,0,255,0" },
        { "deviceIndex": 2, "ledColors": "155,0,255,0" },
        { "deviceIndex": 9, "ledColors": "2,255,0,0" },
    ]);
    let v = g.call("CorsairSetLedsColorsFlushBuffer", json!({ "ledsColorsByDeviceIndex": list }));
    assert_eq!(v, json!({ "errorCode": 0, "result": true }));
    let f = g.frame();
    assert_eq!(f.devices(), [ChromaDevice::Keyboard, ChromaDevice::Mousepad, ChromaDevice::ChromaLink]);
    assert_eq!(g.at(ChromaDevice::Keyboard, 0, 1), RED);
    assert_eq!(g.at(ChromaDevice::Keyboard, 0, 3), Rgb::BLACK, "F1, of a device that isn't there");
}

#[test]
fn every_key_has_a_cell_of_its_own() {
    let leds = Device::Keyboard.leds();
    assert!((105..=125).contains(&leds.len()), "{}", leds.len());
    let mut cells = std::collections::HashMap::new();
    for (id, _) in &leds {
        let mut g = Game::new();
        g.set(&format!("{id},255,0,0"));
        let grid = g.frame().grid(ChromaDevice::Keyboard).unwrap().clone();
        let first = grid.cells().iter().position(|c| *c == RED).unwrap_or_else(|| panic!("LED {id} lights nothing"));
        cells.entry(first).or_insert_with(Vec::new).push(*id);
    }
    let shared: Vec<_> = cells.values().filter(|ids| ids.len() > 1).collect();
    assert_eq!(shared, [&vec![69, 70]], "only Right Win and Menu");

    // No two keys lie on each other.
    for (i, (a, p)) in leds.iter().enumerate() {
        for (b, q) in &leds[i + 1..] {
            let apart = p.left + p.width <= q.left
                || q.left + q.width <= p.left
                || p.top + p.height <= q.top
                || q.top + q.height <= p.top;
            assert!(apart, "LEDs {a} and {b}");
        }
    }
}

/// Some keys by Corsair's numbers, against the cells of Razer's.
#[test]
fn keys_light_the_cell_of_the_same_key() {
    for (id, key) in [
        (1, "Esc"), (12, "F11"), (73, "F12"), (13, "`"), (14, "1"), (22, "9"), (23, "0"), (85, "="), (26, "Q"),
        (35, "P"), (81, "\\"), (38, "A"), (46, "L"), (82, "# (ISO)"), (50, "\\ (ISO)"), (51, "Z"), (57, "M"),
        (83, "Enter"), (91, "Right Shift"), (65, "Space"), (93, "Up"), (94, "Left"), (109, "KP 7"), (115, "KP 6"),
        (116, "KP 1"), (119, "KP 0"), (108, "KP Enter"), (147, "Fn"),
    ] {
        let mut g = Game::new();
        g.set(&format!("{id},255,0,0"));
        let (row, col) = candela_core::chroma::razer_key(key).unwrap();
        assert_eq!(g.at(ChromaDevice::Keyboard, row.into(), col.into()), RED, "{key}");
    }
    let mut g = Game::new();
    g.set("121,255,0,0#99,0,255,0#65,0,0,9");
    assert_eq!(g.at(ChromaDevice::Keyboard, 1, 0), RED, "G1");
    assert_eq!(g.at(ChromaDevice::Keyboard, 0, 18), GREEN, "the first media key");
    assert_eq!(g.at(ChromaDevice::Keyboard, 5, 9), Rgb::new(0, 0, 9), "under the space bar");
    assert_eq!(g.at(ChromaDevice::Keyboard, 5, 4), Rgb::BLACK);
}

#[test]
fn the_mouse_and_the_mat() {
    let mut g = Game::new();
    g.set("148,255,0,0");
    for (row, col) in [(7, 3), (2, 3), (4, 0)] {
        assert_eq!(g.at(ChromaDevice::Mouse, row, col), RED, "one zone lights it all");
    }
    g.set("149,0,255,0");
    assert_eq!((g.at(ChromaDevice::Mouse, 7, 3), g.at(ChromaDevice::Mouse, 2, 3)), (RED, GREEN));
    assert_eq!(g.frame().devices(), [ChromaDevice::Mouse]);

    // Half red, half green.
    let mat: Vec<String> = (155..=169).map(|id| if id < 163 { format!("{id},255,0,0") } else { format!("{id},0,255,0") }).collect();
    g.set(&mat.join("#"));
    let link = |i| g.at(ChromaDevice::ChromaLink, 0, i);
    assert_eq!((link(1), link(2), link(3), link(4)), (RED, RED, GREEN, GREEN));
    assert_eq!(g.frame().ambient(), Some(link(0)));
    assert!(link(0).r > 0 && link(0).g > 0);
}

#[test]
fn the_keyboard_s_layout_is_the_user_s() {
    let mut french = KeyboardLayout::of_language(0x040C);
    for (letter, scan_code) in [('A', 0x10), ('Q', 0x1E), ('M', 0x27), ('W', 0x2C), ('Z', 0x11), ('B', 0)] {
        french.set_letter(letter, scan_code);
    }
    let ask = |layout: &KeyboardLayout, name: Value| {
        let text = json!({ "method": "CorsairGetLedIdForKeyName", "params": { "keyName": name } }).to_string();
        let v: Value = serde_json::from_str(&Session::new(layout.clone()).handle(&text).reply).unwrap();
        assert_eq!(v["errorCode"], 0);
        v["result"].as_u64().unwrap()
    };
    let us = KeyboardLayout::default();
    assert_eq!(["A", "M", "q", "1", "AB", ""].map(|k| ask(&us, json!(k))), [38, 57, 26, 0, 0, 0]);
    assert_eq!((ask(&us, json!(65)), ask(&us, json!(-1)), ask(&us, Value::Null)), (38, 0, 0));
    assert_eq!(["A", "Q", "M", "W", "Z", "B"].map(|k| ask(&french, json!(k))), [26, 38, 47, 51, 27, 55]);

    let layouts = |language: u16| {
        let request = r#"{"method":"CorsairGetDeviceInfo","params":{"deviceIndex":0}}"#;
        let v: Value = serde_json::from_str(&Session::new(KeyboardLayout::of_language(language)).handle(request).reply).unwrap();
        let info = &v["result"];
        assert_eq!(info["type"], 2, "a keyboard");
        (info["physicalLayout"].as_u64().unwrap(), info["logicalLayout"].as_u64().unwrap())
    };
    for (language, want) in [
        (0x0409, (1, 2)), (0x0809, (2, 4)), (0x0407, (2, 9)), (0x0807, (2, 7)), (0x040C, (2, 11)), (0x080C, (2, 5)),
        (0x0416, (3, 6)), (0x0411, (4, 15)), (0x0412, (5, 16)), (0x041D, (2, 13)), (0, (2, 3)), (0xFFFF, (2, 3)),
    ] {
        assert_eq!(layouts(language), want, "{language:#06x}");
    }
}

#[test]
fn requests_that_only_need_a_yes() {
    let mut g = Game::new();
    for (method, params) in [
        ("CorsairSetLayerPriority", json!({ "layerPriority": 200 })),
        ("CorsairSetLayerPriority", Value::Null),
        ("CorsairSubscribeForEventsMethod", json!({})),
        ("CorsairUnsubscribeFromEventsMethod", Value::Null),
        ("CorsairRegisterKeypressCallback", Value::Null),
        ("InternalAquireAccessMode", Value::Null),
    ] {
        assert_eq!(g.call(method, params), json!({ "errorCode": 0, "result": true }), "{method}");
    }
    assert_eq!(g.call("InternalAquireAccessMode", json!({ "accessMode": 1 }))["errorCode"], 5);
    // Known, but no device has properties.
    for (method, id) in [("CorsairGetBoolPropertyValue", 0x1000), ("CorsairGetInt32PropertyValue", 0x2000)] {
        assert_eq!(g.call(method, json!({ "deviceIndex": 0, "propertyId": id })), json!({ "errorCode": 5, "result": false }));
    }
    // A newer library hears its own version.
    assert_eq!(g.call("CorsiarHandshakeMethod", json!({ "sdkProtocolVersion": 18 }))["serverProtocolVersion"], 18);
}

/// The game state SDK sends names, no colours: answered, and nothing lights.
#[test]
fn the_game_state_sdk_lights_nothing() {
    let mut g = Game::new();
    assert_eq!(
        g.ask(r#"{"method":"CgSdkPerfromProtocolHandshake","params":{"gameSdkProtocolVersion":"1"}}"#),
        r#"{"serverProtocolVersion":1,"serverVersion":"5.30.90","breakingChanges":false}"#
    );
    assert_eq!(g.ask(r#"{"method":"CgSdkRequestControl"}"#), r#"{"result":true}"#);
    for method in ["CgSdkSetGame", "CgSdkSetState", "CgSdkSetEvent", "CgSdkClearAllStates", "CgSdkReleaseControl"] {
        let request = json!({ "method": method, "params": { "name": "Burning" } }).to_string();
        assert_eq!(g.ask(&request), r#"{"result":true,"errorCode":0}"#, "{method}");
    }
    assert!(g.hub.status(None, &|_| false, Instant::now()).is_empty());
}

#[test]
fn malformed_requests_get_an_error_and_change_nothing() {
    let mut g = Game::new();
    g.set("1,255,0,0");
    let long = vec!["1,2,3,4"; wire::MAX_LEDS + 1].join("#");
    let deep = "[".repeat(5000);
    for request in [
        "", "null", "[]", "{}", "{", &deep, r#"{"method":7}"#,
        r#"{"method":"CorsairSetLedsColors"}"#,
        r#"{"method":"CorsairSetLedsColors","params":[1]}"#,
        r#"{"method":"CorsairSetLedsColors","params":{"ledsColors":7}}"#,
        r#"{"method":"CorsairSetLedsColors","params":{"ledsColors":"1,2,3"}}"#,
        r#"{"method":"CorsairSetLedsColors","params":{"ledsColors":"1,2,3,4,5"}}"#,
        r#"{"method":"CorsairSetLedsColors","params":{"ledsColors":"1,0,0,0#x"}}"#,
        r#"{"method":"CorsairSetLedsColorsFlushBuffer","params":{"ledsColorsByDeviceIndex":{}}}"#,
        r#"{"method":"CorsairSetLedsColorsFlushBuffer","params":{"ledsColorsByDeviceIndex":[{"deviceIndex":0}]}}"#,
        r#"{"method":"CorsairGetLedPositionsByDeviceIndex","params":{"deviceIndex":-1}}"#,
        r#"{"method":"CorsairGetLedPositionsByDeviceIndex"}"#,
        &json!({ "method": "CorsairSetLedsColors", "params": { "ledsColors": long } }).to_string(),
    ] {
        assert_eq!(g.ask(request), r#"{"errorCode":5,"result":false}"#, "{}", &request[..request.len().min(90)]);
    }
    assert_eq!(g.at(ChromaDevice::Keyboard, 0, 1), RED);
    // Odd but clear: clamped, no such LED, nothing at all.
    g.set("1,999,-5,0#-3,1,1,1#70000,1,1,1# 2 , 0 , 255 , 0 #");
    g.set("");
    assert_eq!((g.at(ChromaDevice::Keyboard, 0, 1), g.at(ChromaDevice::Keyboard, 0, 3)), (RED, GREEN));
}

#[test]
fn messages_have_limits() {
    assert_eq!(wire::body_len([0; 4]), Ok(0));
    assert_eq!(wire::body_len(65_535u32.to_le_bytes()), Ok(65_535));
    assert_eq!(wire::body_len(65_536u32.to_le_bytes()), Err(wire::TooLong(65_536)));
    assert!(wire::body_len([0xFF; 4]).is_err());
    assert_eq!((wire::text(b"a\0"), wire::text(b"a"), wire::text(b"")), ("a".into(), "a".into(), "".into()));
    assert_eq!(wire::text(b"\xFF\0"), "\u{FFFD}");
    for bad in ["", ":pid:", ":pid:0", ":pid:-4", ":pid:99999999999", "pid:4", ":pid:4x"] {
        assert_eq!(wire::greeting(bad), None, "{bad}");
    }
}
