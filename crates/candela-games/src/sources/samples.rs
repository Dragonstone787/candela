//! The game templates of `templates/*.json` against messages made by hand from
//! each game's documentation, sent over loopback the way the games send them:
//! Rocket League's Stats API (TCP), F1 25's UDP telemetry, Forza Motorsport's Data
//! Out and BeamNG.drive's OutGauge and MotionSim (UDP).

use super::tcp::TcpSource;
use super::udp::{Format, UdpSource};
use crate::core::AdapterCore;
use crate::def::{Transport, parse};
use crate::process::ProcessWatcher;
use crate::rules::RuleEngine;
use candela_core::{GameSource, GameUpdate};
use serde_json::{Value, json};
use std::io::Write;
use std::net::{TcpListener, UdpSocket};
use std::time::{Duration, Instant};

/// Template `id` with its `process` filter removed and `changes` made.
fn template(id: &str, changes: Value) -> (crate::def::AdapterDef, AdapterCore) {
    let mut t = crate::templates::templates().into_iter().find(|t| t["id"] == id).unwrap();
    t.as_object_mut().unwrap().remove("process");
    for (k, v) in changes.as_object().unwrap() {
        t[k] = v.clone();
    }
    let d = parse(&t, None).unwrap();
    let core = parse(&t, None).map(|d| {
        AdapterCore::new(d.id, d.name, RuleEngine::new(d.rules), d.stale, d.process, ProcessWatcher::spawn(Duration::from_secs(60)))
    });
    (d, core.unwrap())
}

/// Polls until `f` accepts the update; returns every event seen on the way.
fn poll_until(s: &mut dyn GameSource, f: impl Fn(&GameUpdate) -> bool) -> (GameUpdate, Vec<String>) {
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut events = Vec::new();
    loop {
        let u = s.poll();
        events.extend(u.events.iter().map(|e| e.name.clone()));
        if f(&u) {
            return (u, events);
        }
        assert!(Instant::now() < deadline, "timed out; last update {u:?}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn value(u: &GameUpdate, name: &str) -> Option<f32> {
    u.signals.iter().find(|(n, _)| n == name).map(|(_, v)| *v)
}

/// A Stats API message: the event and its data, which the game sends as JSON text.
fn rl(event: &str, data: Value) -> String {
    json!({ "Event": event, "Data": data.to_string() }).to_string()
}

fn rl_state(blue: u32, orange: u32, overtime: bool) -> String {
    rl("UpdateState", json!({
        "MatchGuid": "",
        "Players": [
            { "Name": "Me", "PrimaryId": "Steam|1|0", "Shortcut": 1, "TeamNum": 0, "Score": 120, "Goals": blue, "Shots": 2, "Assists": 0, "Saves": 1, "Touches": 9, "CarTouches": 0, "Demos": 1 },
            { "Name": "Them", "PrimaryId": "Epic|2|0", "Shortcut": 2, "TeamNum": 1, "Score": 80, "Goals": orange, "Shots": 1, "Assists": 0, "Saves": 0, "Touches": 5, "CarTouches": 0, "Demos": 0 }
        ],
        "Game": {
            "Teams": [
                { "Name": "Blue", "TeamNum": 0, "Score": blue, "ColorPrimary": "1873FF", "ColorSecondary": "E5E5E5" },
                { "Name": "Orange", "TeamNum": 1, "Score": orange, "ColorPrimary": "C26418", "ColorSecondary": "E5E5E5" }
            ],
            "TimeSeconds": 241, "bOvertime": overtime,
            "Ball": { "Speed": 0, "TeamNum": 255 },
            "bReplay": false, "bHasWinner": false, "Winner": "", "Arena": "Stadium_P",
            "bHasTarget": true, "Target": { "Name": "Me", "Shortcut": 1, "TeamNum": 0 }
        }
    }))
}

#[test]
fn rocket_league_stats_api() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let (d, core) = template("rocket_league", json!({ "connect": addr.to_string() }));
    assert!(matches!(d.transport, Transport::TcpJson { .. }));
    let mut s = TcpSource::new(core, addr);
    assert!(s.poll().status.running);
    let (mut game, _) = listener.accept().unwrap();
    let scorer = |team: u32| json!({ "GoalSpeed": 91.4, "GoalTime": 59, "ImpactLocation": { "X": 0, "Y": 5120, "Z": 300 },
        "Scorer": { "Name": "Me", "Shortcut": 1 + team, "TeamNum": team }, "BallLastTouch": { "Player": { "Name": "Me", "Shortcut": 1, "TeamNum": team }, "Speed": 80 } });
    let messages = [
        rl("MatchInitialized", json!({ "MatchGuid": "" })),
        rl_state(0, 0, false),
        rl("CountdownBegin", json!({ "MatchGuid": "" })),
        rl("GoalScored", scorer(0)),
        rl_state(1, 0, false),
        rl("StatfeedEvent", json!({ "EventName": "Demolish", "Type": "Demolition", "MainTarget": { "Name": "Me", "Shortcut": 1, "TeamNum": 0 }, "SecondaryTarget": { "Name": "Them", "Shortcut": 2, "TeamNum": 1 } })),
        rl("GoalScored", scorer(1)),
        rl_state(1, 1, false),
        rl_state(1, 1, true),
        rl("CrossbarHit", json!({ "BallLocation": { "X": 0, "Y": 5120, "Z": 640 }, "BallSpeed": 70, "ImpactForce": 50 })),
        rl("MatchEnded", json!({ "WinnerTeamNum": 0 })),
    ];
    game.write_all(messages.concat().as_bytes()).unwrap();
    let (u, events) = poll_until(&mut s, |u| u.events.iter().any(|e| e.name == "rocket_league.match_end"));
    let want = [
        "match_start", "kickoff", "goal", "blue_goal", "goal_for", "demolition", "goal", "orange_goal",
        "goal_against", "overtime", "crossbar", "match_end", "blue_won",
    ];
    let want: Vec<String> = want.iter().map(|e| format!("rocket_league.{e}")).collect();
    assert_eq!(events, want);
    assert!(u.status.in_match);
    for (name, v) in [("time_left", 241.0), ("blue_score", 1.0), ("orange_score", 1.0), ("my_team", 0.0), ("my_score", 1.0),
                      ("their_score", 1.0), ("goals", 1.0), ("demos", 1.0), ("overtime", 1.0)] {
        assert_eq!(value(&u, &format!("rocket_league.{name}")), Some(v), "{name}");
    }
    assert_eq!(value(&u, "rocket_league.boost"), None, "only while spectating");
}

/// An F1 25 datagram (packet format 2025): packet `id`, the player's car `car`.
fn f1(len: usize, id: u8, car: u8) -> Vec<u8> {
    let mut d = vec![0u8; len];
    d[0..2].copy_from_slice(&2025u16.to_le_bytes());
    d[2] = 25;
    d[3] = 1;
    d[5] = 1;
    d[6] = id;
    d[27] = car;
    d[28] = 255;
    d
}

/// An event packet (id 3) with its four-letter code and detail bytes from 33.
fn f1_event(code: &[u8; 4], car: u8, detail: &[u8]) -> Vec<u8> {
    let mut d = f1(45, 3, car);
    d[29..33].copy_from_slice(code);
    d[33..33 + detail.len()].copy_from_slice(detail);
    d
}

fn put(d: &mut [u8], at: usize, bytes: &[u8]) {
    d[at..at + bytes.len()].copy_from_slice(bytes);
}

#[test]
fn f1_25_udp_telemetry() {
    let (d, core) = template("f1_25", json!({}));
    let Transport::UdpBinary { bind, packets } = d.transport else { panic!() };
    assert!(bind.ip().is_loopback());
    let mut s = UdpSource::new(core, "127.0.0.1:0".parse().unwrap(), Format::Binary { packets });
    s.poll();
    let addr = s.local_addr().unwrap();
    let tx = UdpSocket::bind("127.0.0.1:0").unwrap();
    let car = 3u8;
    // Car telemetry: 22 cars of 60 bytes from 29; yours is number 3.
    let telemetry = |gear: i8, speed: u16| {
        let mut d = f1(1352, 6, car);
        let at = 29 + 60 * usize::from(car);
        put(&mut d, at, &speed.to_le_bytes());
        put(&mut d, at + 2, &0.75f32.to_le_bytes());
        d[at + 15] = gear as u8;
        put(&mut d, at + 16, &11_250u16.to_le_bytes());
        d[at + 18] = 1;
        d[at + 19] = 80;
        // Car 0 is elsewhere.
        put(&mut d, 29, &99u16.to_le_bytes());
        d
    };
    let status = |flag: i8| {
        let mut d = f1(1239, 7, car);
        let at = 29 + 55 * usize::from(car);
        put(&mut d, at + 5, &33.0f32.to_le_bytes());
        put(&mut d, at + 9, &110.0f32.to_le_bytes());
        d[at + 28] = flag as u8;
        put(&mut d, at + 37, &2.0e6f32.to_le_bytes());
        d
    };
    let lap = |position: u8, lap: u8| {
        let mut d = f1(1285, 2, car);
        let at = 29 + 57 * usize::from(car);
        put(&mut d, at, &83_456u32.to_le_bytes());
        d[at + 32] = position;
        d[at + 33] = lap;
        d
    };
    let mut session = f1(753, 1, car);
    session[153] = 2;
    let datagrams = [
        telemetry(5, 250),
        status(0),
        lap(6, 3),
        session,
        f1_event(b"STLG", car, &[1]),
        f1_event(b"LGOT", car, &[]),
        telemetry(6, 287),
        lap(5, 4),
        status(3),
        f1_event(b"FTLP", car, &[car, 0x00, 0x00, 0xa6, 0x42]),
        f1_event(b"FTLP", car, &[7, 0x00, 0x00, 0xa5, 0x42]),
        f1_event(b"OVTK", car, &[9, car]),
        f1_event(b"COLL", car, &[12, car]),
        // While you only watch, your car is number 255: nothing of yours changes.
        telemetry(2, 100).into_iter().enumerate().map(|(i, b)| if i == 27 { 255 } else { b }).collect(),
        // Another format: ignored.
        { let mut d = telemetry(1, 50); d[0..2].copy_from_slice(&2024u16.to_le_bytes()); d },
        f1_event(b"CHQF", car, &[]),
    ];
    for d in &datagrams {
        tx.send_to(d, addr).unwrap();
    }
    let (u, events) = poll_until(&mut s, |u| u.events.iter().any(|e| e.name == "f1_25.chequered_flag"));
    let want = [
        "start_light", "lights_out", "gear_up", "lap", "position_gained", "yellow_flag", "fastest_lap",
        "my_fastest_lap", "fastest_lap", "overtaken", "collision", "chequered_flag",
    ];
    let want: Vec<String> = want.iter().map(|e| format!("f1_25.{e}")).collect();
    assert_eq!(events, want);
    assert!(u.status.running && u.status.in_match);
    for (name, v) in [("speed", 287.0), ("gear", 6.0), ("rpm", 11_250.0), ("throttle", 0.75), ("drs", 1.0), ("rev_lights", 80.0),
                      ("fuel", 0.3), ("ers", 0.5), ("flag", 3.0), ("position", 5.0), ("lap", 4.0), ("last_lap", 83.456),
                      ("safety_car", 2.0), ("start_lights", 1.0), ("player_car", 3.0), ("fastest_lap_car", 7.0)] {
        let got = value(&u, &format!("f1_25.{name}")).unwrap_or_else(|| panic!("no {name}"));
        assert!((got - v).abs() < 1e-3, "{name}: {got} != {v}");
    }
    assert!(s.diagnostics().log.iter().any(|l| l.contains("none of the `packets`")));
}

#[test]
fn forza_motorsport_data_out() {
    let (d, core) = template("forza_motorsport", json!({}));
    let Transport::UdpBinary { bind, packets } = d.transport else { panic!() };
    assert!(bind.ip().is_loopback());
    let mut s = UdpSource::new(core, "127.0.0.1:0".parse().unwrap(), Format::Binary { packets });
    s.poll();
    let addr = s.local_addr().unwrap();
    let tx = UdpSocket::bind("127.0.0.1:0").unwrap();
    // "Car Dash" datagrams: Sled values, Dash values from 232, tyre wear and the track.
    let dash = |race_on: i32, rpm: f32, lap: u16| {
        let mut d = vec![0u8; 331];
        put(&mut d, 0, &race_on.to_le_bytes());
        put(&mut d, 8, &8000.0f32.to_le_bytes());
        put(&mut d, 16, &rpm.to_le_bytes());
        put(&mut d, 244, &50.0f32.to_le_bytes());
        put(&mut d, 300, &lap.to_le_bytes());
        d[307] = 4;
        put(&mut d, 311, &0.12f32.to_le_bytes());
        d
    };
    for d in [dash(0, 900.0, 0), dash(1, 6000.0, 1), dash(1, 7800.0, 1)] {
        tx.send_to(&d, addr).unwrap();
    }
    let (u, events) = poll_until(&mut s, |u| u.events.iter().any(|e| e.name == "forza_motorsport.redline"));
    assert_eq!(events, ["forza_motorsport.race_start", "forza_motorsport.lap", "forza_motorsport.redline"]);
    assert!(u.status.in_match);
    for (name, v) in [("speed", 180.0), ("gear", 4.0), ("rpm_ratio", 0.975), ("tyre_wear_front_left", 0.12)] {
        let got = value(&u, &format!("forza_motorsport.{name}")).unwrap();
        assert!((got - v).abs() < 1e-3, "{name}: {got} != {v}");
    }
}

/// BeamNG.drive's OutGauge datagram: speed in m/s, the lit lamps' bits, the fuel.
fn outgauge(speed: f32, lamps: u32, fuel: f32) -> Vec<u8> {
    let mut d = vec![0u8; 92];
    put(&mut d, 4, b"beam");
    // First gear.
    d[10] = 2;
    put(&mut d, 12, &speed.to_le_bytes());
    put(&mut d, 16, &3200.0f32.to_le_bytes());
    put(&mut d, 20, &0.8f32.to_le_bytes());
    put(&mut d, 24, &92.0f32.to_le_bytes());
    put(&mut d, 28, &fuel.to_le_bytes());
    put(&mut d, 36, &101.0f32.to_le_bytes());
    // The lamps the car has, which aren't those that are lit.
    put(&mut d, 40, &0x0777u32.to_le_bytes());
    put(&mut d, 44, &lamps.to_le_bytes());
    put(&mut d, 48, &0.5f32.to_le_bytes());
    put(&mut d, 52, &0.25f32.to_le_bytes());
    put(&mut d, 56, &1.0f32.to_le_bytes());
    d
}

/// Its MotionSim datagram: 21 numbers after the marker, the acceleration (m/s²) from
/// the seventh.
fn motion(accel: [f32; 3]) -> Vec<u8> {
    let mut d = vec![0u8; 88];
    put(&mut d, 0, b"BNG1");
    for (i, a) in accel.into_iter().enumerate() {
        put(&mut d, 28 + 4 * i, &a.to_le_bytes());
    }
    d
}

#[test]
fn beamng_outgauge_and_motion_sim() {
    let (d, core) = template("beamng", json!({}));
    let Transport::UdpBinary { bind, packets } = d.transport else { panic!() };
    assert!(bind.ip().is_loopback());
    let mut s = UdpSource::new(core, "127.0.0.1:0".parse().unwrap(), Format::Binary { packets });
    s.poll();
    let addr = s.local_addr().unwrap();
    let tx = UdpSocket::bind("127.0.0.1:0").unwrap();
    const LEFT: u32 = 1 << 5;
    const HANDBRAKE: u32 = 1 << 2;
    // With an ID set in the game, 4 bytes more.
    let with_id = |mut d: Vec<u8>| {
        d.extend(7i32.to_le_bytes());
        d
    };
    // Live for Speed's own datagram names one of its cars.
    let mut other_game = outgauge(80.0, u32::MAX, 0.0);
    put(&mut other_game, 4, b"XFG\0");
    let datagrams = [
        outgauge(10.0, 0, 0.12),
        // Hard cornering and braking, and a landing, are no crash.
        motion([12.0, -14.0, 9.0]),
        motion([0.0, 0.0, 150.0]),
        other_game,
        with_id(outgauge(20.0, LEFT, 0.11)),
        outgauge(20.0, LEFT | HANDBRAKE, 0.09),
        // Into a wall: 15 G against the car's way.
        motion([1.0, -147.1, 0.0]),
        outgauge(5.0, LEFT | (1 << 8), 0.09),
    ];
    for d in &datagrams {
        tx.send_to(d, addr).unwrap();
    }
    let (u, events) = poll_until(&mut s, |u| u.events.iter().any(|e| e.name == "beamng.oil_warning"));
    assert_eq!(events, ["beamng.low_fuel", "beamng.handbrake", "beamng.crash", "beamng.oil_warning"]);
    assert!(u.status.running && u.status.in_match);
    for (name, v) in [("speed", 18.0), ("gear", 1.0), ("rpm", 3200.0), ("boost", 0.8), ("engine_temp", 92.0), ("oil_temp", 101.0),
                      ("fuel", 0.09), ("throttle", 0.5), ("brake", 0.25), ("clutch", 1.0), ("blinker_left", 1.0), ("blinker_right", 0.0),
                      ("handbrake", 0.0), ("oil_warning", 1.0), ("shift_light", 0.0), ("abs", 0.0), ("accel_y", -15.0)] {
        let got = value(&u, &format!("beamng.{name}")).unwrap_or_else(|| panic!("no {name}"));
        assert!((got - v).abs() < 1e-2, "{name}: {got} != {v}");
    }
    let crash = u.events.iter().find(|e| e.name == "beamng.crash");
    assert!(crash.is_none_or(|e| e.value.is_some_and(|v| (v - 0.5).abs() < 1e-2)), "half of 30 G: {crash:?}");
}
