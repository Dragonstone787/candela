use super::*;
use crate::chroma::{ChromaHub, GameApp};
use candela_core::{ChromaDevice, ChromaFrame, LightingSdk, Rgb};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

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
        self.ask_at(request, Instant::now())
    }

    fn ask_at(&mut self, request: &str, now: Instant) -> String {
        let answer = self.session.handle(request);
        let app = GameApp { source: LightingSdk::Corsair, pid: 4321, title: self.session.game(), exe: "game.exe" };
        if let Some(grids) = answer.show {
            self.hub.show(&app, grids, now);
        }
        if let Some(says) = answer.says {
            self.hub.hear(&app, &says, now);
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

    /// A request of the game state SDK, sent at `now`; an empty `name` for none.
    fn say(&mut self, method: &str, name: &str, now: Instant) {
        let params = if name.is_empty() { Value::Null } else { json!({ "name": name }) };
        let request = json!({ "method": format!("CgSdk{method}"), "params": params }).to_string();
        assert_eq!(self.ask_at(&request, now), r#"{"result":true,"errorCode":0}"#, "{method} {name}");
    }

    /// What all devices without a grid of their own show at `now`; none without lighting.
    fn fans(&self, now: Instant) -> Option<Rgb> {
        self.hub.current_at(now, None, &|_| false)?.ambient()
    }

    /// The keyboard and the picture for fans and strips at `now`, all their cells.
    fn cells(&self, now: Instant) -> [Vec<Rgb>; 2] {
        let Some(frame) = self.hub.current_at(now, None, &|_| false) else {
            return [Vec::new(), Vec::new()];
        };
        [frame.grid(ChromaDevice::Keyboard), frame.rest()].map(|g| g.map_or(Vec::new(), |g| g.cells().to_vec()))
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

const MS: fn(u64) -> Duration = Duration::from_millis;

/// Everything Far Cry 6 says, in Corsair's list of its names.
const FAR_CRY_6: &str = "FC6_TimeDay FC6_TimeDusk FC6_TimeNight FC6_TimeDawn SDKL_LightningStrike SDKL_FlashWhite \
    SDKL_Flashlight FC6_EnvOutside FC6_EnvUnderground FC6_EnvVillage FC6_EnvCity FC6_EnvFlight FC6_EnvWater \
    SDKL_WaterBlue SDKL_Rain SDKL_StaticRed SDKL_StaticCyan SDKL_StaticBlue SDKL_StaticGreen FC6_Phone SDKL_FlashGreen \
    FC6_Horn SDKL_HintYellow SDKL_HintBlue SDKL_HintRed SDKL_HintGreen SDKL_StaticYellow SDKL_WaveUpRed \
    SDKL_WaveUpYellow SDKL_BloodSplatter FC6_Spotted SDKL_AlertEdgesPurple SDKL_DamageSides SDKL_Melee SDKL_Explosion \
    SDKL_Fire SDKL_FireRed SDKL_Injured SDKL_Alarm SDKL_Downed FC6_Death FC6_Mission FC6_MatchWon FC6_MatchLost \
    FC6_Liberated FC6_MenuDark FC6_MenuLight FC6_MenuMission FC6_MenuMap FC6_MenuMain SDKL_Cutscene SDKL_StaticBlack";

/// The game state SDK sends names, no colours. The replies are the description's.
#[test]
fn a_game_that_only_says_what_happens_is_answered() {
    let mut g = Game::new();
    assert_eq!(
        g.ask(r#"{"method":"CgSdkPerfromProtocolHandshake","params":{"gameSdkProtocolVersion":"1"}}"#),
        r#"{"serverProtocolVersion":1,"serverVersion":"5.30.90","breakingChanges":false}"#
    );
    assert_eq!(g.ask(r#"{"method":"CgSdkRequestControl"}"#), r#"{"result":true}"#);
    let now = Instant::now();
    let status = |g: &Game| g.hub.status(None, &|_| false, now).remove(0);
    assert_eq!(status(&g).name, "game.exe");
    g.say("SetGame", "FarCry6", now);
    let app = status(&g);
    assert_eq!((app.name.as_str(), app.devices.len(), app.active), ("FarCry6", 0, false));
    // Without a name, of the wrong kind, and one Candela can't place: nothing.
    for name in ["", "  ", "XY_Guitar"] {
        g.say("SetState", name, now);
    }
    g.ask(r#"{"method":"CgSdkSetState","params":{"name":7}}"#);
    assert_eq!(g.fans(now), None);

    g.say("SetState", "SDKL_StaticRed", now);
    assert_eq!(g.fans(now), Some(RED));
    let app = status(&g);
    assert_eq!((app.devices.len(), app.active, app.last_event.as_deref()), (6, true, Some("SDKL_StaticRed")));
}

#[test]
fn what_a_game_says_shows_until_it_is_over() {
    let mut g = Game::new();
    let t = Instant::now();
    g.say("SetState", "SDKL_StaticBlue", t);
    let blue = g.fans(t);
    // An event goes by itself, and a second one starts over.
    g.say("SetEvent", "SDKL_FlashRed", t + MS(1000));
    assert_eq!(g.fans(t + MS(1430)), Some(RED));
    assert_eq!(g.fans(t + MS(2000)), blue);
    g.say("SetEvent", "SDKL_FlashRed", t + MS(2000));
    g.say("SetEvent", "SDKL_FlashRed", t + MS(2600));
    assert_eq!(g.fans(t + MS(3030)), Some(RED));
    g.say("ClearAllEvents", "", t + MS(3040));
    assert_eq!(g.fans(t + MS(3040)), blue);
    // A state said twice is over with one "over", in a moment.
    g.say("SetState", "SDKL_StaticBlue", t + MS(3100));
    g.say("ClearState", "SDKL_StaticBlue", t + MS(4000));
    assert_eq!(g.fans(t + MS(4100)), blue, "the engine fades it out");
    assert_eq!(g.fans(t + MS(4400)), None);
    // Said again before it was gone: it stays.
    g.say("SetState", "SDKL_StaticBlue", t + MS(5000));
    g.say("ClearAllStates", "", t + MS(6000));
    g.say("SetState", "SDKL_StaticBlue", t + MS(6100));
    assert_eq!(g.fans(t + MS(9000)), blue);
    g.say("ReleaseControl", "", t + MS(9000));
    assert_eq!(g.fans(t + MS(9000)), None);
}

#[test]
fn what_matters_more_covers_the_rest() {
    let mut g = Game::new();
    let t = Instant::now();
    // The other way round than they lie over each other.
    let rising = ["FC6_TimeNight", "FC6_EnvCity", "SDKL_Rain", "FC6_Phone", "FC6_Spotted", "SDKL_Injured", "FC6_Death", "FC6_Mission", "FC6_MenuMain"];
    let rank = |name: &str| Look::of(name, false).unwrap().rank;
    assert!(rising.windows(2).all(|w| rank(w[0]) < rank(w[1])), "{:?}", rising.map(rank));
    g.say("SetState", "FC6_MenuMain", t);
    let menu = |g: &Game| g.hub.current_at(t + MS(1000), None, &|_| false).unwrap().as_ref().clone();
    let alone = menu(&g);
    for name in rising.iter().rev() {
        g.say("SetState", name, t);
    }
    assert_eq!(menu(&g), alone, "a menu hides the game");
    // The time of day is the sky over a place; the ground is the place's.
    let mut g = Game::new();
    g.say("SetState", "FC6_TimeDay", t);
    let sky = g.cells(t + MS(1000));
    g.say("SetState", "FC6_EnvCity", t);
    let city = g.cells(t + MS(1000));
    for (sky, city) in sky.iter().zip(&city) {
        let row = sky.len() / if sky.len() == 132 { 6 } else { 8 };
        assert_eq!(sky[..row], city[..row]);
        assert!(sky[sky.len() - row..].iter().zip(&city[city.len() - row..]).all(|(a, b)| a != b));
    }
}

/// What a state or an event with this name lights at its brightest in three seconds, on
/// the keyboard and on fans and strips.
fn brightest(method: &str, name: &str) -> [u8; 2] {
    let (mut g, t) = (Game::new(), Instant::now());
    g.say(method, name, t);
    let mut most = [0; 2];
    for i in 0..60 {
        for (most, cells) in most.iter_mut().zip(g.cells(t + MS(i * 50))) {
            *most = cells.iter().map(|c| c.r.max(c.g).max(c.b)).fold(*most, u8::max);
        }
    }
    most
}

/// Every name shows on the keys, and on fans and strips all but those that only point at
/// keys.
#[test]
fn far_cry_6_lights_the_devices() {
    let names: Vec<&str> = FAR_CRY_6.split_whitespace().collect();
    assert_eq!(names.len(), 52);
    for name in names {
        for method in ["SetState", "SetEvent"] {
            let [keys, fans] = brightest(method, name).map(|b| b >= 25);
            let keys_only = name.contains("Hint") || ["FC6_Phone", "FC6_Horn", "FC6_EnvFlight"].contains(&name);
            assert_eq!(keys, name != "SDKL_StaticBlack", "{method} {name}");
            assert_eq!(fans, keys && !keys_only, "{method} {name}");
        }
    }
    let t = Instant::now();
    let mut g = Game::new();
    g.say("SetState", "FC6_TimeNight", t);
    g.say("SetState", "SDKL_Injured", t);
    let [keys, fans] = g.cells(t + MS(450));
    let (border, middle) = (keys[5], keys[3 * 22 + 10]);
    assert!(border.r > 150 && middle.r < 30, "{border:?} {middle:?}");
    // Tab and Enter: the border of a keyboard without macro keys.
    assert!(keys[2 * 22 + 1].r > 150 && keys[2 * 22 + 14].r > 150);
    assert!(fans.iter().all(|c| c.r > 150 && c.b < 40), "{fans:?}");
}

#[test]
fn names_are_read_by_their_words() {
    let of = |name| Look::of(name, false).unwrap_or_else(|| panic!("{name}"));
    let main = |name| of(name).colors[0];
    for (name, motion, color) in [
        ("SDKL_PulseRed", Motion::Pulse, RED),
        ("SDKL_PulseBarRed", Motion::Bar, RED),
        ("SDKL_PulseStarRed", Motion::Stars, RED),
        ("SDKL_WaveDownRed", Motion::Down, RED),
        ("SDKL_RangeHit", Motion::Bar, RED),
        ("SDKL_StaticEdgeRed", Motion::Border, RED),
        ("SDKL_FadeToBlack", Motion::FadeTo, Rgb::BLACK),
        ("SDKL_TVNoise", Motion::Noise, main("SDKL_TVNoise")),
        ("XY_EnvDark_H", Motion::Land, main("SDKL_EnvDark")),
        ("SDKL_Explosion ", Motion::Burst, Rgb::WHITE),
        ("SDKL_FireHit", Motion::Burst, main("SDKL_FireHit")),
        ("FC_FlyDay", Motion::Flight, main("FC_FlightDay")),
        ("FC6_EnvFlight", Motion::Clouds, main("FC6_EnvFlight")),
        ("FC_NightLight", Motion::Beam, main("FC_NightLight")),
        ("FC6_EnvWater", Motion::Shore, main("SDKL_WaterBlue")),
    ] {
        assert_eq!((of(name).motion, main(name)), (motion, color), "{name}");
    }
    assert_eq!(of("SDKL_FireworksYellowWhiteOrange").colors[1], Rgb::WHITE);
    assert_eq!(of("SDKL_StaticBlack25").cover, 0.25);
    for (a, b) in [
        ("FRFR_World01", "FRFR_World02"),
        ("METE_DeathWater", "METE_DeathGas"),
        ("SDKL_Fire", "SDKL_FireRed"),
        ("SDKL_Water", "SDKL_WaterBlue"),
        ("SDKL_Poison", "SDKL_PoisonGreen"),
        ("SDKL_EnvDarkBlue", "SDKL_EnvBlue"),
        // One is an explosion, the other grows in a cave.
        ("SDKL_MushroomCloud", "METE_Mushroom"),
    ] {
        assert_ne!(of(a).colors, of(b).colors, "{a} {b}");
    }
    assert!(main("FC_FlyNight").b < main("FC_FlyDay").b && main("SDKL_NightDark").b < main("FC6_TimeNight").b);
    // A name with a look of its own has that, whatever its words say.
    assert_eq!(of("METE_Guitar").motion, Motion::Fall);
    assert!(own::OWN.windows(2).all(|w| w[0].0 < w[1].0), "sorted, or the search misses some");
    // A state it can't place shows nothing, an event a soft pulse.
    for name in ["XY_Guitar", "", "_", "FC6_", "ÄÖ_ß", "9"] {
        assert_eq!((Look::of(name, false), Look::knows(name)), (None, false), "{name:?}");
        assert_eq!(Look::of(name, true).map(|l| l.motion), Some(Motion::Pulse), "{name:?}");
    }
}

/// No look flashes a whole device faster than three times a second, whatever its motion,
/// on the keys or on fans and strips.
#[test]
fn looks_do_not_flicker() {
    let t = Instant::now();
    let words = looks::WORDS.iter().map(|(word, ..)| format!("X_{word}"));
    let more = ["SDKL_PoliceLightsFull", "SDKL_HeartRed", "SDKL_ShockBlue", "SDKL_FireHit", "FC_FlyDay", "SDKL_WaveDownRed"];
    let own = own::OWN.iter().map(|own| own.0);
    for name in FAR_CRY_6.split_whitespace().chain(more).chain(own).map(String::from).chain(words) {
        let mut g = Game::new();
        g.say("SetState", &name, t);
        let frames: Vec<[Vec<Rgb>; 2]> = (0..250).map(|i| g.cells(t + MS(i * 20))).collect();
        for part in 0..2 {
            let light = |cells: &Vec<Rgb>| {
                let sum: i32 = cells.iter().map(|c| i32::from(c.r) + i32::from(c.g) + i32::from(c.b)).sum();
                sum / cells.len().max(1) as i32
            };
            // Turns from dark to light by more than a tenth of full white, in five seconds.
            let (mut low, mut high, mut flashes) = (light(&frames[0][part]), None, 0);
            for frame in &frames {
                let now = light(&frame[part]);
                match high {
                    None if now > low + 76 => (flashes, high) = (flashes + 1, Some(now)),
                    None => low = low.min(now),
                    Some(top) if now < top - 76 => (low, high) = (now, None),
                    Some(top) => high = Some(top.max(now)),
                }
            }
            assert!(flashes <= 15, "{name}: {flashes} in 5 s");
        }
    }
}

/// A game can't make it grow without end.
#[test]
fn only_so_much_is_kept() {
    let mut g = Game::new();
    let t = Instant::now();
    for i in 0..500 {
        g.say("SetState", &format!("X_World{i}"), t + MS(i));
        g.say("SetEvent", &format!("X_PulseRed{i}"), t + MS(i));
    }
    g.say("ClearAllEvents", "", t + MS(600));
    assert!(g.fans(t + MS(600)).is_some());
    g.say("ClearAllStates", "", t + MS(600));
    assert_eq!(g.fans(t + MS(1000)), None);
    let long = "A".repeat(5000);
    g.say("SetEvent", &long, t + MS(1000));
    assert_eq!(g.hub.status(None, &|_| false, t).remove(0).last_event.map(|e| e.len()), Some(255));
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
