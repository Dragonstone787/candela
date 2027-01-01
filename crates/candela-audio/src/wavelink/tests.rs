//! The Wave Link client against a fake Wave Link on 127.0.0.1, started by each test
//! on a port the system picks: discovery from a port file in the test's own folder,
//! connecting and notifications, losing and finding Wave Link again, versions and
//! answers Candela doesn't know, the readiness wait, re-arms whose read-back fails
//! and their retries, the window after wake, and the allow-list. Nothing else on
//! this machine or the network is touched: the tests' discovery has no fallback
//! ports, so only the fake's port, from the test's own port file, is ever tried.
//!
//! The fake answers in the shapes of wavelink-ts's `PROTOCOL.md`
//! (<https://github.com/Raphiiko/wavelink-ts>, commit 5fef568416, MIT, see `mod.rs`
//! for the licence); its application info is that file's example.

use super::*;
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use tungstenite::handshake::server::{ErrorResponse, Request as Handshake, Response};
use tungstenite::{Message, WebSocket};

const LONG: Duration = Duration::from_secs(10);

/// A folder of the test's own, next to the test program (not the system's
/// temporary folder), removed afterwards.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let exe = std::env::current_exe().expect("the test program's path");
        let dir = exe.parent().expect("its folder").join("candela-wavelink-tests").join(format!("{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("a test folder");
        Folder(dir)
    }

    fn packages(&self) -> PathBuf {
        self.0.join("Packages")
    }

    /// Writes a package's port file, as Wave Link does at each launch.
    fn port_file(&self, package: &str, content: &str) -> PathBuf {
        let dir = self.packages().join(package).join("LocalState");
        std::fs::create_dir_all(&dir).expect("the package's folder");
        let file = dir.join("ws-info.json");
        std::fs::write(&file, content).expect("the port file");
        file
    }

    fn port(&self, port: u16) {
        self.port_file(PACKAGE, &format!(r#"{{"port": {port}}}"#));
    }

    /// Only the port file's port: no fallback range.
    fn discovery(&self) -> Discovery {
        Discovery { packages: Some(self.packages()), fallback: Vec::new() }
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
        if let Some(parent) = self.0.parent() {
            // Only when no other test still has a folder there.
            let _ = std::fs::remove_dir(parent);
        }
    }
}

/// What the fake Wave Link holds and has heard.
#[derive(Default)]
struct World {
    info: Value,
    devices: Vec<Value>,
    channels: Vec<Value>,
    mixes: Vec<Value>,
    /// Every text frame received, on any connection, with when.
    received: Vec<(Instant, String)>,
    /// Each handshake's `Origin` and `User-Agent`.
    origins: Vec<String>,
    agents: Vec<String>,
    connections: usize,
    /// Switching these effects on is ignored this many more times (a plugin that
    /// can't start yet).
    stuck: HashMap<String, usize>,
    /// Methods answered with this error code.
    errors: HashMap<String, i64>,
    /// Methods answered with this result instead.
    overrides: HashMap<String, Value>,
    /// Notifications to send.
    outbox: Vec<Value>,
    /// Close the connection now.
    hang_up: bool,
    /// Close it after the next switch that turns an effect off, without answering
    /// that switch (the connection breaking in the middle of a re-arm).
    hang_up_after_off: bool,
    /// Stop reading and answering (a Wave Link that hangs).
    deaf: bool,
}

/// A fake Wave Link 3 with a Wave:3 (one input, "Noise removal" on, and
/// Clipguard among its mic settings), a "Microphone" channel with "Voice Focus" on
/// and "EQ" off, a "Music" channel without effects, and the Stream Mix.
fn wave_link() -> World {
    World {
        info: json!({"appID": "EWL", "operatingSystem": "windows", "name": "Elgato Wave Link", "version": "3.1.1.3113", "build": 3113, "interfaceRevision": 1}),
        devices: vec![wave3()],
        channels: vec![
            json!({"id": "mic", "name": "Microphone", "type": "Hardware", "isMuted": false, "level": 1.0, "image": {"name": "mic"}, "mixes": [{"id": "stream_mix", "level": 1.0, "isMuted": false}],
                   "effects": [{"id": "vf", "name": "Voice Focus", "isEnabled": true, "isSupported": true}, {"id": "eq", "name": "EQ", "isEnabled": false}]}),
            json!({"id": "music", "name": "Music", "type": "Software", "isMuted": false, "level": 0.5, "apps": [{"id": "com.spotify.music", "name": "Spotify"}], "mixes": [], "effects": []}),
        ],
        mixes: vec![json!({"id": "stream_mix", "name": "Stream Mix", "level": 1.0, "isMuted": false, "image": {"name": "stream"}})],
        ..World::default()
    }
}

fn wave3() -> Value {
    json!({"id": "wave3", "name": "Wave:3", "deviceType": "commonWave", "inputs": [
        {"id": "in1", "name": "Wave:3", "isMuted": false, "gain": {"value": 0.5, "min": 0, "max": 1}, "micPcMix": {"value": 0.5},
         "effects": [{"id": "nr", "name": "Noise removal", "isEnabled": true}],
         "dspEffects": [{"id": "clipguard", "name": "Clipguard", "isEnabled": true}]}
    ]})
}

struct Fake {
    port: u16,
    world: Arc<Mutex<World>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Fake {
    fn start(world: World) -> Fake {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a port for the fake");
        let port = listener.local_addr().expect("its address").port();
        let world = Arc::new(Mutex::new(world));
        let stop = Arc::new(AtomicBool::new(false));
        let (w, s) = (Arc::clone(&world), Arc::clone(&stop));
        let thread = std::thread::spawn(move || serve(&listener, &w, &s));
        Fake { port, world, stop, thread: Some(thread) }
    }

    fn with<R>(&self, f: impl FnOnce(&mut World) -> R) -> R {
        f(&mut self.world.lock().unwrap())
    }

    fn notify(&self, method: &str, params: Value) {
        self.with(|w| w.outbox.push(json!({"jsonrpc": "2.0", "method": method, "params": params})));
    }

    fn frames(&self) -> Vec<Value> {
        self.with(|w| w.received.iter().map(|(_, t)| serde_json::from_str(t).unwrap_or(Value::Null)).collect())
    }

    fn methods(&self) -> Vec<String> {
        self.frames().iter().map(|f| f["method"].as_str().unwrap_or_default().to_owned()).collect()
    }

    /// The switches received: (effect, on), in order.
    fn writes(&self) -> Vec<(String, bool)> {
        self.with(|w| w.received.iter().filter_map(|(_, t)| switch_of(t)).collect())
    }

    /// The switches received with whose effect they are: `"mic/vf on"`,
    /// `"wave3/in1/nr off"` (channel or device and input, effect, switch), in order.
    fn switched(&self) -> Vec<String> {
        self.with(|w| w.received.iter().filter_map(|(_, t)| target_of(t)).collect())
    }

    /// When the first switch came.
    fn first_write(&self) -> Option<Instant> {
        self.with(|w| w.received.iter().find(|(_, t)| switch_of(t).is_some()).map(|(at, _)| *at))
    }

    /// Every frame Candela sent passed the allow-list and named an allowed method.
    fn all_allowed(&self) {
        let received = self.with(|w| w.received.clone());
        assert!(!received.is_empty());
        for (_, text) in &received {
            assert_eq!(guard(text), Ok(()), "{text}");
            let frame: Value = serde_json::from_str(text).unwrap();
            assert!(ALLOWED.contains(&frame["method"].as_str().unwrap()), "{text}");
        }
    }
}

impl Drop for Fake {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn switch_of(text: &str) -> Option<(String, bool)> {
    let frame: Value = serde_json::from_str(text).ok()?;
    let effect = match frame["method"].as_str()? {
        "setChannel" => &frame["params"]["effects"][0],
        "setInputDevice" => &frame["params"]["inputs"][0]["effects"][0],
        _ => return None,
    };
    Some((effect["id"].as_str()?.to_owned(), effect["isEnabled"].as_bool()?))
}

fn target_of(text: &str) -> Option<String> {
    let frame: Value = serde_json::from_str(text).ok()?;
    let p = &frame["params"];
    let (owner, effect) = match frame["method"].as_str()? {
        "setChannel" => (p["id"].as_str()?.to_owned(), &p["effects"][0]),
        "setInputDevice" => (format!("{}/{}", p["id"].as_str()?, p["inputs"][0]["id"].as_str()?), &p["inputs"][0]["effects"][0]),
        _ => return None,
    };
    let on = if effect["isEnabled"].as_bool()? { "on" } else { "off" };
    Some(format!("{owner}/{} {on}", effect["id"].as_str()?))
}

fn serve(listener: &TcpListener, world: &Arc<Mutex<World>>, stop: &AtomicBool) {
    listener.set_nonblocking(true).unwrap();
    while !stop.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((stream, _)) => session(stream, world, stop),
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(2)),
            Err(_) => return,
        }
    }
}

fn session(stream: TcpStream, world: &Arc<Mutex<World>>, stop: &AtomicBool) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
    let w = Arc::clone(world);
    // Wave Link takes connections with the Stream Deck plugin's origin.
    let check = move |request: &Handshake, response: Response| -> Result<Response, ErrorResponse> {
        let header = |name: &str| request.headers().get(name).and_then(|v| v.to_str().ok()).unwrap_or_default().to_owned();
        let origin = header("Origin");
        let mut world = w.lock().unwrap();
        world.origins.push(origin.clone());
        world.agents.push(header("User-Agent"));
        if origin == "streamdeck://" {
            Ok(response)
        } else {
            let mut refused = ErrorResponse::new(Some("origin refused".into()));
            *refused.status_mut() = tungstenite::http::StatusCode::FORBIDDEN;
            Err(refused)
        }
    };
    let Ok(mut socket) = tungstenite::accept_hdr(stream, check) else { return };
    world.lock().unwrap().connections += 1;
    let _ = socket.get_ref().set_nonblocking(true);
    while !stop.load(Ordering::SeqCst) {
        let (hang_up, deaf, outbox) = {
            let mut w = world.lock().unwrap();
            (std::mem::take(&mut w.hang_up), w.deaf, std::mem::take(&mut w.outbox))
        };
        if hang_up {
            return;
        }
        if deaf {
            std::thread::sleep(Duration::from_millis(5));
            continue;
        }
        for note in outbox {
            if send(&mut socket, note.to_string()).is_err() {
                return;
            }
        }
        match socket.read() {
            Ok(Message::Text(text)) => {
                for reply in answer(world, text.as_str()) {
                    if send(&mut socket, reply).is_err() {
                        return;
                    }
                }
            }
            Ok(Message::Close(_)) => return,
            Ok(_) => {}
            Err(tungstenite::Error::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(1)),
            Err(_) => return,
        }
    }
}

fn send(socket: &mut WebSocket<TcpStream>, text: String) -> tungstenite::Result<()> {
    let mut result = socket.send(Message::text(text));
    let until = Instant::now() + Duration::from_secs(1);
    while let Err(tungstenite::Error::Io(e)) = &result {
        if e.kind() != std::io::ErrorKind::WouldBlock || Instant::now() > until {
            break;
        }
        std::thread::sleep(Duration::from_millis(1));
        result = socket.flush();
    }
    result
}

/// The fake's answer to a request, and the notification a change brings.
fn answer(world: &Mutex<World>, text: &str) -> Vec<String> {
    let mut w = world.lock().unwrap();
    w.received.push((Instant::now(), text.to_owned()));
    let Ok(request) = serde_json::from_str::<Value>(text) else { return Vec::new() };
    let id = request["id"].clone();
    let method = request["method"].as_str().unwrap_or_default().to_owned();
    let params = &request["params"];
    let error = |code: i64| vec![json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": "refused by the fake"}}).to_string()];
    if let Some(&code) = w.errors.get(&method) {
        return error(code);
    }
    if let Some(result) = w.overrides.get(&method) {
        return vec![json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string()];
    }
    let mut notes = Vec::new();
    let switches_off = |list: &Value| list.as_array().into_iter().flatten().any(|e| e["isEnabled"] == json!(false));
    let off = switches_off(&params["effects"]) || params["inputs"].as_array().into_iter().flatten().any(|i| switches_off(&i["effects"]));
    let hang_up = off && std::mem::take(&mut w.hang_up_after_off);
    let result = match method.as_str() {
        "getApplicationInfo" => w.info.clone(),
        "getInputDevices" => json!({"inputDevices": w.devices}),
        "getChannels" => json!({"channels": w.channels}),
        "getMixes" => json!({"mixes": w.mixes}),
        "setChannel" => {
            let channel = params["id"].as_str().unwrap_or_default();
            let World { channels, stuck, .. } = &mut *w;
            if let Some(c) = channels.iter_mut().find(|c| c["id"] == channel) {
                for e in params["effects"].as_array().into_iter().flatten() {
                    flip(&mut c["effects"], stuck, e);
                }
                notes.push(json!({"jsonrpc": "2.0", "method": "channelChanged", "params": {"id": channel, "effects": c["effects"]}}));
            }
            json!({})
        }
        "setInputDevice" => {
            let device = params["id"].as_str().unwrap_or_default();
            let World { devices, stuck, .. } = &mut *w;
            if let Some(d) = devices.iter_mut().find(|d| d["id"] == device) {
                for i in params["inputs"].as_array().into_iter().flatten() {
                    let Some(input) = d["inputs"].as_array_mut().and_then(|l| l.iter_mut().find(|x| x["id"] == i["id"])) else { continue };
                    for e in i["effects"].as_array().into_iter().flatten() {
                        flip(&mut input["effects"], stuck, e);
                    }
                }
                notes.push(json!({"jsonrpc": "2.0", "method": "inputDeviceChanged", "params": {"id": device, "inputs": d["inputs"]}}));
            }
            json!({})
        }
        _ => return error(-32601),
    };
    if hang_up {
        w.hang_up = true;
        return Vec::new();
    }
    let mut out = vec![json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string()];
    out.extend(notes.iter().map(Value::to_string));
    out
}

fn flip(effects: &mut Value, stuck: &mut HashMap<String, usize>, change: &Value) {
    let (Some(id), Some(on)) = (change["id"].as_str(), change["isEnabled"].as_bool()) else { return };
    let Some(effect) = effects.as_array_mut().and_then(|l| l.iter_mut().find(|e| e["id"] == id)) else { return };
    if on && let Some(left) = stuck.get_mut(id).filter(|n| **n > 0) {
        *left -= 1;
        return;
    }
    effect["isEnabled"] = json!(on);
}

fn quick() -> Timing {
    Timing {
        window: Duration::from_millis(1500),
        settle: Duration::from_millis(150),
        grace: Duration::from_millis(600),
        retries: vec![Duration::from_millis(100), Duration::from_millis(200), Duration::from_millis(300)],
        gap: Duration::from_millis(5),
        search_first: Duration::from_millis(20),
        search_max: Duration::from_millis(100),
        not_installed: Duration::from_millis(400),
        incompatible: Duration::from_millis(300),
        connect: Duration::from_millis(500),
        answer: Duration::from_secs(2),
        ping: Duration::from_millis(400),
        tick: Duration::from_millis(10),
    }
}

type Saved = Arc<Mutex<Vec<Settings>>>;

fn start(folder: &Folder, settings: Settings, timing: Timing, at_sign_in: bool) -> (WaveLink, Saved) {
    let saved: Saved = Arc::default();
    let s = Arc::clone(&saved);
    let store: Store = Box::new(move |settings: &Settings| s.lock().unwrap().push(settings.clone()));
    let service = WaveLink::idle();
    service.start(settings, folder.discovery(), timing, store, at_sign_in);
    (service, saved)
}

fn last_saved(saved: &Saved) -> Option<Settings> {
    saved.lock().unwrap().last().cloned()
}

/// Waits until `f` holds.
fn until(what: &str, f: impl Fn() -> bool) {
    let end = Instant::now() + LONG;
    while !f() {
        assert!(Instant::now() < end, "timed out waiting: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Whether `f` holds all through `time`.
fn stays(time: Duration, f: impl Fn() -> bool) -> bool {
    let end = Instant::now() + time;
    while Instant::now() < end {
        if !f() {
            return false;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    f()
}

fn wanted(channel: Option<&str>, input: Option<(&str, &str)>, effect: &str, on: bool) -> Wanted {
    let key = match (channel, input) {
        (Some(c), _) => EffectKey::channel(c, effect),
        (None, Some((d, i))) => EffectKey::input(d, i, effect),
        (None, None) => unreachable!(),
    };
    Wanted { key, on }
}

fn effect_view(status: &Status, key: &EffectKey) -> Option<EffectView> {
    let all = status.channels.iter().flat_map(|c| c.effects.iter()).chain(status.inputs.iter().flat_map(|i| i.effects.iter()));
    all.into_iter().find(|e| e.key == *key).cloned()
}

fn remembered(saved: &Saved, n: usize) -> bool {
    last_saved(saved).is_some_and(|s| s.effects.len() == n)
}

#[test]
fn the_port_file_is_found_in_the_tests_own_folder_and_read_each_time() {
    let folder = Folder::new("discovery");
    let d = Discovery { packages: Some(folder.packages()), fallback: vec![1884, 1885] };
    // Not installed: nothing is tried at all.
    assert!(!d.installed() && !d.present());
    assert!(d.candidates().is_empty());
    // Installed, without a port file yet: the fallback range. Never launched, so
    // not on this PC for the Modules page.
    std::fs::create_dir_all(folder.packages().join(PACKAGE)).unwrap();
    assert!(d.installed() && !d.present());
    assert_eq!(d.candidates(), [1884, 1885]);
    // The file's port first, and the fallback without it twice.
    let file = folder.port_file(PACKAGE, r#"{"port": 1885}"#);
    assert!(d.present());
    assert_eq!(d.candidates(), [1885, 1884]);
    // Written again at Wave Link's next launch (here with a byte-order mark and a
    // field Candela doesn't know): read again.
    folder.port_file(PACKAGE, "\u{feff}{\"port\": 40123, \"pid\": 77}");
    assert_eq!(d.candidates(), [40123, 1884, 1885]);
    // Another Wave Link package (a beta) after the release's.
    folder.port_file("Elgato.WaveLinkBeta_x1", r#"{"port": 40124}"#);
    folder.port_file("Other.App_x1", r#"{"port": 40125}"#);
    assert_eq!(d.candidates(), [40123, 40124, 1884, 1885]);
    // What isn't a port is ignored.
    for bad in [r#"{"port": true}"#, r#"{"port": "1886"}"#, r#"{"port": 0}"#, r#"{"port": 70000}"#, r#"{"port": -5}"#, r#"{"port": 1886.5}"#, "{}", "[1886]", "not json", ""] {
        std::fs::write(&file, bad).unwrap();
        assert_eq!(read_port(&file), None, "{bad}");
    }
    assert_eq!(d.candidates(), [40124, 1884, 1885]);
    // Present is only whether a port file is there, whatever it holds.
    std::fs::remove_file(folder.packages().join("Elgato.WaveLinkBeta_x1").join("LocalState").join("ws-info.json")).unwrap();
    assert!(d.present(), "{}", file.display());
    std::fs::remove_file(&file).unwrap();
    assert!(d.installed() && !d.present());
    assert_eq!(read_port(&folder.0.join("missing.json")), None);
    assert_eq!(Discovery::system().fallback, (1884..=1893).collect::<Vec<u16>>());
    if !cfg!(windows) {
        // Where Wave Link can't run there is nothing to look for.
        assert_eq!(Discovery::system().packages, None);
        assert!(Discovery::system().candidates().is_empty());
        assert!(!Discovery::system().present());
    }
}

#[test]
fn connects_reads_the_lists_and_follows_the_notifications() {
    let folder = Folder::new("connect");
    let fake = Fake::start(wave_link());
    folder.port(fake.port);
    let (service, saved) = start(&folder, Settings::default(), quick(), false);
    until("connected", || service.status().state == State::Connected);
    let status = service.status();
    assert_eq!(status.version.as_deref(), Some("3.1.1.3113"));
    assert!(status.seen && status.auto_rearm);
    assert_eq!(status.channels.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["Microphone", "Music"]);
    assert_eq!(status.mixes.len(), 1);
    // The input's effects, without its mic settings.
    assert_eq!(status.inputs.len(), 1);
    assert_eq!(status.inputs[0].effects.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["Noise removal"]);
    assert!(status.inputs[0].wave);
    // The handshake: the origin Wave Link requires, and Candela's name and version.
    fake.with(|w| {
        assert_eq!(w.origins, ["streamdeck://"]);
        assert_eq!(w.agents, [format!("Candela/{}", env!("CARGO_PKG_VERSION"))]);
    });
    // Seen, saved, and once the lists settle the effects remembered as they are.
    until("remembered", || remembered(&saved, 3));
    let settings = last_saved(&saved).unwrap();
    assert!(settings.seen);
    assert_eq!(
        settings.effects,
        [
            wanted(Some("mic"), None, "vf", true),
            wanted(Some("mic"), None, "eq", false),
            wanted(None, Some(("wave3", "in1")), "nr", true),
        ]
    );
    // Voice Focus switched off in Wave Link itself, mid-session: followed, and
    // remembered so (no re-arm brings it back).
    let vf = EffectKey::channel("mic", "vf");
    switch_there(&fake, "vf", false, "eq", false);
    until("followed", || effect_view(&service.status(), &vf).is_some_and(|e| !e.on));
    until("remembered off", || effect_view(&service.status(), &vf).is_some_and(|e| !e.wanted));
    assert!(last_saved(&saved).unwrap().effects.contains(&wanted(Some("mic"), None, "vf", false)));
    // A whole list: a second device, and a renamed channel.
    fake.notify("inputDevicesChanged", json!({"inputDevices": [wave3(), {"id": "usb", "name": "USB mic", "deviceType": "thirdParty", "inputs": [{"id": "u1", "name": "USB mic", "effects": []}]}]}));
    fake.notify("channelChanged", json!({"id": "mic", "name": "Mic"}));
    until("whole list", || service.status().inputs.len() == 2 && service.status().channels[0].name == "Mic");
    // Nothing was switched: no window was open.
    assert!(fake.writes().is_empty());
    assert!(service.status().last.is_none());
    fake.all_allowed();
    service.shutdown();
    assert_eq!(service.status().state, State::Off);
}

/// Voice Focus and EQ switched in Wave Link itself, as its window does.
fn switch_there(fake: &Fake, vf: &str, vf_on: bool, eq: &str, eq_on: bool) {
    fake.with(|w| {
        w.channels[0]["effects"][0]["isEnabled"] = json!(vf_on);
        w.channels[0]["effects"][1]["isEnabled"] = json!(eq_on);
    });
    fake.notify(
        "channelChanged",
        json!({"id": "mic", "effects": [{"id": vf, "name": "Voice Focus", "isEnabled": vf_on}, {"id": eq, "name": "EQ", "isEnabled": eq_on}]}),
    );
}

/// A switch made in Wave Link itself is remembered, so an effect turned off
/// there stays off after a wake; not one in the calm after a wake, when what
/// changes may be the fault or the re-arm.
#[test]
fn an_effect_switched_in_wave_link_is_remembered_but_not_right_after_a_wake() {
    let folder = Folder::new("switched-there");
    let fake = Fake::start(wave_link());
    folder.port(fake.port);
    let (service, saved) = start(&folder, Settings::default(), quick(), false);
    until("connected", || service.status().state == State::Connected);
    until("remembered", || remembered(&saved, 3));
    let (vf, eq) = (EffectKey::channel("mic", "vf"), EffectKey::channel("mic", "eq"));
    let wants = |key: &EffectKey| effect_view(&service.status(), key).map(|e| e.wanted);
    // Turned off there: the next wake leaves it off.
    switch_there(&fake, "vf", false, "eq", false);
    until("remembered off", || wants(&vf) == Some(false));
    service.trigger(Trigger::Wake);
    until("re-armed", || service.status().last.is_some());
    assert_eq!(fake.switched(), ["wave3/in1/nr off", "wave3/in1/nr on"]);
    // In the calm after the wake a switch there isn't taken, nor later.
    switch_there(&fake, "vf", false, "eq", true);
    until("followed", || effect_view(&service.status(), &eq).is_some_and(|e| e.on));
    assert!(stays(Duration::from_millis(2000), || wants(&eq) == Some(false)));
    // Once it is calm, one is.
    switch_there(&fake, "vf", true, "eq", true);
    until("remembered on", || wants(&vf) == Some(true));
    assert_eq!(wants(&eq), Some(false));
    fake.all_allowed();
}

#[test]
fn a_stopped_service_lists_nothing_and_starts_afresh() {
    let folder = Folder::new("restart");
    let fake = Fake::start(wave_link());
    folder.port(fake.port);
    let (service, saved) = start(&folder, Settings::default(), quick(), false);
    until("connected", || service.status().state == State::Connected);
    until("remembered", || remembered(&saved, 3));
    // Stopped (the daemon's Wave Link module removed): the connection closes, and
    // the status lists nothing of Wave Link any more.
    service.shutdown();
    let status = service.status();
    assert!(!service.running() && status.state == State::Off && status.seen, "{status:?}");
    assert!(status.channels.is_empty() && status.inputs.is_empty() && status.mixes.is_empty() && status.version.is_none(), "{status:?}");
    assert_eq!(service.rearm(), Err(Refusal::Unavailable("Wave Link isn't available on this system.".into())));
    let vf = EffectKey::channel("mic", "vf");
    assert!(matches!(service.switch(vf, false, LONG), Err(Refusal::Unavailable(_))));
    // Started again with what was remembered: connected afresh, on a new
    // connection. Mid-session, so nothing is switched.
    let store: Store = Box::new(|_: &Settings| {});
    service.start(last_saved(&saved).unwrap(), folder.discovery(), quick(), store, false);
    until("connected again", || service.status().state == State::Connected && fake.with(|w| w.connections == 2));
    assert_eq!(service.status().channels.len(), 2);
    assert!(stays(Duration::from_millis(300), || fake.writes().is_empty()));
    fake.all_allowed();
}

#[test]
fn wave_link_is_found_again_when_it_comes_back_also_on_a_new_port() {
    let folder = Folder::new("reconnect");
    let fake = Fake::start(wave_link());
    folder.port(fake.port);
    let (service, saved) = start(&folder, Settings::default(), quick(), false);
    until("connected", || service.status().state == State::Connected);
    until("remembered", || remembered(&saved, 3));
    assert!(fake.writes().is_empty());
    // The connection drops and Wave Link answers again: connected again, and as
    // Wave Link may have restarted, a window: the effects on are re-armed.
    fake.with(|w| w.hang_up = true);
    until("connected again", || fake.with(|w| w.connections == 2) && service.status().state == State::Connected);
    until("re-armed", || service.status().last.is_some());
    let last = service.status().last.unwrap();
    assert_eq!((last.cause, last.outcome, last.rearmed), (Cause::WaveLink, Outcome::Done, 2));
    assert_eq!(fake.writes(), [("vf".into(), false), ("vf".into(), true), ("nr".into(), false), ("nr".into(), true)]);
    fake.all_allowed();
    // Wave Link quits: "isn't running", quietly.
    drop(fake);
    until("gone", || service.status().state == State::Absent);
    assert!(service.status().channels.is_empty());
    assert_eq!(service.rearm(), Err(Refusal::Unavailable("Wave Link isn't running.".into())));
    // It starts again on another port, written to its file: found there.
    let again = Fake::start(wave_link());
    folder.port(again.port);
    until("found on the new port", || service.status().state == State::Connected);
    until("re-armed after the restart", || again.writes().len() == 4);
    again.all_allowed();
}

#[test]
fn while_wave_link_isnt_installed_only_a_trigger_looks_before_the_long_pause() {
    let folder = Folder::new("installed");
    std::fs::create_dir_all(folder.packages()).unwrap();
    let timing = Timing { not_installed: Duration::from_secs(60), ..quick() };
    let (service, _) = start(&folder, Settings::default(), timing, false);
    // Not installed: the first look found nothing to try.
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(service.status().state, State::Absent);
    // Installed and started: not looked for again before the long pause...
    let fake = Fake::start(wave_link());
    folder.port(fake.port);
    assert!(stays(Duration::from_millis(400), || service.status().state == State::Absent && fake.with(|w| w.connections == 0)));
    // ...unless a trigger comes, which looks at once (and opens its window).
    service.trigger(Trigger::Wake);
    until("found", || service.status().state == State::Connected);
    until("re-armed", || service.status().last.is_some());
    assert_eq!(service.status().last.unwrap().cause, Cause::Wake);
    fake.all_allowed();
}

#[test]
fn a_wave_link_that_stops_answering_counts_as_gone() {
    let folder = Folder::new("deaf");
    let fake = Fake::start(wave_link());
    folder.port(fake.port);
    let (service, _) = start(&folder, Settings::default(), quick(), false);
    until("connected", || service.status().state == State::Connected);
    // No word for a while: a ping goes out, and without an answer the connection
    // counts as lost.
    fake.with(|w| w.deaf = true);
    until("lost", || service.status().state == State::Absent);
    fake.with(|w| w.deaf = false);
    until("connected again", || service.status().state == State::Connected);
}

#[test]
fn a_version_candela_doesnt_know_turns_the_feature_off() {
    let folder = Folder::new("version");
    let mut world = wave_link();
    world.info = json!({"appID": "EWL", "operatingSystem": "windows", "name": "Elgato Wave Link", "version": "4.0.0.4000", "build": 4000, "interfaceRevision": 3});
    let fake = Fake::start(world);
    folder.port(fake.port);
    let (service, saved) = start(&folder, Settings::default(), quick(), true);
    until("incompatible", || service.status().state == State::Incompatible);
    let status = service.status();
    let message = status.message.clone().unwrap();
    assert!(message.contains("4.0.0.4000"), "{message}");
    assert!(status.channels.is_empty() && status.window.is_none());
    // Asked only who it is (again after a pause), never anything else.
    std::thread::sleep(Duration::from_millis(400));
    let methods = fake.methods();
    assert!(!methods.is_empty() && methods.iter().all(|m| m == "getApplicationInfo"), "{methods:?}");
    assert_eq!(service.rearm(), Err(Refusal::Unavailable(message.clone())));
    assert!(matches!(service.switch(EffectKey::channel("mic", "vf"), true, LONG), Err(Refusal::Unavailable(_))));
    // Not even remembered as seen.
    assert!(last_saved(&saved).is_none());
    fake.all_allowed();
}

#[test]
fn other_programs_and_answers_that_dont_match_are_not_taken_for_wave_link() {
    // Another program on the port: not Wave Link, so Wave Link isn't running.
    let folder = Folder::new("other");
    let mut world = wave_link();
    world.info = json!({"appID": "SOMETHING", "name": "Another app", "version": "3.1.1", "interfaceRevision": 1});
    let other = Fake::start(world);
    folder.port(other.port);
    let (service, _) = start(&folder, Settings::default(), quick(), true);
    until("asked twice", || other.methods().len() >= 2);
    assert_eq!(service.status().state, State::Absent);
    assert!(other.methods().iter().all(|m| m == "getApplicationInfo"));
    service.shutdown();
    drop(other);
    // Wave Link 3 that doesn't know getChannels: off, with why.
    let mut world = wave_link();
    world.errors.insert("getChannels".into(), -32601);
    let fake = Fake::start(world);
    folder.port(fake.port);
    let (service, _) = start(&folder, Settings::default(), quick(), true);
    until("incompatible", || service.status().state == State::Incompatible);
    let message = service.status().message.unwrap();
    assert!(message.contains("getChannels"), "{message}");
    service.shutdown();
    fake.all_allowed();
    drop(fake);
    // Wave Link 3 whose list isn't shaped as the sources say: off too.
    let mut world = wave_link();
    world.info["version"] = json!("3.4.0.5000");
    world.overrides.insert("getInputDevices".into(), json!({"devices": []}));
    let fake = Fake::start(world);
    folder.port(fake.port);
    let (service, _) = start(&folder, Settings::default(), quick(), true);
    until("incompatible", || service.status().state == State::Incompatible);
    let message = service.status().message.unwrap();
    assert!(message.contains("getInputDevices"), "{message}");
    service.shutdown();
    fake.all_allowed();
}

#[test]
fn the_re_arm_waits_until_wave_link_is_ready() {
    let folder = Folder::new("ready");
    // Wave Link is still starting: the Wave:3 isn't listed yet.
    let mut world = wave_link();
    world.devices = Vec::new();
    let fake = Fake::start(world);
    folder.port(fake.port);
    let settings = Settings {
        effects: vec![wanted(None, Some(("wave3", "in1")), "nr", true), wanted(Some("mic"), None, "vf", true)],
        ..Settings::default()
    };
    let timing = Timing { window: Duration::from_secs(4), grace: Duration::from_secs(2), ..quick() };
    let (service, _) = start(&folder, settings, timing, true);
    until("connected", || service.status().state == State::Connected);
    assert_eq!(service.status().busy, Some(Busy::Waiting));
    // The lists have settled, but the input isn't there: nothing switched.
    assert!(stays(Duration::from_millis(600), || fake.writes().is_empty()));
    // The input comes, and the lists keep changing for a while.
    fake.with(|w| w.devices = vec![wave3()]);
    fake.notify("inputDevicesChanged", json!({"inputDevices": [wave3()]}));
    for n in 0..4 {
        std::thread::sleep(Duration::from_millis(60));
        fake.notify("channelChanged", json!({"id": "mic", "name": format!("Microphone {n}")}));
    }
    let last_change = Instant::now();
    until("re-armed", || service.status().last.is_some());
    // Not before the lists had been still for the settle time.
    let first = fake.first_write().unwrap();
    assert!(first >= last_change + Duration::from_millis(100), "switched {:?} after the last change", first.saturating_duration_since(last_change));
    let last = service.status().last.unwrap();
    assert_eq!((last.cause, last.outcome, last.rearmed), (Cause::Start, Outcome::Done, 2));
    assert!(last.missing.is_empty());
    fake.all_allowed();
}

#[test]
fn a_missing_effect_is_reported_and_a_window_that_never_settles_switches_nothing() {
    let folder = Folder::new("missing");
    let fake = Fake::start(wave_link());
    folder.port(fake.port);
    // An effect on a device that never comes: after the grace the others are
    // re-armed, and the missing one reported.
    let settings = Settings {
        effects: vec![wanted(Some("mic"), None, "vf", true), wanted(Some("gone"), None, "fx", true)],
        ..Settings::default()
    };
    let (service, _) = start(&folder, settings, quick(), true);
    until("re-armed", || service.status().last.is_some());
    let last = service.status().last.unwrap();
    assert_eq!((last.outcome, last.rearmed), (Outcome::Done, 2));
    assert_eq!(last.missing, ["fx"]);
    let n = fake.writes().len();
    assert_eq!(n, 4);
    // A wake whose window ends while Wave Link's lists keep changing: nothing is
    // switched, and the card says so.
    service.trigger(Trigger::Wake);
    let end = Instant::now() + Duration::from_millis(2000);
    let mut k = 0;
    while Instant::now() < end {
        k += 1;
        fake.notify("channelChanged", json!({"id": "music", "name": format!("Music {k}")}));
        std::thread::sleep(Duration::from_millis(40));
    }
    until("not ready", || service.status().last.is_some_and(|l| l.outcome == Outcome::NotReady));
    assert_eq!(service.status().last.unwrap().cause, Cause::Wake);
    assert_eq!(fake.writes().len(), n);
    fake.all_allowed();
}

#[test]
fn read_backs_that_fail_are_retried_with_growing_delays() {
    let folder = Folder::new("retry");
    // Voice Focus can't come on the first two times (a plugin not ready yet).
    let mut world = wave_link();
    world.stuck.insert("vf".into(), 2);
    let fake = Fake::start(world);
    folder.port(fake.port);
    let settings = Settings {
        effects: vec![wanted(Some("mic"), None, "vf", true), wanted(None, Some(("wave3", "in1")), "nr", true)],
        ..Settings::default()
    };
    let (service, _) = start(&folder, settings.clone(), quick(), true);
    until("re-armed", || service.status().last.is_some());
    let last = service.status().last.unwrap();
    assert_eq!((last.outcome, last.rearmed), (Outcome::Done, 2));
    // Off and on, the read-back shows Voice Focus off: on again after 100 ms, still
    // off, on again after 200 more: on.
    let v = |id: &str, on: bool| (id.to_owned(), on);
    assert_eq!(fake.writes(), [v("vf", false), v("vf", true), v("nr", false), v("nr", true), v("vf", true), v("vf", true)]);
    let times: Vec<Instant> = fake.with(|w| w.received.iter().filter(|(_, t)| switch_of(t).is_some()).map(|(at, _)| *at).collect());
    let first_retry = times[4].duration_since(times[3]);
    let second_retry = times[5].duration_since(times[4]);
    assert!(first_retry >= Duration::from_millis(90), "{first_retry:?}");
    assert!(second_retry >= Duration::from_millis(190) && second_retry > first_retry, "{second_retry:?}");
    service.shutdown();
    drop(fake);
    // One that never comes on: given up after the third retry, and named.
    let mut world = wave_link();
    world.stuck.insert("vf".into(), usize::MAX);
    let fake = Fake::start(world);
    folder.port(fake.port);
    let (service, _) = start(&folder, settings, quick(), true);
    until("given up", || service.status().last.is_some());
    let last = service.status().last.unwrap();
    assert_eq!(last.outcome, Outcome::Partly);
    assert_eq!(last.stayed_off, ["Voice Focus"]);
    let ons = fake.writes().iter().filter(|(id, on)| id == "vf" && *on).count();
    assert_eq!(ons, 4);
    assert_eq!(service.status().busy, None);
    fake.all_allowed();
}

#[test]
fn by_itself_only_in_the_window_after_wake_and_once() {
    let folder = Folder::new("window");
    let fake = Fake::start(wave_link());
    folder.port(fake.port);
    // Started mid-session: no window.
    let (service, saved) = start(&folder, Settings::default(), quick(), false);
    until("connected", || service.status().state == State::Connected);
    until("remembered", || remembered(&saved, 3));
    // However long the lists stay settled, and whatever changes in Wave Link,
    // nothing is switched mid-session.
    fake.notify("channelChanged", json!({"id": "music", "name": "Music!"}));
    assert!(stays(Duration::from_millis(500), || fake.writes().is_empty() && service.status().window.is_none()));
    // Wake: a window, the lists read again and settled, the effects that should be
    // on (not EQ, remembered off) re-armed, once.
    let reads = fake.methods().len();
    service.trigger(Trigger::Wake);
    until("re-armed", || service.status().last.is_some());
    let last = service.status().last.unwrap();
    assert_eq!((last.cause, last.outcome, last.rearmed), (Cause::Wake, Outcome::Done, 2));
    assert_eq!(fake.methods()[reads..reads + 2], ["getInputDevices", "getChannels"]);
    assert_eq!(fake.writes().len(), 4);
    assert!(stays(Duration::from_millis(700), || fake.writes().len() == 4 && service.status().window.is_none()));
    // Sign-in: the same.
    service.trigger(Trigger::SignIn);
    until("re-armed at sign-in", || fake.writes().len() == 8);
    until("recorded", || service.status().last.is_some_and(|l| l.cause == Cause::SignIn));
    // "Re-arm effects after sign-in and wake" off: a wake switches nothing.
    service.set_auto(false).unwrap();
    until("saved", || last_saved(&saved).is_some_and(|s| !s.auto_rearm));
    assert!(!service.status().auto_rearm);
    service.trigger(Trigger::Wake);
    assert!(stays(Duration::from_millis(700), || fake.writes().len() == 8 && service.status().window.is_none()));
    // On request it re-arms all the same.
    service.rearm().unwrap();
    until("re-armed on request", || fake.writes().len() == 12);
    until("recorded", || service.status().last.is_some_and(|l| l.cause == Cause::Request));
    fake.all_allowed();
}

/// A connection that breaks between a re-arm's off and on: the next one switches
/// the effect on first, though re-arms by themselves are off.
#[test]
fn an_effect_a_broken_re_arm_left_off_is_switched_on_by_the_next_connection() {
    let folder = Folder::new("left_off");
    let fake = Fake::start(wave_link());
    folder.port(fake.port);
    let settings = Settings { auto_rearm: false, ..Settings::default() };
    let (service, saved) = start(&folder, settings, quick(), false);
    until("remembered", || remembered(&saved, 3));
    let connections = fake.with(|w| w.connections);
    fake.with(|w| w.hang_up_after_off = true);
    service.rearm().unwrap();
    until("went away", || service.status().last.is_some_and(|l| l.outcome == Outcome::Failed));
    // Wave Link switched it off and the connection broke before the "on".
    until("connected again", || fake.with(|w| w.connections) > connections && service.status().state == State::Connected);
    let both_on = || fake.with(|w| w.channels[0]["effects"][0]["isEnabled"] == json!(true) && w.devices[0]["inputs"][0]["effects"][0]["isEnabled"] == json!(true));
    until("on again", both_on);
    let writes = fake.writes();
    assert_eq!(writes.len(), 2, "off, and on by the new connection: {writes:?}");
    assert_eq!((writes[0].0 == writes[1].0, writes[0].1, writes[1].1), (true, false, true), "{writes:?}");
    assert!(service.status().window.is_none(), "no window opened");
    fake.all_allowed();
}

#[test]
fn only_effect_switches_and_reads_ever_go_out() {
    let folder = Folder::new("allow");
    let fake = Fake::start(wave_link());
    folder.port(fake.port);
    let (service, saved) = start(&folder, Settings::default(), quick(), true);
    until("re-armed at the start", || service.status().last.is_some());
    // The card's switches: Wave Link's, and what Candela remembers.
    let eq = EffectKey::channel("mic", "eq");
    let nr = EffectKey::input("wave3", "in1", "nr");
    service.switch(eq.clone(), true, LONG).unwrap();
    service.switch(nr.clone(), false, LONG).unwrap();
    assert_eq!(fake.with(|w| w.channels[0]["effects"][1]["isEnabled"].clone()), json!(true));
    assert_eq!(fake.with(|w| w.devices[0]["inputs"][0]["effects"][0]["isEnabled"].clone()), json!(false));
    until("remembered", || {
        last_saved(&saved).is_some_and(|s| s.effects.contains(&Wanted { key: eq.clone(), on: true }) && s.effects.contains(&Wanted { key: nr.clone(), on: false }))
    });
    let status = service.status();
    assert!(effect_view(&status, &eq).is_some_and(|e| e.on && e.wanted));
    assert!(effect_view(&status, &nr).is_some_and(|e| !e.on && !e.wanted));
    // Mic settings and effects Wave Link doesn't list can't be switched: refused
    // before anything is sent.
    let before = fake.with(|w| w.received.len());
    assert_eq!(service.switch(EffectKey::input("wave3", "in1", "clipguard"), false, LONG), Err(Refusal::NotListed));
    assert_eq!(service.switch(EffectKey::channel("nope", "vf"), true, LONG), Err(Refusal::NotListed));
    assert_eq!(fake.with(|w| w.received.len()), before);
    // Everything else there is to do.
    service.rearm().unwrap();
    until("re-armed on request", || service.status().last.is_some_and(|l| l.cause == Cause::Request));
    service.trigger(Trigger::Wake);
    service.trigger(Trigger::SignIn);
    until("re-armed after wake", || service.status().last.is_some_and(|l| l.cause == Cause::Wake));
    service.set_auto(false).unwrap();
    service.shutdown();
    // Every frame passed the allow-list; the methods are the four reads and the two
    // effect switches, and nothing a switch carried was more than one effect's id
    // and switch (the guard checks it).
    fake.all_allowed();
    let methods: BTreeSet<String> = fake.methods().into_iter().collect();
    let expected: BTreeSet<String> = ALLOWED.iter().map(|m| (*m).to_owned()).collect();
    assert_eq!(methods, expected);
    for frame in fake.frames() {
        let params = &frame["params"];
        match frame["method"].as_str().unwrap() {
            "setChannel" => assert_eq!(params.as_object().unwrap().len(), 2),
            "setInputDevice" => assert_eq!(params["inputs"][0].as_object().unwrap().len(), 2),
            _ => assert!(params.is_null()),
        }
    }
}

#[test]
fn settings_load_tolerantly_and_round_trip() {
    let s: Settings = serde_json::from_value(json!({})).unwrap();
    assert_eq!(s, Settings::default());
    assert!(s.auto_rearm && !s.seen && s.effects.is_empty());
    let s: Settings = serde_json::from_value(json!({
        "auto_rearm": false,
        "seen": true,
        "effects": [
            {"channel": "mic", "effect": "vf", "on": true},
            {"effect": "orphan", "on": true},
            {"channel": "mic", "effect": "vf", "on": false},
            {"device": "wave3", "input": "in1", "effect": "nr", "on": false},
            7,
            {"channel": "mic", "effect": "eq"}
        ],
        "from_a_later_version": 1
    }))
    .unwrap();
    assert!(!s.auto_rearm && s.seen);
    assert_eq!(s.effects, [wanted(Some("mic"), None, "vf", true), wanted(None, Some(("wave3", "in1")), "nr", false)]);
    assert_eq!(
        serde_json::to_value(&s).unwrap(),
        json!({"auto_rearm": false, "seen": true, "effects": [
            {"channel": "mic", "effect": "vf", "on": true},
            {"device": "wave3", "input": "in1", "effect": "nr", "on": false}
        ]})
    );
    let s: Settings = serde_json::from_value(json!({"effects": "nonsense"})).unwrap();
    assert!(s.effects.is_empty());
}

#[test]
fn a_service_that_doesnt_run_refuses_and_does_nothing() {
    let service = WaveLink::idle();
    let status = service.status();
    assert_eq!(status.state, State::Off);
    assert_eq!(status.supported, cfg!(windows));
    assert_eq!(status.supported, supported());
    let off = Err(Refusal::Unavailable("Wave Link isn't available on this system.".into()));
    assert_eq!(service.rearm(), off);
    assert_eq!(service.switch(EffectKey::channel("mic", "vf"), true, Duration::from_millis(10)), off);
    assert_eq!(service.set_auto(false), off);
    service.trigger(Trigger::Wake);
    assert!(!service.running());
    service.shutdown();
    assert_eq!(service.status().state, State::Off);
}

#[test]
fn channels_and_inputs_left_out_are_not_re_armed_while_the_others_are() {
    let folder = Folder::new("excluded");
    // A "Game" channel with a Voice Focus of its own, and the Wave:3 not listed yet.
    let mut world = wave_link();
    world.channels.push(json!({"id": "game", "name": "Game", "type": "Software", "isMuted": false, "level": 1.0, "mixes": [],
                               "effects": [{"id": "vf", "name": "Voice Focus", "isEnabled": true}]}));
    world.devices = Vec::new();
    let fake = Fake::start(world);
    folder.port(fake.port);
    // The Wave:3's input left out, as the configuration keeps it.
    let settings = Settings {
        effects: vec![wanted(Some("mic"), None, "vf", true), wanted(Some("game"), None, "vf", true), wanted(None, Some(("wave3", "in1")), "nr", true)],
        excluded: vec![Owner::input("wave3", "in1")],
        ..Settings::default()
    };
    let (service, saved) = start(&folder, settings, quick(), true);
    // At sign-in: both channels' Voice Focus re-armed; the input left out is
    // neither waited for nor missing.
    until("re-armed", || service.status().last.is_some());
    let last = service.status().last.unwrap();
    assert_eq!((last.cause, last.outcome, last.rearmed), (Cause::Start, Outcome::Done, 2));
    assert!(last.missing.is_empty(), "{last:?}");
    assert_eq!(last.message, "Re-armed 2 effects (1 left out).");
    assert_eq!(fake.switched(), ["mic/vf off", "mic/vf on", "game/vf off", "game/vf on"]);
    // The Wave:3 comes: listed, its input marked as left out. Nothing is switched.
    fake.with(|w| w.devices = vec![wave3()]);
    fake.notify("inputDevicesChanged", json!({"inputDevices": [wave3()]}));
    until("listed", || service.status().inputs.len() == 1);
    let status = service.status();
    assert_eq!(status.excluded, [Owner::input("wave3", "in1")]);
    assert!(!status.inputs[0].rearm && status.channels.iter().all(|c| c.rearm), "{status:?}");
    assert_eq!(fake.switched().len(), 4);
    // On request: the same.
    service.rearm().unwrap();
    until("re-armed on request", || fake.switched().len() == 8 && service.status().busy.is_none());
    assert_eq!(fake.switched()[4..], ["mic/vf off", "mic/vf on", "game/vf off", "game/vf on"]);
    assert_eq!(service.status().last.unwrap().cause, Cause::Request);
    // The input re-armed again and the Game channel left out instead (once, however
    // often it is named): shown at once, saved, and followed by the next re-arm.
    service.set_excluded(vec![Owner::channel("game"), Owner::channel("game")]).unwrap();
    let status = service.status();
    assert_eq!(status.excluded, [Owner::channel("game")]);
    assert!(status.inputs[0].rearm);
    assert_eq!(status.channels.iter().map(|c| (c.id.as_str(), c.rearm)).collect::<Vec<_>>(), [("mic", true), ("music", true), ("game", false)]);
    until("saved", || last_saved(&saved).is_some_and(|s| s.excluded == [Owner::channel("game")]));
    service.rearm().unwrap();
    until("re-armed again", || fake.switched().len() == 12 && service.status().busy.is_none());
    assert_eq!(fake.switched()[8..], ["mic/vf off", "mic/vf on", "wave3/in1/nr off", "wave3/in1/nr on"]);
    assert_eq!(service.status().last.unwrap().message, "Re-armed 2 effects (1 left out).");
    // The channel left out still has its effect switched by hand, and remembered.
    service.switch(EffectKey::channel("game", "vf"), false, LONG).unwrap();
    assert_eq!(fake.with(|w| w.channels[2]["effects"][0]["isEnabled"].clone()), json!(false));
    until("remembered off", || last_saved(&saved).is_some_and(|s| s.effects.contains(&wanted(Some("game"), None, "vf", false))));
    // Stopped, the choice stays on the card; started again with what was saved, it
    // still holds.
    service.shutdown();
    assert_eq!(service.status().excluded, [Owner::channel("game")]);
    let s = Arc::clone(&saved);
    let store: Store = Box::new(move |settings: &Settings| s.lock().unwrap().push(settings.clone()));
    service.start(last_saved(&saved).unwrap(), folder.discovery(), quick(), store, false);
    until("connected again", || service.status().state == State::Connected && service.status().channels.len() == 3);
    assert!(!service.status().channels[2].rearm);
    // None left out: what should be on is re-armed (Game's Voice Focus is now
    // wanted off).
    service.set_excluded(Vec::new()).unwrap();
    until("saved", || last_saved(&saved).is_some_and(|s| s.excluded.is_empty()));
    assert!(service.status().channels.iter().all(|c| c.rearm) && service.status().inputs[0].rearm);
    service.rearm().unwrap();
    until("re-armed with none left out", || fake.switched().len() == 17 && service.status().busy.is_none());
    assert_eq!(fake.switched()[13..], ["mic/vf off", "mic/vf on", "wave3/in1/nr off", "wave3/in1/nr on"]);
    assert_eq!(service.status().last.unwrap().message, "Re-armed 2 effects.");
    fake.all_allowed();
}

#[test]
fn a_retry_drops_the_effects_of_a_channel_left_out_meanwhile() {
    let folder = Folder::new("excluded-retry");
    // Voice Focus never comes back on.
    let mut world = wave_link();
    world.stuck.insert("vf".into(), usize::MAX);
    let fake = Fake::start(world);
    folder.port(fake.port);
    let settings = Settings {
        effects: vec![wanted(Some("mic"), None, "vf", true), wanted(None, Some(("wave3", "in1")), "nr", true)],
        ..Settings::default()
    };
    let timing = Timing { retries: vec![Duration::from_millis(300); 3], ..quick() };
    let (service, _) = start(&folder, settings, timing, true);
    until("retrying", || service.status().busy == Some(Busy::Retrying));
    // Its channel left out before the retry: the retry leaves it alone.
    service.set_excluded(vec![Owner::channel("mic")]).unwrap();
    until("done", || service.status().last.is_some());
    let last = service.status().last.unwrap();
    assert_eq!((last.outcome, last.rearmed), (Outcome::Done, 2), "{last:?}");
    let ons = || fake.switched().iter().filter(|s| *s == "mic/vf on").count();
    assert!(stays(Duration::from_millis(400), || ons() == 1));
    assert_eq!(service.status().busy, None);
    fake.all_allowed();
}

#[test]
fn channels_and_inputs_left_out_load_tolerantly_and_round_trip() {
    // A configuration from before the choice: nothing left out, saved as it was.
    let old = json!({"auto_rearm": true, "seen": true, "effects": [{"channel": "mic", "effect": "vf", "on": true}]});
    let s: Settings = serde_json::from_value(old.clone()).unwrap();
    assert!(s.excluded.is_empty());
    assert_eq!(serde_json::to_value(&s).unwrap(), old);
    // By ids; entries it can't read and repeats dropped (fields from a later
    // version ignored).
    let s: Settings = serde_json::from_value(json!({
        "excluded": [{"channel": "music"}, {"device": "wave3", "input": "in1"}, {"channel": "music"}, {"device": "wave3"}, {"channel": ""},
                     {"channel": "mic", "device": "wave3", "input": "in1"}, "mic", 7, {"channel": "game", "later": true}]
    }))
    .unwrap();
    assert_eq!(s.excluded, [Owner::channel("music"), Owner::input("wave3", "in1"), Owner::channel("game")]);
    assert!(!s.rearms(&Owner::channel("music")) && !s.rearms(&Owner::input("wave3", "in1")));
    assert!(s.rearms(&Owner::channel("mic")) && s.rearms(&Owner::input("usb", "in1")));
    let v = serde_json::to_value(&s).unwrap();
    assert_eq!(v["excluded"], json!([{"channel": "music"}, {"device": "wave3", "input": "in1"}, {"channel": "game"}]));
    assert_eq!(serde_json::from_value::<Settings>(v).unwrap(), s);
    // Not a list: none left out. Past the limit, the first ones are kept.
    let s: Settings = serde_json::from_value(json!({"excluded": {"channel": "music"}})).unwrap();
    assert!(s.excluded.is_empty());
    let many: Vec<Value> = (0..MAX_EXCLUDED + 5).map(|n| json!({"channel": format!("c{n}")})).collect();
    let s: Settings = serde_json::from_value(json!({"excluded": many})).unwrap();
    assert_eq!((s.excluded.len(), s.excluded[0].clone()), (MAX_EXCLUDED, Owner::channel("c0")));
    // A service that doesn't run refuses the choice.
    let off = Err(Refusal::Unavailable("Wave Link isn't available on this system.".into()));
    assert_eq!(WaveLink::idle().set_excluded(vec![Owner::channel("mic")]), off);
}
