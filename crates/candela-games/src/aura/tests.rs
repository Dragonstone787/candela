use super::film::{Picture, Reel};
use super::*;

const RED: Rgb = Rgb::new(255, 0, 0);
const GREEN: Rgb = Rgb::new(0, 255, 0);
const BLUE: Rgb = Rgb::new(0, 0, 255);

/// The server with a game that talks to it.
struct Pc {
    hub: Arc<ChromaHub>,
    server: Aura,
    now: Instant,
    pid: Option<u32>,
}

impl Pc {
    fn new() -> Self {
        let hub = Arc::new(ChromaHub::new());
        // One picture of a second, green on keyboards and blue elsewhere.
        let load = |path: &str| {
            let still = |c: Rgb, n: usize| Reel { pictures: vec![Picture { lasts: Duration::from_secs(1), pixels: vec![(c, 255); n] }] };
            path.contains("there").then(|| Film { keys: still(GREEN, 132), rest: still(BLUE, 64) })
        };
        Self { server: Aura::new(Arc::clone(&hub), Box::new(load)), hub, now: Instant::now(), pid: Some(7) }
    }

    fn after(&mut self, ms: u64) -> &mut Self {
        self.now += Duration::from_millis(ms);
        self
    }

    fn ask(&self, method: &str, path: &str, body: &str) -> Value {
        let reply = self.server.request(method, path, body.as_bytes(), &Sender { pid: self.pid, exe: "game.exe".into() }, self.now);
        assert_eq!(reply.status, 200, "{method} {path}");
        serde_json::from_str(&reply.body).unwrap()
    }

    /// The result of a request.
    fn send(&self, method: &str, path: &str, body: Value) -> i32 {
        self.ask(method, path, &body.to_string())["result"].as_str().unwrap().parse().unwrap()
    }

    fn event(&self, name: &str) -> i32 {
        self.send("POST", "/AuraSDK/Event", json!({ "event": name }))
    }

    fn color(&self, data: Value) -> i32 {
        self.send("PUT", "/AuraSDK/AuraDevice", json!({ "data": [data] }))
    }

    fn frame(&self) -> Option<Arc<ChromaFrame>> {
        self.hub.current_at(self.now, None, &|_| false)
    }

    /// What a key shows; `None` where the user's scene shows.
    fn key(&self, name: &str) -> Option<Rgb> {
        let (frame, s) = (self.frame()?, Spot::key(name).unwrap());
        let grid = frame.grid(ChromaDevice::Keyboard)?;
        let (row, col) = (usize::from(s.row), usize::from(s.col));
        (grid.cover(row, col) > 0).then(|| grid.at(row, col))
    }

    fn fans(&self) -> Option<Rgb> {
        self.frame()?.rest().filter(|g| g.cover(4, 4) > 0).map(|g| g.at(4, 4))
    }
}

#[test]
fn colours_for_devices() {
    let pc = Pc::new();
    assert_eq!(pc.send("POST", "/AuraSDK", json!({ "category": "SDK" })), 0);
    assert!(pc.frame().is_none());
    // Held back, then shown.
    assert_eq!(pc.color(json!({ "device": "Keyboard", "range": "all", "color": "65280", "apply": "false" })), 0);
    assert!(pc.frame().is_none());
    assert_eq!(pc.color(json!({ "device": "Keyboard", "apply": "true" })), 0);
    assert_eq!(pc.key("a"), Some(GREEN));
    assert_eq!(pc.fans(), None);
    // By place and by key, as the guide's example does it, stray blank included.
    let data = json!({ "data": [
        { "device": "Keyboard", "range": "custom", "x": "4", "y": "4", "color": "65280", "apply": "true" },
        { "device": "Keyboard ", "range": "custom", "x": "5", "y": "5", "color": "255", "apply": "true" },
        { "device": "Keyboard", "range": "custom", "keycode": ["59", 60], "color": 16711680, "apply": true },
    ] });
    assert_eq!(pc.send("POST", "/AuraSDK/AuraDevice", data), 0);
    let at = |row, col| pc.frame().unwrap().grid(ChromaDevice::Keyboard).unwrap().at(row, col);
    assert_eq!([at(4, 4), at(5, 5), at(5, 6)], [GREEN, RED, GREEN]);
    assert_eq!([pc.key("f1"), pc.key("f2"), pc.key("f3")], [Some(BLUE), Some(BLUE), Some(GREEN)]);
    // Every other device in a row of parts.
    assert_eq!(pc.color(json!({ "device": "Mouse", "range": "custom", "x": "2", "y": "0", "color": "255", "apply": "true" })), 0);
    let frame = pc.frame().unwrap();
    let mouse = frame.grid(ChromaDevice::Mouse).unwrap();
    assert_eq!((mouse.at(7, 3), mouse.cover(2, 3)), (RED, 0));
    // The board's strips win over a graphics card, in whichever order they come.
    assert_eq!(pc.color(json!({ "device": "Motherboard_LED_Strip", "range": "all", "color": "255", "apply": "true" })), 0);
    assert_eq!(pc.color(json!({ "device": "VGA", "range": "all", "color": "65280", "apply": "true" })), 0);
    assert_eq!(pc.fans(), Some(RED));
    let app = &pc.hub.status(None, &|_| false, pc.now)[0];
    assert_eq!((app.name.as_str(), app.source, app.pid), ("game.exe", Some(LightingSdk::Asus), Some(7)));
    // Given back.
    assert_eq!(pc.send("DELETE", "/AuraSDK", Value::Null), 0);
    assert!(pc.frame().is_none() && pc.server.playing() == 0);
}

#[test]
fn devices_and_the_places_of_keys() {
    let pc = Pc::new();
    let devices = pc.ask("GET", "/AuraSDK/AuraDevice", "");
    assert_eq!(devices["Keyboard"], json!({ "count": "132", "width": "22", "height": "6" }));
    assert_eq!(devices["Mouse"], json!({ "count": "3", "width": "3", "height": "1" }));
    assert_eq!((devices.as_object().unwrap().len(), &devices["result"]), (6, &json!("0")));
    let layout = pc.ask("GET", "/AuraSDK/Keyboard/layout", "");
    assert_eq!(layout["ROG_KEY_ESCAPE"], json!({ "x": "1", "y": "0" }));
    // What it says of a key's place is the place.
    let place = &layout["ROG_KEY_W"];
    assert_eq!(pc.color(json!({ "device": "Keyboard", "range": "custom", "x": place["x"], "y": place["y"], "color": "255" })), 0);
    assert_eq!((pc.key("w"), pc.key("e")), (Some(RED), None));
    assert_eq!(pc.ask("GET", "/AuraSDK/Mouse/layout", "")["result"], "6");
}

#[test]
fn loops_and_what_happens_over_them() {
    let mut pc = Pc::new();
    assert_eq!(pc.send("POST", "/AuraSDK", json!({ "category": "GameEvent" })), 0);
    assert_eq!(pc.event("Scene_snow"), 0);
    pc.after(5000);
    let snow = pc.fans().unwrap();
    assert!(snow.b >= snow.r, "{snow:?}");
    assert_eq!(pc.event("Attacked"), 0);
    let hit = (0..10).any(|_| pc.after(50).fans().is_some_and(|c| c.r > 150 && c.b < 100));
    assert!(hit);
    // Then the loop goes on, until another takes its place.
    pc.after(5000);
    assert!(pc.fans().is_some_and(|c| c.b >= c.r));
    assert_eq!(pc.event("Full_black"), 0);
    pc.after(5000);
    assert_eq!((pc.fans(), pc.key("g")), (Some(Rgb::BLACK), Some(Rgb::BLACK)));
    assert_eq!(pc.send("DELETE", "/AuraSDK/Event/Full_black", Value::Null), 0);
    assert!(pc.after(1000).frame().is_none());
    assert_eq!((pc.event("Nothing"), pc.send("DELETE", "/AuraSDK/Event/Nothing", Value::Null)), (7, 7));
    let app = &pc.hub.status(None, &|_| false, pc.now)[0];
    assert_eq!(app.last_event.as_deref(), Some("Full_black"));
}

#[test]
fn keys_stay_over_everything() {
    let mut pc = Pc::new();
    let hotkeys = |behavior: &str| {
        json!({ "event": " Hotkey", "hotkey_data": [
            { "keycode": ["36", "38"], "color": "65280", "behavior": behavior },
            { "keycode": ["37"], "color": "16711680", "behavior": behavior },
        ] })
    };
    assert_eq!(pc.send("POST", "/AuraSDK/bind_event", hotkeys("")), 0);
    assert_eq!(pc.send("POST", "/AuraSDK/bind_event", json!({ "event": "Health" })), 0);
    assert_eq!((pc.key("j"), pc.key("k"), pc.key("f1")), (Some(GREEN), Some(BLUE), None));
    assert_eq!(pc.event("Win"), 0);
    pc.after(3000);
    assert_eq!((pc.key("j"), pc.key("k"), pc.key("l")), (Some(GREEN), Some(BLUE), Some(GREEN)));
    assert!(pc.key("h").is_some());
    assert_eq!(pc.send("POST", "/AuraSDK/Event", hotkeys("flashing")), 0);
    let seen: Vec<Rgb> = (0..8).map(|_| pc.after(125).key("j").unwrap()).collect();
    assert!(seen.contains(&GREEN) && seen.contains(&Rgb::BLACK), "{seen:?}");
    let level = |l: &str| pc.send("POST", "/AuraSDK/Event", json!({ "event": "Health", "health_data": l }));
    assert_eq!(level("High"), 0);
    assert_eq!((pc.key("f1"), pc.key("f12")), (Some(GREEN), Some(GREEN)));
    assert_eq!(level("Low"), 0);
    assert_eq!((pc.key("f1"), pc.key("f3"), pc.key("f4")), (Some(RED), Some(RED), Some(Rgb::BLACK)));
    assert_eq!(level("Dead"), 3);
    for event in ["Hotkey", "Health", "Win"] {
        assert_eq!(pc.send("DELETE", &format!("/AuraSDK/Event/{event}"), Value::Null), 0);
    }
    assert!(pc.after(1000).frame().is_none());
}

#[test]
fn events_of_a_games_own() {
    let mut pc = Pc::new();
    let register = |name: &str, course: &str, path: &str| {
        pc.send("POST", "/AuraSDK/register_event", json!({ "event": name, "type": course, "data": path }))
    };
    assert_eq!(register("circle", "Loop", r"D:\gif\there.gif"), 0);
    assert_eq!(register("big hit", "Oneshot", r"D:\gif\there.gif"), 0);
    // Without its picture: by its name.
    assert_eq!(register("Explosion", "Oneshot", r"D:\gif\gone.gif"), 0);
    assert_eq!(register("Win", "Loop", r"D:\gif\there.gif"), 12, "ASUS' own name");
    assert_eq!(register("x", "Sometimes", r"D:\gif\there.gif"), 10);
    assert!(pc.frame().is_none());
    assert_eq!(pc.event("circle"), 0);
    pc.after(90_000);
    assert_eq!((pc.key("a"), pc.fans()), (Some(GREEN), Some(BLUE)));
    assert_eq!(pc.event("Menu_Idle"), 0);
    pc.after(5000);
    assert_ne!(pc.key("a"), Some(GREEN), "one loop at a time");
    assert_eq!(pc.event("big hit"), 0);
    assert_eq!(pc.after(500).key("a"), Some(GREEN));
    assert_ne!(pc.after(600).key("a"), Some(GREEN));
    assert_eq!(pc.event("Explosion"), 0);
    assert_eq!(pc.send("DELETE", "/AuraSDK/Event/big%20hit", Value::Null), 0);
    assert_eq!(pc.event("big hit"), 7);
}

#[test]
fn only_pictures_on_a_drive_are_read() {
    for ok in [r"C:\Games\x\circle.gif", "d:/a.GIF"] {
        assert!(is_film_path(ok), "{ok}");
    }
    for bad in ["", "a.gif", r"\\server\share\a.gif", r"\\.\pipe\a.gif", r"C:\a.png", r"C:\a.exe:b.gif", "C:a.gif", r"\\?\C:\a.gif", "ä:\\abcd.gif"] {
        assert!(!is_film_path(bad), "{bad}");
    }
}

#[test]
fn errors_and_other_addresses() {
    let pc = Pc::new();
    assert_eq!(pc.ask("POST", "/AuraSDK", "no JSON")["result"], "3");
    assert_eq!(pc.send("POST", "/AuraSDK", json!({ "category": "Toaster" })), 3);
    assert_eq!(pc.send("PUT", "/AuraSDK/AuraDevice", json!({})), 3);
    assert_eq!(pc.color(json!({ "device": "Toaster", "range": "all", "color": "1" })), 6);
    assert_eq!(pc.color(json!({ "device": "Keyboard", "range": "custom", "keycode": ["84"], "color": "1" })), 11);
    assert_eq!(pc.color(json!({ "device": "Mouse", "range": "custom", "x": "3", "y": "0", "color": "1" })), 11);
    assert_eq!(pc.color(json!({ "device": "Mouse", "range": "custom", "x": "300", "color": "1" })), 3);
    assert_eq!(pc.server.request("GET", "/", b"", &Sender::default(), pc.now).status, 404);
    assert_eq!(pc.server.request("POST", "/AuraSDK/nothing", b"{}", &Sender::default(), pc.now).status, 404);
}

#[test]
fn games_that_end_are_forgotten() {
    let mut pc = Pc::new();
    assert_eq!(pc.event("Win"), 0);
    pc.pid = None;
    assert_eq!(pc.event("Win"), 0);
    assert_eq!(pc.server.playing(), 2);
    pc.after(60_000);
    pc.server.expire(pc.now, |pid| pid == 7);
    assert_eq!(pc.server.playing(), 2);
    pc.server.expire(pc.now, |_| false);
    assert_eq!(pc.server.playing(), 1);
    pc.after(600_000);
    pc.server.expire(pc.now, |_| true);
    assert_eq!(pc.server.playing(), 0);
    assert!(pc.frame().is_none());
    assert_eq!(pc.event("Win"), 0);
    pc.server.clear();
    assert!(pc.frame().is_none());
}

#[test]
fn what_a_game_says_becomes_a_game_of_its_own_named_after_its_program() {
    let hub = Arc::new(ChromaHub::new());
    let makers = Arc::new(MakerGames::new());
    let server = Aura::new(Arc::clone(&hub), Box::new(|_: &str| None)).with_register(Arc::clone(&makers));
    let now = Instant::now();
    let sender = Sender { pid: Some(7), exe: "Game.exe".into() };
    let send = |path: &str, body: Value| server.request("POST", path, body.to_string().as_bytes(), &sender, now).status;
    for event in ["Menu_Idle", "Attacked", "Game_Idle"] {
        assert_eq!(send("/AuraSDK/Event", json!({ "event": event })), 200);
    }
    assert_eq!(send("/AuraSDK/Event", json!({ "event": "Health", "health_data": "medium" })), 200);
    let out = makers.take(&|_, app| app == "Game.exe");
    let events: Vec<_> = out.events.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(events, ["aura_game.menu_idle", "aura_game.attacked", "aura_game.game_idle"]);
    // One loop at a time: the menu's is over.
    assert!(out.values.contains(&("aura_game.menu_idle".into(), 0.0)));
    assert!(out.values.contains(&("aura_game.game_idle".into(), 1.0)));
    assert!(out.values.contains(&("aura_game.health".into(), 58.0)));
    let names = makers.names("aura_game").unwrap();
    assert!(names.names.iter().find(|n| n.name == "Game_Idle").is_some_and(|n| n.kind == crate::maker_games::Kind::State && n.look.is_some()));
    server.clear();
    assert_eq!(makers.take(&|_, _| true).gone, ["aura_game."]);
}

#[test]
fn health_or_a_preset_the_profile_takes_over_isnt_drawn() {
    use candela_core::game::NamesTaken;
    let hub = Arc::new(ChromaHub::new());
    let makers = Arc::new(MakerGames::new());
    let server = Aura::new(Arc::clone(&hub), Box::new(|_: &str| None)).with_register(Arc::clone(&makers));
    let now = Instant::now();
    let sender = Sender { pid: Some(7), exe: "Game.exe".into() };
    let send = |path: &str, body: Value| server.request("POST", path, body.to_string().as_bytes(), &sender, now).status;
    let shows = |at: Instant| hub.current_at(at, None, &|_| false).is_some();
    assert_eq!(send("/AuraSDK/Event", json!({ "event": "Health", "health_data": "high" })), 200);
    assert!(shows(now));
    let take = |names: &[&str]| NamesTaken { taken: names.iter().map(|n| n.to_string()).collect(), ..NamesTaken::default() };
    assert!(makers.take_over(&take(&["aura_game.health"])));
    assert!(!shows(now), "the health bar is the profile's: the PC's own lighting shows");
    // A loop the same way.
    assert_eq!(send("/AuraSDK/Event", json!({ "event": "Game_Idle" })), 200);
    assert!(shows(now));
    assert!(makers.take_over(&take(&["aura_game.health", "aura_game.game_idle"])));
    assert!(!shows(now + Duration::from_millis(100)));
    // Given back, Candela's look again.
    assert!(makers.take_over(&NamesTaken::default()));
    assert!(shows(now + Duration::from_millis(200)));
}
