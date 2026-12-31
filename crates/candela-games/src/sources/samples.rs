//! The game templates of `templates/*.json` against messages made by hand from
//! each game's documentation, sent over loopback the way the games send them:
//! Rocket League's Stats API (TCP), F1 25's UDP telemetry, Forza Motorsport's Data
//! Out and BeamNG.drive's OutGauge and MotionSim (UDP). The other racing games' UDP,
//! what games share in memory, Fallout 4's Pip-Boy and the logs of online games are
//! further down.

use super::file::{FileSource, Files};
use super::memory::MemorySource;
use super::pipboy::PipboySource;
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

/// Bytes as a game lays them out: numbers at offsets.
struct Bytes(Vec<u8>);

impl Bytes {
    fn new(len: usize) -> Self {
        Self(vec![0; len])
    }

    fn put<const N: usize>(&mut self, at: usize, bytes: [u8; N]) -> &mut Self {
        self.0[at..at + N].copy_from_slice(&bytes);
        self
    }

    fn f(&mut self, at: usize, v: f32) -> &mut Self {
        self.put(at, v.to_le_bytes())
    }

    fn i(&mut self, at: usize, v: i32) -> &mut Self {
        self.put(at, v.to_le_bytes())
    }

    fn b(&mut self, at: usize, v: u8) -> &mut Self {
        self.put(at, [v])
    }
}

/// A UDP template and a socket to send it datagrams with.
fn udp(id: &str) -> (UdpSource, impl Fn(&Bytes)) {
    let (d, core) = template(id, json!({}));
    let Transport::UdpBinary { bind, packets } = d.transport else { panic!("{id}") };
    assert!(bind.ip().is_loopback());
    let mut s = UdpSource::new(core, "127.0.0.1:0".parse().unwrap(), Format::Binary { packets });
    s.poll();
    let addr = s.local_addr().unwrap();
    let tx = UdpSocket::bind("127.0.0.1:0").unwrap();
    (s, move |b: &Bytes| {
        tx.send_to(&b.0, addr).unwrap();
    })
}

/// The events until the one called `last`, without the template's id.
fn events_until(s: &mut dyn GameSource, id: &str, last: &str) -> (GameUpdate, Vec<String>) {
    let last = format!("{id}.{last}");
    let (u, events) = poll_until(s, |u| u.events.iter().any(|e| e.name == last));
    (u, events.iter().map(|e| e.strip_prefix(id).unwrap()[1..].to_string()).collect())
}

fn check(u: &GameUpdate, id: &str, wanted: &[(&str, f32)]) {
    for (name, v) in wanted {
        let got = value(u, &format!("{id}.{name}")).unwrap_or_else(|| panic!("no {name}: {u:?}"));
        assert!((got - v).abs() < 1e-2 * v.abs().max(1.0), "{id}.{name}: {got} != {v}");
    }
}

fn event_value(u: &GameUpdate, name: &str) -> f32 {
    u.events.iter().find(|e| e.name == name).and_then(|e| e.value).unwrap_or_else(|| panic!("{name}: {u:?}"))
}

#[test]
fn wreckfest_2_main_packet() {
    let (mut s, send) = udp("wreckfest2");
    let mut p = Bytes::new(1218);
    p.0[..4].copy_from_slice(b"pkro");
    p.b(5, 32).b(16, 2).b(18, 1).b(20, 5).b(21, 100).b(411, 3).f(413, 20.0).b(434, 1).i(435, 4000).i(439, 8000).f(463, 88.0).f(490, 1.0).f(502, 0.0);
    send(&p);
    // The other packets (type 1 and on) have other values in these places.
    let mut other = Bytes::new(900);
    other.0[..5].copy_from_slice(b"pkro\x01");
    other.b(21, 3);
    send(&other);
    send(p.b(14, 1));
    send(p.b(14, 1 | 2).b(18, 2).b(20, 4).b(21, 60).b(24, 1));
    send(p.b(21, 10));
    send(p.b(21, 0).b(16, 8));
    let (u, events) = events_until(&mut s, "wreckfest2", "wrecked");
    assert!(u.status.running && u.status.in_match);
    check(&u, "wreckfest2", &[("speed", 72.0), ("gear", 2.0), ("rpm", 4000.0), ("rpm_ratio", 0.5), ("engine_temp", 88.0), ("throttle", 1.0), ("lap", 2.0), ("position", 4.0), ("health", 0.0), ("frags", 1.0), ("last_lap", 1.0)]);
    for wanted in ["race_start", "hurt", "kill", "lap", "last_lap", "position_gained", "low_health"] {
        assert_eq!(events.iter().filter(|e| *e == wanted).count(), 1, "{wanted}: {events:?}");
    }
    assert!(!events.iter().any(|e| ["finished", "position_lost", "misfire"].contains(&e.as_str())), "{events:?}");
}

#[test]
fn forza_horizon_6_data_out() {
    let (mut s, send) = udp("forza_horizon6");
    let mut p = Bytes::new(324);
    p.f(8, 8000.0).f(16, 1000.0);
    send(&p);
    send(p.i(0, 1).f(16, 4000.0).f(256, 50.0).f(288, 0.5).b(312, 1).b(315, 255).b(319, 4).b(320, 127));
    send(p.b(312, 2).f(28, -15.0));
    send(p.f(16, 7900.0));
    let (u, events) = events_until(&mut s, "forza_horizon6", "redline");
    assert_eq!(events, ["race_start", "lap", "lap", "hard_braking", "redline"]);
    check(&u, "forza_horizon6", &[("speed", 180.0), ("fuel", 0.5), ("throttle", 1.0), ("gear", 4.0), ("steer", 1.0), ("rpm_ratio", 0.9875)]);
}

/// The file the description has the player save makes the packet the layout reads.
#[test]
fn ea_wrc_with_its_own_structure() {
    let t = crate::templates::templates().into_iter().find(|t| t["id"] == "ea_wrc").unwrap();
    // The page shows what is after the empty line as text to copy.
    let (intro, file) = t["description"].as_str().unwrap().split_once("\n\n").unwrap();
    let structure: Value = serde_json::from_str(file).unwrap();
    let line: Value = serde_json::from_str(&intro[intro.find('{').unwrap()..]).unwrap();
    assert_eq!((&line["structure"], &line["packet"]), (&structure["id"], &structure["packets"][0]["id"]));
    assert_eq!(t["bind"], format!("{}:{}", line["ip"].as_str().unwrap(), line["port"]));
    let mut at = 0;
    let mut offsets = Vec::new();
    for channel in structure["packets"][0]["channels"].as_array().unwrap() {
        let name = channel.as_str().unwrap();
        offsets.push((name, at));
        at += match name {
            "vehicle_gear_index" => 1,
            "stage_current_distance" | "stage_length" => 8,
            _ => 4,
        };
    }
    assert_eq!(t["length"], at);
    let of = |name: &str| offsets.iter().find(|(n, _)| *n == name).unwrap().1;
    for (value, channel) in [("shift_lights", "shiftlights_fraction"), ("gear", "vehicle_gear_index"), ("speed", "vehicle_speed"),
                             ("accel_x", "vehicle_acceleration_x"), ("accel_z", "vehicle_acceleration_z"), ("max_rpm", "vehicle_engine_rpm_max"),
                             ("rpm", "vehicle_engine_rpm_current"), ("throttle", "vehicle_throttle"), ("brake", "vehicle_brake"),
                             ("clutch", "vehicle_clutch"), ("steer", "vehicle_steering"), ("handbrake", "vehicle_handbrake"),
                             ("distance", "stage_current_distance"), ("stage_length", "stage_length")] {
        let field = t["layout"].as_array().unwrap().iter().find(|f| f["name"] == value).unwrap();
        assert_eq!(field["offset"], of(channel), "{value}");
    }

    let (mut s, send) = udp("ea_wrc");
    let mut p = Bytes::new(at);
    p.f(of("vehicle_engine_rpm_max"), 8000.0).f(of("vehicle_engine_rpm_current"), 2000.0).put(of("stage_length"), 5000f64.to_le_bytes());
    send(&p);
    send(p.put(of("stage_current_distance"), 100f64.to_le_bytes()).f(of("vehicle_speed"), 30.0).b(8, 3).f(of("shiftlights_fraction"), 1.0));
    send(p.f(of("vehicle_acceleration_x"), -147.1).f(of("vehicle_handbrake"), 1.0));
    send(p.f(of("vehicle_acceleration_x"), 0.0).put(of("stage_current_distance"), 5000.2f64.to_le_bytes()));
    let (u, events) = events_until(&mut s, "ea_wrc", "finished");
    assert_eq!(events, ["stage_start", "shift_light", "crash", "handbrake", "finished"]);
    check(&u, "ea_wrc", &[("speed", 108.0), ("gear", 3.0), ("rpm_ratio", 0.25), ("progress", 1.0), ("accel_x", 0.0)]);
}

#[test]
fn dirt_rally_2_with_extradata_3() {
    let (mut s, send) = udp("dirt_rally2");
    let mut p = Bytes::new(264);
    p.f(4 * 61, 9000.0).f(4 * 63, 780.0).f(4 * 64, 90.0);
    send(&p);
    send(p.f(4 * 7, 25.0).f(4 * 29, 0.8).f(4 * 33, 2.0).f(4 * 37, 390.0).f(4 * 3, 0.4).f(4 * 53, 250.0));
    send(p.f(4 * 35, 12.0));
    send(p.f(4 * 35, 0.0).f(4 * 37, 770.0));
    send(p.f(4 * 59, 1.0).f(4 * 37, 390.0));
    let (u, events) = events_until(&mut s, "dirt_rally2", "finished");
    assert_eq!(events, ["crash", "redline", "finished"]);
    check(&u, "dirt_rally2", &[("speed", 90.0), ("throttle", 0.8), ("gear", 2.0), ("rpm", 3900.0), ("max_rpm", 7800.0), ("rpm_ratio", 0.5), ("progress", 0.4), ("track_length", 9000.0)]);
}

#[test]
fn live_for_speed_outgauge() {
    let (mut s, send) = udp("live_for_speed");
    let mut p = Bytes::new(92);
    p.b(10, 0).f(12, 10.0).f(16, 1500.0).f(28, 0.5);
    send(&p);
    // Bit 40 on says which lamps the car has; which are lit is at 44.
    send(p.i(40, 0x7ff).i(44, 1 | 1 << 3 | 1 << 6).b(10, 3));
    send(p.i(44, 1 << 8).f(28, 0.05));
    let (u, events) = events_until(&mut s, "live_for_speed", "low_fuel");
    assert_eq!(events, ["shift_light", "oil_warning", "low_fuel"]);
    check(&u, "live_for_speed", &[("speed", 36.0), ("rpm", 1500.0), ("gear", 2.0), ("fuel", 0.05), ("pit_limiter", 0.0), ("oil_warning", 1.0)]);
}

thread_local! {
    /// What the pretended games share.
    static SHARED: std::cell::RefCell<std::collections::HashMap<String, Vec<u8>>> = std::cell::RefCell::default();
}

fn share(name: &str, b: &Bytes) {
    SHARED.with_borrow_mut(|m| m.insert(name.into(), b.0.clone()));
}

fn memory(id: &str) -> MemorySource {
    let (d, core) = template(id, json!({}));
    let Transport::SharedMemory { maps, .. } = d.transport else { panic!("{id}") };
    MemorySource::pretended(core, maps, |name, most| {
        SHARED.with_borrow(|m| m.get(name).map(|b| b[..b.len().min(most)].to_vec())).ok_or_else(|| std::io::ErrorKind::NotFound.into())
    })
}

fn polled(s: &mut MemorySource, id: &str) -> (GameUpdate, Vec<String>) {
    let u = s.poll();
    let events = u.events.iter().map(|e| e.name.strip_prefix(id).unwrap()[1..].to_string()).collect();
    (u, events)
}

#[test]
fn raceroom_shared_memory() {
    let mut s = memory("raceroom");
    assert!(!s.poll().status.running, "the game isn't there");
    let mut m = Bytes::new(44024);
    m.i(0, 3).i(780, 2).i(988, 8).f(1392, 0.0).f(1396, 100.0).f(1400, 800.0).i(1408, 0).f(1456, 40.0).f(1460, 80.0);
    m.f(1984, 1.0).f(1992, 1.0).f(1996, 1.0);
    share("$R3E", &m);
    let (u, events) = polled(&mut s, "raceroom");
    assert!(u.status.running && events.is_empty());
    for lit in 1..=5 {
        share("$R3E", m.i(800, lit));
        assert_eq!(polled(&mut s, "raceroom").1, ["start_light"]);
    }
    share("$R3E", m.i(800, 6).f(1392, 50.0).f(1396, 400.0).i(1408, 3));
    let (u, events) = polled(&mut s, "raceroom");
    assert_eq!(events, ["lights_out"]);
    check(&u, "raceroom", &[("speed", 180.0), ("rpm", 3819.7), ("rpm_ratio", 0.5), ("gear", 3.0), ("fuel_left", 0.5), ("position", 8.0)]);
    share("$R3E", m.i(932, 1).f(1992, 0.7).i(988, 6).i(1568, 1));
    let (u, events) = polled(&mut s, "raceroom");
    assert_eq!(events, ["yellow_flag", "collision", "position_gained", "drs_open"]);
    assert!((event_value(&u, "raceroom.collision") - 0.3).abs() < 1e-3);
    share("$R3E", m.i(932, 0).i(1024, 1).i(848, 1).f(1456, 7.0).i(1028, 1));
    assert_eq!(polled(&mut s, "raceroom").1, ["penalty", "pit_entry", "lap", "low_fuel"]);
    // Another version of the game's memory is not read.
    share("$R3E", m.i(0, 4));
    assert!(!s.poll().status.running);
}

#[test]
fn automobilista_2_shared_memory() {
    let mut s = memory("automobilista2");
    let mut m = Bytes::new(20700);
    let car = |n: usize| 28 + 100 * n;
    // The player is the third of the list; the first one is somebody else.
    m.i(8, 2).i(12, 5).i(16, 1).i(20, 2).i(car(0) + 84, 1).i(car(2) + 84, 7).f(6852, 1000.0).f(6856, 8000.0).f(6840, 0.5);
    share("$pcars2$", &m);
    let (u, events) = polled(&mut s, "automobilista2");
    assert!(events.is_empty() && u.status.in_match);
    share("$pcars2$", m.i(16, 2).f(6848, 40.0).i(6876, 4).i(6816, 1 | 1 << 5));
    let (u, events) = polled(&mut s, "automobilista2");
    assert_eq!(events, ["race_start"]);
    check(&u, "automobilista2", &[("speed", 144.0), ("gear", 4.0), ("rpm_ratio", 0.125), ("position", 7.0), ("headlights", 1.0), ("handbrake", 1.0), ("abs", 0.0)]);
    share("$pcars2$", m.i(6800, 6).i(car(0) + 84, 2).i(car(2) + 84, 5).f(7284, 0.2).i(7280, 3));
    let (u, events) = polled(&mut s, "automobilista2");
    assert_eq!(events, ["yellow_flag", "collision", "spin", "position_gained"]);
    assert!((event_value(&u, "automobilista2.collision") - 0.2).abs() < 1e-3);
    share("$pcars2$", m.i(6800, 11).i(6808, 1).i(car(2) + 88, 1).i(6816, 1 << 2));
    assert_eq!(polled(&mut s, "automobilista2").1, ["chequered_flag", "pit_entry", "lap", "engine_warning"]);
}

#[test]
fn assetto_corsa_shared_memory() {
    for (id, flag) in [("assetto_corsa", 268), ("assetto_corsa_competizione", 1228)] {
        SHARED.with_borrow_mut(|m| m.clear());
        let mut s = memory(id);
        let (mut physics, mut graphics, mut fixed) = (Bytes::new(800), Bytes::new(1500), Bytes::new(820));
        fixed.i(412, 8000);
        physics.f(4, 1.0).i(16, 0).i(20, 2000).f(28, 0.0);
        graphics.i(4, 2).i(136, 4);
        let show = |p: &Bytes, g: &Bytes| {
            share("Local\\acpmf_physics", p);
            share("Local\\acpmf_graphics", g);
        };
        share("Local\\acpmf_static", &fixed);
        show(&physics, &graphics);
        assert!(polled(&mut s, id).1.is_empty());
        show(physics.i(16, 3).i(20, 4000).f(28, 120.0), graphics.i(flag, 2));
        let (u, events) = polled(&mut s, id);
        assert_eq!(events, ["yellow_flag"]);
        check(&u, id, &[("speed", 120.0), ("gear", 2.0), ("rpm_ratio", 0.5), ("throttle", 1.0), ("position", 4.0)]);
        show(physics.f(232, 12.0), graphics.i(flag, 5).i(132, 1).i(136, 5).i(160, 1));
        assert_eq!(polled(&mut s, id).1, ["collision", "chequered_flag", "pit_entry", "lap", "position_lost"]);
    }
}

#[test]
fn guild_wars_2_mumble_link() {
    let mut s = memory("guild_wars2");
    let mut m = Bytes::new(5460);
    m.i(1136, 50);
    share("MumbleLink", &m);
    assert!(polled(&mut s, "guild_wars2").0.status.in_match);
    share("MumbleLink", m.i(1156, 1 << 6).b(1192, 5));
    let (u, events) = polled(&mut s, "guild_wars2");
    assert_eq!(events, ["combat_start", "mounted"]);
    check(&u, "guild_wars2", &[("in_combat", 1.0), ("mount", 5.0)]);
    share("MumbleLink", m.i(1156, 1).b(1192, 0).i(1136, 15));
    assert_eq!(polled(&mut s, "guild_wars2").1, ["combat_end", "dismounted", "map_change"]);
}

#[test]
fn fallout_4_as_its_pip_boy_app() {
    use crate::pipboy::made;
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let (d, core) = template("fallout4", json!({ "connect": addr.to_string() }));
    assert!(matches!(d.transport, Transport::Pipboy { connect } if connect == addr));
    let mut s = PipboySource::new(core, addr);
    s.poll();
    let (mut game, _) = listener.accept().unwrap();
    let mut tell = |hp: f32, xp: u32, vats: bool, arm: f32, dead: bool| {
        let all = json!({
            "PlayerInfo": { "CurrHP": hp, "MaxHP": 150.0, "CurrAP": 45.0, "MaxAP": 90.0, "CurrWeight": 100.0, "MaxWeight": 200.0, "Caps": 512, "TimeHour": 13.5, "XPLevel": xp, "PlayerName": "Nora" },
            "Status": { "IsInVats": vats, "IsPlayerDead": dead },
            "Stats": { "HeadCondition": 100.0, "TorsoCondition": 100.0, "LArmCondition": arm, "RArmCondition": 100.0, "LLegCondition": 100.0, "RLegCondition": 100.0, "StimpakCount": 6 } });
        let mut data = Vec::new();
        made::entries(&all, 0, &mut 0, &mut data);
        game.write_all(&made::message(3, &data)).unwrap();
    };
    tell(150.0, 7, false, 100.0, false);
    let (u, events) = poll_until(&mut s, |u| value(u, "fallout4.health").is_some());
    assert!(events.is_empty() && u.status.in_match);
    assert_eq!(u.status.detail.as_deref(), Some("Nora"));
    check(&u, "fallout4", &[("health", 1.0), ("action_points", 0.5), ("weight", 0.5), ("level", 7.0), ("caps", 512.0), ("stimpaks", 6.0), ("time", 13.5)]);
    tell(30.0, 8, true, 0.0, false);
    let (u, events) = events_until(&mut s, "fallout4", "hurt");
    assert_eq!(events, ["hurt", "low_health", "level_up", "vats", "crippled"]);
    assert!((event_value(&u, "fallout4.hurt") - 0.8).abs() < 1e-3);
    tell(0.0, 8, false, 0.0, true);
    assert!(events_until(&mut s, "fallout4", "died").1.contains(&"died".to_string()));
}

/// A log of template `id`: the source, and a way to write lines to it. What `before`
/// says was written before Candela started.
fn log(id: &str, before: &str) -> (FileSource, impl Fn(&str)) {
    let dir = std::env::temp_dir().join(format!("candela-sample-{id}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("game.txt");
    std::fs::write(&path, before).unwrap();
    let (d, core) = template(id, json!({ "path": path.to_str().unwrap() }));
    let Transport::File { paths, lines, .. } = d.transport else { panic!("{id}") };
    let mut s = FileSource::new(core, Files { paths, base: dir, steam_app: None, steam_roots: Vec::new }, lines, false);
    assert!(s.poll().events.is_empty(), "nothing of before fires");
    (s, move |line: &str| {
        let mut f = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
        f.write_all(format!("{line}\r\n").as_bytes()).unwrap();
    })
}

fn heard(s: &mut FileSource) -> (GameUpdate, Vec<(String, Option<f32>)>) {
    let u = s.poll();
    let events = u.events.iter().map(|e| (e.name.split_once('.').unwrap().1.to_string(), e.value)).collect();
    (u, events)
}

#[test]
fn eve_online_game_log() {
    let (mut s, write) = log("eve_online", "\u{feff}------------------------------------------------------------\n  Gamelog\n  Listener: Someone\n");
    write("[ 2026.12.30 20:15:01 ] (combat) <color=0xffcc0000><b>375</b> <color=0x77ffffff><font size=10>from</font> <b><color=0xffffffff>Pith Eliminator</b><font size=10><color=0x77ffffff> - Scourge Heavy Missile - Hits");
    write("[ 2026.12.30 20:15:03 ] (combat) <color=0xff00ffff><b>1200</b> <color=0x77ffffff><font size=10>to</font> <b><color=0xffffffff>Pith Eliminator</b><font size=10><color=0x77ffffff> - Mega Pulse Laser II - Penetrates");
    write("[ 2026.12.30 20:15:04 ] (combat) Pith Eliminator misses you completely");
    write("[ 2026.12.30 20:15:05 ] (notify) You deserve <b>375</b> medals.");
    let (u, events) = heard(&mut s);
    assert_eq!(events, [("hurt".into(), Some(0.75)), ("hit".into(), Some(2.4))]);
    check(&u, "eve_online", &[("damage_taken", 375.0), ("damage_dealt", 1200.0)]);
}

#[test]
fn swtor_combat_log() {
    let me = |hp: u32| format!("[@Nova Ray#690123456789|(4650.02,4694.84,710.07,-1.09)|({hp}/400000)]");
    let foe = |hp: u32| format!("[Sand Demon {{3153493213380608}}:20857000012345|(4640.00,4690.10,710.07,88.01)|({hp}/90000)]");
    let line = |from: &str, to: &str, ability: &str, effect: &str, amount: &str| format!("[20:15:01.123] {from} {to} [{ability}] [{effect}] {amount}").trim_end().to_string();
    let area = format!("[20:00:00.001] {} [] [] [AreaEntered {{836045448953664}}: Tatooine {{137438953503}}] (he3000) <v7.0.0b>\n", me(400000));
    let (mut s, write) = log("swtor", &area);
    let damage = "ApplyEffect {836045448945477}: Damage {836045448945501}";
    let event = |what: &str| format!("Event {{836045448945472}}: {what}");
    write(&line(&me(400000), "[]", "", &event("EnterCombat {836045448945489}"), ""));
    write(&line(&foe(90000), &me(300000), "Claw {3153497508347904}", damage, "(100000 kinetic {836045448940873}) <100000>"));
    write(&line(&me(300000), &foe(0), "Double Strike {807801313959936}", damage, "(90000* energy {836045448940874}) <90000>"));
    write(&line(&me(300000), &foe(0), "", &event("Death {836045448945493}"), ""));
    let (u, events) = heard(&mut s);
    assert_eq!(events, [("combat_start".into(), None), ("hurt".into(), Some(0.25)), ("hit".into(), None), ("kill".into(), None)]);
    check(&u, "swtor", &[("health", 0.75)]);
    assert_eq!(u.status.detail.as_deref(), Some("Tatooine"));
    // Somebody else's fight, healing oneself (the target is `=`), and the end.
    let friend = "[@Luna#690000000001|(1.0,2.0,3.0,4.0)|(1000/2000)]";
    write(&line(&foe(90000), friend, "Claw {3153497508347904}", damage, "(1000 kinetic {836045448940873}) <1000>"));
    write(&line(friend, &me(400000), "Heal {1}", "ApplyEffect {836045448945477}: Heal {836045448945500}", "(100000) <45000>"));
    write(&line(&foe(90000), &me(100000), "Claw {3153497508347904}", damage, "(~300000 kinetic {836045448940873})"));
    write(&line(&foe(90000), &me(0), "", &event("Death {836045448945493}"), ""));
    write(&line(&me(400000), "[]", "", &event("ExitCombat {836045448945490}"), ""));
    let (_, events) = heard(&mut s);
    let names: Vec<&str> = events.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["healed", "low_health", "died", "combat_end"]);
}

#[test]
fn path_of_exile_client_log() {
    for id in ["path_of_exile", "path_of_exile2"] {
        let (mut s, write) = log(id, "2026/12/30 19:00:00 1000 1186a0 [DEBUG Client 200] Generating level 65 area \"HideoutLuxurious\" with seed 1\n");
        write("2026/12/30 20:15:01 1234 1186a0 [DEBUG Client 200] Generating level 68 area \"MapWorldsStrand\" with seed 3456");
        write("2026/12/30 20:15:20 1235 1186a1 [INFO Client 200] #Someone: ] : Nova has been slain, she said.");
        write("2026/12/30 20:15:30 1236 1186a1 [INFO Client 200] : Nova has been slain.");
        write("2026/12/30 20:15:40 1237 1186a1 [INFO Client 200] : Nova (Deadeye) is now level 91");
        let (u, events) = heard(&mut s);
        assert_eq!(events, [("area".into(), None), ("died".into(), None), ("level_up".into(), Some(91.0))]);
        check(&u, id, &[("area_level", 68.0), ("level", 91.0)]);
        assert_eq!(u.status.detail.as_deref(), Some("MapWorldsStrand"));
    }
}
