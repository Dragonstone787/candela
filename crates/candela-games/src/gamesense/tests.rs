use super::*;
use crate::chroma::canvas::Surface;
use candela_core::{ChromaDevice, Rgb};

const BLACK: Rgb = Rgb::BLACK;
const FN: [&str; 12] = ["f1", "f2", "f3", "f4", "f5", "f6", "f7", "f8", "f9", "f10", "f11", "f12"];

/// The server with a game that posts to it.
struct Pc {
    hub: Arc<ChromaHub>,
    server: GameSense,
    start: Instant,
    now: Instant,
}

impl Pc {
    fn new() -> Self {
        let hub = Arc::new(ChromaHub::new());
        let start = Instant::now();
        Self { server: GameSense::new(Arc::clone(&hub)), hub, start, now: start }
    }

    fn after(&mut self, ms: u64) -> &mut Self {
        self.now += Duration::from_millis(ms);
        self
    }

    fn post(&self, path: &str, body: Value) -> u16 {
        let sender = Sender { pid: Some(77), exe: "demo.exe".into() };
        self.server.request("POST", path, body.to_string().as_bytes(), &sender, self.now).status
    }

    fn bind(&self, event: &str, more: Value) {
        let mut body = json!({ "game": "DEMO-GAME", "event": event });
        body.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        assert_eq!(self.post("/bind_game_event", body), 200, "{event}");
    }

    fn event(&self, event: &str, data: Value) {
        assert_eq!(self.post("/game_event", json!({ "game": "DEMO-GAME", "event": event, "data": data })), 200, "{event}");
    }

    fn frame(&self) -> Option<Arc<ChromaFrame>> {
        self.hub.current_at(self.now, None, &|_| false)
    }

    /// What a key shows; `None` where the user's scene shows.
    fn key(&self, name: &str) -> Option<Rgb> {
        self.at(Spot::key(name).unwrap())
    }

    fn at(&self, spot: Spot) -> Option<Rgb> {
        let frame = self.frame()?;
        let grid = match spot.on {
            Surface::Device(d) => frame.grid(d),
            Surface::Rest => frame.rest(),
        }?;
        let (row, col) = (usize::from(spot.row), usize::from(spot.col));
        (grid.cover(row, col) > 0).then(|| grid.at(row, col))
    }

    fn keys(&self, names: &[&str]) -> Vec<Option<Rgb>> {
        names.iter().map(|n| self.key(n)).collect()
    }
}

fn shield() -> Value {
    json!({
        "min_value": 0, "max_value": 100, "icon_id": 2,
        "handlers": [{
            "device-type": "rgb-per-key-zones", "zone": "function-keys", "mode": "percent",
            "color": { "gradient": { "zero": { "red": 255, "green": 0, "blue": 0 }, "hundred": { "red": 0, "green": 0, "blue": 255 } } },
        }],
    })
}

/// So many keys in `color`, the next in `last`, the others dark.
fn bar(full: usize, color: Rgb, last: Rgb) -> Vec<Option<Rgb>> {
    (0..12).map(|i| Some(if i < full { color } else if i == full { last } else { BLACK })).collect()
}

#[test]
fn games_find_the_server_by_a_file() {
    let text = announcement("127.0.0.1:51777".parse().unwrap());
    assert_eq!(text, r#"{"address":"127.0.0.1:51777"}"#);
    assert_eq!(announced(&text).unwrap().port(), 51777);
    // As SteelSeries writes it, with more in it.
    assert_eq!(announced("\u{feff}{ \"address\": \"127.0.0.1:1\", \"encrypted_address\": \"127.0.0.1:2\" }").unwrap().port(), 1);
    for bad in ["", "{}", "[]", r#"{"address":7}"#, r#"{"address":"localhost"}"#] {
        assert_eq!(announced(bad), None, "{bad}");
    }
}

#[test]
fn a_bar_on_the_function_keys() {
    let pc = Pc::new();
    pc.bind("SHIELD", shield());
    assert!(pc.frame().is_none(), "nothing has happened yet");
    pc.event("SHIELD", json!({ "value": 50 }));
    assert_eq!(pc.keys(&FN), bar(6, Rgb::new(128, 0, 128), BLACK));
    assert_eq!(pc.key("a"), None, "the scene");
    let bar55 = bar(6, Rgb::new(115, 0, 140), Rgb::new(69, 0, 84));
    pc.event("SHIELD", json!({ "value": 55 }));
    assert_eq!(pc.keys(&FN), bar55);
    pc.event("SHIELD", json!({ "value": 0 }));
    // The same as text.
    pc.event("SHIELD", json!(r#"{"value":55}"#));
    assert_eq!(pc.keys(&FN), bar55);
    let app = &pc.hub.status(None, &|_| false, pc.now)[0];
    assert_eq!((app.name.as_str(), app.exe.as_str(), app.pid, app.frames), ("Demo Game", "demo.exe", Some(77), 4));
    assert_eq!((app.source, app.last_event.as_deref()), (Some(LightingSdk::SteelSeries), Some("SHIELD")));
    assert_eq!(app.devices, [ChromaDevice::Keyboard]);
}

#[test]
fn keys_by_number_in_a_colour_that_comes_along() {
    let pc = Pc::new();
    pc.bind("MOVE-KEYS", json!({
        "value_optional": true,
        "handlers": [{ "device-type": "rgb-per-key-zones", "custom-zone-keys": [26, 4, 22, 7], "mode": "context-color", "context-frame-key": "tint" }],
    }));
    pc.event("MOVE-KEYS", json!({ "frame": { "tint": { "red": 0, "green": 200, "blue": 40 } } }));
    assert_eq!(pc.keys(&["w", "a", "s", "d"]), [Some(Rgb::new(0, 200, 40)); 4]);
    assert_eq!(pc.key("e"), None);
    // With another colour, and one that isn't there: nothing to show.
    pc.event("MOVE-KEYS", json!({ "frame": { "tint": { "red": 9 } } }));
    assert_eq!(pc.key("w"), Some(Rgb::new(9, 0, 0)));
    pc.event("MOVE-KEYS", json!({ "frame": {} }));
    assert!(pc.frame().is_none());
}

#[test]
fn ranges_that_flash_on_a_zone() {
    const RED: Rgb = Rgb::new(255, 0, 0);
    let mut pc = Pc::new();
    pc.bind("HEAT", json!({ "handlers": [{
        "device-type": "rgb-2-zone", "zone": "two", "mode": "color",
        "rate": { "repeat_limit": 8, "frequency": [{ "low": 0, "high": 20, "frequency": 4 }] },
        "color": [
            { "low": 0, "high": 20, "color": { "red": 255, "green": 0, "blue": 0 } },
            { "low": 21, "high": 100, "color": { "red": 0, "green": 255, "blue": 0 } },
        ],
    }] }));
    let [left, right] = [1, 6].map(|col| Spot { on: Surface::Rest, row: 3, col });
    pc.event("HEAT", json!({ "value": 60 }));
    assert_eq!((pc.at(left), pc.at(right)), (None, Some(Rgb::new(0, 255, 0))));
    assert_eq!(pc.after(500).at(right), Some(Rgb::new(0, 255, 0)), "no flashing here");
    pc.event("HEAT", json!({ "value": 10 }));
    // Three times a second at most, for as long as the game's eight flashes take.
    assert_eq!(pc.at(right), Some(RED));
    assert_eq!(pc.after(100).at(right), Some(RED));
    assert_eq!(pc.after(100).at(right), Some(BLACK));
    assert_eq!(pc.after(200).at(right), Some(RED));
    assert_eq!(pc.after(1700).at(right), Some(RED), "steady after two seconds");
    assert_eq!(pc.after(180).at(right), Some(RED));
    pc.event("HEAT", json!({ "value": 0 }));
    assert_eq!(pc.at(right), Some(BLACK), "nothing left, nothing lit");
}

#[test]
fn a_picture_leaves_other_events_keys_alone() {
    const DIM: Rgb = Rgb::new(0, 0, 64);
    let pc = Pc::new();
    pc.bind("SHIELD", shield());
    pc.bind("BACKDROP", json!({
        "value_optional": true,
        "handlers": [{ "device-type": "rgb-per-key-zones", "mode": "partial-bitmap", "excluded-events": ["SHIELD"] }],
    }));
    pc.event("SHIELD", json!({ "value": 50 }));
    let picture = |n: usize| vec![json!([0, 0, 64]); n];
    pc.event("BACKDROP", json!({ "frame": { "bitmap": picture(132) } }));
    assert_eq!(pc.keys(&["esc", "a", "kp.", "space"]), [Some(DIM); 4]);
    assert_eq!(pc.keys(&FN), bar(6, Rgb::new(128, 0, 128), BLACK));
    // An update may say itself what it leaves alone.
    pc.event("BACKDROP", json!({ "frame": { "bitmap": picture(132), "excluded-events": [] } }));
    assert_eq!(pc.keys(&FN), [Some(DIM); 12]);
    // One of the wrong size is none.
    pc.event("BACKDROP", json!({ "frame": { "bitmap": picture(131) } }));
    assert_eq!(pc.key("a"), None);
}

#[test]
fn several_events_at_once() {
    let pc = Pc::new();
    pc.bind("SHIELD", shield());
    pc.bind("TINT", json!({ "handlers": [{ "device-type": "mouse", "zone": "logo", "mode": "color", "color": { "red": 1, "green": 2, "blue": 3 } }] }));
    let batch = |second: Value| json!({ "game": "DEMO-GAME", "events": [{ "event": "SHIELD", "data": { "value": 100 } }, second] });
    assert_eq!(pc.post("/multiple_game_events", batch(json!({ "event": "TINT", "data": { "value": 1 } }))), 200);
    assert_eq!(pc.key("f12"), Some(Rgb::new(0, 0, 255)));
    let mouse = |row| Spot { on: Surface::Device(ChromaDevice::Mouse), row, col: 3 };
    assert_eq!((pc.at(mouse(7)), pc.at(mouse(2))), (Some(Rgb::new(1, 2, 3)), None));
    // One that can't be read doesn't stop the others.
    let mut mixed = batch(json!({ "event": "TINT" }));
    mixed["events"][0]["data"]["value"] = 0.into();
    assert_eq!(pc.post("/multiple_game_events", mixed), 400);
    assert_eq!(pc.key("f12"), Some(BLACK));
}

#[test]
fn what_has_no_light_is_taken_and_not_used() {
    let pc = Pc::new();
    pc.bind("NOTE", json!({ "handlers": [{ "device-type": "screened", "zone": "one", "mode": "screen", "datas": [{ "has-text": true }] }] }));
    pc.event("NOTE", json!({ "value": 3 }));
    assert_eq!(pc.post("/load_golisp_handlers", json!({ "game": "DEMO-GAME", "golisp": "(anything)" })), 200);
    assert_eq!(pc.post("/autoclip", json!({ "game": "DEMO-GAME", "key": "x" })), 200);
    assert!(pc.frame().is_none());
    // What a client asks to see whether the server is there.
    let probe = pc.server.request("GET", "/supports_multiple_game_events", b"", &Sender::default(), pc.now);
    assert_eq!((probe.status, probe.body.as_str()), (200, "{}"));
}

#[test]
fn errors() {
    let pc = Pc::new();
    pc.bind("SHIELD", shield());
    for (path, body, status) in [
        ("/game_event", json!({ "game": "DEMO-GAME", "event": "SHIELD" }), 400),
        ("/game_event", json!({ "game": "DEMO-GAME", "event": "SHIELD", "data": [] }), 400),
        ("/game_event", json!({ "game": "bad name!", "event": "X", "data": { "value": 1 } }), 400),
        ("/game_event", json!([1, 2]), 400),
        ("/game_heartbeat", json!({}), 400),
        ("/bind_game_event", json!({ "game": "DEMO-GAME", "event": "X", "handlers": [] }), 400),
        ("/bind_game_event", json!({ "game": "DEMO-GAME", "event": "X", "handlers": [{ "device-type": "toaster", "mode": "color" }] }), 400),
        ("/nothing_here", json!({}), 404),
    ] {
        assert_eq!(pc.post(path, body.clone()), status, "{path} {body}");
    }
    let reply = pc.server.request("POST", "/game_event", b"no JSON", &Sender::default(), pc.now);
    assert_eq!(reply.status, 400);
    assert!(serde_json::from_str::<Value>(&reply.body).unwrap()["error"].is_string());
    assert_eq!(pc.server.request("GET", "/game_event", b"{}", &Sender::default(), pc.now).status, 404);
}

#[test]
fn a_silent_game_gives_the_lighting_back() {
    let mut pc = Pc::new();
    let metadata = json!({ "game": "DEMO-GAME", "game_display_name": "The Demo", "deinitialize_timer_length_ms": 5000 });
    assert_eq!(pc.post("/game_metadata", metadata), 200);
    pc.bind("SHIELD", shield());
    pc.event("SHIELD", json!({ "value": 100 }));
    assert_eq!(pc.frame().unwrap().app, "The Demo");
    for _ in 0..3 {
        pc.after(4000);
        assert_eq!(pc.post("/game_heartbeat", json!({ "game": "DEMO-GAME" })), 200);
        pc.server.expire(pc.now);
    }
    assert!(pc.frame().is_some());
    assert_eq!(pc.server.playing(), 1);
    pc.after(5000);
    pc.server.expire(pc.now);
    assert!(pc.frame().is_none());
    assert_eq!(pc.server.playing(), 0);
    // It goes on where it was, without binding anything again.
    pc.event("SHIELD", json!({ "value": 100 }));
    assert_eq!(pc.key("f12"), Some(Rgb::new(0, 0, 255)));
    assert_eq!(pc.post("/stop_game", json!({ "game": "DEMO-GAME" })), 200);
    assert!(pc.frame().is_none());
    pc.event("SHIELD", json!({ "value": 100 }));
    pc.server.clear();
    assert!(pc.frame().is_none() && pc.server.playing() == 0);
}

#[test]
fn events_without_colours_have_lighting_of_candelas() {
    let mut pc = Pc::new();
    let declare = |event: &str, max: u32, icon: u32| {
        json!({ "game": "DEMO-GAME", "event": event, "min_value": 0, "max_value": max, "icon_id": icon })
    };
    for (event, max, icon) in [("AMMO", 30, 3), ("HEALTH", 100, 1), ("KILLS", 100, 0), ("FROZEN", 1, 0), ("XQ_SEED", 999, 0), ("CPU_LOAD", 100, 15)] {
        assert_eq!(pc.post("/register_game_event", declare(event, max, icon)), 200);
    }
    pc.event("AMMO", json!({ "value": 15 }));
    // Alone it takes the top row; health goes above it.
    assert!(pc.key("f1").is_some());
    pc.event("HEALTH", json!({ "value": 100 }));
    assert_eq!(pc.keys(&FN), [Some(Rgb::new(0, 255, 0)); 12]);
    let ammo = pc.keys(&["1", "5", "6", "0"]).map_all(|c| u32::from(c.unwrap().r));
    assert!(ammo[0] > 200 && ammo[1] > 200 && ammo[2] < 20 && ammo[3] < 20, "{ammo:?}");
    // Fans and strips show how healthy one is.
    assert_eq!(pc.frame().unwrap().ambient(), Some(Rgb::new(0, 255, 0)));
    // Nothing for what says nothing, or isn't a game's.
    let before = pc.frame().unwrap();
    pc.event("XQ_SEED", json!({ "value": 431 }));
    pc.event("CPU_LOAD", json!({ "value": 99 }));
    assert!(*pc.frame().unwrap() == *before);
    // A kill shows for a moment, on everything.
    let letters = |pc: &Pc| pc.keys(&["g", "h", "b"]).iter().any(Option::is_some);
    assert!(!letters(&pc));
    pc.event("KILLS", json!({ "value": 1 }));
    let seen = (0..20).any(|_| letters(pc.after(50)));
    assert!(seen);
    pc.after(10_000);
    assert!(!letters(&pc));
    // Set back to none, it isn't one more.
    pc.event("KILLS", json!({ "value": 0 }));
    assert!(!(0..20).any(|_| letters(pc.after(50))));
    // Something that is so until it is over.
    pc.event("FROZEN", json!({ "value": 1 }));
    pc.after(60_000);
    assert!(letters(&pc));
    pc.event("FROZEN", json!({ "value": 0 }));
    pc.after(1000);
    assert!(!letters(&pc));
    assert!(pc.now > pc.start);
}

trait MapAll<T> {
    fn map_all<U>(self, f: impl Fn(T) -> U) -> Vec<U>;
}

impl<T> MapAll<T> for Vec<T> {
    fn map_all<U>(self, f: impl Fn(T) -> U) -> Vec<U> {
        self.into_iter().map(f).collect()
    }
}

#[test]
fn an_event_registered_again_keeps_its_handlers() {
    let pc = Pc::new();
    pc.bind("SHIELD", shield());
    assert_eq!(pc.post("/register_game_event", json!({ "game": "DEMO-GAME", "event": "SHIELD" })), 200);
    pc.event("SHIELD", json!({ "value": 100 }));
    assert_eq!(pc.key("f12"), Some(Rgb::new(0, 0, 255)));
    assert_eq!(pc.post("/remove_game_event", json!({ "game": "DEMO-GAME", "event": "SHIELD" })), 200);
    assert!(pc.frame().is_none());
    // The first event of all may come unannounced.
    pc.event("SHIELD", json!({ "value": 100 }));
    assert!(pc.frame().is_some());
    assert_eq!(pc.post("/remove_game", json!({ "game": "DEMO-GAME" })), 200);
    assert!(pc.hub.status(None, &|_| false, pc.now).is_empty());
}

#[test]
fn nothing_grows_without_end() {
    let mut pc = Pc::new();
    for i in 0..MOST_GAMES + 9 {
        pc.after(10);
        let body = json!({ "game": format!("GAME-{i}"), "event": "HEALTH", "data": { "value": 50 } });
        assert_eq!(pc.post("/game_event", body), 200);
    }
    assert_eq!(pc.server.playing(), MOST_GAMES);
    for i in 0..MOST_EVENTS + 9 {
        let body = json!({ "game": "GAME-40", "event": format!("E{i}") });
        assert_eq!(pc.post("/register_game_event", body), if i < MOST_EVENTS - 1 { 200 } else { 400 }, "{i}");
    }
}

#[test]
fn what_a_game_posts_becomes_events_states_and_values_of_a_game_of_its_own() {
    let hub = Arc::new(ChromaHub::new());
    let makers = Arc::new(MakerGames::new());
    let server = GameSense::new(Arc::clone(&hub)).with_register(Arc::clone(&makers));
    let now = Instant::now();
    let sender = Sender { pid: Some(77), exe: "demo.exe".into() };
    let post = |path: &str, body: Value| server.request("POST", path, body.to_string().as_bytes(), &sender, now).status;
    assert_eq!(post("/game_metadata", json!({ "game": "DEMO-GAME", "game_display_name": "Demo" })), 200);
    assert_eq!(post("/register_game_event", json!({ "game": "DEMO-GAME", "event": "HEALTH", "min_value": 0, "max_value": 150 })), 200);
    assert_eq!(post("/register_game_event", json!({ "game": "DEMO-GAME", "event": "BURNING", "min_value": 0, "max_value": 1 })), 200);
    for (event, value) in [("HEALTH", 80), ("KILLS", 1), ("BURNING", 1), ("HEALTH", 80)] {
        assert_eq!(post("/game_event", json!({ "game": "DEMO-GAME", "event": event, "data": { "value": value } })), 200);
    }
    let out = makers.take(&|_, app| app == "Demo");
    let events: Vec<_> = out.events.iter().map(|e| (e.name.as_str(), e.value)).collect();
    assert_eq!(events, [("steelseries_demogame.kills", Some(1.0)), ("steelseries_demogame.burning", None)]);
    assert!(out.values.contains(&("steelseries_demogame.health".into(), 80.0)));
    assert!(out.values.contains(&("steelseries_demogame.burning".into(), 1.0)));
    let names = makers.names("steelseries_demogame").unwrap();
    let health = names.names.iter().find(|n| n.name == "HEALTH").unwrap();
    assert_eq!((health.kind, health.range, health.heard), (Kind::Value, Some([0.0, 150.0]), 1), "the same value counts once");
    assert_eq!(names.sends, crate::maker_games::Sends::Values);
    // It stops: it goes from the bus.
    assert_eq!(post("/stop_game", json!({ "game": "DEMO-GAME" })), 200);
    assert_eq!(makers.take(&|_, _| true).gone, ["steelseries_demogame."]);
}

#[test]
fn a_bar_or_a_moment_the_profile_takes_over_isnt_drawn() {
    use candela_core::game::NamesTaken;
    let hub = Arc::new(ChromaHub::new());
    let makers = Arc::new(MakerGames::new());
    let server = GameSense::new(Arc::clone(&hub)).with_register(Arc::clone(&makers));
    let start = Instant::now();
    let mut pc = Pc { hub, server, start, now: start };
    let declare = |event: &str, max: u32, icon: u32| {
        json!({ "game": "DEMO-GAME", "event": event, "min_value": 0, "max_value": max, "icon_id": icon })
    };
    for (event, max, icon) in [("AMMO", 30, 3), ("HEALTH", 100, 1), ("KILLS", 100, 0)] {
        assert_eq!(pc.post("/register_game_event", declare(event, max, icon)), 200);
    }
    pc.event("HEALTH", json!({ "value": 100 }));
    pc.event("AMMO", json!({ "value": 30 }));
    assert_eq!(pc.keys(&FN), [Some(Rgb::new(0, 255, 0)); 12]);
    let taken = ["steelseries_demogame.health", "steelseries_demogame.kills"];
    assert!(makers.take_over(&NamesTaken { taken: taken.map(String::from).into(), ..NamesTaken::default() }));
    // At once, before the game says more: health is the profile's now.
    assert!(pc.keys(&FN).iter().all(|k| k.is_none_or(|c| c != Rgb::new(0, 255, 0))), "{:?}", pc.keys(&FN));
    // Said again, the ammunition takes the top row.
    pc.event("AMMO", json!({ "value": 30 }));
    assert!(pc.key("f1").is_some());
    // A kill lights nothing of Candela's.
    let letters = |pc: &Pc| pc.keys(&["g", "h", "b"]).iter().any(Option::is_some);
    pc.event("KILLS", json!({ "value": 1 }));
    assert!(!(0..20).any(|_| letters(pc.after(50))));
}

#[test]
fn a_name_taken_over_shows_nothing_of_the_games_own_colours_either() {
    use candela_core::game::NamesTaken;
    let hub = Arc::new(ChromaHub::new());
    let makers = Arc::new(MakerGames::new());
    let server = GameSense::new(Arc::clone(&hub)).with_register(Arc::clone(&makers));
    let start = Instant::now();
    let pc = Pc { hub, server, start, now: start };
    pc.bind("SHIELD", shield());
    pc.event("SHIELD", json!({ "value": 100 }));
    assert!(pc.key("f1").is_some());
    assert!(makers.take_over(&NamesTaken { taken: ["steelseries_demogame.shield".to_string()].into(), ..NamesTaken::default() }));
    assert!(pc.key("f1").is_none(), "the profile's look shows, not the game's");
}
