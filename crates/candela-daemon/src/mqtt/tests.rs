//! The link against a fake broker on 127.0.0.1 (never a real one): what it says,
//! what Home Assistant gets, its commands and the permissions, refusals, and a
//! broker that is slow or gone.

use super::packet::client_side::{self, Sent};
use super::{Control, LinkState, MqttConfig, apply};
use crate::config::{Config, Overrides};
use crate::state::{AppState, lock};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

/// How long the tests wait for anything before they fail.
const WAIT: Duration = Duration::from_secs(8);

/// The service, without devices, with its settings in a folder of its own.
struct Pc {
    state: Arc<AppState>,
    dir: PathBuf,
}

impl Pc {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("candela-mqtt-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut cfg = Config::default();
        cfg.ensure_profiles();
        let overrides = Overrides {
            demo: true,
            no_hid: true,
            ..Default::default()
        };
        let state = AppState::new(cfg, dir.join("config.json"), overrides);
        Self { state, dir }
    }

    /// Turns the link on to the broker on `port`, as Settings would.
    fn link(&self, port: u16, change: impl FnOnce(&mut MqttConfig)) {
        {
            let mut cfg = lock(&self.state.config);
            cfg.mqtt = MqttConfig {
                enabled: true,
                host: "127.0.0.1".into(),
                port,
                node_id: "test_pc".into(),
                name: "Test PC".into(),
                sensors: vec!["cpu.temp".into()],
                ..MqttConfig::default()
            };
            change(&mut cfg.mqtt);
        }
        apply(&self.state);
    }

    /// Turns the link off; returns how long that took.
    fn off(&self) -> Duration {
        lock(&self.state.config).mqtt.enabled = false;
        let started = Instant::now();
        apply(&self.state);
        started.elapsed()
    }

    fn status(&self) -> LinkState {
        lock(&self.state.mqtt.status).clone()
    }

    /// Waits until the link's state passes `test`.
    fn wait_status(&self, what: &str, test: impl Fn(&LinkState) -> bool) -> LinkState {
        let until = Instant::now() + WAIT;
        loop {
            let s = self.status();
            if test(&s) {
                return s;
            }
            assert!(Instant::now() < until, "never {what}: {s:?}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for Pc {
    fn drop(&mut self) {
        self.state.shutdown.store(true, Ordering::SeqCst);
        self.state.mqtt.shutdown();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// A broker on 127.0.0.1 that the test plays by hand.
struct Broker {
    listener: TcpListener,
}

impl Broker {
    fn new() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        Self { listener }
    }

    fn port(&self) -> u16 {
        self.listener.local_addr().unwrap().port()
    }

    /// The link's next connection.
    fn accept(&self) -> Client {
        let until = Instant::now() + WAIT;
        loop {
            match self.listener.accept() {
                Ok((stream, _)) => {
                    stream.set_nonblocking(false).unwrap();
                    stream.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
                    return Client { stream, buf: Vec::new() };
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => {
                    assert!(Instant::now() < until, "the link never connected");
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(e) => panic!("{e}"),
            }
        }
    }
}

/// One connection of the link, as the broker sees it.
struct Client {
    stream: TcpStream,
    buf: Vec<u8>,
}

impl Client {
    fn send(&mut self, bytes: &[u8]) {
        self.stream.write_all(bytes).unwrap();
    }

    /// The link's next packet within `limit`; `None` when none came or the link
    /// hung up.
    fn next_within(&mut self, limit: Duration) -> Option<Sent> {
        let until = Instant::now() + limit;
        loop {
            if let Some(p) = client_side::read(&mut self.buf) {
                return Some(p);
            }
            if Instant::now() >= until {
                return None;
            }
            let mut chunk = [0u8; 4096];
            match self.stream.read(&mut chunk) {
                Ok(0) => return None,
                Ok(n) => self.buf.extend_from_slice(&chunk[..n]),
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
                Err(_) => return None,
            }
        }
    }

    fn next(&mut self) -> Sent {
        self.next_within(WAIT).expect("the link sent nothing more")
    }

    /// The link's packets up to the first that passes `test`.
    fn until(&mut self, what: &str, test: impl Fn(&Sent) -> bool) -> Vec<Sent> {
        let mut seen = Vec::new();
        loop {
            let p = self.next_within(WAIT).unwrap_or_else(|| panic!("never {what}; got {seen:?}"));
            let done = test(&p);
            seen.push(p);
            if done {
                return seen;
            }
        }
    }

    /// Accepts the link's CONNECT and SUBSCRIBE; returns them.
    fn welcome(&mut self) -> (Sent, Vec<String>) {
        let hello = self.next();
        assert!(matches!(hello, Sent::Connect { .. }), "{hello:?}");
        self.send(&client_side::connack(0));
        let Sent::Subscribe { id, filters } = self.next() else {
            panic!("no SUBSCRIBE");
        };
        let granted = vec![0u8; filters.len()];
        self.send(&client_side::suback(id, &granted));
        (hello, filters)
    }

    /// The next `n` messages published, by topic; none of them kept.
    fn messages(&mut self, n: usize) -> BTreeMap<String, String> {
        let mut out = BTreeMap::new();
        for _ in 0..n {
            let p = self.next();
            let (topic, payload, retain) = published(&p).unwrap_or_else(|| panic!("{p:?}"));
            assert!(!retain, "{topic} isn't for the broker to keep");
            out.insert(topic.to_string(), payload.to_string());
        }
        out
    }
}

fn published(p: &Sent) -> Option<(&str, &str, bool)> {
    match p {
        Sent::Publish { topic, payload, retain } => Some((topic.as_str(), payload.as_str(), *retain)),
        _ => None,
    }
}

fn on(topic: &'static str) -> impl Fn(&Sent) -> bool {
    move |p| published(p).is_some_and(|(t, _, _)| t == topic)
}

fn json_of(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("{text}: {e}"))
}

fn brightness(pc: &Pc) -> f32 {
    lock(&pc.state.config).brightness
}

#[test]
fn home_assistant_finds_the_pc_and_can_turn_its_lighting_off() {
    let pc = Pc::new("hello");
    lock(&pc.state.signals).set("cpu.temp", 54.26);
    lock(&pc.state.config).brightness = 0.8;
    let broker = Broker::new();
    pc.link(broker.port(), |c| {
        c.username = "ha".into();
        c.password = Some("secret".into());
    });
    let mut link = broker.accept();
    let (hello, filters) = link.welcome();
    assert_eq!(
        hello,
        Sent::Connect {
            client_id: "candela-test_pc".into(),
            keep_alive_s: 30,
            username: Some("ha".into()),
            password: Some("secret".into()),
            will: Some(("candela/test_pc/status".into(), "offline".into(), true)),
        }
    );
    assert_eq!(filters, ["homeassistant/status", "candela/test_pc/lighting/set", "candela/test_pc/profile/set"]);
    // Online, kept by the broker; the will says offline.
    assert_eq!(
        link.next(),
        Sent::Publish { topic: "candela/test_pc/status".into(), payload: "online".into(), retain: true }
    );
    // The discovery messages, then the states once Home Assistant listens.
    let configs = link.messages(3);
    let topics: Vec<&str> = configs.keys().map(String::as_str).collect();
    assert_eq!(
        topics,
        [
            "homeassistant/light/test_pc/lighting/config",
            "homeassistant/select/test_pc/profile/config",
            "homeassistant/sensor/test_pc/cpu_temp/config",
        ]
    );
    let light = json_of(&configs["homeassistant/light/test_pc/lighting/config"]);
    assert_eq!(light["command_topic"], "candela/test_pc/lighting/set");
    assert_eq!(light["availability_topic"], "candela/test_pc/status");
    assert_eq!(light["device"]["name"], "Test PC");
    let profile = json_of(&configs["homeassistant/select/test_pc/profile/config"]);
    assert_eq!(profile["options"], json!(["Default"]));
    let sensor = json_of(&configs["homeassistant/sensor/test_pc/cpu_temp/config"]);
    assert_eq!(sensor["unit_of_measurement"], "°C");
    assert_eq!(sensor["device_class"], "temperature");
    let states = link.messages(3);
    assert_eq!(
        json_of(&states["candela/test_pc/lighting"]),
        json!({"state": "ON", "brightness": 80, "color_mode": "brightness"})
    );
    assert_eq!(states["candela/test_pc/profile"], "Default");
    assert_eq!(states["candela/test_pc/sensor/cpu_temp"], "54.3");
    let s = pc.wait_status("connected", |s| s.state == "connected" && !s.entities.is_empty());
    assert_eq!(s.entities, ["Lighting", "Profile", "CPU temperature"]);
    assert!(s.since_s.is_some() && s.error.is_none());

    // Off, as Home Assistant sends it (at QoS 1, which the link acknowledges).
    link.send(&client_side::publish("candela/test_pc/lighting/set", br#"{"state":"OFF"}"#, Some(7)));
    assert_eq!(link.next(), Sent::PubAck(7));
    let sent = link.until("the lighting's new state", on("candela/test_pc/lighting"));
    let (_, payload, _) = published(sent.last().unwrap()).unwrap();
    assert_eq!(json_of(payload), json!({"state": "OFF", "color_mode": "brightness"}));
    assert_eq!(brightness(&pc), 0.0);
    assert_eq!(pc.status().last_command.as_deref(), Some("Lighting off"));
    // On at 40 %.
    link.send(&client_side::publish("candela/test_pc/lighting/set", br#"{"state":"ON","brightness":40}"#, None));
    let sent = link.until("the lighting's new state", on("candela/test_pc/lighting"));
    let (_, payload, _) = published(sent.last().unwrap()).unwrap();
    assert_eq!(json_of(payload)["brightness"], 40);
    assert!((brightness(&pc) - 0.4).abs() < 1e-6);
    // A command the broker kept from some earlier time (it would come again at
    // every connect): not carried out.
    link.send(&client_side::publish_retained("candela/test_pc/lighting/set", br#"{"state":"OFF"}"#));
    link.send(&client_side::publish("candela/test_pc/lighting/set", br#"{"state":"ON","brightness":41}"#, None));
    pc.wait_status("the command after it", |s| s.last_command.as_deref() == Some("Brightness 41 %"));
    assert!((brightness(&pc) - 0.41).abs() < 1e-6, "the kept command didn't turn the lighting off");
    link.send(&client_side::publish("candela/test_pc/lighting/set", br#"{"state":"ON","brightness":40}"#, None));
    pc.wait_status("back at 40 %", |s| s.last_command.as_deref() == Some("Brightness 40 %"));
    // A profile that doesn't exist: refused, said in Settings.
    link.send(&client_side::publish("candela/test_pc/profile/set", b"Nope", None));
    let s = pc.wait_status("the refusal", |s| s.last_command.as_deref() != Some("Brightness 40 %"));
    assert!(s.last_command.unwrap().contains("Nope"));

    // Home Assistant restarts: everything again.
    link.send(&client_side::publish("homeassistant/status", b"online", None));
    let again = link.until("the discovery messages again", on("homeassistant/sensor/test_pc/cpu_temp/config"));
    assert!(again.iter().any(on("homeassistant/light/test_pc/lighting/config")));

    // Turned off: "offline", kept, then a goodbye, at once.
    let took = pc.off();
    assert!(took < Duration::from_secs(1), "{took:?}");
    let bye = link.until("the goodbye", |p| *p == Sent::Disconnect);
    assert_eq!(
        bye[bye.len() - 2],
        Sent::Publish { topic: "candela/test_pc/status".into(), payload: "offline".into(), retain: true }
    );
    assert_eq!(pc.status().state, "off");
}

#[test]
fn a_link_for_sensors_only_takes_no_commands() {
    let pc = Pc::new("sensors-only");
    lock(&pc.state.signals).set("cpu.temp", 61.0);
    lock(&pc.state.config).brightness = 0.7;
    // An earlier connection, with the lighting allowed, showed the light.
    lock(&pc.state.mqtt.published).push("homeassistant/light/test_pc/lighting/config".into());
    let broker = Broker::new();
    pc.link(broker.port(), |c| c.control = Control { lighting: false, cooling: false });
    let mut link = broker.accept();
    let (hello, filters) = link.welcome();
    // Without a user name, no login.
    assert!(matches!(hello, Sent::Connect { username: None, password: None, .. }), "{hello:?}");
    // Only Home Assistant's own status: no command topics.
    assert_eq!(filters, ["homeassistant/status"]);
    assert!(published(&link.next()).is_some_and(|(t, p, _)| (t, p) == ("candela/test_pc/status", "online")));
    // The light goes from Home Assistant (an empty discovery message); the sensor comes.
    let configs = link.messages(2);
    assert_eq!(configs["homeassistant/light/test_pc/lighting/config"], "");
    assert!(configs["homeassistant/sensor/test_pc/cpu_temp/config"].starts_with('{'), "{configs:?}");
    let states = link.messages(1);
    assert_eq!(states["candela/test_pc/sensor/cpu_temp"], "61.0");
    // A broker that passes a command on anyway: refused, nothing changes.
    link.send(&client_side::publish("candela/test_pc/lighting/set", b"OFF", None));
    let s = pc.wait_status("the refusal", |s| s.last_command.is_some());
    assert!(s.last_command.unwrap().contains("may not change the lighting"));
    assert_eq!(brightness(&pc), 0.7);
    assert_eq!(s.entities, ["CPU temperature"]);
}

#[test]
fn a_refused_login_is_shown_and_tried_again_after_a_growing_pause() {
    let pc = Pc::new("refused");
    let broker = Broker::new();
    pc.link(broker.port(), |c| {
        c.username = "ha".into();
        c.password = Some("wrong".into());
    });
    let mut first = broker.accept();
    assert!(matches!(first.next(), Sent::Connect { .. }));
    first.send(&client_side::connack(4));
    let s = pc.wait_status("the refusal", |s| s.state == "error");
    assert!(s.error.as_deref().unwrap().contains("user name or password"), "{s:?}");
    assert_eq!(s.retry_s, Some(1));
    // Tried again after a second, then after two.
    let mut second = broker.accept();
    assert!(matches!(second.next(), Sent::Connect { .. }));
    second.send(&client_side::connack(5));
    let s = pc.wait_status("the second refusal", |s| s.retry_s == Some(2));
    assert!(s.error.as_deref().unwrap().contains("isn't allowed"), "{s:?}");
    // Accepted: connected.
    let mut third = broker.accept();
    third.welcome();
    pc.wait_status("connected", |s| s.state == "connected");
    // The broker goes away within a minute: the pause goes on growing (only a
    // minute connected sets it back, see `Pace`).
    drop(third);
    let s = pc.wait_status("the lost connection", |s| s.state == "error");
    assert_eq!(s.retry_s, Some(4), "{s:?}");
    let mut fourth = broker.accept();
    fourth.welcome();
    pc.wait_status("connected again", |s| s.state == "connected");
}

#[test]
fn a_gone_or_silent_broker_holds_nothing_up() {
    let pc = Pc::new("gone");
    // Nobody listening there (a port bound, then let go).
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let started = Instant::now();
    pc.link(port, |_| {});
    assert!(started.elapsed() < Duration::from_millis(500), "turning it on waits for nothing");
    let s = pc.wait_status("the error", |s| s.state == "error");
    assert!(s.error.as_deref().unwrap().contains(r#"cannot reach "127.0.0.1""#), "{s:?}");
    // A broker that takes the connection and never answers: the link can still be
    // turned off at once, and says goodbye.
    let broker = Broker::new();
    pc.link(broker.port(), |_| {});
    let mut link = broker.accept();
    assert!(matches!(link.next(), Sent::Connect { .. }));
    pc.wait_status("connecting", |s| s.state == "connecting");
    let took = pc.off();
    assert!(took < Duration::from_secs(1), "{took:?}");
    assert_eq!(link.next(), Sent::Disconnect);
    assert_eq!(pc.status().state, "off");
    // While off, nothing runs.
    assert!(lock(&pc.state.mqtt.thread).is_none());
}

#[test]
fn two_pcs_with_one_device_id_wait_longer_each_time_and_are_told() {
    use super::bridge::Pace;
    let mut pace = Pace::new();
    let second = Some(std::time::Duration::from_secs(1));
    let mut waits = Vec::new();
    let mut told = Vec::new();
    // Thrown out a second after each connect: the pause grows, and the fifth says why.
    for _ in 0..6 {
        let (wait, same) = pace.ended(second);
        waits.push(wait.as_secs());
        told.push(same);
    }
    assert_eq!(waits, [1, 2, 4, 8, 16, 32]);
    assert_eq!(told, [false, false, false, false, true, true]);
    // A minute connected sets it back, and so the row ends.
    assert_eq!(pace.ended(Some(std::time::Duration::from_secs(60))), (std::time::Duration::from_secs(1), false));
    // A broker that is away isn't another PC.
    for _ in 0..6 {
        assert!(!pace.ended(None).1);
    }
}

#[test]
fn client_ids_stay_apart_for_pcs_named_alike() {
    use super::bridge::client_id;
    assert_eq!(client_id("test_pc"), "candela-test_pc", "a short one as it is");
    assert_eq!(client_id("exactly_15_char"), "candela-exactly_15_char");
    let (a, b) = (client_id("gaming_pc_living_room_1"), client_id("gaming_pc_living_room_2"));
    assert_ne!(a, b);
    assert!(a.len() == 23 && b.len() == 23, "{a} {b}");
    assert!(a.starts_with("candela-gaming_pc"), "{a}");
    assert_eq!(a, client_id("gaming_pc_living_room_1"), "the same at every start");
}
