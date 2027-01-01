//! User adapters end to end: the example templates loaded from an adapters folder
//! and fed with realistic data (`tests/fixtures`).

mod common;

use candela_core::GameSource;
use candela_games::{
    GamesConfig, PushError, WarThunderConfig, adapter_templates, load, validate_adapter,
};
use common::{HttpServer, TempDir, context, fixture, fixture_json, names, poll_until, value};
use serde_json::{Value, json};
use std::net::UdpSocket;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Settings without War Thunder, so only adapter files load.
fn adapters_only() -> GamesConfig {
    GamesConfig {
        war_thunder: WarThunderConfig {
            enabled: false,
            ..Default::default()
        },
        ..Default::default()
    }
}

/// A template by id, without its `process` filter (the game is not running here).
fn template(id: &str) -> Value {
    let mut t = adapter_templates()
        .into_iter()
        .find(|t| t["id"] == id)
        .unwrap_or_else(|| panic!("no template {id}"));
    t.as_object_mut().unwrap().remove("process");
    t
}

/// Writes `def` as `<id>.json` and loads the folder; returns the only source.
fn load_one(dir: &TempDir, def: &Value, ctx: &candela_games::GameContext) -> Box<dyn GameSource> {
    let id = validate_adapter(def).unwrap();
    dir.write(&format!("{id}.json"), &serde_json::to_string_pretty(def).unwrap());
    let mut loaded = load(&adapters_only(), ctx);
    let info = loaded.adapters.iter().find(|a| a.id == id).unwrap();
    assert_eq!(info.error, None);
    assert_eq!(loaded.sources.len(), 1);
    loaded.sources.remove(0)
}

#[test]
fn counter_strike_2_over_game_state_integration() {
    let dir = TempDir::new("cs2");
    let ctx = context(dir.path());
    let mut cs2 = load_one(&dir, &template("cs2"), &ctx);
    assert_eq!(cs2.display_name(), "Counter-Strike 2");
    assert!(cs2.events().iter().any(|e| e.name == "cs2.kill"));
    assert!(cs2.signals().iter().any(|s| s.name == "cs2.health"));

    // The template sets no token, so the adapter got a random one, kept in the
    // adapters folder. Pushes without it are refused, and so is the "candela"
    // every example used to have (the fixtures still carry it in auth.token).
    let token = ctx.push.token("cs2").expect("a random token");
    assert_eq!(token.len(), 32);
    assert!(std::fs::read_to_string(dir.path().join(".push-tokens.json")).unwrap().contains(&token));
    assert_eq!(ctx.push.push("cs2", json!({ "round": {} }), None), Err(PushError::BadToken));
    assert_eq!(ctx.push.push("cs2", fixture_json("cs2/01_menu.json"), None), Err(PushError::BadToken));
    assert_eq!(ctx.push.push("nope", json!({}), None), Err(PushError::NotFound));

    let mut push = |file: &str| -> candela_core::GameUpdate {
        ctx.push.push("cs2", fixture_json(&format!("cs2/{file}")), Some(&token)).unwrap();
        cs2.poll()
    };
    let u = push("01_menu.json");
    assert!(u.status.running && !u.status.in_match, "in the menu: {u:?}");
    assert!(u.events.is_empty());

    let u = push("02_freezetime.json");
    assert!(u.status.in_match);
    assert_eq!(u.status.detail.as_deref(), Some("de_dust2"));
    assert!(u.events.is_empty(), "{:?}", u.events);
    assert_eq!(value(&u, "cs2.health"), Some(1.0));
    assert_eq!(value(&u, "cs2.money"), Some(3250.0));
    assert_eq!(value(&u, "cs2.kills"), Some(3.0));
    assert_eq!(value(&u, "cs2.ct_score"), Some(2.0));

    assert_eq!(names(&push("03_live.json").events), vec!["cs2.round_start"]);
    let u = push("04_kill.json");
    assert_eq!(names(&u.events), vec!["cs2.kill", "cs2.headshot"]);
    assert_eq!(u.events[0].value, Some(1.0));
    let u = push("05_hurt.json");
    assert_eq!(names(&u.events), vec!["cs2.hurt"]);
    assert!((u.events[0].value.unwrap() - 0.27).abs() < 1e-6);
    assert_eq!(value(&u, "cs2.armor"), Some(0.88));
    let u = push("06_flashed.json");
    assert_eq!(names(&u.events), vec!["cs2.flashed"]);
    assert!((value(&u, "cs2.flashed").unwrap() - 1.0).abs() < 1e-3);
    // Past the 250 ms cooldown of "hurt".
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(
        names(&push("07_low.json").events),
        vec!["cs2.hurt", "cs2.low_health", "cs2.bomb_planted"]
    );
    std::thread::sleep(Duration::from_millis(300));
    let u = push("08_died.json");
    assert_eq!(names(&u.events), vec!["cs2.hurt", "cs2.died"]);
    assert_eq!(value(&u, "cs2.health"), Some(0.0));

    // Dead and spectating a teammate: their kills and health are not ours.
    let u = push("09_spectating.json");
    assert!(u.events.is_empty(), "{:?}", u.events);
    assert_eq!(value(&u, "cs2.health"), Some(0.0));
    assert!(push("10_spectating_kill.json").events.is_empty());
    let u = push("11_round_over.json");
    assert_eq!(names(&u.events), vec!["cs2.round_won", "cs2.bomb_defused"]);
    assert_eq!(value(&u, "cs2.ct_score"), Some(3.0));

    // Alive again next round: a new baseline, not a kill.
    let u = push("12_next_round.json");
    assert!(u.events.is_empty(), "{:?}", u.events);
    assert_eq!(value(&u, "cs2.health"), Some(1.0));
    assert_eq!(cs2.diagnostics().last_error, None);
}

#[test]
fn euro_truck_simulator_2_over_http_poll() {
    let telemetry = Arc::new(Mutex::new(fixture_json("ets2/telemetry.json")));
    let t = Arc::clone(&telemetry);
    let server = HttpServer::start("127.0.0.1:0", move |path| match path {
        "/api/ets2/telemetry" => (200, t.lock().unwrap().to_string()),
        _ => (404, "{}".into()),
    })
    .unwrap();
    let dir = TempDir::new("ets2");
    let ctx = context(dir.path());
    let mut def = template("ets2");
    def["url"] = json!(format!("{}/api/ets2/telemetry", server.url()));
    let mut ets2 = load_one(&dir, &def, &ctx);

    let u = ets2.poll();
    assert!(u.status.running && u.status.in_match);
    assert_eq!(u.status.detail.as_deref(), Some("Scania"));
    assert_eq!(value(&u, "ets2.speed"), Some(78.42));
    assert_eq!(value(&u, "ets2.rpm"), Some(1312.5));
    assert_eq!(value(&u, "ets2.gear"), Some(11.0));
    assert_eq!(value(&u, "ets2.blinker_left"), Some(1.0));
    assert_eq!(value(&u, "ets2.blinker_right"), Some(0.0));
    assert_eq!(value(&u, "ets2.throttle"), Some(0.62));
    assert_eq!(ets2.poll_interval(&u.status), Duration::from_millis(100));

    {
        let mut doc = telemetry.lock().unwrap();
        doc["truck"]["fuelWarningOn"] = json!(true);
        doc["truck"]["engineOn"] = json!(false);
        doc["truck"]["blinkerLeftOn"] = json!(false);
        doc["game"]["paused"] = json!(true);
    }
    let u = ets2.poll();
    assert_eq!(names(&u.events), vec!["ets2.engine_stop", "ets2.fuel_warning", "ets2.paused"]);
    assert_eq!(value(&u, "ets2.blinker_left"), Some(0.0));

    // The telemetry server is closed: still running through two missed answers, then not.
    drop(server);
    assert!(ets2.poll().status.running && ets2.poll().status.running);
    let u = ets2.poll();
    assert!(!u.status.running && u.signals.is_empty());
    assert_eq!(ets2.poll_interval(&u.status), Duration::from_secs(2));
}

#[test]
fn dcs_world_over_udp() {
    let port = UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let dir = TempDir::new("dcs");
    let ctx = context(dir.path());
    let mut def = template("dcs");
    def["bind"] = json!(format!("127.0.0.1:{port}"));
    let mut dcs = load_one(&dir, &def, &ctx);
    assert!(!dcs.poll().status.running, "listening, nothing received yet");

    // What the Export.lua script sends (DCS's JSON:encode output).
    let tx = UdpSocket::bind("127.0.0.1:0").unwrap();
    let send = |doc: Value| {
        tx.send_to(doc.to_string().as_bytes(), ("127.0.0.1", port)).unwrap();
    };
    send(json!({ "aircraft": "F-16C_50", "ias": 150.0, "altitude": 3000.5, "g": 2.5, "rpm": 85.0,
                 "gear": 0.0, "flaps": 0.0, "airbrake": 0.0 }));
    let (u, _) = poll_until(&mut dcs, "the first datagram", |u| u.status.running);
    assert!(u.status.in_match);
    assert_eq!(u.status.detail.as_deref(), Some("F-16C_50"));
    assert_eq!(value(&u, "dcs.speed"), Some(540.0));
    assert_eq!(value(&u, "dcs.rpm"), Some(0.85));
    send(json!({ "aircraft": "F-16C_50", "ias": 80.0, "altitude": 120.0, "g": 7.6, "rpm": 70.0,
                 "gear": 1.0, "flaps": 1.0, "airbrake": 1.0 }));
    let (_, events) = poll_until(&mut dcs, "gear down", |u| !u.events.is_empty());
    assert_eq!(names(&events), vec!["dcs.gear_down", "dcs.high_g", "dcs.airbrake_out"]);
}

fn has_python() -> bool {
    Command::new("python3")
        .args(["-c", "pass"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

#[test]
fn elite_dangerous_through_the_python_script() {
    if !has_python() {
        eprintln!("python3 not found; skipped");
        return;
    }
    if !candela_games::scripts_start() {
        // Covered by script.rs: the adapter says why and starts nothing.
        eprintln!("administrator rights: scripts don't start; skipped");
        return;
    }
    let journal = TempDir::new("elite-journal");
    journal.write("Status.json", &fixture("elite/Status.json"));
    let log_name = "Journal.2026-12-07T192000.01.log";
    journal.write(log_name, &fixture(&format!("elite/{log_name}")));
    let dir = TempDir::new("elite");
    let ctx = context(dir.path());
    let mut def = template("elite");
    def["env"] = json!({ "ED_JOURNAL_DIR": journal.path().display().to_string() });
    def["stale_ms"] = json!(10000);
    let mut elite = load_one(&dir, &def, &ctx);

    let (u, events) = poll_until(&mut elite, "the status", |u| {
        u.status.running && u.status.detail.is_some() && value(u, "elite.docked").is_some()
    });
    assert!(u.status.in_match);
    assert_eq!(u.status.detail.as_deref(), Some("Shinrarta Dezhra"));
    assert_eq!(value(&u, "elite.docked"), Some(1.0));
    assert_eq!(value(&u, "elite.gear"), Some(1.0));
    assert_eq!(value(&u, "elite.shields"), Some(1.0));
    assert_eq!(value(&u, "elite.supercruise"), Some(0.0));
    assert_eq!(value(&u, "elite.fuel"), Some(16.0));
    assert!(events.is_empty(), "the old bounty is not replayed: {events:?}");

    // New journal lines.
    let mut log = std::fs::OpenOptions::new()
        .append(true)
        .open(journal.path().join(log_name))
        .unwrap();
    use std::io::Write;
    writeln!(log, r#"{{ "timestamp":"3312-12-07T19:25:00Z", "event":"Bounty", "Target":"python", "Target_Localised":"Python", "TotalReward":612000 }}"#).unwrap();
    writeln!(log, r#"{{ "timestamp":"3312-12-07T19:25:02Z", "event":"ShieldState", "ShieldsUp":false }}"#).unwrap();
    writeln!(log, r#"{{ "timestamp":"3312-12-07T19:25:03Z", "event":"HullDamage", "Health":0.6, "PlayerPilot":true }}"#).unwrap();
    log.flush().unwrap();
    let (_, events) = poll_until(&mut elite, "the journal events", |u| {
        u.events.iter().any(|e| e.name == "elite.hull_damage")
    });
    let found = names(&events);
    assert_eq!(found, vec!["elite.kill", "elite.shields_down", "elite.hull_damage"], "{events:?}");
    assert_eq!(events[0].text.as_deref(), Some("Python"));
    assert!((events[2].value.unwrap() - 0.4).abs() < 1e-6);

    // Undocking changes the flags.
    journal.write("Status.json", &fixture("elite/Status.json").replace("16842765", "16842760"));
    let (u, _) = poll_until(&mut elite, "undocked", |u| value(u, "elite.docked") == Some(0.0));
    assert_eq!(value(&u, "elite.shields"), Some(1.0));
    assert_eq!(elite.diagnostics().restarts, 0);
}

#[test]
fn reloading_releases_udp_ports() {
    let port = UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let dir = TempDir::new("reload");
    let ctx = context(dir.path());
    let def = json!({ "id": "u", "type": "udp_json", "bind": format!("127.0.0.1:{port}") });
    let mut first = load_one(&dir, &def, &ctx);
    first.poll();
    assert!(UdpSocket::bind(("127.0.0.1", port)).is_err(), "the adapter holds the port");
    drop(first);
    let mut second = load(&adapters_only(), &ctx).sources.remove(0);
    second.poll();
    let d = second.diagnostics();
    assert!(d.log.iter().any(|l| l.contains("listening")), "{d:?}");
    assert!(!d.last_error.unwrap_or_default().contains("cannot listen"));
}

#[test]
fn push_inboxes_follow_reloads() {
    let dir = TempDir::new("push-reload");
    let ctx = context(dir.path());
    let def = json!({ "id": "game", "type": "http_push" });
    let _src = load_one(&dir, &def, &ctx);
    let token = ctx.push.token("game").unwrap();
    assert_eq!(ctx.push.push("game", json!({ "a": 1 }), None), Err(PushError::BadToken));
    assert_eq!(ctx.push.push("game", json!({ "a": 1 }), Some(&token)), Ok(()));
    // Loading again keeps the token.
    let _again = load(&adapters_only(), &ctx);
    assert_eq!(ctx.push.token("game"), Some(token.clone()));
    std::fs::remove_file(dir.path().join("game.json")).unwrap();
    let loaded = load(&adapters_only(), &ctx);
    assert!(loaded.sources.is_empty());
    assert_eq!(ctx.push.push("game", json!({ "a": 1 }), Some(&token)), Err(PushError::NotFound));
}

#[test]
fn an_explicit_token_is_kept_and_the_old_default_is_pointed_out() {
    let dir = TempDir::new("push-explicit");
    let ctx = context(dir.path());
    let mut src = load_one(&dir, &json!({ "id": "game", "type": "http_push", "token": "candela" }), &ctx);
    assert_eq!(ctx.push.token("game").as_deref(), Some("candela"));
    assert_eq!(ctx.push.push("game", json!({ "a": 1 }), Some("candela")), Ok(()));
    assert!(!dir.path().join(".push-tokens.json").exists(), "nothing to keep");
    let log = src.poll().log;
    assert!(log.iter().any(|l| l.contains("remove `token`")), "{log:?}");
}

#[test]
fn elite_dangerous_through_its_journal_file() {
    let journal = TempDir::new("elite-journal-file");
    let log_name = "Journal.2026-12-07T192000.01.log";
    journal.write(log_name, &fixture(&format!("elite/{log_name}")));
    let dir = TempDir::new("elite-file");
    let ctx = context(dir.path());
    let mut def = template("elite_journal");
    def["path"] = json!(journal.path().join("Journal.*.log").display().to_string());
    def["stale_ms"] = json!(60000);
    let mut elite = load_one(&dir, &def, &ctx);
    let u = elite.poll();
    assert!(u.events.is_empty(), "the old bounty is not replayed: {u:?}");
    assert!(elite.diagnostics().log.iter().any(|l| l.contains(log_name)));

    // The game writes on.
    let append = |text: &str| {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new().append(true).open(journal.path().join(log_name)).unwrap();
        f.write_all(text.as_bytes()).unwrap();
    };
    append(concat!(
        r#"{ "timestamp":"3312-12-07T19:25:00Z", "event":"Bounty", "Target":"python", "Target_Localised":"Python", "TotalReward":612000 }"#, "\n",
        r#"{ "timestamp":"3312-12-07T19:25:01Z", "event":"Bounty", "Target":"viper", "TotalReward":12000 }"#, "\n",
        r#"{ "timestamp":"3312-12-07T19:25:02Z", "event":"ShieldState", "ShieldsUp":false }"#, "\n",
        r#"{ "timestamp":"3312-12-07T19:25:03Z", "event":"HullDamage", "Health":0.6, "PlayerPilot":true }"#, "\n",
    ));
    let (u, events) = poll_until(&mut elite, "the journal events", |u| u.events.len() >= 4);
    assert_eq!(names(&events), ["elite_journal.kill", "elite_journal.kill", "elite_journal.shields_down", "elite_journal.hull_damage"]);
    assert_eq!(value(&u, "elite_journal.hull"), Some(0.6));

    // The next session starts a new journal, read from its first line.
    std::thread::sleep(Duration::from_millis(20));
    journal.write(
        "Journal.2026-12-08T200000.01.log",
        concat!(
            r#"{ "timestamp":"3312-12-08T20:00:00Z", "event":"Fileheader", "part":1 }"#, "\n",
            r#"{ "timestamp":"3312-12-08T20:01:00Z", "event":"FSDJump", "StarSystem":"Achenar", "JumpDist":12.5, "FuelLevel":14.25 }"#, "\n",
        ),
    );
    let (u, events) = poll_until(&mut elite, "the new journal", |u| u.events.iter().any(|e| e.name == "elite_journal.jump"));
    assert_eq!(names(&events), ["elite_journal.jump"]);
    assert_eq!(u.status.detail.as_deref(), Some("Achenar"));
    assert_eq!(value(&u, "elite_journal.fuel"), Some(14.25));
    assert_eq!(value(&u, "elite_journal.jump_distance"), Some(12.5));
}

/// A Forza Horizon 5 "Data Out" datagram: 324 bytes, the Sled values, 12 more
/// bytes, then the Dash values.
fn forza_datagram(race_on: i32, rpm: f32, speed_ms: f32, gear: u8, lap: u16, g_long: f32) -> Vec<u8> {
    let mut d = vec![0u8; 324];
    d[0..4].copy_from_slice(&race_on.to_le_bytes());
    d[8..12].copy_from_slice(&8000.0f32.to_le_bytes());
    d[16..20].copy_from_slice(&rpm.to_le_bytes());
    d[28..32].copy_from_slice(&(g_long * 9.80665).to_le_bytes());
    d[256..260].copy_from_slice(&speed_ms.to_le_bytes());
    d[288..292].copy_from_slice(&0.75f32.to_le_bytes());
    d[312..314].copy_from_slice(&lap.to_le_bytes());
    d[314] = 3;
    d[315] = 255;
    d[319] = gear;
    d[320] = (-127i8) as u8;
    d
}

#[test]
fn forza_horizon_over_binary_udp() {
    let port = UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let dir = TempDir::new("forza");
    let ctx = context(dir.path());
    let mut def = template("forza");
    def["bind"] = json!(port);
    let mut forza = load_one(&dir, &def, &ctx);
    assert!(!forza.poll().status.running);
    assert!(forza.diagnostics().log.iter().any(|l| l.contains(&format!("udp://127.0.0.1:{port}"))), "a port alone listens on this PC");

    let tx = UdpSocket::bind("127.0.0.1:0").unwrap();
    // In the menu, then driving.
    tx.send_to(&forza_datagram(0, 800.0, 0.0, 0, 0, 0.0), ("127.0.0.1", port)).unwrap();
    let (u, _) = poll_until(&mut forza, "the menu", |u| u.status.running);
    assert!(!u.status.in_match);
    tx.send_to(&forza_datagram(1, 6500.0, 50.0, 4, 0, 0.0), ("127.0.0.1", port)).unwrap();
    let (u, events) = poll_until(&mut forza, "driving", |u| u.status.in_match);
    assert_eq!(names(&events), ["forza.race_start"]);
    assert_eq!(value(&u, "forza.rpm"), Some(6500.0));
    assert_eq!(value(&u, "forza.speed"), Some(180.0));
    assert_eq!(value(&u, "forza.gear"), Some(4.0));
    assert_eq!(value(&u, "forza.position"), Some(3.0));
    assert!((value(&u, "forza.throttle").unwrap() - 1.0).abs() < 1e-3);
    assert!((value(&u, "forza.steer").unwrap() + 1.0).abs() < 1e-3);
    assert_eq!(value(&u, "forza.fuel"), Some(0.75));
    // A lap, and hard braking.
    tx.send_to(&forza_datagram(1, 7000.0, 40.0, 3, 1, -1.4), ("127.0.0.1", port)).unwrap();
    let (u, events) = poll_until(&mut forza, "the lap", |u| !u.events.is_empty());
    assert_eq!(names(&events), ["forza.lap", "forza.hard_braking"]);
    assert!((value(&u, "forza.g_longitudinal").unwrap() + 1.4).abs() < 1e-3);
    // Another format (Forza Motorsport's 331 bytes) is ignored, and said so.
    tx.send_to(&[0u8; 331], ("127.0.0.1", port)).unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while !forza.diagnostics().log.iter().any(|l| l.contains("331-byte datagram was ignored")) {
        assert!(std::time::Instant::now() < deadline, "{:?}", forza.diagnostics());
        forza.poll();
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(value(&forza.poll(), "forza.rpm"), Some(7000.0), "the values stay");
}

#[test]
fn reserved_ids_are_refused() {
    for id in ["cpu", "gpu", "mem", "wireview", "aio", "audio", "media", "sensor"] {
        let e = validate_adapter(&json!({ "id": id, "type": "http_push" })).unwrap_err();
        assert!(e.contains("reserved"), "{id}: {e}");
    }
    assert!(validate_adapter(&json!({ "id": "cpu_game", "type": "http_push" })).is_ok());
}

#[test]
fn disabled_adapters_are_listed_but_not_run() {
    let dir = TempDir::new("disabled");
    let ctx = context(dir.path());
    let mut def = template("cs2");
    def["enabled"] = json!(false);
    dir.write("cs2.json", &def.to_string());
    let loaded = load(&adapters_only(), &ctx);
    assert!(loaded.sources.is_empty());
    let info = loaded.adapters.iter().find(|a| a.id == "cs2").unwrap();
    assert!(!info.enabled && info.error.is_none());
    assert_eq!(info.kind, "http_push");
    assert_eq!(ctx.push.push("cs2", json!({}), Some("candela")), Err(PushError::NotFound));
}

#[test]
fn voices_of_the_void_through_the_mods_file() {
    // What the mod wrote through a session (tests/fixtures/votv/session.lua).
    let session = fixture("votv/session.jsonl");
    let dir = TempDir::new("votv");
    dir.write("candela-votv.jsonl", "");
    let ctx = context(dir.path());
    let mut def = template("votv");
    def["path"] = json!(dir.path().join("candela-votv.jsonl").display().to_string());
    def["stale_ms"] = json!(60000);
    let mut votv = load_one(&dir, &def, &ctx);
    assert!(votv.poll().events.is_empty());
    {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new().append(true).open(dir.path().join("candela-votv.jsonl")).unwrap();
        f.write_all(session.as_bytes()).unwrap();
    }
    let (u, events) = poll_until(&mut votv, "the session", |u| u.events.iter().any(|e| e.name == "votv.death"));
    assert_eq!(
        names(&events),
        [
            "votv.damage", "votv.fire", "votv.damage", "votv.fire_out", "votv.rain", "votv.lightning",
            "votv.alarm", "votv.alarm_off", "votv.red_sky", "votv.hungry", "votv.fell_asleep",
            "votv.woke_up", "votv.radiation", "votv.damage", "votv.death",
        ],
        "hunger losing a little health is no damage"
    );
    let damage: Vec<f32> = events.iter().filter(|e| e.name == "votv.damage").filter_map(|e| e.value).collect();
    assert_eq!(damage.len(), 3);
    for (got, want) in damage.iter().zip([0.3, 0.1, 0.6]) {
        assert!((got - want).abs() < 0.005, "damage {got}, not {want}");
    }
    assert!(u.status.in_match);
    assert_eq!(u.status.detail.as_deref(), Some("Day 4"));
    assert_eq!(value(&u, "votv.health"), Some(0.0));
    assert_eq!(value(&u, "votv.food"), Some(0.15));
    assert_eq!(value(&u, "votv.hour"), Some(12.0));
    assert_eq!(value(&u, "votv.red_sky"), Some(1.0));
}

#[test]
fn minecraft_through_its_mod() {
    // A session as Candela's mod sends it, a document a line (the mod's own tests
    // write the same lines: github.com/Dragonstone787/candela-minecraft, SessionFixtureTest).
    let docs: Vec<Value> = fixture("minecraft/session.jsonl")
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let dir = TempDir::new("minecraft");
    let ctx = context(dir.path());
    let mut mc = load_one(&dir, &template("minecraft"), &ctx);
    assert_eq!(mc.display_name(), "Minecraft");
    // The mod reads this token from the file Candela writes for it.
    let token = ctx.push.token("minecraft").expect("a random token");
    assert_eq!(ctx.push.push("minecraft", docs[0].clone(), None), Err(PushError::BadToken));

    // What each document fires.
    let fired: [&[&str]; 18] = [
        &[],
        &["joined_world"],
        &["damage"],
        &["nightfall"],
        &["rain"],
        &["damage", "low_health"],
        &["damage", "death"],
        &["respawn"],
        &["level_up"],
        // Leaving the rain and the night behind is no rain_stop and no sunrise.
        &["entered_nether"],
        &["damage", "fire", "lava"],
        // Nor is coming back into them rain and nightfall.
        &["entered_overworld"],
        &["underwater"],
        &["damage", "out_of_air"],
        // Leaving under water is no surfacing; the menus are no drowning or hunger.
        &["left_world"],
        // Joining where the last session ended (the Nether) is no entering it.
        &["joined_world"],
        &["damage", "low_health"],
        &["damage", "totem"],
    ];
    assert_eq!(docs.len(), fired.len());
    let mut updates = Vec::new();
    let mut damage = Vec::new();
    for (i, (doc, want)) in docs.iter().zip(fired).enumerate() {
        ctx.push.push("minecraft", doc.clone(), Some(&token)).unwrap();
        let u = mc.poll();
        let want: Vec<String> = want.iter().map(|e| format!("minecraft.{e}")).collect();
        assert_eq!(names(&u.events), want, "document {}", i + 1);
        damage.extend(u.events.iter().filter(|e| e.name == "minecraft.damage").map(|e| e.value.unwrap()));
        if let Some(level) = u.events.iter().find(|e| e.name == "minecraft.level_up") {
            assert_eq!(level.value, Some(1.0), "one level");
        }
        updates.push(u);
    }
    // In hearts.
    assert_eq!(damage, [1.5, 6.0, 2.5, 2.0, 1.0, 4.0, 2.5]);

    let near = |u: &candela_core::GameUpdate, name: &str, want: f32| {
        let got = value(u, &format!("minecraft.{name}")).unwrap_or_else(|| panic!("no {name}"));
        assert!((got - want).abs() < 1e-3, "{name}: {got}, not {want}");
    };
    // The title screen: running, in no world.
    assert!(updates[0].status.running && !updates[0].status.in_match);
    let u = &updates[1];
    assert!(u.status.in_match);
    assert_eq!(u.status.detail.as_deref(), Some("Overworld, Plains"));
    for (name, want) in [("health", 1.0), ("food", 1.0), ("air", 1.0), ("overworld", 1.0), ("nether", 0.0), ("hour", 7.0), ("light", 1.0), ("night", 0.0)] {
        near(u, name, want);
    }
    let u = &updates[5];
    for (name, want) in [("health", 0.25), ("low_health", 1.0), ("armor", 0.1), ("rain", 1.0), ("night", 1.0), ("food", 0.85)] {
        near(u, name, want);
    }
    near(&updates[6], "dead", 1.0);
    near(&updates[6], "in_menu", 1.0);
    let u = &updates[9];
    assert_eq!(u.status.detail.as_deref(), Some("The Nether, Nether Wastes"));
    for (name, want) in [("nether", 1.0), ("overworld", 0.0), ("rain", 0.0), ("night", 0.0), ("xp_level", 1.0), ("xp_progress", 0.15)] {
        near(u, name, want);
    }
    for (name, want) in [("in_lava", 1.0), ("on_fire", 1.0), ("light", 1.0), ("health", 0.8)] {
        near(&updates[10], name, want);
    }
    for (name, want) in [("underwater", 1.0), ("in_water", 1.0), ("air", 0.5)] {
        near(&updates[12], name, want);
    }
    // Back in the menus every tint goes off: no dimension, no water, no fire.
    let u = &updates[14];
    assert!(u.status.running && !u.status.in_match);
    assert_eq!(u.status.detail, None);
    for (name, want) in [("underwater", 0.0), ("overworld", 0.0), ("nether", 0.0), ("health", 0.0), ("in_menu", 1.0), ("low_health", 0.0)] {
        near(u, name, want);
    }
    let u = &updates[17];
    for (name, want) in [("health", 0.05), ("absorption", 8.0), ("regeneration", 2.0), ("fire_resistance", 1.0), ("low_health", 1.0), ("poison", 0.0)] {
        near(u, name, want);
    }
    assert_eq!(mc.diagnostics().last_error, None);
}

#[test]
fn minecrafts_default_lighting_follows_the_template() {
    let t = template("minecraft");
    assert_eq!(t["id"], candela_core::scene::minecraft::ID);
    let named = |list: &str| -> Vec<String> {
        t[list].as_array().unwrap().iter().map(|x| format!("minecraft.{}", x["name"].as_str().unwrap())).collect()
    };
    let (events, signals) = (named("events"), named("signals"));
    for r in candela_core::scene::minecraft::reactions() {
        assert!(events.contains(&r.event), "{} is no event of the template", r.event);
    }
    // What lasts is the event's own state, as the website's looks and "Stay on
    // while it lasts" have it.
    let dir = TempDir::new("minecraft-states");
    let mc = load_one(&dir, &t, &context(dir.path()));
    let states: Vec<String> = mc.events().into_iter().filter_map(|e| e.state).collect();
    assert!(states.contains(&"minecraft.low_health".into()) && states.contains(&"minecraft.underwater".into()), "{states:?}");
    for r in candela_core::scene::minecraft::reactions() {
        if let Some(hold) = &r.hold {
            assert!(*hold == r.event && states.contains(hold), "{hold} is no state of the template");
        }
    }
    for layer in candela_core::scene::minecraft::layers() {
        let candela_core::Param::Bound(b) = &layer.opacity else { panic!("{} isn't bound", layer.name) };
        assert!(signals.contains(&b.signal), "{} is no signal of the template", b.signal);
    }
}
