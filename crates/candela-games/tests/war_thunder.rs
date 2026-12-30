//! The built-in War Thunder integration against a fake telemetry server that
//! serves realistic responses (`tests/fixtures/wt`). The MiG-21bis's
//! (`indicators_mig21.json`, `state_mig21_*.json`) follow the form of the
//! piston aircraft's with a jet's values: 1,310 km/h indicated at 1,500 m is
//! Mach 1.15, and Mach 2.12 at 13,500 m only about 1,090 km/h indicated; it
//! pulls 11.9 G in a hard turn at 4,000 m (`state_mig21_pull.json`) and pushes
//! -6.8 G (`state_mig21_push.json`) with 1,380 kg of fuel left. The aircraft
//! limits are those of `limits/war-thunder-limits.json`, a user's file of two,
//! and more words of the messages those of `limits/war-thunder-phrases.json`.

mod common;

use candela_core::GameSource;
use candela_games::{GamesConfig, WarThunderConfig, load};
use common::{HttpServer, TempDir, context, fixture, names, poll_until, value};
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// What the fake game currently serves.
struct Game {
    map_info: String,
    indicators: String,
    state: String,
    mission: String,
    /// HUD damage messages with their ids.
    hud: Vec<(u64, String)>,
    next_id: u64,
    requests: Vec<String>,
    /// Paths that answer with HTTP 500.
    broken: Vec<String>,
}

/// A fake War Thunder telemetry server.
struct FakeWarThunder {
    game: Arc<Mutex<Game>>,
    server: Option<HttpServer>,
    addr: SocketAddr,
}

impl FakeWarThunder {
    /// Starts in the hangar.
    fn start() -> Self {
        let game = Arc::new(Mutex::new(Game {
            map_info: fixture("wt/map_info_hangar.json"),
            indicators: fixture("wt/indicators_invalid.json"),
            state: fixture("wt/state_invalid.json"),
            mission: fixture("wt/mission_hangar.json"),
            hud: Vec::new(),
            next_id: 1,
            requests: Vec::new(),
            broken: Vec::new(),
        }));
        let server = HttpServer::start("127.0.0.1:0", handler(Arc::clone(&game))).unwrap();
        let addr = server.addr;
        Self {
            game,
            server: Some(server),
            addr,
        }
    }

    fn url(&self) -> String {
        format!("http://{}", self.addr)
    }

    fn set(&self, f: impl FnOnce(&mut Game)) {
        f(&mut self.game.lock().unwrap());
    }

    /// Adds HUD messages (a JSON array of strings in a fixture file).
    fn hud_fixture(&self, file: &str) {
        let list: Vec<String> = serde_json::from_str(&fixture(file)).unwrap();
        self.hud(&list);
    }

    fn hud(&self, messages: &[String]) {
        let mut g = self.game.lock().unwrap();
        for m in messages {
            let id = g.next_id;
            g.next_id += 1;
            g.hud.push((id, m.clone()));
        }
    }

    fn battle_air(&self) {
        self.set(|g| {
            g.map_info = fixture("wt/map_info_battle.json");
            g.indicators = fixture("wt/indicators_air.json");
            g.state = fixture("wt/state_air.json");
            g.mission = fixture("wt/mission_running.json");
        });
    }

    /// A MiG-21bis in the air, at the speed of `state` (a fixture).
    fn battle_mig21(&self, state: &str) {
        let state = fixture(state);
        self.set(|g| {
            g.map_info = fixture("wt/map_info_battle.json");
            g.indicators = fixture("wt/indicators_mig21.json");
            g.state = state;
            g.mission = fixture("wt/mission_running.json");
        });
    }

    fn battle_tank(&self) {
        self.set(|g| {
            g.map_info = fixture("wt/map_info_battle.json");
            g.indicators = fixture("wt/indicators_tank.json");
            g.state = fixture("wt/state_invalid.json");
            g.mission = fixture("wt/mission_running.json");
        });
    }

    fn hangar(&self) {
        self.set(|g| {
            g.map_info = fixture("wt/map_info_hangar.json");
            g.indicators = fixture("wt/indicators_invalid.json");
            g.state = fixture("wt/state_invalid.json");
            g.mission = fixture("wt/mission_hangar.json");
        });
    }

    /// The game exits: nothing listens any more.
    fn stop(&mut self) {
        self.server = None;
    }

    /// The game starts again on the same port.
    fn restart(&mut self) {
        let server = HttpServer::start(&self.addr.to_string(), handler(Arc::clone(&self.game))).unwrap();
        self.server = Some(server);
    }

    fn requests(&self) -> Vec<String> {
        self.game.lock().unwrap().requests.clone()
    }
}

fn handler(game: Arc<Mutex<Game>>) -> impl Fn(&str) -> (u16, String) + Send + Sync + 'static {
    move |target| {
        let mut g = game.lock().unwrap();
        g.requests.push(target.to_string());
        let (path, query) = target.split_once('?').unwrap_or((target, ""));
        if g.broken.iter().any(|b| b == path) {
            return (500, "<h1>Internal error</h1>".into());
        }
        match path {
            "/map_info.json" => (200, g.map_info.clone()),
            "/indicators" => (200, g.indicators.clone()),
            "/state" => (200, g.state.clone()),
            "/mission.json" => (200, g.mission.clone()),
            "/hudmsg" => {
                let last_dmg: u64 = query
                    .split('&')
                    .find_map(|kv| kv.strip_prefix("lastDmg="))
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(0);
                let damage: Vec<Value> = g
                    .hud
                    .iter()
                    .filter(|(id, _)| *id > last_dmg)
                    .map(|(id, msg)| {
                        json!({ "id": id, "msg": msg, "sender": "", "enemy": false, "mode": "", "time": 300 })
                    })
                    .collect();
                (200, json!({ "events": [], "damage": damage }).to_string())
            }
            _ => (404, "{}".into()),
        }
    }
}

fn config(url: String, player: Option<&str>) -> GamesConfig {
    GamesConfig {
        war_thunder: WarThunderConfig {
            url,
            player_name: player.map(str::to_string),
            // Never read this machine's own War Thunder logs.
            find_name_in_logs: false,
            ..Default::default()
        },
        adapters: false,
        ..Default::default()
    }
}

/// Loads only War Thunder and returns its source.
fn war_thunder(url: String, player: Option<&str>) -> Box<dyn GameSource> {
    war_thunder_in(&Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/wt/limits"), url, player)
}

/// Loads only War Thunder, configured in `dir` (adapters in `dir/adapters`, the
/// table of aircraft limits and the list of more HUD phrases in `dir`).
fn war_thunder_in(dir: &Path, url: String, player: Option<&str>) -> Box<dyn GameSource> {
    let mut loaded = load(&config(url, player), &context(&dir.join("adapters")));
    assert_eq!(loaded.adapters.len(), 1);
    assert_eq!(loaded.adapters[0].id, "wt");
    assert_eq!(loaded.sources.len(), 1);
    loaded.sources.remove(0)
}

/// The War Thunder page's part of the status.
fn info(u: &candela_core::GameUpdate) -> &Value {
    u.status.info.as_ref().expect("War Thunder's status says more")
}

#[test]
fn an_air_battle_from_hangar_to_exit() {
    let mut game = FakeWarThunder::start();
    // Messages from earlier battles, including the player's own kill and death.
    game.hud_fixture("wt/hud_backlog.json");
    let mut wt = war_thunder(game.url(), Some("Kampfwurst"));
    assert_eq!(wt.display_name(), "War Thunder");

    // The hangar.
    let u = wt.poll();
    assert!(u.status.running && !u.status.in_match, "{u:?}");
    assert!(u.log.iter().any(|l| l.starts_with("connected to")), "the game log: {:?}", u.log);
    assert!(u.events.is_empty(), "old HUD messages must not be replayed: {:?}", u.events);
    assert_eq!(wt.poll_interval(&u.status), Duration::from_millis(1000));
    assert_eq!(value(&u, "wt.throttle"), Some(0.0));
    assert_eq!(value(&u, "wt.in_match"), Some(0.0));
    assert!(game.requests().iter().any(|r| r == "/hudmsg?lastEvt=0&lastDmg=0"));
    assert!(game.requests().iter().any(|r| r == "/hudmsg?lastEvt=0&lastDmg=7"), "{:?}", game.requests());

    // The battle loads (the vehicle is still the placeholder).
    game.set(|g| {
        g.map_info = fixture("wt/map_info_battle.json");
        g.indicators = fixture("wt/indicators_loading.json");
        g.mission = fixture("wt/mission_running.json");
    });
    let u = wt.poll();
    assert!(u.status.in_match);
    assert_eq!(names(&u.events), vec!["wt.match_start"]);
    assert!(u.log.iter().any(|l| l.contains("battle started") && l.contains("Kampfwurst")), "{:?}", u.log);
    assert_eq!(wt.poll_interval(&u.status), Duration::from_millis(150));
    assert_eq!(value(&u, "wt.in_vehicle"), Some(0.0));
    assert_eq!(u.status.detail, None);

    // Flying.
    game.battle_air();
    let u = wt.poll();
    assert!(u.events.is_empty(), "{:?}", u.events);
    assert_eq!(value(&u, "wt.throttle"), Some(1.0));
    assert_eq!(value(&u, "wt.rpm"), Some(2980.0));
    assert_eq!(value(&u, "wt.speed"), Some(508.0));
    assert_eq!(value(&u, "wt.altitude"), Some(2134.0));
    assert_eq!(value(&u, "wt.vertical_speed"), Some(6.2));
    assert_eq!(value(&u, "wt.g_load"), Some(1.84));
    assert_eq!(value(&u, "wt.gear"), Some(0.0));
    assert_eq!(value(&u, "wt.oil_temp"), Some(84.0));
    assert!((value(&u, "wt.fuel").unwrap() - 412.0 / 618.0).abs() < 1e-4);
    assert_eq!(value(&u, "wt.in_vehicle"), Some(1.0));
    assert_eq!(u.status.detail.as_deref(), Some("P-51D-5"), "the name from the aircraft limits");
    assert!(game.requests().iter().any(|r| r == "/state"));
    // 508 of its 850 km/h (Mach 0.48 of 0.85).
    assert!((value(&u, "wt.overspeed_margin").unwrap() - 508.0 / 850.0).abs() < 1e-4);
    assert_eq!(value(&u, "wt.overspeed"), Some(0.0));
    let aircraft = &info(&u)["aircraft"];
    assert_eq!((aircraft["name"].as_str(), aircraft["ias_limit"].as_f64()), (Some("P-51D-5"), Some(850.0)));
    assert_eq!(aircraft["mach_limit"].as_f64(), Some(0.85));

    // The HUD during the battle.
    game.hud_fixture("wt/hud_battle_en.json");
    let u = wt.poll();
    assert_eq!(
        names(&u.events),
        vec!["wt.hit", "wt.kill", "wt.achievement", "wt.hit_taken", "wt.fire", "wt.hit_taken", "wt.kill"]
    );
    // The game log says what became of every message, the player's and others'.
    let kill_line = u.log.iter().find(|l| l.contains("Kampfwurst (P-51D-5) shot down")).unwrap();
    assert!(kill_line.ends_with("→ wt.kill"), "{kill_line}");
    assert!(u.log.iter().any(|l| l.starts_with("HUD") && l.ends_with("→ not about you")), "{:?}", u.log);
    let kill = &u.events[1];
    assert_eq!(kill.value, Some(1.0));
    assert_eq!(
        kill.text.as_deref(),
        Some("=DACH= Kampfwurst (P-51D-5) shot down [RAF] Biggles (▄Bf 109 G-6)")
    );
    assert_eq!(u.events[2].text.as_deref(), Some("First strike"));
    assert_eq!(value(&u, "wt.kills"), Some(2.0));
    assert_eq!(u.status.detail.as_deref(), Some("P-51D-5"), "the vehicle's name from the HUD");
    // Only new messages are asked for.
    let last = game.requests().into_iter().rfind(|r| r.starts_with("/hudmsg")).unwrap();
    assert_eq!(last, "/hudmsg?lastEvt=0&lastDmg=7");
    let u = wt.poll();
    assert!(u.events.is_empty(), "messages are read once: {:?}", u.events);

    // Coming in to land on fumes.
    game.set(|g| g.state = fixture("wt/state_low_fuel.json"));
    let u = wt.poll();
    assert_eq!(names(&u.events), vec!["wt.low_fuel"]);
    assert_eq!(value(&u, "wt.gear"), Some(1.0));
    assert!((value(&u, "wt.flaps").unwrap() - 0.2).abs() < 1e-6);
    assert!((value(&u, "wt.throttle").unwrap() - 0.35).abs() < 1e-6);

    // The mission is won (mission.json is re-read about once a second).
    game.set(|g| g.mission = fixture("wt/mission_success.json"));
    let (_, events) = poll_until(&mut wt, "mission success", |u| {
        u.events.iter().any(|e| e.name == "wt.mission_success")
    });
    assert_eq!(names(&events), vec!["wt.mission_success"]);

    // Back to the hangar.
    game.hangar();
    let (u, events) = poll_until(&mut wt, "the hangar", |u| !u.status.in_match);
    assert_eq!(names(&events), vec!["wt.match_end"]);
    assert_eq!(value(&u, "wt.throttle"), Some(0.0), "vehicle values go to 0");
    assert_eq!(value(&u, "wt.kills"), Some(2.0));
    assert_eq!(wt.poll_interval(&u.status), Duration::from_millis(1000));

    // The game exits.
    game.stop();
    let u = wt.poll();
    assert!(!u.status.running && u.signals.is_empty());
    assert_eq!(wt.poll_interval(&u.status), Duration::from_secs(2));
    let d = wt.diagnostics();
    assert!(d.last_error.as_deref().unwrap().contains("not running"), "{d:?}");

    // While away, more happened; after the restart none of it is replayed.
    game.hud(&["=DACH= Kampfwurst (P-51D-5) shot down Someone (Yak-3)".to_string()]);
    game.restart();
    let u = wt.poll();
    assert!(u.status.running);
    assert!(u.events.is_empty(), "{:?}", u.events);
    assert_eq!(wt.diagnostics().last_error, None);
}

#[test]
fn a_tank_battle_in_german() {
    let game = FakeWarThunder::start();
    game.battle_tank();
    let mut wt = war_thunder(game.url(), Some("Kampfwurst"));

    // Connecting in the middle of a battle fires nothing.
    let u = wt.poll();
    assert!(u.status.running && u.status.in_match);
    assert!(u.events.is_empty(), "{:?}", u.events);
    assert_eq!(value(&u, "wt.crew"), Some(1.0));
    assert_eq!(value(&u, "wt.tank_gear"), Some(3.0));
    assert!((value(&u, "wt.speed").unwrap() - 18.734).abs() < 1e-3);
    assert_eq!(value(&u, "wt.rpm"), Some(2280.5));
    assert_eq!(value(&u, "wt.altitude"), Some(0.0), "tanks have no altitude");
    assert_eq!(u.status.detail.as_deref(), Some("germ_pzkpfw_VI_ausf_e_tiger"));
    assert!(!game.requests().iter().any(|r| r == "/state"), "tanks have no /state");
    assert_eq!((value(&u, "wt.overspeed"), value(&u, "wt.overspeed_margin")), (Some(0.0), Some(0.0)));
    assert_eq!(info(&u)["aircraft"], Value::Null, "no aircraft");

    // Two crew members knocked out.
    game.set(|g| g.indicators = fixture("wt/indicators_tank_hit.json"));
    let u = wt.poll();
    assert_eq!(names(&u.events), vec!["wt.crew_lost"]);
    assert_eq!(u.events[0].value, Some(2.0));
    assert!((value(&u, "wt.crew").unwrap() - 0.6).abs() < 1e-6);

    // The HUD in another language: some words built in, some from the user's file.
    game.hud_fixture("wt/hud_battle_other.json");
    let u = wt.poll();
    assert_eq!(
        names(&u.events),
        vec![
            "wt.hit",
            "wt.kill",
            "wt.hit_taken",
            "wt.fire",
            "wt.hit_taken",
            "wt.achievement",
            "wt.destroyed"
        ]
    );
    let hits: Vec<Option<f32>> = u
        .events
        .iter()
        .filter(|e| e.name == "wt.hit_taken")
        .map(|e| e.value)
        .collect();
    assert_eq!(hits, vec![Some(1.0), Some(0.5)], "severe damage counts more");
    assert_eq!(u.events[5].text.as_deref(), Some("Rächer"));
    assert_eq!(u.status.detail.as_deref(), Some("Tiger E"));

    // The battle is lost.
    game.set(|g| g.mission = fixture("wt/mission_fail.json"));
    let (_, events) = poll_until(&mut wt, "mission fail", |u| {
        u.events.iter().any(|e| e.name == "wt.mission_fail")
    });
    assert_eq!(names(&events), vec!["wt.mission_fail"]);
}

#[test]
fn a_mig_21_too_fast_low_down_and_high_up() {
    let game = FakeWarThunder::start();
    let mut wt = war_thunder(game.url(), Some("Kampfwurst"));
    wt.poll();

    // Cruising at 900 km/h, 1,500 m up.
    game.battle_mig21("wt/state_mig21_cruise.json");
    let u = wt.poll();
    assert_eq!(names(&u.events), vec!["wt.match_start"]);
    assert_eq!(u.status.detail.as_deref(), Some("MiG-21bis"));
    assert!((value(&u, "wt.overspeed_margin").unwrap() - 900.0 / 1360.0).abs() < 1e-4);
    assert_eq!(value(&u, "wt.overspeed"), Some(0.0));
    assert_eq!(value(&u, "wt.speed"), Some(900.0));
    let i = info(&u);
    let mut speeds = i["aircraft"].clone();
    for key in ["g", "g_limit", "g_margin"] {
        speeds.as_object_mut().unwrap().remove(key);
    }
    assert_eq!(
        speeds,
        json!({ "type": "mig-21_bis", "name": "MiG-21bis", "ias_limit": 1360.0, "mach_limit": 2.2,
                "ias": 900.0, "mach": 0.8, "margin": 900.0 / 1360.0 })
    );
    assert_eq!(i["aircraft"]["g"], 1.03);
    assert_eq!(i["overspeed"]["warning"], 0.95);
    assert_eq!(i["overspeed"]["on"], false);
    assert_eq!(i["limits"]["aircraft"], 2);

    // A dive low down: 1,310 of 1,360 km/h indicated, though only Mach 1.15.
    game.set(|g| g.state = fixture("wt/state_mig21_low.json"));
    let u = wt.poll();
    assert_eq!(names(&u.events), vec!["wt.overspeed"]);
    assert_eq!(u.events[0].text.as_deref(), Some("MiG-21bis: 1310 of 1360 km/h"));
    assert!((u.events[0].value.unwrap() - 1310.0 / 1360.0).abs() < 1e-4);
    assert_eq!(value(&u, "wt.overspeed"), Some(1.0));
    assert_eq!(info(&u)["overspeed"]["on"], true);
    let u = wt.poll();
    assert!(u.events.is_empty(), "once: {:?}", u.events);
    assert_eq!(value(&u, "wt.overspeed"), Some(1.0), "it lasts");

    // Slower again: it ends.
    game.set(|g| g.state = fixture("wt/state_mig21_cruise.json"));
    let u = wt.poll();
    assert!(u.events.is_empty(), "{:?}", u.events);
    assert_eq!(value(&u, "wt.overspeed"), Some(0.0));

    // High up: Mach 2.12 of 2.2 at only 1,090 km/h indicated.
    game.set(|g| g.state = fixture("wt/state_mig21_high.json"));
    let u = wt.poll();
    assert_eq!(names(&u.events), vec!["wt.overspeed"]);
    assert_eq!(u.events[0].text.as_deref(), Some("MiG-21bis: Mach 2.12 of 2.2"));
    assert!((value(&u, "wt.overspeed_margin").unwrap() - 2.12 / 2.2).abs() < 1e-4);
    assert_eq!(value(&u, "wt.altitude"), Some(13512.0));

    // /state not valid: no warning, whatever it was.
    game.set(|g| g.state = fixture("wt/state_invalid.json"));
    let u = wt.poll();
    assert_eq!((value(&u, "wt.overspeed"), value(&u, "wt.overspeed_margin")), (Some(0.0), Some(0.0)));
    assert_eq!(info(&u)["aircraft"]["name"], "MiG-21bis", "still flying it");
    assert!(info(&u)["aircraft"].get("margin").is_none());

    // Shot down at the limit: the telemetry may still show the aircraft (or
    // the one watched), but the warning stays off until the next vehicle.
    game.set(|g| g.state = fixture("wt/state_mig21_high.json"));
    assert_eq!(names(&wt.poll().events), vec!["wt.overspeed"]);
    game.hud(&["Ace (F-4E) shot down =DACH= Kampfwurst (MiG-21bis)".to_string()]);
    let u = wt.poll();
    assert_eq!(names(&u.events), vec!["wt.destroyed"]);
    assert_eq!(value(&u, "wt.overspeed"), Some(0.0));
    game.set(|g| {
        g.indicators = fixture("wt/indicators_loading.json");
        g.state = fixture("wt/state_invalid.json");
    });
    wt.poll();
    game.battle_mig21("wt/state_mig21_low.json");
    assert_eq!(names(&wt.poll().events), vec!["wt.overspeed"], "the next aircraft warns again");

    // Back in the hangar.
    game.hangar();
    let (u, _) = poll_until(&mut wt, "the hangar", |u| !u.status.in_match);
    assert_eq!(value(&u, "wt.overspeed"), Some(0.0));
    assert_eq!(info(&u)["aircraft"], Value::Null);
}

/// The MiG-21bis's wings with 1,380 kg of fuel left: pulling and pushing.
fn mig21_g_limits() -> (f64, f64) {
    let weight = (6000.0 + 1380.0) * 9.806_65;
    (2.0 * 470_000.0 / weight, 2.0 * 265_000.0 / weight)
}

#[test]
fn a_mig_21_pulling_and_pushing_too_hard() {
    let game = FakeWarThunder::start();
    let mut wt = war_thunder(game.url(), Some("Kampfwurst"));
    wt.poll();
    game.battle_mig21("wt/state_mig21_cruise.json");
    let u = wt.poll();
    assert_eq!(names(&u.events), vec!["wt.match_start"]);
    assert_eq!(value(&u, "wt.overg"), Some(0.0));
    let i = info(&u);
    assert_eq!(i["overg"], json!({ "warning": 0.9, "release": 0.87, "on": false }));
    assert_eq!(i["limits"]["with_load"], 1);

    // A hard turn: 11.9 G of the 13.0 the wings take with this fuel.
    let (pull, push) = mig21_g_limits();
    game.set(|g| g.state = fixture("wt/state_mig21_pull.json"));
    let u = wt.poll();
    assert_eq!(names(&u.events), vec!["wt.overg"], "no overspeed at 880 km/h");
    assert_eq!(u.events[0].text.as_deref(), Some("MiG-21bis: 11.9 of 13.0 G"));
    assert!((f64::from(value(&u, "wt.overg_margin").unwrap()) - 11.9 / pull).abs() < 1e-4);
    assert_eq!((value(&u, "wt.overg"), value(&u, "wt.overspeed")), (Some(1.0), Some(0.0)));
    assert_eq!(value(&u, "wt.g_load"), Some(11.9));
    let a = &info(&u)["aircraft"];
    assert!((a["g_limit"][1].as_f64().unwrap() - pull).abs() < 1e-9 && (a["g_limit"][0].as_f64().unwrap() + push).abs() < 1e-9);
    assert_eq!(info(&u)["overg"]["on"], true);
    let u = wt.poll();
    assert!(u.events.is_empty(), "once: {:?}", u.events);
    assert_eq!(value(&u, "wt.overg"), Some(1.0), "it lasts");

    // Level again, then pushing: -6.8 G of the -7.3 the wings take.
    game.set(|g| g.state = fixture("wt/state_mig21_cruise.json"));
    assert_eq!(value(&wt.poll(), "wt.overg"), Some(0.0));
    game.set(|g| g.state = fixture("wt/state_mig21_push.json"));
    let u = wt.poll();
    assert_eq!(names(&u.events), vec!["wt.overg"]);
    assert_eq!(u.events[0].text.as_deref(), Some("MiG-21bis: -6.8 of -7.3 G"));
    assert!((f64::from(u.events[0].value.unwrap()) - 6.8 / push).abs() < 1e-4);

    // Shot down while pushing: off until the next aircraft.
    game.hud(&["Ace (F-4E) shot down =DACH= Kampfwurst (MiG-21bis)".to_string()]);
    let u = wt.poll();
    assert_eq!(names(&u.events), vec!["wt.destroyed"]);
    assert_eq!((value(&u, "wt.overg"), value(&u, "wt.overg_margin")), (Some(0.0), Some(0.0)));
    game.set(|g| {
        g.indicators = fixture("wt/indicators_loading.json");
        g.state = fixture("wt/state_invalid.json");
    });
    wt.poll();
    game.battle_mig21("wt/state_mig21_pull.json");
    assert_eq!(names(&wt.poll().events), vec!["wt.overg"], "the next aircraft warns again");

    // In a tank there is no such thing.
    game.battle_tank();
    let u = wt.poll();
    assert_eq!((value(&u, "wt.overg"), value(&u, "wt.overg_margin")), (Some(0.0), Some(0.0)));
}

#[test]
fn an_aircraft_without_known_limits_gets_no_warning() {
    let game = FakeWarThunder::start();
    let mut wt = war_thunder(game.url(), Some("Kampfwurst"));
    wt.poll();
    game.battle_mig21("wt/state_mig21_low.json");
    game.set(|g| g.indicators = g.indicators.replace("\"mig-21_bis\"", "\"xp-99_prototype\""));
    let u = wt.poll();
    assert_eq!(names(&u.events), vec!["wt.match_start"]);
    assert_eq!((value(&u, "wt.overspeed"), value(&u, "wt.overspeed_margin")), (Some(0.0), Some(0.0)));
    assert_eq!(info(&u)["aircraft"], json!({ "type": "xp-99_prototype", "ias": 1310.0, "mach": 1.15, "g": 0.97 }));
    assert_eq!((value(&u, "wt.overg"), value(&u, "wt.overg_margin")), (Some(0.0), Some(0.0)), "no G limit either");
    assert_eq!(u.status.detail.as_deref(), Some("xp-99_prototype"));
}

#[test]
fn a_table_of_ones_own_is_read_at_the_start_of_a_battle() {
    let game = FakeWarThunder::start();
    let dir = TempDir::new("wt-limits");
    // Say the P-51D-5 tore apart at 520 km/h in a future version.
    dir.write(
        "war-thunder-limits.json",
        r#"{ "game_version": "9.1.0.1", "date": "2031-04-01",
             "aircraft": { "p-51d-5": { "name": "P-51D-5", "ias": 520, "mach": 0.85 },
                           "bad": { "ias": 99999, "mach": 0.8 } } }"#,
    );
    let mut wt = war_thunder_in(dir.path(), game.url(), Some("Kampfwurst"));
    let d = wt.diagnostics();
    assert!(
        d.log.iter().any(|l| l.contains("(1 aircraft, War Thunder 9.1.0.1)") && l.contains("1 left out")),
        "{d:?}"
    );
    wt.poll();
    game.battle_air();
    let u = wt.poll();
    let mut fired = names(&u.events);
    fired.sort();
    assert_eq!(fired, vec!["wt.match_start", "wt.overspeed"]);
    let overspeed = u.events.iter().find(|e| e.name == "wt.overspeed").unwrap();
    assert_eq!(overspeed.text.as_deref(), Some("P-51D-5: 508 of 520 km/h"));
    let limits = &info(&u)["limits"];
    assert_eq!((limits["game_version"].as_str(), limits["aircraft"].as_u64()), (Some("9.1.0.1"), Some(1)));
    let file = dir.path().join("war-thunder-limits.json");
    assert_eq!(limits["file"].as_str(), Some(file.to_str().unwrap()));

    // Changed during the battle: read at the next one.
    dir.write(
        "war-thunder-limits.json",
        r#"{ "game_version": "9.1.0.2", "aircraft": { "p-51d-5": { "ias": 900, "mach": 0.85 } } }"#,
    );
    let u = wt.poll();
    assert_eq!(info(&u)["limits"]["game_version"], "9.1.0.1");
    game.hangar();
    poll_until(&mut wt, "the hangar", |u| !u.status.in_match);
    game.battle_air();
    let (u, _) = poll_until(&mut wt, "the next battle", |u| u.status.in_match);
    assert_eq!(info(&u)["limits"]["game_version"], "9.1.0.2");
    assert_eq!(info(&u)["aircraft"]["ias_limit"], 900.0);
    assert_eq!(value(&u, "wt.overspeed"), Some(0.0));

}

#[test]
fn without_a_table_of_limits_the_warnings_are_not_there() {
    let game = FakeWarThunder::start();
    let dir = TempDir::new("wt-no-limits");
    let mut wt = war_thunder_in(dir.path(), game.url(), Some("Kampfwurst"));
    assert!(wt.events().iter().all(|e| !e.name.starts_with("wt.over")) && wt.signals().iter().all(|s| !s.name.starts_with("wt.over")));
    wt.poll();
    game.battle_mig21("wt/state_mig21_low.json");
    let u = wt.poll();
    assert_eq!(names(&u.events), vec!["wt.match_start"]);
    assert_eq!(info(&u)["limits"]["aircraft"], 0);
    assert_eq!(info(&u)["aircraft"], json!({ "type": "mig-21_bis", "ias": 1310.0, "mach": 1.15, "g": 0.97 }));
}

#[test]
fn english_tank_messages() {
    let game = FakeWarThunder::start();
    game.battle_tank();
    let mut wt = war_thunder(game.url(), Some("Kampfwurst"));
    wt.poll();
    game.hud_fixture("wt/hud_tank_en.json");
    let u = wt.poll();
    assert_eq!(names(&u.events), vec!["wt.hit_taken", "wt.kill", "wt.destroyed"]);
}

#[test]
fn without_a_player_name_kills_are_not_guessed() {
    let game = FakeWarThunder::start();
    let mut wt = war_thunder(game.url(), None);
    wt.poll();
    game.battle_air();
    let u = wt.poll();
    assert_eq!(names(&u.events), vec!["wt.match_start"], "rule events still work");
    game.hud_fixture("wt/hud_battle_en.json");
    let u = wt.poll();
    assert!(u.events.is_empty(), "{:?}", u.events);
    assert!(u.log.iter().all(|l| l.ends_with("your player name is not known yet")), "{:?}", u.log);
    assert!(!u.log.is_empty());
    let d = wt.diagnostics();
    assert!(d.log.iter().any(|l| l.contains("player_name is not set")), "{d:?}");
}

#[test]
fn hud_ids_that_start_over_are_followed() {
    let game = FakeWarThunder::start();
    game.hud_fixture("wt/hud_backlog.json");
    let mut wt = war_thunder(game.url(), Some("Kampfwurst"));
    wt.poll();
    // A new battle, and the game's message ids start from 1 again.
    game.set(|g| {
        g.hud.clear();
        g.next_id = 1;
    });
    game.hud(&["Someone (Yak-3) shot down Other (Bf 109 F-4)".to_string()]);
    game.battle_air();
    let u = wt.poll();
    assert_eq!(names(&u.events), vec!["wt.match_start"]);
    assert!(wt.diagnostics().log.iter().any(|l| l.contains("started over")));
    game.hud(&["=DACH= Kampfwurst (P-51D-5) shot down Other (Bf 109 F-4)".to_string()]);
    let u = wt.poll();
    assert_eq!(names(&u.events), vec!["wt.kill"]);
}

#[test]
fn endpoint_errors_do_not_stop_the_rest() {
    let game = FakeWarThunder::start();
    game.hud_fixture("wt/hud_backlog.json");
    game.set(|g| g.broken = vec!["/hudmsg".into()]);
    let mut wt = war_thunder(game.url(), Some("Kampfwurst"));
    let u = wt.poll();
    assert!(u.status.running, "an HTTP error still means the game runs");
    let d = wt.diagnostics();
    assert!(d.last_error.as_deref().unwrap().contains("/hudmsg"), "{d:?}");
    // The HUD answers again: the old messages are still not replayed.
    game.set(|g| g.broken.clear());
    let u = wt.poll();
    assert!(u.events.is_empty(), "{:?}", u.events);
    assert_eq!(wt.diagnostics().last_error, None);

    // A failing /state does not stop the HUD.
    game.battle_air();
    game.set(|g| g.broken = vec!["/state".into()]);
    assert_eq!(names(&wt.poll().events), vec!["wt.match_start"]);
    game.hud(&["=DACH= Kampfwurst (P-51D-5) shot down Other (Yak-3)".to_string()]);
    let u = wt.poll();
    assert_eq!(names(&u.events), vec!["wt.kill"]);
    assert_eq!(value(&u, "wt.throttle"), Some(1.0), "the gauges stand in for /state");
    let d = wt.diagnostics();
    assert!(d.last_error.as_deref().unwrap().contains("/state: HTTP status 500"), "{d:?}");
    assert_eq!(d.log.iter().filter(|l| l.contains("/state")).count(), 1, "logged once: {:?}", d.log);
}

#[test]
fn nothing_listening_means_not_running() {
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let mut wt = war_thunder(format!("http://127.0.0.1:{port}"), Some("x"));
    let u = wt.poll();
    assert!(!u.status.running);
    assert_eq!(wt.poll_interval(&u.status), Duration::from_secs(2));
    let d = wt.diagnostics();
    assert!(d.last_error.unwrap().contains("not running"));
    assert!(!d.log.iter().any(|l| l.contains("refused")), "quietly: {:?}", d.log);
}

/// Whatever answers at `url` without being War Thunder must not count as it.
fn not_war_thunder(server: &HttpServer, what: &str) {
    let mut wt = war_thunder(server.url(), Some("x"));
    for _ in 0..2 {
        let u = wt.poll();
        assert!(!u.status.running, "{what}: {u:?}");
        assert!(u.signals.is_empty(), "{what}");
    }
    let e = wt.diagnostics().last_error.unwrap_or_default();
    assert!(e.contains("not like the game's telemetry"), "{what}: {e}");
}

#[test]
fn other_servers_on_the_port_are_not_war_thunder() {
    let web = HttpServer::start("127.0.0.1:0", |_| (404, "{}".into())).unwrap();
    not_war_thunder(&web, "a web server's 404");
    let html = HttpServer::start("127.0.0.1:0", |_| (200, "<html>hello</html>".into())).unwrap();
    not_war_thunder(&html, "an HTML page");
    let other = HttpServer::start("127.0.0.1:0", |_| (200, r#"{"ok": true}"#.into())).unwrap();
    not_war_thunder(&other, "another program's JSON");
    let broken = HttpServer::start("127.0.0.1:0", |_| (500, "{}".into())).unwrap();
    not_war_thunder(&broken, "errors only");
    // A redirect is not followed, not even to the real game.
    let game = FakeWarThunder::start();
    let to = game.url();
    let redirect = HttpServer::start("127.0.0.1:0", move |path| (302, format!("{to}{path}"))).unwrap();
    not_war_thunder(&redirect, "a redirect");
    assert!(game.requests().is_empty(), "nothing reached the game behind the redirect");
}

#[test]
fn a_game_that_stops_answering_like_war_thunder_stops_running() {
    let game = FakeWarThunder::start();
    game.battle_air();
    let mut wt = war_thunder(game.url(), Some("Kampfwurst"));
    assert!(wt.poll().status.running);
    // Every endpoint fails at once (the port taken over, the game shutting down).
    game.set(|g| {
        g.broken = ["/map_info.json", "/indicators", "/state", "/mission.json", "/hudmsg"].map(String::from).to_vec()
    });
    let (u, _) = poll_until(&mut wt, "not running", |u| !u.status.running);
    assert!(u.signals.is_empty());
    assert!(wt.diagnostics().last_error.unwrap().contains("stopped answering like the game's telemetry"));
    // Back: running again, without replaying anything.
    game.set(|g| g.broken.clear());
    let (u, _) = poll_until(&mut wt, "running", |u| u.status.running);
    assert!(u.events.is_empty() || names(&u.events) == ["wt.match_start"], "{:?}", u.events);
}

#[test]
fn the_catalog_describes_signals_and_events() {
    let wt = war_thunder("http://127.0.0.1:8111".into(), None);
    let signals = wt.signals();
    assert!(signals.iter().any(|s| s.name == "wt.throttle" && s.range == [0.0, 1.0]));
    let events = wt.events();
    for name in ["wt.kill", "wt.hit_taken", "wt.destroyed", "wt.mission_success", "wt.overspeed"] {
        assert!(events.iter().any(|e| e.name == name), "{name}: the default scene reacts to it");
    }
    for name in ["wt.overspeed", "wt.overspeed_margin"] {
        assert!(signals.iter().any(|s| s.name == name && s.range == [0.0, 1.0]), "{name}: the warning holds by it");
    }
}
