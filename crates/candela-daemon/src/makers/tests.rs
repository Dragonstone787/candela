//! Manufacturers' packages with a stand-in for GitHub and the example's practice device:
//! adding, updating, going back, removing, and what never happens by itself.

use super::*;
use crate::devices::{DeviceManager, DeviceSnapshot, WorkerState, testing::FAST};
use crate::lcd::LcdState;
use crate::web::tests::TestApp;
use axum::http::StatusCode;
use candela_core::{Rgb, SensorKind, SensorReading};
use candela_maker::sign::SecretKey;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};

const EXAMPLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../makers/example");
const REPO: &str = "example/candela";
const DEVICE: &str = "maker_example:1209:0001:practice";

/// A module that opens its device and crashes with the first frame.
const FRAGILE: &str = r#"(module
    (import "candela_1" "describe" (func $describe (param i32 i32) (result i32)))
    (memory (export "memory") 1)
    (data (i32.const 0) "{\"zones\":[{\"name\":\"A\",\"leds\":3}]}")
    (func (export "candela_buffer") (param i32) (result i32) i32.const 1024)
    (func (export "candela_open") (param i32) (result i32) (call $describe (i32.const 0) (i32.const 33)))
    (func (export "candela_start") (result i32) i32.const 0)
    (func (export "candela_fan") (param i32 i32) (result i32) i32.const 0)
    (func (export "candela_frame") (param i32) (result i32) unreachable))"#;

/// A module for a device with a screen, 32 pixels wide and 16 high: it sends `A0` with a
/// picture, and `B1` with a brightness.
const SCREEN: &str = r#"(module
    (import "candela_1" "describe" (func $describe (param i32 i32) (result i32)))
    (import "candela_1" "send" (func $send (param i32 i32 i32) (result i32)))
    (memory (export "memory") 4)
    (data (i32.const 0) "{\"zones\":[{\"name\":\"A\",\"leds\":3}]}")
    (data (i32.const 1000) "\b1") (data (i32.const 1023) "\a0")
    (func (export "candela_buffer") (param i32) (result i32) i32.const 1024)
    (func (export "candela_open") (param i32) (result i32) (call $describe (i32.const 0) (i32.const 33)))
    (func (export "candela_picture") (param $len i32) (param i32) (result i32)
        (i32.lt_s (call $send (i32.const 3) (i32.const 1023) (i32.add (local.get $len) (i32.const 1))) (i32.const 0)))
    (func (export "candela_screen") (param i32) (param $brightness i32) (result i32)
        (i32.store8 (i32.const 1001) (local.get $brightness))
        (i32.lt_s (call $send (i32.const 3) (i32.const 1000) (i32.const 2)) (i32.const 0))))"#;

struct Release {
    repo: String,
    tag: String,
    file: String,
    bytes: Vec<u8>,
}

/// As much of GitHub as the packages need.
#[derive(Clone, Default)]
struct GitHub {
    api: String,
    releases: Arc<Mutex<Vec<Release>>>,
    /// The first line of every request, and whether it had a token.
    asked: Arc<Mutex<Vec<(String, bool)>>>,
}

impl GitHub {
    fn new() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let hub = Self { api: format!("http://{}", listener.local_addr().unwrap()), ..Self::default() };
        let h = hub.clone();
        std::thread::spawn(move || listener.incoming().flatten().for_each(|s| h.answer(s)));
        hub
    }

    fn answer(&self, mut s: TcpStream) {
        let mut request = Vec::new();
        let mut buf = [0; 4096];
        while !request.windows(4).any(|w| w == b"\r\n\r\n") {
            match s.read(&mut buf) {
                Ok(n) if n > 0 => request.extend_from_slice(&buf[..n]),
                _ => return,
            }
        }
        let request = String::from_utf8_lossy(&request).to_lowercase();
        let line = request.lines().next().unwrap_or_default().to_string();
        let path = line.split(' ').nth(1).unwrap_or_default().to_string();
        lock(&self.asked).push((line, request.contains("\r\nauthorization:")));
        let releases = lock(&self.releases);
        let about = |_: usize, r: &Release| {
            // (Files with the same tag are of one release.)
            let beside = releases.iter().enumerate().filter(|(_, o)| (&o.repo, &o.tag) == (&r.repo, &r.tag));
            let file = |(i, o): (usize, &Release)| {
                json!({ "name": o.file, "size": o.bytes.len(), "url": format!("{}/files/{i}", self.api) })
            };
            json!({ "tag_name": r.tag, "name": "", "body": "Notes", "draft": false, "prerelease": false,
                    "html_url": "https://github.com/x", "published_at": null,
                    "assets": beside.map(file).collect::<Vec<_>>() })
        };
        let body = if let Some(i) = path.strip_prefix("/files/") {
            releases.get(i.parse::<usize>().unwrap()).map(|r| r.bytes.clone())
        } else {
            let of = |r: &Release| path.starts_with(&format!("/repos/{}/releases", r.repo.to_lowercase()));
            let mut found = releases.iter().enumerate().filter(|(_, r)| of(r)).peekable();
            match path.split_once("/tags/") {
                Some((_, tag)) => found.find(|(_, r)| r.tag == tag).map(|(i, r)| about(i, r).to_string().into_bytes()),
                None if found.peek().is_none() => None,
                None => Some(Value::from(found.map(|(i, r)| about(i, r)).collect::<Vec<_>>()).to_string().into_bytes()),
            }
        };
        let status = if body.is_some() { "200 OK" } else { "404 Not Found" };
        let body = body.unwrap_or_default();
        let _ = write!(s, "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
        let _ = s.write_all(&body);
    }

    /// Publishes a version of the example in `repo`.
    fn publish(&self, repo: &str, version: &str, bytes: Vec<u8>) {
        let file = format!("example-{version}{}", package::EXTENSION);
        lock(&self.releases).push(Release { repo: repo.into(), tag: format!("v{version}"), file, bytes });
    }

    /// Publishes the example's list of firmware, and the file of its version 1.4.0.
    fn publish_firmware(&self, key: &SecretKey, number: u64, versions: &Value, file: &[u8]) {
        let v = json!({ "format": candela_maker::firmware::FORMAT, "maker": "example", "number": number, "products": { "hub_pro": versions } });
        let l: candela_maker::FirmwareList = serde_json::from_value(v.clone()).unwrap();
        let list = key.seal(v.to_string().as_bytes(), &l.comment()).unwrap();
        let mut releases = lock(&self.releases);
        releases.retain(|r| r.tag != "firmware");
        for (name, bytes) in [("example.candela-firmware", list), ("hub.bin", file.to_vec())] {
            releases.push(Release { repo: REPO.into(), tag: "firmware".into(), file: name.into(), bytes });
        }
    }

    fn publish_list(&self, bytes: Vec<u8>) {
        let mut releases = lock(&self.releases);
        releases.retain(|r| r.tag != "makers-list");
        releases.push(Release {
            repo: "Dragonstone787/candela-makers".into(),
            tag: "makers-list".into(),
            file: "makers.candela-list".into(),
            bytes,
        });
    }
}

/// The example, signed with `key`, after `change`, with another module if there is one.
fn package(key: &SecretKey, version: &str, module: Option<&str>, change: impl FnOnce(&mut Value)) -> Vec<u8> {
    package_of(candela_maker::folder::files(EXAMPLE.as_ref()).unwrap(), key, version, module, change)
}

fn package_of(
    mut files: BTreeMap<String, Vec<u8>>,
    key: &SecretKey,
    version: &str,
    module: Option<&str>,
    change: impl FnOnce(&mut Value),
) -> Vec<u8> {
    let mut m: Value = serde_json::from_slice(&files["maker.json"]).unwrap();
    m["version"] = json!(version);
    // (Without its screen on raw USB, which not every package may have: `with_screen`.)
    let p = &mut m["products"][0];
    p.as_object_mut().unwrap().remove("screens");
    p["usb"].as_array_mut().unwrap().truncate(1);
    p["messages"].as_array_mut().unwrap().retain(|m| m["report"] != "data");
    if let Some(module) = module {
        // (One that draws nothing, has no buttons and updates nothing.)
        for key in ["page", "update"] {
            m["products"][0].as_object_mut().unwrap().remove(key);
        }
        files.insert("hub.wasm".into(), wat::parse_str(module).unwrap());
    }
    change(&mut m);
    files.insert("maker.json".into(), m.to_string().into_bytes());
    let m = Manifest::parse(&files["maker.json"]).unwrap();
    key.seal(&package::pack(&files).unwrap(), &package::comment(&m)).unwrap()
}

/// The example with a screen of `format`, on raw USB, and nothing but lighting besides.
fn with_screen(key: &SecretKey, change: impl FnOnce(&mut Value)) -> Vec<u8> {
    package(key, "1.0.0", Some(SCREEN), |m| {
        let p = &mut m["products"][0];
        p.as_object_mut().unwrap().remove("fans");
        p["usb"] = json!([{ "vid": "1209", "pid": "0001", "by": "bulk" }]);
        p["messages"] = json!([{ "report": "data", "starts": "A0", "length": 60_000 }, { "report": "data", "starts": "B1", "length": 2 }]);
        p["screens"] = json!([{ "id": "front", "name": "Front", "width": 32, "height": 16, "format": "jpeg", "fps": 10 }]);
        change(&mut p["screens"][0]);
    })
}

/// Such a package, with `change` in what it says of its screen.
pub(crate) fn screen_package(change: Value) -> Package {
    let bytes = with_screen(&SecretKey::new().unwrap(), |s| {
        s.as_object_mut().unwrap().extend(change.as_object().unwrap().clone());
    });
    Package::open(&bytes).unwrap()
}

fn plain(key: &SecretKey, version: &str) -> Vec<u8> {
    package(key, version, None, |_| {})
}

/// The public list with the example's `key`, signed with `own`.
fn list(own: &SecretKey, key: &SecretKey, number: u64, change: impl FnOnce(&mut Value)) -> Vec<u8> {
    let mut v = json!({
        "format": candela_maker::list::FORMAT, "version": number,
        "makers": [{ "id": "example", "name": "Example Lighting", "website": "https://example.com", "repository": REPO,
            "key": key.public(), "usb": [{ "vid": "1209", "pids": ["0001"] }], "until": "2099-12-31" }]
    });
    change(&mut v["makers"][0]);
    let l: MakersList = serde_json::from_value(v.clone()).unwrap();
    own.seal(v.to_string().as_bytes(), &l.comment()).unwrap()
}

/// The demo with that GitHub.
fn app(name: &str, hub: &GitHub) -> TestApp {
    app_with_list(name, hub, None)
}

fn app_with_list(name: &str, hub: &GitHub, list_key: Option<&SecretKey>) -> TestApp {
    TestApp::made(&format!("makers-{name}"), |state| {
        state.devices = DeviceManager::with_timing(FAST);
        state.makers.api.clone_from(&hub.api);
        if let Some(k) = list_key {
            state.makers.list_key = k.public();
        }
    })
}

/// Looks at the example's repository and adds what is there.
fn add_example(app: &TestApp) {
    let seen = look(&app.state, REPO).unwrap();
    assert_eq!(add(&app.state, seen["sha256"].as_str().unwrap()).unwrap(), "example");
}

fn device(app: &TestApp) -> Option<DeviceSnapshot> {
    app.state.devices.snapshot().into_iter().find(|d| d.info.id == DEVICE)
}

fn example(app: &TestApp) -> Value {
    view(&app.state)["makers"][0].clone()
}

fn until(what: &str, mut done: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(30);
    while !done() {
        assert!(Instant::now() < end, "{what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_repository_is_looked_at_and_then_added() {
    let (hub, key) = (GitHub::new(), SecretKey::new().unwrap());
    hub.publish(REPO, "1.0.0", plain(&key, "1.0.0"));
    let app = app("add", &hub);
    let seen = look(&app.state, "https://github.com/example/candela").unwrap();
    assert_eq!((&seen["name"], &seen["version"], &seen["verified"]), (&json!("Example Lighting"), &json!("1.0.0"), &json!(false)));
    assert_eq!(seen["key"], json!(signed::key_number(&key.public())));
    assert_eq!(seen["products"][0]["usb"], json!(["1209:0001"]));
    assert_eq!((view(&app.state), device(&app).is_none()), (json!({ "makers": [], "listed": [] }), true), "only looked at");

    let sha256 = seen["sha256"].as_str().unwrap();
    assert!(add(&app.state, "0123").is_err());
    add(&app.state, sha256).unwrap();
    assert!(add(&app.state, sha256).is_err(), "once");
    until("its device runs", || device(&app).is_some_and(|d| d.status.state == WorkerState::Running));
    let d = device(&app).unwrap();
    assert_eq!((d.info.vendor.as_str(), d.info.name.as_str(), d.zones.len()), ("Example Lighting", "Hub Pro", 2));
    // Nobody vouches for it: no fans unless experimental drivers are on.
    assert!(d.fan_channels.is_empty());
    let v = example(&app);
    assert_eq!((&v["fans_off"], &v["on"], &v["repository"]), (&json!(true), &json!(true), &json!(REPO)));
    assert_eq!(v["devices"][0]["id"], json!(DEVICE));
    lock(&app.state.config).experimental_drivers = true;
    app.state.rescan();
    assert_eq!(device(&app).unwrap().fan_channels.len(), 2);
    assert_eq!(example(&app)["fans_off"], json!(false));

    assert_eq!(app.state.makers.said(), ["Example Lighting 1.0.0 (not verified, on)"]);
    set_on(&app.state, "example", false).unwrap();
    assert!(device(&app).is_none());
    set_on(&app.state, "example", true).unwrap();
    assert!(device(&app).is_some());

    // After a restart it is there again, from the disk.
    let config = app.state.config_path.clone();
    assert_eq!(Makers::load(&config).in_use(false).len(), 1);
    // A file that somebody changed isn't used.
    let path = package_path(&app.state.makers.dir, "example", &Version::parse("1.0.0").unwrap());
    let mut bytes = std::fs::read(&path).unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 1;
    std::fs::write(&path, bytes).unwrap();
    let changed = Makers::load(&config);
    assert!(changed.in_use(true).is_empty());
    assert!(lock(&changed.kept).items["example"].package.is_err());

    remove(&app.state, "example").unwrap();
    assert!(device(&app).is_none() && !path.exists());
    assert_eq!(view(&app.state)["makers"], json!([]));
    assert!(Makers::load(&config).in_use(true).is_empty());
}

#[test]
fn what_cannot_be_added_says_why() {
    let (hub, key) = (GitHub::new(), SecretKey::new().unwrap());
    let app = app("no", &hub);
    assert!(look(&app.state, "example/none").unwrap_err().contains("no public repository"));
    hub.publish("example/other", "1.2.0", plain(&key, "1.1.0"));
    assert!(look(&app.state, "example/other").unwrap_err().contains("1.1.0"), "the file has another version");
    hub.publish("example/beta", "1.0.0-beta.1", plain(&key, "1.0.0-beta.1"));
    let beta = look(&app.state, "example/beta");
    let is_beta = lock(&app.state.config).updates.channel == Channel::Beta;
    assert!(is_beta == beta.is_ok(), "{beta:?}");
    // A screen that is a disk; any other one that Candela drives can be taken over.
    let of = |(vid, pid): (u16, u16)| {
        let usb = json!([{ "vid": format!("{vid:04x}"), "pid": format!("{pid:04x}") }]);
        look_at_file(&app.state, package(&key, "1.0.0", None, |m| m["products"][0]["usb"] = usb))
    };
    let disk = candela_lcd::supported_disk_lcds()[0];
    assert!(of((disk.vid, disk.pid)).unwrap_err().contains("is a disk"));
    lock(&app.state.config).experimental_drivers = true;
    let lcd = candela_lcd::supported_lcds()[0];
    assert_eq!(of((lcd.vid, lcd.pid)).unwrap()["products"][0]["replaces"], json!(true));
    assert!(look_at_file(&app.state, b"no package".to_vec()).is_err());

    // A second manufacturer with the same device.
    look_at_file(&app.state, plain(&key, "1.0.0")).and_then(|v| add(&app.state, v["sha256"].as_str().unwrap())).unwrap();
    let second = package(&SecretKey::new().unwrap(), "1.0.0", None, |m| {
        (m["maker"], m["name"]) = (json!("second"), json!("Second"));
    });
    assert!(look_at_file(&app.state, second).unwrap_err().contains("Example Lighting has this device"));
    // A package from a file has no repository to ask.
    assert!(versions(&app.state, "example").unwrap_err().contains("came as a file"));
}

#[test]
fn no_package_changes_the_words_of_another() {
    let (hub, key) = (GitHub::new(), SecretKey::new().unwrap());
    hub.publish(REPO, "1.0.0", plain(&key, "1.0.0"));
    let app = app("words", &hub);
    let seen = look(&app.state, REPO).unwrap();
    let about = seen["products"][0]["messages"][2]["about"].as_str().unwrap();
    assert!(seen["texts"]["de"][about].is_string(), "{seen}");
    assert_eq!(seen["texts"]["de"]["Water"], Value::Null, "what its device says comes with it");
    const LIMIT: &str = "Highest brightness";
    let words = |state: &AppState| super::texts(state, "de");
    assert_eq!(words(&app.state), json!({ "devices": {}, "packages": {} }), "only looked at");
    add(&app.state, seen["sha256"].as_str().unwrap()).unwrap();
    until("the device", || words(&app.state)["devices"]["Strip 2"].is_string());
    let now = words(&app.state);
    assert_eq!((&now["devices"][LIMIT], &now["packages"]["example"]["Water"]), (&json!("Höchste Helligkeit"), &json!("Wasser")));
    assert_eq!(now["devices"]["Strip 2"], "Streifen 2", "said with its number");
    assert_eq!(now["devices"]["Connections"], Value::Null, "what only its page says");

    // Another package's device says the same, in other words: neither counts among the
    // others, and each has its own on its own page.
    let mut files = candela_maker::folder::files(EXAMPLE.as_ref()).unwrap();
    files.insert("texts/de.json".into(), json!({ LIMIT: "Grenze", "Strip {n}": "Quatsch {n}" }).to_string().into_bytes());
    let second = package_of(files, &SecretKey::new().unwrap(), "1.0.0", None, |m| {
        (m["maker"], m["name"]) = (json!("second"), json!("Second"));
        m["products"][0]["usb"] = json!([{ "vid": "1209", "pid": "0077" }]);
    });
    look_at_file(&app.state, second).and_then(|v| add(&app.state, v["sha256"].as_str().unwrap())).unwrap();
    until("the second device", || words(&app.state)["devices"][LIMIT] == Value::Null);
    let both = words(&app.state);
    assert_eq!(both["packages"]["example"][LIMIT], "Höchste Helligkeit");
    assert_eq!(both["packages"]["second"][LIMIT], "Grenze");
    set_on(&app.state, "second", false).unwrap();
    until("the first alone", || words(&app.state)["devices"] == now["devices"]);
    // A reading of another program with that name keeps it.
    let limit = SensorReading::new("hwinfo/lamp/limit", "Lamp", SensorKind::Load, LIMIT, 30.0);
    lock(&app.state.sensors).entries.insert(limit.id.clone(), (crate::state::SensorEntry::new(limit), 0));
    assert_eq!(words(&app.state)["devices"][LIMIT], Value::Null);
    set_on(&app.state, "example", false).unwrap();
    assert_eq!(words(&app.state)["packages"]["example"], Value::Null, "off");
}

#[test]
fn versions_wait_are_skipped_and_go_back() {
    let (hub, key) = (GitHub::new(), SecretKey::new().unwrap());
    hub.publish(REPO, "1.0.0", plain(&key, "1.0.0"));
    let app = app("versions", &hub);
    let state = &app.state;
    add_example(&app);
    hub.publish(REPO, "1.1.0", plain(&key, "1.1.0"));
    check(state, "example").unwrap();
    assert_eq!(example(&app)["available"]["version"], json!("1.1.0"));
    for (what, kind) in [(Decide::Later, json!("later")), (Decide::Skip, json!("skip")), (Decide::Offer, Value::Null)] {
        decide(state, "example", "1.1.0", what).unwrap();
        assert_eq!(example(&app)["choice"]["kind"], kind);
        let waiting: &[&str] = if kind.is_null() { &["Example Lighting 1.1.0"] } else { &[] };
        assert_eq!(state.makers.waiting(), waiting);
    }
    assert!(decide(state, "example", "1.0.0", Decide::Skip).is_err());

    install(state, "example", "1.1.0", false).unwrap();
    let v = example(&app);
    assert_eq!((&v["version"], &v["previous"], &v["available"]), (&json!("1.1.0"), &json!("1.0.0"), &Value::Null));
    let all = versions(state, "example").unwrap();
    assert_eq!(all.iter().map(|v| v["version"].as_str().unwrap()).collect::<Vec<_>>(), ["1.1.0", "1.0.0"]);
    assert_eq!((&all[0]["installed"], &all[1]["older"]), (&json!(true), &json!(true)));

    // Back, without a download, and it stays there.
    let files = lock(&hub.asked).iter().filter(|(l, _)| l.contains("/files/")).count();
    install(state, "example", "1.0.0", false).unwrap();
    assert_eq!(lock(&hub.asked).iter().filter(|(l, _)| l.contains("/files/")).count(), files);
    let v = example(&app);
    assert_eq!((&v["version"], &v["went_back_from"], &v["choice"]["kind"]), (&json!("1.0.0"), &json!("1.1.0"), &json!("went_back")));
    lock(&state.config).updates.auto_install = true;
    daily(state);
    assert_eq!(example(&app)["version"], json!("1.0.0"));
    // The next one is offered, and not installed by itself either.
    hub.publish(REPO, "1.2.0", plain(&key, "1.2.0"));
    daily(state);
    let v = example(&app);
    assert_eq!((&v["version"], &v["available"]["version"], &v["choice"]), (&json!("1.0.0"), &json!("1.2.0"), &Value::Null));
    install(state, "example", "1.2.0", false).unwrap();
    assert_eq!(example(&app)["went_back_from"], Value::Null);
    assert!(install(state, "example", "3.0.0", false).unwrap_err().contains("no version 3.0.0"));
    // Only the installed one and the one before are kept.
    let kept = std::fs::read_dir(&state.makers.dir).unwrap().flatten().map(|e| e.file_name().into_string().unwrap());
    let mut kept: Vec<String> = kept.filter(|n| n.ends_with(package::EXTENSION)).collect();
    kept.sort();
    assert_eq!(kept, ["example-1.0.0.candela-maker", "example-1.2.0.candela-maker"]);
}

#[test]
fn a_newer_version_comes_by_itself_unless_it_may_do_more() {
    let (hub, key) = (GitHub::new(), SecretKey::new().unwrap());
    hub.publish(REPO, "1.0.0", plain(&key, "1.0.0"));
    let app = app("auto", &hub);
    add_example(&app);
    hub.publish(REPO, "1.1.0", plain(&key, "1.1.0"));
    lock(&app.state.config).updates.auto_install = false;
    daily(&app.state);
    assert_eq!(example(&app)["version"], json!("1.0.0"), "the user installs updates");
    lock(&app.state.config).updates.auto_install = true;
    daily(&app.state);
    assert_eq!(example(&app)["version"], json!("1.1.0"));

    // Another message, or a device more: the user looks at it first.
    let more = |m: &mut Value| {
        let message = json!({ "report": "output", "starts": "00 B0", "length": 65 });
        m["products"][0]["messages"].as_array_mut().unwrap().push(message);
    };
    hub.publish(REPO, "1.2.0", package(&key, "1.2.0", None, more));
    daily(&app.state);
    let v = example(&app);
    assert_eq!((&v["version"], &v["available"]["version"]), (&json!("1.1.0"), &json!("1.2.0")));
    let what = json!([{ "kind": "message", "starts": "00 B0", "about": "" }]);
    assert_eq!(v["available"]["more"], what);
    assert_eq!(json!(install(&app.state, "example", "1.2.0", false).unwrap()), what);
    assert_eq!(example(&app)["version"], json!("1.1.0"), "asked first");
    // When the installed one can't be read, nobody knows what is new: everything is.
    let there = std::mem::replace(&mut lock(&app.state.makers.kept).items.get_mut("example").unwrap().package, Err("no".into()));
    let all = json!(install(&app.state, "example", "1.2.0", false).unwrap());
    assert_eq!((&all, &example(&app)["version"]), (&json!([{ "kind": "product", "name": "Hub Pro" }]), &json!("1.1.0")));
    lock(&app.state.makers.kept).items.get_mut("example").unwrap().package = there;
    assert!(install(&app.state, "example", "1.2.0", true).unwrap().is_empty());
    assert_eq!(example(&app)["version"], json!("1.2.0"));
    // Nothing signs in anywhere.
    lock(&hub.asked).clear();
    daily(&app.state);
    let asked = lock(&hub.asked).clone();
    assert!(asked.iter().any(|(l, _)| l.contains("/makers-list")) && asked.iter().any(|(l, _)| l.contains(REPO)), "{asked:?}");
    assert!(asked.iter().all(|(_, t)| !t), "{asked:?}");
}

#[test]
fn only_the_first_key_counts() {
    let (hub, key, thief) = (GitHub::new(), SecretKey::new().unwrap(), SecretKey::new().unwrap());
    hub.publish(REPO, "1.0.0", plain(&key, "1.0.0"));
    let app = app("key", &hub);
    add_example(&app);
    lock(&app.state.config).updates.auto_install = true;
    hub.publish(REPO, "1.1.0", plain(&thief, "1.1.0"));
    daily(&app.state);
    let v = example(&app);
    assert_eq!(v["version"], json!("1.0.0"));
    assert!(v["error"].as_str().unwrap().contains("another key"), "{v}");
    assert!(install(&app.state, "example", "1.1.0", false).unwrap_err().contains("another key"));
    assert!(look(&app.state, REPO).unwrap_err().contains("another key"));
    assert!(look_at_file(&app.state, plain(&thief, "2.0.0")).is_err());
}

#[test]
fn the_public_list_vouches_for_a_key_and_can_stop_it() {
    let (hub, key, own, thief) =
        (GitHub::new(), SecretKey::new().unwrap(), SecretKey::new().unwrap(), SecretKey::new().unwrap());
    let app = app_with_list("list", &hub, Some(&own));
    let state = &app.state;
    // While there is no list, or it isn't signed with its key, nobody is verified.
    assert!(daily(state));
    hub.publish_list(list(&thief, &key, 9, |_| {}));
    assert!(!daily(state) && lock(&state.makers.kept).list.is_none());
    hub.publish_list(list(&own, &key, 5, |_| {}));
    assert!(daily(state));

    // Its device is plugged in, so it is offered.
    state.makers.set_plugged(vec![(0x1209, 2)]);
    assert_eq!(view(state)["listed"], json!([]));
    state.makers.set_plugged(vec![(0x1209, 1)]);
    assert_eq!(view(state)["listed"][0]["repository"], json!(REPO));

    // Somebody else under its name.
    hub.publish("thief/candela", "1.0.0", plain(&thief, "1.0.0"));
    assert!(look(state, "thief/candela").is_err());
    hub.publish(REPO, "1.0.0", plain(&key, "1.0.0"));
    add_example(&app);
    let v = example(&app);
    assert_eq!((&v["verified"], &v["fans_off"], &view(state)["listed"]), (&json!(true), &json!(false), &json!([])));
    assert_eq!(device(&app).unwrap().fan_channels.len(), 2, "its fans without experimental drivers");

    // An older list doesn't come back; a newer one can withdraw a version.
    hub.publish_list(list(&own, &key, 4, |e| e["stopped"] = json!("old")));
    daily(state);
    assert!(device(&app).is_some());
    hub.publish_list(list(&own, &key, 6, |e| e["blocked"] = json!({ "1.0.0": "it stops the pump" })));
    daily(state);
    assert!(device(&app).is_none());
    assert!(example(&app)["stopped"].as_str().unwrap().contains("it stops the pump"));
    assert!(versions(state, "example").unwrap()[0]["withdrawn"].as_str().unwrap().contains("it stops the pump"));
    hub.publish(REPO, "1.0.1", plain(&key, "1.0.1"));
    lock(&state.config).updates.auto_install = true;
    daily(state);
    assert_eq!((&example(&app)["version"], device(&app).is_some()), (&json!("1.0.1"), true), "the repaired one comes by itself");
    assert!(install(state, "example", "1.0.0", false).unwrap_err().contains("it stops the pump"));
}

#[test]
fn what_the_list_withdrew_isnt_installed_before_the_next_daily_look() {
    let (hub, key, own) = (GitHub::new(), SecretKey::new().unwrap(), SecretKey::new().unwrap());
    let app = app_with_list("withdrawn", &hub, Some(&own));
    let state = &app.state;
    let withdraw = |number, version: &str| {
        hub.publish_list(list(&own, &key, number, |e| e["blocked"] = json!({ version: "it stops the pump" })));
        lock(&state.makers.kept).list_at = None;
    };
    hub.publish(REPO, "1.0.0", plain(&key, "1.0.0"));
    withdraw(1, "1.0.0");
    assert!(look(state, REPO).unwrap_err().contains("it stops the pump"));
    assert!(look_at_file(state, plain(&key, "1.0.0")).unwrap_err().contains("it stops the pump"));
    withdraw(2, "1.1.0");
    add_example(&app);
    assert_eq!(example(&app)["verified"], json!(true));
    hub.publish(REPO, "1.1.0", plain(&key, "1.1.0"));
    assert!(install(state, "example", "1.1.0", true).unwrap_err().contains("it stops the pump"));
    // The one that runs, too.
    withdraw(3, "1.0.0");
    check(state, "example").unwrap();
    assert!(device(&app).is_none() && example(&app)["stopped"].is_string());

    // A list that was there and is gone isn't one that says nothing.
    lock(&hub.releases).retain(|r| r.tag != "makers-list");
    lock(&state.makers.kept).list_at = None;
    assert!(!daily(state));
    assert!(look_at_file(state, plain(&key, "1.0.1")).unwrap()["list_error"].is_string());

    // Without the list a file can still be looked at, and that is said.
    let alone = self::app("nolist", &GitHub { api: "http://127.0.0.1:9".into(), ..GitHub::default() });
    let seen = look_at_file(&alone.state, plain(&key, "1.0.0")).unwrap();
    assert!(seen["list_error"].is_string(), "{seen}");
}

#[test]
fn a_device_that_cools_waits_when_nobody_vouches_for_its_package() {
    let app = app("cools", &GitHub::new());
    let key = SecretKey::new().unwrap();
    // Its package says nothing of fans.
    let silent = |(vid, pid): (u16, u16)| {
        package(&key, "1.0.0", None, |m| {
            let p = &mut m["products"][0];
            p["usb"] = json!([{ "vid": format!("{vid:04x}"), "pid": format!("{pid:04x}") }]);
            p["messages"] = json!([{ "report": "output", "starts": "00", "length": 65 }]);
            for part in ["fans", "page"] {
                p.as_object_mut().unwrap().remove(part);
            }
        })
    };
    // A device with a pump that a package can take over.
    let (ids, bytes) = candela_drivers::supported_devices()
        .into_iter()
        .filter(|e| candela_drivers::descriptor(e.driver).is_some_and(|d| d.has(candela_drivers::Control::Pump)))
        .filter_map(|e| Some((e.vid, e.pid?)))
        .map(|ids| (ids, silent(ids)))
        .find(|(_, b)| Package::open(b).is_ok_and(|p| in_the_way(&p.manifest, &[]).is_ok()))
        .unwrap();
    let seen = look_at_file(&app.state, bytes).unwrap();
    assert_eq!((&seen["products"][0]["waits"], &seen["products"][0]["replaces"]), (&json!(true), &json!(false)));
    add(&app.state, seen["sha256"].as_str().unwrap()).unwrap();
    let makers = &app.state.makers;
    assert!(!found::takes(&makers.in_use(false), ids) && found::takes(&makers.in_use(true), ids));
    assert!(app.state.devices.snapshot().iter().all(|d| d.info.driver != "maker_example"));
    lock(&app.state.config).experimental_drivers = true;
    let p = &example(&app)["products"][0];
    assert_eq!((&p["waits"], &p["replaces"]), (&json!(false), &json!(true)));
}

#[test]
fn a_version_that_keeps_crashing_makes_room_for_the_one_before() {
    let (hub, key) = (GitHub::new(), SecretKey::new().unwrap());
    hub.publish(REPO, "1.0.0", plain(&key, "1.0.0"));
    let app = app("faults", &hub);
    let state = &app.state;
    lock(&state.config).updates.auto_install = true;
    add_example(&app);
    hub.publish(REPO, "1.1.0", package(&key, "1.1.0", Some(FRAGILE), |_| {}));
    daily(state);
    assert_eq!(example(&app)["version"], json!("1.1.0"));
    go_back_from_faults(state);
    assert_eq!(example(&app)["version"], json!("1.1.0"), "nothing happened yet");
    until("the module gave up", || {
        state.devices.post_color(DEVICE, Rgb { r: 9, g: 9, b: 9 });
        lock(&state.makers.kept).items["example"].gave_up.load(Ordering::SeqCst)
    });
    go_back_from_faults(state);
    let v = example(&app);
    assert_eq!((&v["version"], &v["gave_up"], &v["went_back_from"]), (&json!("1.0.0"), &json!("1.1.0"), &Value::Null));
    until("the older one runs", || device(&app).is_some_and(|d| d.zones.len() == 2 && d.status.state == WorkerState::Running));
    daily(state);
    assert_eq!(example(&app)["version"], json!("1.0.0"), "not again by itself");
    // The next one is tried.
    hub.publish(REPO, "1.1.1", plain(&key, "1.1.1"));
    daily(state);
    assert_eq!(example(&app)["version"], json!("1.1.1"));
}

#[tokio::test(flavor = "multi_thread")]
async fn only_this_pc_adds_packages() {
    let (hub, key) = (GitHub::new(), SecretKey::new().unwrap());
    hub.publish(REPO, "1.0.0", plain(&key, "1.0.0"));
    let app = app("api", &hub);
    let look = json!({ "repository": REPO });
    let (status, seen) = app.call("POST", "/api/makers/look", Some(look.clone()), &[]).await;
    assert_eq!(status, StatusCode::OK, "{seen}");
    let add = json!({ "sha256": seen["sha256"] });
    for (method, uri, body) in [
        ("POST", "/api/makers/look", Some(look)),
        ("POST", "/api/makers", Some(add.clone())),
        ("PUT", "/api/makers/example", Some(json!({ "on": false }))),
        ("DELETE", "/api/makers/example", None),
        ("GET", "/api/makers/example/versions", None),
        ("POST", "/api/makers/example/check", None),
        ("POST", "/api/makers/example/install", Some(json!({ "version": "1.0.0" }))),
        ("POST", "/api/makers/example/choice", Some(json!({ "version": "1.0.0", "choice": "skip" }))),
        ("POST", "/api/makers/look_at_file", Some(json!({}))),
    ] {
        let (status, v) = app.lan_call(method, uri, body).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{method} {uri}: {v}");
    }
    let (status, v) = app.call("POST", "/api/makers", Some(add), &[]).await;
    assert_eq!((status, &v["id"], &v["makers"][0]["name"]), (StatusCode::OK, &json!("example"), &json!("Example Lighting")));
    let (status, v) = app.lan_call("GET", "/api/makers", None).await;
    assert_eq!((status, &v["makers"][0]["on"]), (StatusCode::OK, &json!(true)));
    let (_, v) = app.call("PUT", "/api/makers/example", Some(json!({ "on": false })), &[]).await;
    assert_eq!(v["makers"][0]["on"], json!(false));
    let (_, v) = app.call("GET", "/api/makers/example/versions", None, &[]).await;
    assert_eq!(v["versions"][0]["version"], json!("1.0.0"));
    let (status, _) = app.call("POST", "/api/makers/other/check", None, &[]).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (_, v) = app.call("DELETE", "/api/makers/example", None, &[]).await;
    assert_eq!(v["makers"], json!([]));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_packages_screen_is_one_of_candelas_screens() {
    let app = app("screen", &GitHub::new());
    let state = &app.state;
    let seen = look_at_file(state, with_screen(&SecretKey::new().unwrap(), |_| {})).unwrap();
    // Raw USB: only with someone's word for it, or with experimental drivers on.
    assert_eq!(seen["products"][0]["waits"], json!(true));
    add(state, seen["sha256"].as_str().unwrap()).unwrap();
    let id = format!("{DEVICE}:front");
    let shown = || state.lcds.snapshot().into_iter().find(|l| l.id == id);
    assert!(shown().is_none());
    lock(&state.config).experimental_drivers = true;
    state.rescan();
    until("it shows a dashboard", || shown().is_some_and(|l| l.status.state == LcdState::Running));
    let (_, v) = app.call("GET", &format!("/api/lcds/{id}"), None, &[]).await;
    assert_eq!((&v["info"]["name"], &v["source"]), (&json!("Hub Pro Front"), &json!("maker")), "{v}");
    assert_eq!((&v["info"]["width"], &v["info"]["height"], &v["capabilities"]["live"]["max_fps"]), (&json!(32), &json!(16), &json!(10.0)));
    assert_eq!(state.screen_devices()[&id].0, DEVICE, "the screen of that device");
    // It comes and goes with its package, and keeps running through a search.
    state.rescan();
    assert!(shown().is_some_and(|l| l.status.state == LcdState::Running));
    set_on(state, "example", false).unwrap();
    until("it is gone", || shown().is_none());
    set_on(state, "example", true).unwrap();
    until("it is back", || shown().is_some_and(|l| l.status.state == LcdState::Running));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_devices_own_page_shows_and_changes_what_its_package_says() {
    let (hub, key) = (GitHub::new(), SecretKey::new().unwrap());
    hub.publish(REPO, "1.0.0", plain(&key, "1.0.0"));
    let app = app("page", &hub);
    lock(&app.state.config).experimental_drivers = true;
    add_example(&app);
    until("its device runs", || device(&app).is_some_and(|d| d.status.state == WorkerState::Running));

    // Its page, with the package's pictures by their addresses.
    let v = app.device(DEVICE).await;
    let page = &v["page"];
    assert_eq!(page["sections"][0]["items"][0], json!({ "show": "reading", "of": "water", "as": "graph" }));
    let photo = page["picture"].as_str().unwrap();
    assert!(photo.starts_with("/api/makers/example/files/pictures/hub_pro.webp?v="), "{photo}");
    let (status, _) = app.call("GET", photo, None, &[]).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = app.call("GET", "/api/makers/example/files/maker.json", None, &[]).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "pictures only");
    let (_, texts) = app.call("GET", "/api/makers/texts/de", None, &[]).await;
    assert!(texts["packages"]["example"]["Fill the loop"].is_string(), "{texts}");

    let base = format!("/api/devices/{DEVICE}/page");
    crate::fans::tick(&app.state);
    let (_, read) = app.call("GET", &base, None, &[]).await;
    assert_eq!(read["readings"]["water"]["unit"], json!("°C"), "{read}");
    let area = format!("{base}/areas/power");
    let (status, drawn) = app.lan_call("GET", &area, None).await;
    assert_eq!(status, StatusCode::OK, "{drawn}");
    assert!(!drawn["shapes"].as_array().unwrap().is_empty());
    let (status, _) = app.call("GET", &format!("{base}/areas/other"), None, &[]).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // A drag sets its limit, which is saved; other computers only look.
    let touch = |what: &str, x: f32| Some(json!({ "what": what, "x": x, "y": 20 }));
    assert_eq!(app.lan_call("POST", &area, touch("up", 160.0)).await.0, StatusCode::FORBIDDEN);
    let press = format!("{base}/press");
    assert_eq!(app.lan_call("POST", &press, Some(json!({ "button": "fill" }))).await.0, StatusCode::FORBIDDEN);
    app.call("POST", &area, touch("down", 250.0), &[]).await;
    let (status, v) = app.call("POST", &area, touch("up", 160.0), &[]).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let option = v["options"].as_array().unwrap().iter().find(|o| o["key"] == "brightness").unwrap();
    assert_eq!(option["value"].as_f64(), Some(50.0));
    let saved = lock(&app.state.config).device(DEVICE).options.get("brightness").cloned();
    assert_eq!(saved.and_then(|v| v.as_f64()), Some(50.0));
    assert_eq!(app.call("POST", &press, Some(json!({ "button": "fill" })), &[]).await.0, StatusCode::OK);
    let (status, v) = app.call("POST", &press, Some(json!({ "button": "other" })), &[]).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{v}");
}

/// The example with its list of firmware, looked at just now. Experimental drivers are on.
fn with_firmware(app: &TestApp, hub: &GitHub, key: &SecretKey, versions: &Value, file: &[u8]) {
    lock(&app.state.config).experimental_drivers = true;
    hub.publish(REPO, "1.1.0", plain(key, "1.1.0"));
    hub.publish_firmware(key, 1, versions, file);
    add_example(app);
    until("its device runs", || device(app).is_some_and(|d| d.info.firmware.is_some()));
}

fn versions_of(file: &[u8]) -> Value {
    json!([
        { "version": "1.4.0", "date": "2026-12-20", "kind": "recommended", "notes": "Quieter.", "from": "1.2.0",
          "file": { "name": "hub.bin", "size": file.len(), "sha256": candela_maker::firmware::hash(file) } },
        { "version": "1.3.0", "date": "2026-10-02" },
        { "version": "1.2.0", "date": "2026-09-01", "withdrawn": "It forgets its colours." }
    ])
}

fn new_firmware(app: &TestApp) -> Value {
    firmware::view(&app.state)["devices"][DEVICE].clone()
}

#[test]
fn new_firmware_is_offered_waits_and_is_skipped() {
    let (hub, key) = (GitHub::new(), SecretKey::new().unwrap());
    let app = app("firmware", &hub);
    let state = &app.state;
    with_firmware(&app, &hub, &key, &versions_of(b"abc"), b"abc");
    let v = new_firmware(&app);
    assert_eq!((&v["installed"], &v["newest"], &v["newer"]), (&json!("1.3.0"), &json!("1.4.0"), &json!(true)), "{v}");
    let cannot: Vec<&Value> = v["versions"].as_array().unwrap().iter().map(|f| &f["cannot"]).collect();
    // (1.3.0 is the installed one and has no file.)
    assert_eq!(cannot, [&Value::Null, &json!("elsewhere"), &json!("elsewhere")]);
    let older: Vec<&Value> = v["versions"].as_array().unwrap().iter().map(|f| &f["older"]).collect();
    assert_eq!(older, [&json!(false), &json!(false), &json!(true)], "only 1.2.0 is a step back");
    lock(&state.config).experimental_drivers = false;
    assert_eq!(new_firmware(&app)["versions"][0]["cannot"], "experimental", "nobody vouches for the package");
    lock(&state.config).experimental_drivers = true;

    let decide = |version, what| firmware::decide(state, "example", "hub_pro", version, what);
    for (what, kind) in [(Decide::Later, json!("later")), (Decide::Skip, json!("skip")), (Decide::Offer, Value::Null)] {
        decide("1.4", what).unwrap();
        assert_eq!(new_firmware(&app)["choice"]["kind"], kind);
        assert_eq!(firmware::waiting(state).is_empty(), !kind.is_null());
    }
    assert_eq!(firmware::waiting(state), ["Hub Pro 1.4.0"]);
    assert!(decide("1.9", Decide::Skip).is_err());

    // An older list never takes the place of a newer one, and one with another key neither.
    hub.publish_firmware(&key, 1, &json!([]), b"");
    firmware::look(state, "example").unwrap();
    hub.publish_firmware(&SecretKey::new().unwrap(), 9, &json!([]), b"");
    assert!(firmware::look(state, "example").unwrap_err().contains("another key"));
    assert_eq!(new_firmware(&app)["newest"], "1.4.0");
    assert_eq!(Makers::load(&state.config_path).kept.lock().unwrap().items["example"].firmware.as_ref().unwrap().number, 1);

    // One that matters is told of once, and the user's choice ends that.
    assert_eq!(firmware::notices(state), Vec::<Value>::new());
    let mut urgent = versions_of(b"abc");
    urgent[0]["kind"] = json!("security");
    hub.publish_firmware(&key, 2, &urgent, b"abc");
    firmware::look(state, "example").unwrap();
    firmware::settle(state);
    firmware::settle(state);
    let told = firmware::notices(state);
    assert_eq!((told.len(), &told[0]["name"]), (1, &json!("New firmware: Hub Pro")), "{told:?}");
    assert_eq!(told[0]["text"], "Version 1.4.0 closes a security hole.");
    decide("1.4.0", Decide::Skip).unwrap();
    assert!(firmware::notices(state).is_empty() && firmware::waiting(state).is_empty());

    let kept = state.makers.dir.join("example.candela-firmware");
    assert!(kept.exists());
    remove(state, "example").unwrap();
    assert!(!kept.exists());
}

#[test]
fn firmware_is_installed_while_nothing_else_touches_the_package() {
    let (hub, key) = (GitHub::new(), SecretKey::new().unwrap());
    let app = app("install-firmware", &hub);
    let state = &app.state;
    let file = std::fs::read(format!("{EXAMPLE}/firmware/hub_pro-1.4.0.bin")).unwrap();
    with_firmware(&app, &hub, &key, &versions_of(&file), &file);
    let install = |version| firmware::install(state, "example", "hub_pro", version);
    let job = || firmware::view(state)["job"].clone();
    assert!(install("1.3.0").unwrap_err().contains("can't install"));
    assert!(install("1.2.0").unwrap_err().contains("withdrew"));
    assert!(install("1.9").unwrap_err().contains("no version 1.9"));
    lock(&state.config).experimental_drivers = false;
    assert!(install("1.4.0").unwrap_err().contains("can't install"));
    lock(&state.config).experimental_drivers = true;

    install("1.4.0").unwrap();
    until("it is done", || job()["state"] != "running");
    assert_eq!((&job()["state"], &job()["percent"]), (&json!("done"), &json!(100)), "{}", job());
    assert!(!state.flash_busy());

    // The manufacturer's release holds another file than its list says.
    hub.publish_firmware(&key, 2, &versions_of(&file), b"something else");
    firmware::look(state, "example").unwrap();
    install("1.4.0").unwrap();
    until("it failed", || job()["state"] != "running");
    assert!(job()["error"].as_str().unwrap().contains("signed for"), "{}", job());
    assert_eq!(firmware::view(state)["interrupted"], json!([]), "nothing went to the device");
}

#[test]
fn an_update_holds_its_package_and_its_device() {
    let (hub, key) = (GitHub::new(), SecretKey::new().unwrap());
    let app = app("hold-firmware", &hub);
    let state = &app.state;
    with_firmware(&app, &hub, &key, &versions_of(b"abc"), b"abc");
    state.makers.updates.pretend("example", "hub_pro");
    assert!(state.flash_busy() && !crate::update::quiet_enough(state));
    assert!(state.close_for_update(DEVICE));
    // No search for devices opens it, and it stays in the list.
    state.rescan();
    let d = device(&app).unwrap();
    assert_ne!(d.status.state, WorkerState::Running);
    for refused in [set_on(state, "example", false), remove(state, "example"), firmware::install(state, "example", "hub_pro", "1.4.0")] {
        assert!(refused.unwrap_err().contains("new firmware now"));
    }
    state.makers.updates.pretend_done();
    state.rescan();
    until("it runs again", || device(&app).is_some_and(|d| d.status.state == WorkerState::Running));
}

/// The whole example is on raw USB too, which only a verified package drives, or any with
/// experimental drivers on.
#[test]
fn a_device_in_its_update_stays_taken_when_experimental_drivers_are_switched_off() {
    let files = candela_maker::folder::files(EXAMPLE.as_ref()).unwrap();
    let m = Manifest::parse(&files["maker.json"]).unwrap();
    let sealed = SecretKey::new().unwrap().seal(&package::pack(&files).unwrap(), &package::comment(&m)).unwrap();
    let ids = (m.products[0].usb[0].vid, m.products[0].usb[0].pid);
    let mut one = InUse {
        package: Arc::new(Package::open(&sealed).unwrap()),
        fans: true,
        gave_up: Arc::default(),
        screens: Arc::default(),
        updating: None,
    };
    assert!(found::takes(std::slice::from_ref(&one), ids));
    one.fans = false;
    assert!(!found::takes(std::slice::from_ref(&one), ids), "Candela's own driver may have it");
    one.updating = Some("hub_pro".into());
    assert!(found::takes(std::slice::from_ref(&one), ids), "in the middle of its update");
}

#[test]
fn an_update_that_was_cut_off_is_known_after_the_next_start() {
    let (hub, key) = (GitHub::new(), SecretKey::new().unwrap());
    let app = app("cut-firmware", &hub);
    let state = &app.state;
    with_firmware(&app, &hub, &key, &versions_of(b"abc"), b"abc");
    // Two of them: this device's, and one of a product that isn't plugged in.
    let note = |product: &str| {
        let note = json!({ "maker": "example", "product": product, "name": "Hub Pro", "to": "1.4.0", "installed": "1.3.0", "at": 1 });
        let path = state.makers.dir.join(format!("firmware-update-example-{product}.json"));
        std::fs::write(&path, note.to_string()).unwrap();
        path
    };
    let (here, away) = (note("hub_pro"), note("hub_mini"));
    std::fs::write(state.makers.dir.join("firmware-update-example-other.json"), std::fs::read(&here).unwrap()).unwrap();
    state.makers.updates.load_again(&state.makers.dir);
    let open = || firmware::view(state)["interrupted"].as_array().unwrap().clone();
    assert_eq!(open().len(), 2, "a note under another's name is none");
    assert!(firmware::is_open(state));
    let mine = open().into_iter().find(|b| b["product"] == "hub_pro").unwrap();
    assert_eq!(mine["to"], "1.4.0");
    // The version was withdrawn meanwhile: it goes on with another one that fits.
    let mut other = versions_of(b"abc");
    other[0]["withdrawn"] = json!("The pump stops.");
    other[1]["file"] = other[0]["file"].clone();
    hub.publish_firmware(&key, 2, &other, b"abc");
    firmware::look(state, "example").unwrap();
    let mine = open().into_iter().find(|b| b["product"] == "hub_pro").unwrap();
    assert_eq!(mine["to"], "1.3.0");
    // The device is back as usual: its update isn't open any more. The other one's is.
    firmware::settle(state);
    assert_eq!((open().len(), here.exists(), away.exists()), (1, false, true));
    remove(state, "example").unwrap();
    assert!(open().is_empty() && !away.exists());
}

#[test]
fn a_cut_off_update_of_a_device_that_is_gone_can_be_forgotten() {
    let (hub, key) = (GitHub::new(), SecretKey::new().unwrap());
    let app = app("forget-firmware", &hub);
    let state = &app.state;
    with_firmware(&app, &hub, &key, &versions_of(b"abc"), b"abc");
    let dir = &state.makers.dir;
    let note = json!({ "maker": "example", "product": "hub_mini", "name": "Hub Mini", "to": "1.4.0", "at": 1 });
    let (path, file) = (dir.join("firmware-update-example-hub_mini.json"), dir.join("firmware-update-example-hub_mini.bin"));
    std::fs::write(&path, note.to_string()).unwrap();
    std::fs::write(&file, b"abc").unwrap();
    state.makers.updates.load_again(dir);
    let open = || firmware::view(state)["interrupted"].as_array().unwrap().len();
    assert_eq!(open(), 1);
    // Not while it is being updated.
    state.makers.updates.pretend("example", "hub_mini");
    assert!(firmware::forget_cut_off(state, "example", "hub_mini").unwrap_err().contains("runs now"));
    state.makers.updates.pretend_done();
    assert!(firmware::forget_cut_off(state, "example", "hub_pro").is_err(), "nothing of that one was cut off");
    firmware::forget_cut_off(state, "example", "hub_mini").unwrap();
    assert_eq!((open(), path.exists(), file.exists()), (0, false, false));
    state.makers.updates.load_again(dir);
    assert_eq!(open(), 0, "nor after the next start");
}

#[test]
fn an_entry_that_cant_be_read_loses_neither_the_others_nor_their_packages() {
    let (hub, key) = (GitHub::new(), SecretKey::new().unwrap());
    hub.publish(REPO, "1.0.0", plain(&key, "1.0.0"));
    let app = app("bad-entry", &hub);
    add_example(&app);
    let (config, dir) = (app.state.config_path.clone(), app.state.makers.dir.clone());
    let store = dir.join(FILE);
    let mut kept: Value = serde_json::from_slice(&std::fs::read(&store).unwrap()).unwrap();
    kept["makers"].as_array_mut().unwrap().push(json!({ "maker": "other", "name": "Other", "on": "maybe" }));
    std::fs::write(&store, serde_json::to_vec(&kept).unwrap()).unwrap();
    let other = dir.join(format!("other-1.0.0{}", package::EXTENSION));
    std::fs::write(&other, b"its package").unwrap();
    let asides = || std::fs::read_dir(&dir).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("makers.json.")).count();

    let makers = Makers::load(&config);
    assert_eq!(makers.in_use(false).len(), 1, "the readable entry stays");
    assert_eq!(asides(), 1, "the file is copied aside");
    makers.save(&lock(&makers.kept)).unwrap();
    makers.tidy(&lock(&makers.kept));
    assert!(other.exists(), "no package is deleted in that run");

    // A file that can't be read at all is copied aside too.
    std::fs::write(&store, b"{ not json").unwrap();
    std::thread::sleep(Duration::from_millis(1100));
    let none = Makers::load(&config);
    assert!(none.in_use(true).is_empty() && none.unsure);
    assert_eq!(asides(), 2);
}

/// An entry that ended stops only what comes after it: a package installed by its last
/// day keeps its fans, one installed later doesn't, and one the list stops or blocks is
/// stopped all the same.
#[test]
fn an_entry_that_ended_keeps_what_was_installed_before_it() {
    let (own, key) = (SecretKey::new().unwrap(), SecretKey::new().unwrap());
    let package = Package::open(&plain(&key, "1.0.0")).unwrap();
    let (m, k) = (&package.manifest, package.key.as_str());
    let open = |change: fn(&mut Value)| MakersList::open(&list(&own, &key, 1, change), &own.public()).unwrap();
    let over = open(|e| e["until"] = json!("2026-01-31"));
    // 2026-01-31 23:59:59 and the next second.
    let (by, after) = (1_769_903_999, 1_769_904_000);
    assert_eq!(standing(Some(&over), m, k, Some(by)), Standing::Verified);
    assert_eq!(ended(Some(&over), m, k).as_deref(), Some("2026-01-31"), "for \"Verified until\"");
    assert_eq!(standing(Some(&over), m, k, Some(after)), Standing::Unknown, "installed after it");
    assert_eq!(standing(Some(&over), m, k, None), Standing::Unknown, "to be installed now");
    let stopped = open(|e| {
        e["until"] = json!("2026-01-31");
        e["stopped"] = json!("its key leaked");
    });
    assert!(matches!(standing(Some(&stopped), m, k, Some(by)), Standing::Refused(_)));
    let blocked = open(|e| {
        e["until"] = json!("2026-01-31");
        e["blocked"] = json!({ "1.0.0": "it burns fans" });
    });
    assert!(matches!(standing(Some(&blocked), m, k, Some(by)), Standing::Refused(_)));
    // A running entry: no "Verified until".
    assert_eq!(ended(Some(&open(|_| {})), m, k), None);
}
