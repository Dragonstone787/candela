//! The whole setup over HTTP: export, the two steps of an import, and backups.

use super::{BAD, LAN, LOOPBACK, NOT_FOUND, OK, TestApp, peer};
use crate::state::lock;
use crate::web::router;
use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode};
use serde_json::{Value, json};
use std::sync::Arc;
use tower::ServiceExt;

/// Held by the tests that import or restore: the service does one at a time, and
/// refuses another meanwhile.
pub(super) static ONE_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Sends `body` as it is from `from` and returns the status, the headers and the
/// body's bytes.
pub(super) async fn bytes(app: &TestApp, from: [u8; 4], method: &str, uri: &str, body: Vec<u8>) -> (StatusCode, HeaderMap, Vec<u8>) {
    let mut req = Request::builder()
        .method(method)
        .uri(uri)
        .header("host", "127.0.0.1:7733")
        .header("content-type", "application/octet-stream")
        .body(Body::from(body))
        .unwrap();
    peer(&mut req, from);
    let resp = router(Arc::clone(&app.state)).oneshot(req).await.unwrap();
    let status = resp.status();
    let headers = resp.headers().clone();
    let body = axum::body::to_bytes(resp.into_body(), 1 << 28).await.unwrap().to_vec();
    (status, headers, body)
}

fn json_of(b: &[u8]) -> Value {
    serde_json::from_slice(b).unwrap_or(Value::Null)
}

pub(super) async fn export(app: &TestApp, uri: &str) -> Vec<u8> {
    let (status, headers, body) = bytes(app, LOOPBACK, "GET", uri, Vec::new()).await;
    assert_eq!(status, OK, "{}", String::from_utf8_lossy(&body));
    let disposition = headers["content-disposition"].to_str().unwrap();
    assert!(disposition.starts_with("attachment; filename=\"Candela-setup-20"), "{disposition}");
    assert!(disposition.ends_with(".candela-setup\""), "{disposition}");
    assert_eq!(headers["content-type"], "application/zip");
    body
}

#[tokio::test]
async fn the_whole_setup_goes_out_and_comes_back_part_by_part() {
    let _one = ONE_AT_A_TIME.lock().await;
    let app = TestApp::new("setup-http");
    let scene = json!({ "layers": [ { "name": "Warm", "effect": { "type": "solid", "color": "#ff8800" } } ] });
    assert_eq!(app.send("PUT", "/api/profiles/Night", scene).await.0, OK);
    lock(&app.state.config).mqtt.password = Some("mqtt-secret".into());
    let file = export(&app, "/api/setup/export").await;
    let with_secrets = export(&app, "/api/setup/export?secrets=true").await;

    // Read: what each part holds and what applying it would replace.
    let (status, _, body) = bytes(&app, LOOPBACK, "POST", "/api/setup/import/read", file.clone()).await;
    let read = json_of(&body);
    assert_eq!(status, OK, "{read}");
    assert_eq!((&read["kind"], &read["format"], &read["secrets"]), (&json!("candela-setup"), &json!(1), &json!(false)));
    assert_eq!(read["secrets_left_out"], json!(["the Home Assistant (MQTT) password"]));
    let parts: Vec<&str> = read["parts"].as_array().unwrap().iter().map(|p| p["id"].as_str().unwrap()).collect();
    assert_eq!(
        parts,
        ["profiles", "lighting", "devices", "fans", "sensors", "screens", "audio", "games", "gpu", "appearance", "osd", "connections", "settings"]
    );
    let profiles = &read["parts"][0];
    assert_eq!(profiles["same"], true, "{profiles}");
    assert!(profiles["holds"].to_string().contains("Night"), "{profiles}");
    assert_eq!(profiles["refused"], Value::Null);
    let (status, _, body) = bytes(&app, LOOPBACK, "POST", "/api/setup/import/read", with_secrets.clone()).await;
    assert_eq!((status, &json_of(&body)["secrets"]), (OK, &json!(true)));

    // Changed since; the file's profiles and lighting come back, nothing else.
    assert_eq!(app.call("DELETE", "/api/profiles/Night", None, &[]).await.0, OK);
    lock(&app.state.config).mqtt.password = Some("mine".into());
    lock(&app.state.config).fan_safety.gpu_critical = 85.0;
    let (status, _, body) = bytes(&app, LOOPBACK, "POST", "/api/setup/import?parts=profiles,lighting", file.clone()).await;
    let v = json_of(&body);
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["result"]["applied"], json!(["profiles", "lighting"]));
    let backup = v["result"]["backup"]["name"].as_str().unwrap().to_string();
    assert!(backup.ends_with("-before-import.candela-setup"), "{backup}");
    {
        let cfg = lock(&app.state.config);
        assert!(cfg.profiles.contains_key("Night"), "the profile came back");
        assert_eq!(cfg.mqtt.password.as_deref(), Some("mine"), "connections weren't ticked");
        assert_eq!(cfg.fan_safety.gpu_critical, 85.0, "fans weren't ticked");
    }
    let saved = crate::config::Config::load(&app.state.config_path).unwrap();
    assert!(saved.profiles.contains_key("Night"), "saved");

    // Without secrets in the file, applying Connections keeps this PC's.
    let (status, _, body) = bytes(&app, LOOPBACK, "POST", "/api/setup/import?parts=connections", file.clone()).await;
    assert_eq!(status, OK, "{}", json_of(&body));
    assert_eq!(lock(&app.state.config).mqtt.password.as_deref(), Some("mine"));

    // Refused: no parts, an unknown part, not a setup file.
    for uri in ["/api/setup/import", "/api/setup/import?parts=", "/api/setup/import?parts=nope"] {
        let (status, _, body) = bytes(&app, LOOPBACK, "POST", uri, file.clone()).await;
        assert_eq!(status, BAD, "{uri}: {}", json_of(&body));
    }
    let (status, _, body) = bytes(&app, LOOPBACK, "POST", "/api/setup/import/read", b"PK nope".to_vec()).await;
    assert_eq!(status, BAD, "{}", json_of(&body));

    // Backups: the one made before the import, one by hand, then each route.
    lock(&app.state.config).pairing_code = Some("OLDCODE0123456789ABC".into());
    let (status, v) = app.call("POST", "/api/setup/backups", None, &[]).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["backup"]["why"], "by_hand");
    let by_hand = v["backup"]["name"].as_str().unwrap().to_string();
    let list = app.get("/api/setup/backups").await;
    assert_eq!(list["keep"], 10);
    let names: Vec<&str> = list["backups"].as_array().unwrap().iter().map(|b| b["name"].as_str().unwrap()).collect();
    assert!(names.contains(&backup.as_str()) && names.contains(&by_hand.as_str()), "{list}");
    assert_eq!(list["backups"][0]["secrets"], true, "backups keep the secrets");
    let (status, headers, body) = bytes(&app, LOOPBACK, "GET", &format!("/api/setup/backups/{by_hand}"), Vec::new()).await;
    assert_eq!(status, OK);
    assert!(headers["content-disposition"].to_str().unwrap().contains(&by_hand));
    assert!(body.starts_with(b"PK"));
    let read = app.get(&format!("/api/setup/backups/{by_hand}/read")).await;
    assert_eq!((&read["why"], &read["secrets"]), (&json!("by_hand"), &json!(true)));

    assert_eq!(app.call("DELETE", "/api/profiles/Night", None, &[]).await.0, OK);
    let (status, v) = app
        .send("POST", &format!("/api/setup/backups/{by_hand}/restore"), json!({ "parts": ["profiles"] }))
        .await;
    assert_eq!(status, OK, "{v}");
    assert!(v["result"]["backup"]["name"].as_str().unwrap().ends_with("-before-restore.candela-setup"), "{v}");
    assert!(lock(&app.state.config).profiles.contains_key("Night"));
    // A backup of this PC brings its pairing code back: the live connections the
    // other code let in end, as with a new code. The same code ends none.
    let ended = || app.state.live_ends[0].load(std::sync::atomic::Ordering::SeqCst);
    let before = ended();
    for (code, ends) in [("OLDCODE0123456789ABC", 0), ("NEWCODE0123456789ABC", 1)] {
        lock(&app.state.config).pairing_code = Some(code.into());
        let (status, v) = app.send("POST", &format!("/api/setup/backups/{by_hand}/restore"), json!({ "parts": ["settings"] })).await;
        assert_eq!(status, OK, "{v}");
        assert_eq!(lock(&app.state.config).pairing_code.as_deref(), Some("OLDCODE0123456789ABC"));
        assert_eq!(ended() - before, ends, "{code}");
    }
    let (status, v) = app.send("POST", &format!("/api/setup/backups/{by_hand}/restore"), json!({ "parts": [] })).await;
    assert_eq!(status, BAD, "{v}");
    let (status, v) = app.send("POST", &format!("/api/setup/backups/{by_hand}/restore"), json!({ "parts": ["profiles"], "x": 1 })).await;
    assert!(status.is_client_error(), "{status} {v}");

    assert_eq!(app.call("DELETE", &format!("/api/setup/backups/{by_hand}"), None, &[]).await.0, OK);
    for uri in [format!("/api/setup/backups/{by_hand}"), "/api/setup/backups/..%2Fconfig.json".into(), "/api/setup/backups/config.json".into()] {
        assert_eq!(app.call("GET", &uri, None, &[]).await.0, NOT_FOUND, "{uri}");
        assert_eq!(app.call("DELETE", &uri, None, &[]).await.0, NOT_FOUND, "{uri}");
    }

    // Only this PC: not even a paired computer exports or reads a backup.
    // (The security tests ask each route from a paired computer.)
    for uri in ["/api/setup/export?secrets=true", "/api/setup/backups"] {
        assert_eq!(app.lan_call("GET", uri, None).await.0, StatusCode::FORBIDDEN, "{uri}");
    }
    let (status, _, _) = bytes(&app, LAN, "POST", "/api/setup/import?parts=profiles", file).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "not paired");
}

/// Fan settings and graphics cards' values from a file go on at once and nobody is asked
/// about each: those this PC didn't have count in full once they are kept here.
#[tokio::test]
async fn what_a_file_brings_counts_in_full_once_it_is_kept_here() {
    let _one = ONE_AT_A_TIME.lock().await;
    let app = TestApp::new("setup-unkept");
    let gpu = "nvml:GPU-of-a-test";
    let quiet = || -> crate::fans::FanConfig { serde_json::from_value(json!({ "mode": "fixed", "duty": 15, "response_s": 0 })).unwrap() };
    let empty = {
        let mut cfg = lock(&app.state.config);
        let empty = cfg.clone();
        cfg.fans.entry("virtual:hub".into()).or_default().insert("port1".into(), quiet());
        cfg.fan_safety.enabled = false;
        cfg.gpu.apply_at_start = true;
        cfg.gpu.saved.insert(gpu.into(), serde_json::from_value(json!({ "core_offset_mhz": 120 })).unwrap());
        empty
    };
    let file = export(&app, "/api/setup/export").await;
    let (_, v) = app.call("POST", "/api/setup/backups", None, &[]).await;
    let backup = v["backup"]["name"].as_str().unwrap().to_string();
    let parts_of = |read: &Value, key: &str| -> Vec<String> {
        let on = |p: &&Value| p[key] == true;
        read["parts"].as_array().unwrap().iter().filter(on).map(|p| p["id"].as_str().unwrap().to_string()).collect()
    };
    let nothing: [&str; 0] = [];

    // The same PC after Windows was installed again, with the owner's own file.
    *lock(&app.state.config) = empty.clone();
    let (_, _, body) = bytes(&app, LOOPBACK, "POST", "/api/setup/import/read", file.clone()).await;
    assert_eq!(parts_of(&json_of(&body), "unkept"), ["fans", "gpu"]);
    let import = "/api/setup/import?parts=lighting,fans,gpu";
    let (status, _, body) = bytes(&app, LOOPBACK, "POST", import, file.clone()).await;
    let r = &json_of(&body)["result"];
    assert_eq!((status, &r["unkept"], &r["later"]), (OK, &json!(["fans", "gpu"]), &json!([])), "{r}");
    assert_eq!(r["start_stays_off"], false);
    {
        let cfg = lock(&app.state.config);
        assert!(cfg.gpu.apply_at_start && cfg.gpu.saved.is_empty(), "on, with nothing to write yet");
        assert_eq!(cfg.gpu.presets[gpu][0].kept, Some(false));
    }
    lock(&app.state.signals).set("cpu.temp", 95.0);
    crate::fans::tick(&app.state);
    let port = |all: &Value| all["channels"].as_array().unwrap().iter().find(|c| c["device"] == "virtual:hub" && c["channel"] == "port1").unwrap().clone();
    let all = app.get("/api/fans").await;
    assert_eq!((&port(&all)["unkept"], &port(&all)["config"]["duty"], &all["safety"]["unkept"]), (&json!(true), &json!(15.0), &json!(true)));
    assert_eq!((&port(&all)["duty"], &all["safety"]["active"]), (&json!(100.0), &json!(true)), "{}", port(&all));

    // Kept, from this PC only. A request can't set the mark.
    let keep = "/api/fans/imported/keep";
    assert_eq!(app.lan_call("POST", keep, None).await.0, StatusCode::FORBIDDEN);
    assert_eq!(app.send("PUT", "/api/fans/virtual:hub/port1", json!({ "unkept": false })).await.0, BAD);
    assert_eq!(app.send("PUT", "/api/fans/safety", json!({ "unkept": false })).await.0, BAD);
    let (_, v) = app.send("PUT", "/api/fans/virtual:hub/port1", json!({ "duty": 20 })).await;
    assert_eq!((&v["unkept"], &v["duty"]), (&json!(true), &json!(100.0)), "a change of one value keeps nothing");
    let (status, v) = app.call("POST", keep, None, &[]).await;
    assert_eq!((status, &v["channels"], &v["safety"]), (OK, &json!(1), &json!(true)), "{v}");
    let all = app.get("/api/fans").await;
    assert_eq!((&port(&all)["unkept"], &port(&all)["duty"], &all["safety"]["unkept"]), (&json!(false), &json!(20.0), &Value::Null));

    // A restore of this PC's own backup asks for nothing again.
    *lock(&app.state.config) = empty;
    let read = app.get(&format!("/api/setup/backups/{backup}/read")).await;
    assert_eq!((parts_of(&read, "unkept"), parts_of(&read, "later")), (Vec::new(), vec!["gpu".to_string()]));
    let (_, v) = app.send("POST", &format!("/api/setup/backups/{backup}/restore"), json!({ "parts": ["fans", "gpu"] })).await;
    assert_eq!((&v["result"]["unkept"], &v["result"]["later"]), (&json!(nothing), &json!(["gpu"])), "{v}");
    assert!(lock(&app.state.config).gpu.saved.contains_key(gpu));
}

/// "Apply at start" that Candela switched off after crashes is only turned on by hand.
#[tokio::test]
async fn an_import_doesnt_undo_the_start_guard() {
    use crate::gpu::start_guard;
    let _one = ONE_AT_A_TIME.lock().await;
    let app = TestApp::new("setup-start-guard");
    lock(&app.state.config).gpu.apply_at_start = true;
    lock(&app.state.config).gpu.apply_after_sleep = true;
    let file = export(&app, "/api/setup/export").await;
    // The backup also has all of it set aside by an older Candela, to come back later.
    let aside = json!([{ "path": "/gpu", "value": { "apply_at_start": true }, "error": "x" }]);
    lock(&app.state.config).unreadable = serde_json::from_value(aside).unwrap();
    let (_, v) = app.call("POST", "/api/setup/backups", None, &[]).await;
    let backup = v["backup"]["name"].as_str().unwrap().to_string();
    start_guard::lock_out(&app.state, "the PC went down".into(), Vec::new());
    let is_off = || {
        let g = lock(&app.state.config).gpu.clone();
        !g.apply_at_start && !g.apply_after_sleep && start_guard::locked_out(&app.state)
    };
    let (_, _, body) = bytes(&app, LOOPBACK, "POST", "/api/setup/import?parts=gpu", file.clone()).await;
    let r = &json_of(&body)["result"];
    assert!(r["start_stays_off"] == true && is_off(), "{r}");
    let (_, v) = app.send("POST", &format!("/api/setup/backups/{backup}/restore"), json!({ "parts": ["gpu"] })).await;
    assert!(v["result"]["start_stays_off"] == true && is_off(), "{v}");
    assert!(lock(&app.state.config).unreadable.is_empty(), "nor does a later start");
    // Turned on again by hand: a file may from then on.
    let (status, v) = app.send("PUT", "/api/gpu", json!({ "apply_at_start": true })).await;
    assert_eq!(status, OK, "{v}");
    let (_, _, body) = bytes(&app, LOOPBACK, "POST", "/api/setup/import?parts=gpu", file).await;
    assert_eq!(json_of(&body)["result"]["start_stays_off"], false);
    assert!(lock(&app.state.config).gpu.apply_after_sleep);
}

/// A setup or backup of a Candela that still had its library: the files it had
/// installed come back as the user's own, and its record, readable or not, is
/// skipped without a word.
#[tokio::test]
async fn an_old_setup_with_library_records_comes_back() {
    let _one = ONE_AT_A_TIME.lock().await;
    use crate::setup::file;
    let app = TestApp::new("setup-old-library");
    let dir = app.state.config_path.parent().unwrap().to_path_buf();
    let new = file::open(export(&app, "/api/setup/export").await).unwrap();
    // What the library wrote: the layout it had for TL fans and the CS2 adapter,
    // with its fields, a device rule and a theme.
    let layout = component_file("lianli.tl_wireless");
    let adapter = json!({ "id": "cs2", "name": "Counter-Strike 2", "_vendor": "Valve", "_author": "Candela", "_version": 2,
        "type": "http_push", "process": "cs2.exe", "signals": [ { "name": "health", "path": "/player/state/health" } ] });
    // (Like the Aura LED controller: one like the UNI HUB SL-INF, whose driver runs
    // fans, is skipped now, see `setup::tests::a_device_rule_like_a_fan_hub_is_skipped`.)
    let rule = json!({ "format": "candela.device/1", "id": "test.aura_rev7", "name": "Aura LED controller (rev. 7)", "vendor": "ASUS",
        "usb": { "vid": "0cf2", "pid": "a1f7" }, "like": { "vid": "0b05", "pid": "19af" } });
    let theme = json!({ "name": "Tiny Sea", "type": "light", "colors": { "editor.background": "#eeeeffff" } });
    let files = [
        ("components/lianli.tl_wireless.json", layout),
        ("adapters/cs2.json", adapter),
        ("devices/test.aura_rev7.json", rule),
        ("themes/tiny-sea.json", theme),
    ];
    let mut installed = serde_json::Map::new();
    for (kind, id, i) in [("component", "lianli.tl_wireless", 0), ("adapter", "cs2", 1), ("device", "test.aura_rev7", 2), ("theme", "tiny-sea", 3)] {
        let sha = file::sha256_hex(files[i].1.to_string().as_bytes());
        installed.insert(kind.into(), json!({ id: { "sha256": sha, "version": 1, "path": files[i].0, "name": id } }));
    }
    let records = json!({ "format": "candela.library.installed/1", "installed": installed }).to_string();
    for (name, library) in [("a record", records.as_str()), ("a damaged record", "{ nope")] {
        let mut contents: Vec<(String, Vec<u8>)> = new.files.clone().into_iter().collect();
        contents.extend(files.iter().map(|(n, v)| (n.to_string(), v.to_string().into_bytes())));
        contents.push((file::LIBRARY.into(), library.as_bytes().to_vec()));
        let mut manifest = new.manifest.clone();
        manifest.files = contents
            .iter()
            .map(|(n, b)| file::FileEntry { name: n.clone(), bytes: b.len() as u64, sha256: file::sha256_hex(b) })
            .collect();
        let old = file::zip(&manifest, &contents).unwrap();
        let (status, _, body) = bytes(&app, LOOPBACK, "POST", "/api/setup/import/read", old.clone()).await;
        assert_eq!(status, OK, "{name}: {}", json_of(&body));
        // The same file as a backup of this PC, restored.
        let backup = crate::setup::backups::write(&crate::setup::backups::dir(&app.state), old, &manifest).unwrap().name;
        let parts = json!({ "parts": ["devices", "games", "appearance"] });
        let (status, v) = app.send("POST", &format!("/api/setup/backups/{backup}/restore"), parts).await;
        assert_eq!(status, OK, "{name}: {v}");
        assert_eq!(v["result"]["applied"], json!(["devices", "games", "appearance"]), "{name}: {v}");
        assert!(!v.to_string().contains("library"), "{name}: {v}");
        for (n, content) in &files {
            assert_eq!(std::fs::read_to_string(dir.join(n)).unwrap(), content.to_string(), "{name}: {n}");
        }
        assert!(!dir.join(file::LIBRARY).exists(), "{name}: the record isn't written");
        let (set, notes) = crate::components::load(&dir.join("components"));
        assert!(notes.is_empty(), "{name}: {notes:?}");
        assert_eq!(set.get("lianli.tl_wireless").unwrap().source, candela_core::products::component::ComponentSource::User);
        for (n, _) in &files {
            std::fs::remove_file(dir.join(n)).unwrap();
        }
    }
    // The components in use are every test's.
    crate::components::reload(&app.state);
}

/// A component file with the id `id`, as the library had them.
fn component_file(id: &str) -> Value {
    json!({ "format": "candela.component/1", "id": id, "name": "UNI FAN TL Wireless", "vendor": "Lian Li", "size_mm": [120, 120],
        "groups": [ { "name": "Ring", "shape": "ring", "count": 26, "center": [60, 60], "radius": 50 } ], "fits": ["lianli_wireless:28"] })
}

#[tokio::test]
async fn a_file_larger_than_the_limit_is_refused_before_it_is_read() {
    let app = TestApp::new("setup-huge");
    let huge = vec![0u8; crate::setup::file::MAX_FILE + (2 << 20)];
    let (status, _, _) = bytes(&app, LOOPBACK, "POST", "/api/setup/import/read", huge).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
}

#[tokio::test]
async fn on_screen_display_groups_in_groups_go_out_and_come_back_as_they_were() {
    let _one = ONE_AT_A_TIME.lock().await;
    let app = TestApp::new("setup-osd-sub-groups");
    // A main group with two sub-groups, one following its look, one with its own; their layers.
    let osd = json!({
        "groups": [
            { "id": "left", "name": "Left", "gap": 10, "plates": "each", "background": { "plate": true, "padding": 6 } },
            { "id": "perf", "name": "Performance", "parent": "left" },
            { "id": "g1", "name": "Game 1", "parent": "left", "when": "only", "programs": ["acc.exe"],
              "arrange_from": "own", "gap": 2, "background_from": "own", "background": { "plate": false } },
        ],
        "layers": [
            { "id": "fps", "group": "perf", "background_from": "group" },
            { "id": "laps", "group": "g1" },
            { "id": "clock", "group": "left", "background_from": "group" },
        ],
    });
    let (status, v) = app.send("PUT", "/api/osd", osd).await;
    assert_eq!(status, OK, "{v}");
    let before = lock(&app.state.config).osd.clone();
    let file = export(&app, "/api/setup/export").await;
    // Changed since: no groups.
    let (status, v) = app.send("PUT", "/api/osd", json!({ "groups": [], "layers": [] })).await;
    assert_eq!(status, OK, "{v}");
    let (status, _, body) = bytes(&app, LOOPBACK, "POST", "/api/setup/import?parts=osd", file).await;
    assert_eq!(status, OK, "{}", json_of(&body));
    let after = lock(&app.state.config).osd.clone();
    assert_eq!(after, before);
    assert_eq!(after.groups[1].parent, "left");
    assert_eq!(after.groups[2].gap, 2.0);
    assert_eq!(after.layers[0].background_from, crate::osd::Follow::Group);
    assert_eq!(after.layers[1].background_from, crate::osd::Follow::Own, "not given: its own");
}

/// The user's sounds go with the alerts that have them: a sound this PC got since
/// goes, the file's comes back as it was.
#[tokio::test]
async fn sounds_go_out_and_come_back_with_the_alerts() {
    let _one = ONE_AT_A_TIME.lock().await;
    let app = TestApp::new("setup-sounds");
    let wav = super::sounds::wav;
    let bell = app.state.sounds.add("Bell", &wav(4_000)).unwrap();
    lock(&app.state.config).alerts[0].sound = bell.id.clone();
    let file = export(&app, "/api/setup/export").await;
    let sensors = |file: Vec<u8>| async {
        let (status, _, body) = bytes(&app, LOOPBACK, "POST", "/api/setup/import/read", file).await;
        let read = json_of(&body);
        assert_eq!(status, OK, "{read}");
        read["parts"].as_array().unwrap().iter().find(|p| p["id"] == "sensors").cloned().unwrap()
    };
    let read = sensors(file.clone()).await;
    assert_eq!((&read["same"], &read["skipped"]), (&json!(true), &Value::Null), "{read}");
    assert!(read["holds"].as_array().unwrap().contains(&json!({ "kind": "sound", "count": 1 })), "{read}");

    app.state.sounds.remove(&bell.id).unwrap();
    lock(&app.state.config).alerts[0].sound = "windows".into();
    app.state.sounds.add("Later", &wav(2_000)).unwrap();
    assert_eq!(sensors(file.clone()).await["same"], false);
    let (status, _, body) = bytes(&app, LOOPBACK, "POST", "/api/setup/import?parts=sensors", file).await;
    let v = json_of(&body);
    assert_eq!((status, &v["result"]["skipped"]), (OK, &json!([])), "{v}");
    assert_eq!(app.state.sounds.list(), std::slice::from_ref(&bell));
    assert_eq!(lock(&app.state.config).alerts[0].sound, bell.id);
}

/// The fields of an alert as `GET /api/alerts` hands it out that `PUT` takes back.
fn alert_body(a: &Value) -> Value {
    const RULE: [&str; 14] = [
        "name", "enabled", "when", "signal", "limit", "for_s", "hysteresis", "channels", "notify", "sound", "sound_volume", "profile",
        "power", "countdown_s",
    ];
    RULE.iter().filter_map(|k| Some((k.to_string(), a.get(*k)?.clone()))).collect::<serde_json::Map<_, _>>().into()
}

/// A deleted profile leaves the alerts that switched to it, and the answer names them;
/// an alert can be changed while another one names a profile that is gone (settings
/// from before); an import whose alert names a profile this PC hasn't got applies it,
/// switching to none, and says so.
#[tokio::test]
async fn a_deleted_profile_leaves_the_alerts() {
    let _one = ONE_AT_A_TIME.lock().await;
    let app = TestApp::new("setup-profile-gone");
    let scene = json!({ "layers": [ { "name": "Red", "effect": { "type": "solid", "color": "#ff0000" } } ] });
    assert_eq!(app.send("PUT", "/api/profiles/Raid", scene).await.0, OK);
    let alerts = app.get("/api/alerts").await["alerts"].as_array().unwrap().clone();
    let (first, second) = (&alerts[0], &alerts[1]);
    let mut raid = alert_body(first);
    raid["profile"] = json!("Raid");
    let (status, v) = app.send("PUT", &format!("/api/alerts/{}", first["id"].as_str().unwrap()), raid).await;
    assert_eq!(status, OK, "{v}");
    let file = export(&app, "/api/setup/export").await;

    let (status, v) = app.call("DELETE", "/api/profiles/Raid", None, &[]).await;
    assert_eq!((status, &v["alerts"]), (OK, &json!([first["title"]])), "{v}");
    assert_eq!(lock(&app.state.config).alerts[0].profile, None);
    let (status, v) = app.send("PUT", &format!("/api/alerts/{}", second["id"].as_str().unwrap()), alert_body(second)).await;
    assert_eq!(status, OK, "{v}");

    // Settings from before: an alert names a profile that is gone. The others still change.
    lock(&app.state.config).alerts[0].profile = Some("Gone".into());
    let (status, v) = app.send("PUT", &format!("/api/alerts/{}", second["id"].as_str().unwrap()), alert_body(second)).await;
    assert_eq!(status, OK, "{v}");
    let mut gone = alert_body(first);
    gone["profile"] = json!("Gone");
    let (status, _) = app.send("PUT", &format!("/api/alerts/{}", first["id"].as_str().unwrap()), gone).await;
    assert_eq!(status, BAD, "the alert that changes names a profile there is");

    // The file's alert switches to Raid, which this PC hasn't got now.
    let (status, _, body) = bytes(&app, LOOPBACK, "POST", "/api/setup/import/read", file.clone()).await;
    let read = json_of(&body);
    assert_eq!(status, OK, "{read}");
    let sensors = read["parts"].as_array().unwrap().iter().find(|p| p["id"] == "sensors").unwrap();
    assert_eq!(sensors["refused"], Value::Null, "{sensors}");
    assert!(sensors["notes"].to_string().contains("Raid"), "{sensors}");
    let (status, _, body) = bytes(&app, LOOPBACK, "POST", "/api/setup/import?parts=sensors", file).await;
    let v = json_of(&body);
    assert_eq!((status, &v["result"]["applied"]), (OK, &json!(["sensors"])), "{v}");
    assert!(v["result"]["notes"].to_string().contains("Raid"), "{v}");
    assert!(lock(&app.state.config).alerts.iter().all(|a| a.profile.is_none()));
}

/// A small picture, kept by `app` as `name`.
fn picture(app: &TestApp, name: &str) -> crate::lcd::pictures::PictureInfo {
    use candela_lcd::picture::{self, Format, Picture};
    let p = Picture::still(8, 8, [200, 100, 50, 255].repeat(64)).unwrap();
    app.state.pictures.add(name, &picture::encode(&p, Format::Png).unwrap().bytes).unwrap()
}

/// Picture `id` counts as larger than a setup file takes (its details say so: the size
/// is all the limit looks at).
fn too_large(app: &TestApp, id: &str) {
    let path = app.state.config_path.parent().unwrap().join("pictures").join(format!("{id}.json"));
    let mut details: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    details["bytes"] = json!(crate::setup::file::MAX_PICTURE + 1);
    std::fs::write(&path, details.to_string()).unwrap();
}

/// What a setup file can't carry stays on this PC: an import from elsewhere, or a
/// restore, never deletes it. A picture over the size limit; a script adapter (no import
/// writes one) with its program. What the backup made first has goes as before.
#[tokio::test]
async fn an_import_keeps_what_the_backup_before_it_couldnt_carry() {
    let _one = ONE_AT_A_TIME.lock().await;
    let elsewhere = export(&TestApp::new("setup-keeps-elsewhere"), "/api/setup/export").await;
    let app = TestApp::new("setup-keeps");
    let dir = app.state.config_path.parent().unwrap().to_path_buf();
    let big = picture(&app, "Big");
    too_large(&app, &big.id);
    let small = picture(&app, "Small");
    std::fs::create_dir_all(dir.join("adapters")).unwrap();
    let script = json!({ "id": "my_game", "name": "My game", "type": "script", "command": "python", "args": ["my_game.py"] });
    std::fs::write(dir.join("adapters/my_game.json"), script.to_string()).unwrap();
    std::fs::write(dir.join("adapters/my_game.py"), "print('{}')").unwrap();
    let ids = |app: &TestApp| app.state.pictures.list().into_iter().map(|p| p.id).collect::<Vec<_>>();

    let (status, _, body) = bytes(&app, LOOPBACK, "POST", "/api/setup/import?parts=screens,games", elsewhere).await;
    let v = json_of(&body);
    assert_eq!(status, OK, "{v}");
    assert_eq!(ids(&app), std::slice::from_ref(&big.id), "the picture the backup has goes, the one it couldn't carry stays");
    assert!(dir.join("adapters/my_game.json").is_file() && dir.join("adapters/my_game.py").is_file());

    // The backup made first brings back what it has; restoring it deletes nothing either.
    let backup = v["result"]["backup"]["name"].as_str().unwrap().to_string();
    let parts = json!({ "parts": ["screens", "games"] });
    let (status, v) = app.send("POST", &format!("/api/setup/backups/{backup}/restore"), parts).await;
    assert_eq!(status, OK, "{v}");
    let mut both = vec![big.id.clone(), small.id.clone()];
    both.sort();
    let mut now = ids(&app);
    now.sort();
    assert_eq!(now, both);
    assert!(dir.join("adapters/my_game.json").is_file(), "{v}");
}

/// Restoring the oldest of the backups kept doesn't delete it: the backup made first
/// pushes out the next oldest.
#[tokio::test]
async fn restoring_the_oldest_backup_keeps_it() {
    let _one = ONE_AT_A_TIME.lock().await;
    use crate::setup::{backups, file};
    let app = TestApp::new("setup-oldest");
    let made = file::open(export(&app, "/api/setup/export").await).unwrap();
    let contents: Vec<(String, Vec<u8>)> = made.files.clone().into_iter().collect();
    let dir = backups::dir(&app.state);
    let mut names = Vec::new();
    for n in 0..backups::KEEP as u64 {
        let mut m = made.manifest.clone();
        (m.made, m.made_s, m.why) = (format!("2026-12-01 10:00:{n:02}"), 1_000 + n, file::Why::ByHand);
        names.push(backups::write(&dir, file::zip(&m, &contents).unwrap(), &m).unwrap().name);
    }
    let oldest = &names[0];
    let (status, v) = app.send("POST", &format!("/api/setup/backups/{oldest}/restore"), json!({ "parts": ["appearance"] })).await;
    assert_eq!(status, OK, "{v}");
    let list: Vec<String> = backups::list(&dir).unwrap().into_iter().map(|e| e.name).collect();
    assert_eq!(list.len(), backups::KEEP);
    assert!(list.contains(oldest), "{list:?}");
    assert!(!list.contains(&names[1]), "the next oldest went: {list:?}");
    let (status, v) = app.send("POST", &format!("/api/setup/backups/{oldest}/restore"), json!({ "parts": ["profiles"] })).await;
    assert_eq!(status, OK, "its other parts can still be restored: {v}");
}

/// Part and adapter files put in by hand under any name go into the file under their
/// id; what can't go in (a script adapter's program) is named. Restoring them on the same
/// PC writes no second copy.
#[tokio::test]
async fn files_put_in_by_hand_go_in_under_their_id() {
    let _one = ONE_AT_A_TIME.lock().await;
    use crate::setup::file;
    let app = TestApp::new("setup-by-hand");
    let dir = app.state.config_path.parent().unwrap().to_path_buf();
    for folder in ["components", "adapters"] {
        std::fs::create_dir_all(dir.join(folder)).unwrap();
    }
    let part = component_file("user.front_fans").to_string();
    std::fs::write(dir.join("components/Front fans (2).json"), &part).unwrap();
    let adapter = json!({ "id": "uebung", "name": "Übung", "type": "http_push", "signals": [ { "name": "health", "path": "/player/health" } ] });
    std::fs::write(dir.join("adapters/Mein Spiel Übung.json"), adapter.to_string()).unwrap();
    std::fs::write(dir.join("adapters/my_game.py"), "print('{}')").unwrap();

    let (status, headers, body) = bytes(&app, LOOPBACK, "GET", "/api/setup/export", Vec::new()).await;
    assert_eq!(status, OK);
    let o = file::open(body).unwrap();
    assert_eq!(o.files.get("components/user.front_fans.json").map(Vec::as_slice), Some(part.as_bytes()));
    assert!(o.files.contains_key("adapters/uebung.json"), "{:?}", o.files.keys());
    let left_out: Vec<&str> = o.manifest.left_out.iter().map(|l| l.file.as_str()).collect();
    assert_eq!(left_out, ["adapters/my_game.py"]);
    let header = headers["x-candela-left-out"].to_str().unwrap();
    assert!(header.contains("my_game.py") && header.is_ascii(), "{header}");

    let (status, v) = app.call("POST", "/api/setup/backups", None, &[]).await;
    assert_eq!(status, OK, "{v}");
    let name = v["backup"]["name"].as_str().unwrap();
    let read = app.get(&format!("/api/setup/backups/{name}/read")).await;
    let devices = read["parts"].as_array().unwrap().iter().find(|p| p["id"] == "devices").unwrap();
    assert_eq!(devices["same"], true, "{devices}");
    let (status, v) = app.send("POST", &format!("/api/setup/backups/{name}/restore"), json!({ "parts": ["devices", "games"] })).await;
    assert_eq!(status, OK, "{v}");
    assert!(!dir.join("components/user.front_fans.json").exists() && !dir.join("adapters/uebung.json").exists());
    assert!(dir.join("components/Front fans (2).json").is_file() && dir.join("adapters/Mein Spiel Übung.json").is_file());
    crate::components::reload(&app.state);
}

/// Whatever is deleted, what refers to it doesn't block the rest: every alert can still
/// be saved as it is handed out, and a backup made now reads whole and comes back in
/// every part. The setup refers to each thing that has a name; `GONE` deletes them one
/// after the other. A new thing that can be deleted gets one more line there.
#[tokio::test]
async fn whatever_is_deleted_the_alerts_and_a_backup_still_go_in_whole() {
    let _one = ONE_AT_A_TIME.lock().await;
    let app = TestApp::new("setup-gone");
    let ok = |what: &str, (status, v): (StatusCode, Value)| {
        assert!(status.is_success(), "{what}: {status} {v}");
        v
    };
    let layer = json!({ "layers": [ { "name": "L", "effect": { "type": "solid", "color": "#ff8800" } } ] });
    for name in ["Raid", "Night"] {
        ok(name, app.send("PUT", &format!("/api/profiles/{name}"), layer.clone()).await);
    }
    let sound = app.state.sounds.add("Bell", &super::sounds::wav(4_000)).unwrap().id;
    let calc = ok("calculated", app.send("POST", "/api/sensors/calculated", json!({ "name": "Delta", "kind": "difference", "inputs": ["gpu.temp", "cpu.temp"] })).await);
    let calc = calc["sensor"]["id"].as_str().unwrap().to_string();
    let reading = format!("sensor:calc/{calc}");
    ok("calculated 2", app.send("POST", "/api/sensors/calculated", json!({ "name": "Mean", "kind": "moving_average", "inputs": [reading] })).await);
    let alert = json!({ "name": "CPU too hot", "signal": "cpu.temp", "when": "above", "limit": 95, "profile": "Raid", "sound": sound });
    ok("alert", app.send("POST", "/api/alerts", alert).await);
    ok("alert 2", app.send("POST", "/api/alerts", json!({ "name": "Delta high", "signal": reading, "when": "above", "limit": 20 })).await);
    let curve = json!({ "name": "Shared", "sensors": [reading, "cpu.temp"], "points": [[40, 25], [80, 100]],
        "channels": [ { "device": "virtual:hub", "channel": "port1" } ] });
    let curve = ok("curve", app.send("POST", "/api/fans/curves", curve).await)["id"].as_str().unwrap().to_string();
    let preset = ok("card preset", app.send("POST", "/api/gpu/demo%3Agpu0/presets", json!({ "name": "Quiet card" })).await);
    let preset = preset["preset"]["id"].as_str().unwrap().to_string();
    let settings = json!({ "gpu": { "demo:gpu0": preset }, "fans": { "virtual:hub": { "port1": { "mode": "curve", "curve": curve } } } });
    ok("profile settings", app.send("PUT", "/api/profiles/Night/settings", settings).await);
    let rules = json!([ { "process": "aces.exe", "profile": "Raid" }, { "process": "notepad.exe", "profile": "Night", "pause_devices": ["virtual:lamp"] } ]);
    ok("rules", app.send("PATCH", "/api/settings", json!({ "games": { "auto_profiles": rules } })).await);
    let look = json!({ "name": "Evening", "scene": { "layers": [], "reactions": [] } });
    ok("look", app.send("PUT", "/api/lighting/library", json!({ "looks": [look], "palettes": [] })).await);
    for (key, action) in [("F13", json!({ "action": "profile", "name": "Raid" })), ("F14", json!({ "action": "gpu_preset", "card": "demo:gpu0", "preset": preset })),
        ("F15", json!({ "action": "look", "name": "Evening" }))]
    {
        ok("hotkey", app.send("POST", "/api/hotkeys", json!({ "key": key, "do": action })).await);
    }
    let theme = json!({ "name": "Mine", "type": "dark", "colors": { "editor.background": "#101010", "editor.foreground": "#eeeeee" } });
    ok("theme", app.send("PUT", "/api/themes/mine", theme).await);
    ok("appearance", app.send("PUT", "/api/appearance", json!({ "dark": "mine" })).await);
    let card = json!({ "id": "c", "type": "gauge", "w": 1, "h": 2, "reading": reading });
    let desk = json!({ "id": "desk", "name": "Desk", "sections": [ { "id": "main", "title": "T", "span": 2, "show": "always", "cards": [card] } ] });
    ok("dashboard", app.send("PUT", "/api/dashboards", json!({ "version": 1, "dashboards": [desk] })).await);
    let pic = picture(&app, "Pic").id;
    let screen = json!({ "layout": { "background": { "type": "image", "image": pic }, "elements": [] } });
    ok("screen", app.send("PATCH", "/api/lcds/virtual_lcd%3Aaio", screen).await);
    let own = json!({ "name": "Desk", "suits": "square", "layout": { "name": "Desk", "elements": [] } });
    ok("own layout", app.send("PUT", "/api/lcd/layouts", json!({ "yours": [own] })).await);
    ok("screen theme", app.send("PUT", "/api/lcd/themes", json!({ "yours": [ { "name": "Mine", "accent": "#ff00ff" } ] })).await);
    still_whole(&app, "nothing").await;

    let none = |key: &str| Some(json!({ key: [] }));
    let gone: [(&str, &str, String, Option<Value>); 12] = [
        ("profile Raid (an alert, a rule, a hotkey)", "DELETE", "/api/profiles/Raid".into(), None),
        ("profile Night (a rule, a card preset, a shared curve)", "DELETE", "/api/profiles/Night".into(), None),
        ("the sound (an alert)", "DELETE", format!("/api/sounds/{sound}"), None),
        ("a calculated sensor (an alert, a curve, a dashboard, a sensor)", "DELETE", format!("/api/sensors/calculated/{calc}"), None),
        ("the shared curve (a fan)", "DELETE", format!("/api/fans/curves/{curve}?release=true"), None),
        ("the card preset (a hotkey)", "DELETE", format!("/api/gpu/demo%3Agpu0/presets/{preset}"), None),
        ("the theme (the appearance)", "DELETE", "/api/themes/mine".into(), None),
        ("the picture (a screen)", "DELETE", format!("/api/lcd/pictures/{pic}"), None),
        ("the saved look (a hotkey)", "PUT", "/api/lighting/library".into(), Some(json!({ "looks": [], "palettes": [] }))),
        ("the own screen layout", "PUT", "/api/lcd/layouts".into(), none("yours")),
        ("the screen theme", "PUT", "/api/lcd/themes".into(), none("yours")),
        ("the dashboard (a calculated sensor's card)", "PUT", "/api/dashboards".into(), Some(json!({ "version": 1, "dashboards": [] }))),
    ];
    for (what, method, uri, body) in gone {
        ok(what, app.call(method, &uri, body, &[]).await);
        still_whole(&app, what).await;
    }
    // (The read checks each part as restoring does; restoring every part takes longer.)
    let name = still_whole(&app, "all of them").await;
    let parts = json!(crate::setup::parts::Part::ALL.map(|p| p.id()));
    let (status, v) = app.send("POST", &format!("/api/setup/backups/{name}/restore"), json!({ "parts": parts })).await;
    assert_eq!((status, &v["result"]["refused"], &v["result"]["applied"]), (OK, &json!({}), &parts), "{v}");
}

/// After `what` was deleted: each alert saves as it is handed out, and a backup made now
/// reads with no part refused. Returns its name.
async fn still_whole(app: &TestApp, what: &str) -> String {
    for a in app.get("/api/alerts").await["alerts"].as_array().unwrap() {
        let (status, v) = app.send("PUT", &format!("/api/alerts/{}", a["id"].as_str().unwrap()), alert_body(a)).await;
        assert_eq!(status, OK, "after {what}: alert {}: {v}", a["name"]);
    }
    let (status, v) = app.call("POST", "/api/setup/backups", None, &[]).await;
    assert_eq!(status, OK, "after {what}: {v}");
    let name = v["backup"]["name"].as_str().unwrap().to_string();
    let read = app.get(&format!("/api/setup/backups/{name}/read")).await;
    for p in read["parts"].as_array().unwrap() {
        assert_eq!(p["refused"], Value::Null, "after {what}: {p}");
    }
    name
}

/// Files 0.2.0-beta.10 made with Star Citizen set up, in its demo (`setup/testdata/older-star-citizen`:
/// its module, passphrase, reactions, and its values in a dashboard, an alert, a calculated sensor, a
/// screen, the on-screen display, a layer and a threshold): the setup with its secrets, a profile and
/// a pack all come in whole, the pages that show them answer, and the passphrase stays out.
#[tokio::test]
async fn files_of_a_version_that_read_star_citizen_come_in_whole() {
    let _one = ONE_AT_A_TIME.lock().await;
    let app = TestApp::new("setup-older-sc");
    let old = |name: &str| {
        std::fs::read(format!("{}/src/setup/testdata/older-star-citizen/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
    };
    let (status, _, body) = bytes(&app, LOOPBACK, "POST", "/api/setup/import/read", old("setup.candela-setup")).await;
    let v = json_of(&body);
    assert_eq!(status, OK, "{v}");
    for p in v["parts"].as_array().unwrap() {
        assert_eq!(p["refused"], Value::Null, "{p}");
    }
    let all = "profiles,lighting,devices,fans,sensors,screens,audio,games,gpu,appearance,osd,connections,settings";
    let (status, _, body) = bytes(&app, LOOPBACK, "POST", &format!("/api/setup/import?parts={all}"), old("setup.candela-setup")).await;
    let v = json_of(&body);
    assert_eq!((status, v["result"]["applied"].as_array().map(Vec::len)), (OK, Some(13)), "{v}");
    {
        let cfg = lock(&app.state.config);
        assert!(cfg.alerts.iter().any(|a| a.signal == "sc.shield" && a.check().is_ok()));
        assert!(cfg.calculated_sensors.iter().any(|d| d.id == "shields"));
        assert!(cfg.profiles[&cfg.active_profile].reactions.iter().any(|r| r.event == "sc.hit"));
        assert!(!serde_json::to_string(&*cfg).unwrap().contains("Abc123xyz"));
    }
    for uri in ["/api/modules", "/api/games/catalog", "/api/games", "/api/alerts", "/api/sensors/calculated", "/api/dashboards", "/api/thresholds", "/api/osd"] {
        assert!(!app.get(uri).await.to_string().contains("Star Citizen"), "{uri}");
    }
    assert!(app.get("/api/settings").await["games"].get("star_citizen").is_none());
    assert!(app.get("/api/dashboards").await.to_string().contains("sc.shield"), "the card stays");

    let mut profile: Value = serde_json::from_slice(&old("profile.json")).unwrap();
    profile["name"] = json!("Ship");
    let (status, v) = app.send("POST", "/api/profiles/import", profile).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(app.get("/api/profiles/Ship").await["reactions"].as_array().map(Vec::len), Some(5));
    let (status, _, body) = bytes(&app, LOOPBACK, "POST", "/api/packs/read", old("look.candela-pack")).await;
    assert_eq!(status, OK, "{}", String::from_utf8_lossy(&body));
    let (status, _, body) = bytes(&app, LOOPBACK, "POST", "/api/packs/add?screens=0", old("look.candela-pack")).await;
    assert_eq!(status, OK, "{}", String::from_utf8_lossy(&body));
}

/// An LED count set after the backup goes with the restore at once: the device is
/// opened again, as at a start, and not only at the next one.
#[tokio::test]
async fn a_restore_takes_back_an_led_count_made_since() {
    let _one = ONE_AT_A_TIME.lock().await;
    let app = TestApp::new("setup-count-since");
    let id = "virtual:motherboard";
    app.wait_state(id, "running").await;
    let before = app.device(id).await["zones"][2]["led_count"].clone();
    let backup = export(&app, "/api/setup/export").await;

    let (status, v) = app.send("POST", "/api/devices/virtual:motherboard/zones/2", json!({ "led_count": 30 })).await;
    assert_eq!(status, OK, "{v}");
    assert_ne!(before, json!(30), "the test needs another count");
    assert_eq!(app.device(id).await["zones"][2]["led_count"], 30);

    let (status, _, body) = bytes(&app, LOOPBACK, "POST", "/api/setup/import?parts=devices", backup).await;
    assert_eq!(status, OK, "{}", String::from_utf8_lossy(&body));
    assert_eq!(lock(&app.state.config).device(id).zone_sizes.get(&2), None);
    app.wait_state(id, "running").await;
    assert_eq!(app.device(id).await["zones"][2]["led_count"], before, "the running board has the backup's count");
}
