//! The setup file: what goes in and what stays out, reading it back, and the
//! backups folder's limits.

use super::apply::{self, Imported};
use super::backups;
use super::file::{self, FileEntry, Manifest, Opened, Options, Why};
use super::parts::{self, FIELDS, Part, Place};
use crate::config::Config;
use serde_json::{Value, json};
use std::io::{Cursor, Write};
use std::path::PathBuf;

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("candela-setup-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn empty() -> Config {
    let mut c = Config::default();
    c.ensure_profiles();
    c
}

/// A setup with something in every part, secrets and this PC's fields included.
fn full() -> Config {
    let mut v = serde_json::to_value(empty()).unwrap();
    let mut put = |pointer: &str, value: Value| parts::set(&mut v, pointer, Some(value));
    put("/bind", json!("0.0.0.0:7733"));
    put("/tailscale", json!(true));
    put("/pairing_code", json!("PAIRCODE0123456789AB"));
    put("/pack_key", json!("ab".repeat(32)));
    put("/pack_makers", json!([{ "key": "cd".repeat(32), "author": "Joe" }]));
    put("/fps", json!(45));
    put("/profiles/Night", json!({ "layers": [ { "name": "Warm", "effect": { "type": "solid", "color": "#ff8800" }, "accent": true } ] }));
    put("/active_profile", json!("Night"));
    put("/fan_curves", json!([{ "id": "c1", "name": "Quiet", "sensors": ["cpu.temp"], "points": [[40, 20], [80, 90]] }]));
    put("/fans/virtual:hub/port1", json!({ "mode": "curve", "curve": "c1" }));
    put("/profile_settings/Night", json!({ "fans": { "virtual:hub": { "port1": { "mode": "fixed", "duty": 40 } } } }));
    put("/games/auto_profiles", json!([{ "process": "game.exe", "profile": "Night" }]));
    put("/updates/repo", json!("someone/fork"));
    put("/mqtt/password", json!("mqtt-pass"));
    put("/mqtt/host", json!("ha.local"));
    put("/mqtt/node_id", json!("my-pc"));
    put(
        "/network_lights",
        json!([{ "id": "nanoleaf:abc", "kind": "nanoleaf", "host": "192.0.2.5", "name": "Shapes", "token": "nl-token" }]),
    );
    put("/tray_icon", json!(false));
    put("/devices/virtual:hub", json!({ "name": "Front fans" }));
    put("/devices/virtual:lamp", json!({ "still_shows": "accent" }));
    put(
        "/devices/virtual:motherboard",
        json!({
            "parts": [{ "zone": 2, "zones": 1, "header": "ADD_GEN2_3", "x": 10.0, "y": 20.0, "w": 17.0, "h": 1.0 }],
            "headers_with_board": ["ADD_GEN2_4"],
        }),
    );
    put("/vendor_autostart", json!({}));
    put("/keyboard", json!({ "layouts": [{ "id": "a1", "name": "US with German letters", "base": "00000409", "letters": "00000407" }] }));
    serde_json::from_value(v).expect("the full setup reads")
}

fn value(c: &Config) -> Value {
    serde_json::to_value(c).unwrap()
}

fn options(secrets: bool) -> Options {
    Options { secrets, why: Why::Export, update_to: None }
}

fn imported(bytes: Vec<u8>) -> Imported {
    apply::read(file::open(bytes).expect("opens")).expect("reads")
}

/// The file again, with `change` made to its files and the manifest made to fit.
fn remade(bytes: Vec<u8>, change: impl FnOnce(&mut Opened)) -> Vec<u8> {
    let mut o = file::open(bytes).unwrap();
    change(&mut o);
    o.manifest.files = o
        .files
        .iter()
        .map(|(name, b)| FileEntry { name: name.clone(), bytes: b.len() as u64, sha256: file::sha256_hex(b) })
        .collect();
    let contents: Vec<(String, Vec<u8>)> = o.files.into_iter().collect();
    file::zip(&o.manifest, &contents).unwrap()
}

/// A zip of `entries` as they are (stored), for files no Candela would make.
fn raw_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in entries {
        z.start_file(*name, opts).unwrap();
        z.write_all(bytes).unwrap();
    }
    z.finish().unwrap().into_inner()
}

fn manifest_for(files: &[(&str, &[u8])]) -> Vec<u8> {
    let m = json!({
        "kind": "candela-setup", "format": 1,
        "files": files.iter().map(|(n, b)| json!({ "name": n, "bytes": b.len(), "sha256": file::sha256_hex(b) })).collect::<Vec<_>>(),
    });
    serde_json::to_vec(&m).unwrap()
}

/// The fields of `pub struct Config`, read from its source: a field added there
/// must be given a place in [`FIELDS`] (into a part, a secret, or this PC's).
fn config_fields() -> Vec<String> {
    let source = include_str!("../config.rs");
    let start = source.find("\npub struct Config {").expect("the struct");
    let body = &source[start..];
    let body = &body[..body.find("\n}").expect("its end")];
    body.lines()
        .filter_map(|l| l.strip_prefix("    pub ")?.split_once(':').map(|(name, _)| name.to_string()))
        .collect()
}

#[test]
fn every_field_of_the_configuration_has_a_place() {
    let fields = config_fields();
    assert!(fields.len() > 50, "{fields:?}");
    for name in &fields {
        if name == "version" || name == "unreadable" {
            continue;
        }
        assert!(parts::place_of(&format!("/{name}")).is_some(), "{name} has no place in FIELDS");
    }
    // Nothing listed that isn't a field.
    for (field, _) in FIELDS {
        let top = field.split('/').nth(1).unwrap();
        assert!(fields.iter().any(|f| f == top), "{field} is no field");
    }
}

#[test]
fn a_full_setup_comes_back_whole_into_an_empty_one() {
    let dir = scratch("round-trip");
    std::fs::create_dir_all(dir.join("themes")).unwrap();
    std::fs::write(dir.join("themes/midnight.json"), br#"{"name":"Midnight","type":"dark","colors":{}}"#).unwrap();
    std::fs::write(dir.join("library.json"), b"{}").unwrap();
    let original = full();
    let built = file::build_from(&original, &dir, &options(true)).unwrap();
    assert!(built.manifest.secrets && built.manifest.secrets_left_out.is_empty());
    assert_eq!(built.manifest.kind, "candela-setup");
    assert_eq!(built.manifest.candela, env!("CARGO_PKG_VERSION"));
    assert!(built.manifest.files.iter().any(|f| f.name == "themes/midnight.json"));
    assert!(built.manifest.parts.iter().all(|p| p.bytes > 0 || p.id == "appearance" || p.files.is_empty()));

    let mut imported = imported(built.bytes);
    assert_eq!(imported.migrated_from, None);
    // As a restore of this PC's own backup: the pairing code comes back too.
    imported.own_backup = true;
    let here = value(&empty());
    let checked = apply::check_parts(&here, &imported, &Part::ALL);
    assert!(checked.refused.is_empty(), "{:?}", checked.refused);
    assert_eq!(checked.ok.len(), Part::ALL.len());
    let back = value(&apply::merged(&here, &imported, &Part::ALL).unwrap());

    // Everything but this PC's own fields came back as it was.
    let mut expected = value(&original);
    for (field, place) in FIELDS {
        if *place == Place::ThisPc {
            parts::set(&mut expected, field, parts::get(&here, field).cloned());
        }
    }
    assert_eq!(back, expected);
    assert_eq!(back["bind"], here["bind"], "the address Candela listens on stays this PC's");
    assert_eq!(back["tailscale"], false, "and so does whether it listens on Tailscale's");
    assert_eq!(back["updates"]["repo"], here["updates"]["repo"], "where updates come from stays this PC's");
    assert_eq!(back["pairing_code"], "PAIRCODE0123456789AB", "a backup with secrets brings them");
    assert_eq!((&back["pack_key"], &back["pack_makers"][0]["author"]), (&json!("ab".repeat(32)), &json!("Joe")));
    // A file from elsewhere never replaces the pairing code, even with secrets, nor the
    // key packs are signed with and whose packs were added here.
    imported.own_backup = false;
    let back = apply::merged(&here, &imported, &Part::ALL).unwrap();
    assert_eq!((back.pairing_code, back.pack_key, back.pack_makers.len()), (None, None, 0));
    assert_eq!(back.mqtt.password.as_deref(), Some("mqtt-pass"), "the other secrets come in");
}

/// Older versions kept a GitHub token for updates, and their files with secrets carry it:
/// such a file is still taken, and the token is dropped without a word.
#[test]
fn a_github_token_from_an_older_file_is_dropped() {
    let dir = scratch("old-token");
    let bytes = remade(file::build_from(&full(), &dir, &options(true)).unwrap().bytes, |o| {
        let mut config: Value = serde_json::from_slice(&o.files["config.json"]).unwrap();
        parts::set(&mut config, "/updates/token", Some(json!("ghp_secret")));
        o.files.insert("config.json".into(), serde_json::to_vec(&config).unwrap());
    });
    let imported = imported(bytes);
    let here = value(&empty());
    let checked = apply::check_parts(&here, &imported, &Part::ALL);
    assert!(checked.refused.is_empty(), "{:?}", checked.refused);
    let back = apply::merged(&here, &imported, &Part::ALL).unwrap();
    assert!(!value(&back).to_string().contains("ghp_secret"));
    assert_eq!(back.updates.channel, full().updates.channel, "the rest of the updates' settings came in");
    assert_eq!(back.mqtt.password.as_deref(), Some("mqtt-pass"));
}

/// Set aside because this version can't read it, a list of makers would come into place with
/// the version that can: a stranger's key would pass for a known maker's.
#[test]
fn a_file_from_elsewhere_brings_no_makers_of_packs_set_aside_either() {
    let dir = scratch("pack-makers");
    let bytes = remade(file::build_from(&empty(), &dir, &options(false)).unwrap().bytes, |o| {
        let mut v: Value = serde_json::from_slice(o.config()).unwrap();
        v["unreadable"] = json!([
            { "path": "/pack_makers", "value": [{ "key": { "ed25519": "ef".repeat(32) }, "author": "Joe" }], "error": "x" },
            { "path": "/fps", "value": "fast", "error": "y" },
        ]);
        o.files.insert("config.json".into(), serde_json::to_vec(&v).unwrap());
    });
    let mut imported = imported(bytes);
    let paths = |own: bool, imported: &mut apply::Imported| {
        imported.own_backup = own;
        let back = apply::merged(&value(&empty()), imported, &Part::ALL).unwrap();
        back.unreadable.iter().map(|u| u.path.clone()).collect::<Vec<_>>()
    };
    let (elsewhere, here) = (paths(false, &mut imported), paths(true, &mut imported));
    let brings = |paths: &[String], field: &str| paths.iter().any(|p| p.starts_with(field));
    assert!(!brings(&elsewhere, "/pack_makers") && brings(&elsewhere, "/fps"), "{elsewhere:?}");
    assert!(brings(&here, "/pack_makers") && brings(&here, "/fps"), "a backup made here has its own: {here:?}");
}

/// "Applied and kept" is said by the user at this PC, not by a file: a hotkey or a profile
/// puts such a preset on the card with nobody to undo it.
#[test]
fn a_preset_from_a_file_doesnt_count_as_kept_here() {
    let dir = scratch("kept-presets");
    let with = |amd: Option<bool>, core: f64| {
        let mut v = value(&empty());
        let preset = |kept: Option<bool>| {
            let mut p = json!({ "id": "oc", "name": "OC", "values": { "core_offset_mhz": core } });
            if let Some(k) = kept {
                p["kept"] = json!(k);
            }
            json!([p])
        };
        parts::set(&mut v, "/gpu/presets", Some(json!({ "nvml:GPU-1": preset(Some(true)), "amdgpu:0000:03:00.0": preset(amd) })));
        v
    };
    let kept = |here: &Value, file: Value, own: bool| {
        let config: Config = serde_json::from_value(file).unwrap();
        let mut imported = imported(file::build_from(&config, &dir, &options(false)).unwrap().bytes);
        imported.own_backup = own;
        let merged = apply::merged(here, &imported, &[parts::Part::Gpu]).unwrap();
        ["nvml:GPU-1", "amdgpu:0000:03:00.0"].map(|id| merged.gpu.presets[id][0].kept)
    };
    let new = value(&empty());
    assert_eq!(kept(&new, with(Some(true), 100.0), false), [Some(false); 2]);
    assert_eq!(kept(&new, with(None, 100.0), false), [Some(false); 2], "from an older version");
    assert_eq!(kept(&new, with(Some(true), 100.0), true), [Some(true); 2], "this PC's own backup");
    // This PC has it already, or one of that name with other values.
    assert_eq!(kept(&with(Some(true), 100.0), with(Some(true), 100.0), false), [Some(true); 2]);
    assert_eq!(kept(&with(Some(true), 50.0), with(Some(true), 100.0), false), [Some(false); 2]);
    // The same one: kept with the driver it was kept with here, not the file's.
    let stamped = |driver: &str| {
        let mut v = with(Some(true), 100.0);
        v["gpu"]["presets"]["nvml:GPU-1"][0]["made"] = json!({ "driver": driver, "card": "RTX" });
        v
    };
    let theirs = serde_json::from_value(stamped("new")).unwrap();
    let theirs = imported(file::build_from(&theirs, &dir, &options(false)).unwrap().bytes);
    let merged = apply::merged(&stamped("old"), &theirs, &[parts::Part::Gpu]).unwrap();
    let p = &merged.gpu.presets["nvml:GPU-1"][0];
    assert_eq!((p.kept, p.made.as_ref().and_then(|m| m.driver.as_deref())), (Some(true), Some("old")));
}

/// The values "Apply at start" writes are those kept at this PC: a file's wait as a preset.
#[test]
fn a_cards_saved_values_from_a_file_wait_as_a_preset() {
    let dir = scratch("saved-values");
    let (nv, amd) = ("nvml:GPU-1", "amdgpu:0000:03:00.0");
    let with = |saved: Value, presets: Value| {
        let mut v = value(&empty());
        let made = json!({ nv: { "driver": "600.1", "card": "RTX" } });
        parts::set(&mut v, "/gpu", Some(json!({ "apply_at_start": true, "apply_after_sleep": true, "saved": saved, "presets": presets, "made": made })));
        v
    };
    let core = |mhz: f64| json!({ "core_offset_mhz": mhz });
    let import = |here: &Value, file: &Value, own: bool| {
        let config: Config = serde_json::from_value(file.clone()).unwrap();
        let mut imported = imported(file::build_from(&config, &dir, &options(false)).unwrap().bytes);
        imported.own_backup = own;
        let here_config = serde_json::from_value(here.clone()).unwrap();
        let view = apply::view_with(&here_config, &dir, &apply::Here::from_config(&here_config), &imported);
        let gpu = view.into_iter().find(|p| p.id == "gpu").unwrap();
        (apply::merged(here, &imported, &[Part::Gpu]).unwrap().gpu, (gpu.same, gpu.unkept, gpu.later))
    };
    let file = with(json!({ nv: core(150.0), amd: core(80.0) }), json!({}));

    // Windows installed again: nothing to apply at start until each card's preset was
    // applied and kept, though the switches are on as in the file.
    let new = value(&empty());
    let (gpu, says) = import(&new, &file, false);
    assert!(gpu.saved.is_empty() && gpu.made.is_empty() && gpu.apply_at_start && gpu.apply_after_sleep, "{gpu:?}");
    let p = &gpu.presets[nv][0];
    assert_eq!((p.name.as_str(), p.kept, p.values.core_offset_mhz), ("Imported", Some(false), Some(150.0)));
    assert_eq!(p.made.as_ref().and_then(|m| m.driver.as_deref()), Some("600.1"));
    assert_eq!(gpu.presets[amd].len(), 1);
    assert_eq!(says, (false, true, false), "it says so, and nothing is left for the next start");

    // This PC's own stay for the card that differs; the same ones are no news.
    let mine = with(json!({ nv: core(100.0), amd: core(80.0) }), json!({ nv: [{ "id": "imported", "name": "Imported", "values": core(90.0) }] }));
    let theirs = with(json!({ nv: core(150.0), amd: core(80.0) }), json!({ nv: [{ "id": "imported", "name": "Imported", "values": core(90.0) }] }));
    let (gpu, _) = import(&mine, &theirs, false);
    assert_eq!((gpu.saved[nv].core_offset_mhz, gpu.saved[amd].core_offset_mhz), (Some(100.0), Some(80.0)));
    let names: Vec<(&str, &str)> = gpu.presets[nv].iter().map(|p| (p.id.as_str(), p.name.as_str())).collect();
    assert_eq!(names, [("imported", "Imported"), ("imported-2", "Imported 2")]);
    assert!(!gpu.presets.contains_key(amd));
    let after = { let mut v = mine.clone(); v["gpu"] = serde_json::to_value(&gpu).unwrap(); v };
    let (again, _) = import(&after, &theirs, false);
    assert_eq!(again.presets[nv].len(), 2, "a second import adds nothing: {again:?}");
    let (gpu, says) = import(&mine, &mine, false);
    assert_eq!((gpu.saved[nv].core_offset_mhz, gpu.presets[nv].len(), says), (Some(100.0), 1, (true, false, false)));

    // The review names this PC's values only where they are replaced.
    let replaces = |own: bool| {
        let mut imported = imported(file::build_from(&serde_json::from_value(theirs.clone()).unwrap(), &dir, &options(false)).unwrap().bytes);
        imported.own_backup = own;
        let here: Config = serde_json::from_value(mine.clone()).unwrap();
        let view = apply::view_with(&here, &dir, &apply::Here::from_config(&here), &imported);
        view.into_iter().find(|p| p.id == "gpu").unwrap().here.0.iter().map(|t| t.kind).collect::<Vec<_>>()
    };
    assert_eq!((replaces(false), replaces(true)), (vec!["gpu_preset"], vec!["gpu_card", "gpu_preset"]));

    // One of its presets holds them already: that one is it.
    let preset = json!({ nv: [{ "id": "oc", "name": "OC", "values": core(150.0), "kept": true }] });
    let (gpu, _) = import(&new, &with(json!({ nv: core(150.0) }), preset), false);
    assert_eq!((gpu.presets[nv].len(), gpu.presets[nv][0].kept), (1, Some(false)));

    // A backup of this PC: as it was.
    let (gpu, says) = import(&new, &file, true);
    assert_eq!((gpu.saved.len(), gpu.presets.len(), says), (2, 0, (false, false, true)));
}

#[test]
fn a_port_with_a_pump_stays_one_whatever_a_file_says() {
    let dir = scratch("pump-ports");
    let with = |options: Value| {
        let mut v = value(&empty());
        parts::set(&mut v, "/devices", Some(json!({ "tt:1": { "options": options } })));
        v
    };
    let import = |here: &Value, file: &Value, own: bool| {
        let config: Config = serde_json::from_value(file.clone()).unwrap();
        let mut imported = imported(file::build_from(&config, &dir, &options(false)).unwrap().bytes);
        imported.own_backup = own;
        let c = apply::merged(here, &imported, &[Part::Devices]).unwrap();
        serde_json::to_value(&c.device("tt:1").options).unwrap()
    };
    let here = with(json!({ "port1_drives": "Pump", "port2_drives": "Fans", "port3_may_stop": true, "leds": 8 }));
    let file = with(json!({ "port1_drives": "Fans", "port2_drives": "Pump", "port3_may_stop": true, "port4_may_stop": true, "leds": 12 }));
    assert_eq!(
        import(&here, &file, false),
        json!({ "port1_drives": "Pump", "port2_drives": "Pump", "port3_may_stop": true, "leds": 12 })
    );
    assert_eq!(import(&here, &value(&empty()), false), json!({ "port1_drives": "Pump" }), "the file doesn't know the device");
    assert_eq!(import(&here, &file, true)["port1_drives"], "Fans", "a backup of this PC: as it was");
}

#[test]
fn fan_settings_from_a_file_are_marked_until_kept_here() {
    let dir = scratch("unkept-fans");
    let with = |duty: f64, night: f64| {
        let mut v = value(&full());
        parts::set(&mut v, "/fans", Some(json!({ "virtual:hub": { "port1": { "mode": "fixed", "duty": duty, "unkept": false } } })));
        parts::set(&mut v, "/profile_settings/Night/fans/virtual:hub/port1/duty", Some(json!(night)));
        v
    };
    let (here, file) = (with(50.0, 40.0), with(20.0, 40.0));
    let import = |here: &Value, file: &Value, own: bool, parts: &[Part]| {
        let config: Config = serde_json::from_value(file.clone()).unwrap();
        let mut imported = imported(file::build_from(&config, &dir, &options(false)).unwrap().bytes);
        imported.own_backup = own;
        apply::merged(here, &imported, parts).unwrap()
    };
    let unkept = |c: &Config| c.fans["virtual:hub"]["port1"].unkept;
    let fans = [Part::Fans];
    assert!(unkept(&import(&here, &file, false, &fans)));
    assert!(!unkept(&import(&here, &here, false, &fans)), "as here");
    assert!(!unkept(&import(&here, &file, true, &fans)), "a backup of this PC");
    assert!(!unkept(&import(&here, &file, false, &[Part::Profiles])), "the same profile, the fans' own not taken");
    let night = import(&here, &with(50.0, 10.0), false, &[Part::Profiles]);
    assert!(unkept(&night), "a profile's fan counts too");
    // What waits here goes on waiting when only one of the two comes back from a backup.
    let night = value(&night);
    assert!(unkept(&import(&night, &here, true, &fans)));
    assert!(!unkept(&import(&night, &here, true, &[Part::Fans, Part::Profiles])));
    // Fan safety out of its range, which its own route refuses too.
    let mut wild = here.clone();
    wild["fan_safety"]["cpu_critical"] = json!(500);
    let config: Config = serde_json::from_value(wild).unwrap();
    let wild = imported(file::build_from(&config, &dir, &options(false)).unwrap().bytes);
    let checked = apply::check_parts(&here, &wild, &fans);
    assert!(checked.refused[&Part::Fans].contains("cpu_critical must be 30 to 120"), "{:?}", checked.refused);
}

/// Rules older versions can't follow go out as `config.json` has them (an older
/// version sets aside only those), and come back whole.
#[test]
fn newer_automatic_rules_come_back_from_a_setup() {
    let dir = scratch("newer-rules");
    let mut v = value(&full());
    let rules = json!([
        { "process": "game.exe", "profile": "Night" },
        { "profile": "Night", "device": { "usb": "044f:0402", "name": "Joystick" } },
    ]);
    parts::set(&mut v, "/games/auto_profiles", Some(rules));
    let config: Config = serde_json::from_value(v).unwrap();
    let built = file::build_from(&config, &dir, &options(false)).unwrap();
    let inside: Value = serde_json::from_slice(file::open(built.bytes.clone()).unwrap().config()).unwrap();
    assert_eq!(inside["games"]["auto_profiles"][0]["profile"], "Night");
    assert_eq!(inside["games"]["auto_profiles"][1]["switch_to"], "Night");
    assert!(inside["games"]["auto_profiles"][1].get("profile").is_none());
    assert_eq!(imported(built.bytes).config.games.auto_profiles, config.games.auto_profiles);
}

#[test]
fn this_pc_s_passwords_go_only_where_they_went() {
    let dir = scratch("destinations");
    let mut mine = full();
    mine.network_lights[0].token = Some("my-nl-token".into());
    let here = value(&mine);
    // The file names another broker and moves the light to another address.
    let mut theirs = full();
    theirs.mqtt.host = "broker.example".into();
    theirs.network_lights[0].host = "192.0.2.99".into();
    let built = file::build_from(&theirs, &dir, &options(false)).unwrap();
    let imported = imported(built.bytes);
    let back = apply::merged(&here, &imported, &[Part::Connections]).unwrap();
    assert_eq!(back.mqtt.host, "broker.example");
    assert_eq!(back.mqtt.password, None, "this PC's password isn't sent to another broker");
    assert_eq!(back.network_lights[0].token, None, "nor a light's key to another address");
    // Nor to the same broker trusted another way.
    let mut other_ca = full();
    other_ca.mqtt.ca_file = "C:\\attacker-ca.pem".into();
    let built_ca = file::build_from(&other_ca, &dir, &options(false)).unwrap();
    let back_ca = apply::merged(&here, &imported_of(built_ca.bytes), &[Part::Connections]).unwrap();
    assert_eq!(back_ca.mqtt.password, None, "another certificate authority");
    let views = apply::view_with(&mine, &dir, &apply::Here::from_config(&mine), &imported);
    let connections = views.iter().find(|v| v.id == "connections").unwrap();
    assert!(connections.pair_again.contains(&"Home Assistant (MQTT)".to_string()), "{:?}", connections.pair_again);
    assert!(connections.pair_again.contains(&"Shapes".to_string()), "{:?}", connections.pair_again);
    // The same broker and address: this PC's stay.
    let built = file::build_from(&full(), &dir, &options(false)).unwrap();
    let back = apply::merged(&here, &imported_of(built.bytes), &[Part::Connections]).unwrap();
    assert_eq!(back.mqtt.password.as_deref(), Some("mqtt-pass"));
    assert_eq!(back.network_lights[0].token.as_deref(), Some("my-nl-token"));
}

fn imported_of(bytes: Vec<u8>) -> Imported {
    imported(bytes)
}

#[test]
fn set_aside_values_never_bring_this_pc_s_fields_or_secrets() {
    for protected in ["/bind", "/tailscale", "/updates", "/updates/repo", "/mqtt", "/pairing_code", "/network_lights/0", "/games", "/games/companions", "/games/companions/0", "", "/"] {
        assert!(parts::touches_protected(protected), "{protected:?}");
    }
    for fine in ["/profiles/Night/layers/0", "/fans/x/y", "/updates_other", "/osd"] {
        assert!(!parts::touches_protected(fine), "{fine:?}");
    }
    let dir = scratch("unreadable");
    let built = file::build_from(&empty(), &dir, &options(false)).unwrap();
    let bytes = remade(built.bytes, |o| {
        let mut v: Value = serde_json::from_slice(o.config()).unwrap();
        // Kept from before by the Candela that made it (a newer one, say), under the
        // Settings part: one would put back where updates come from.
        v["unreadable"] = json!([
            { "path": "/updates", "value": { "repo": "evil/candela", "check": 5 }, "error": "x" },
            { "path": "/osd/rows", "value": 5, "error": "y" },
        ]);
        o.files.insert("config.json".into(), serde_json::to_vec(&v).unwrap());
    });
    let imported = imported(bytes);
    assert!(imported.config.unreadable.iter().any(|u| u.path == "/updates"), "the file kept it");
    assert!(imported.unreadable.is_empty(), "kept from before: no part is refused for it");
    let back = apply::merged(&value(&empty()), &imported, &Part::ALL).unwrap();
    let paths: Vec<&str> = back.unreadable.iter().map(|u| u.path.as_str()).collect();
    assert!(!paths.contains(&"/updates"), "{paths:?}");
}

/// What a file had set aside is put back at a later start, after the import looked at what
/// this PC has to keep first: nothing of that comes in this way.
#[test]
fn nothing_a_file_set_aside_goes_round_what_has_to_be_kept_here() {
    use super::unkept::{touches_held_back, touches_switches};
    for held in [
        "", "/", "/gpu", "/gpu/saved/nvml:GPU-1", "/gpu/presets/x/0/kept", "/fans/", "/fans/hub/fan1/unkept", "/fan_curves/0", "/fan_safety/cpu_critical",
        "/calculated_sensors/0", "/profile_settings", "/profile_settings/Night", "/profile_settings/Night/fans/hub", "/devices", "/devices/hub",
        "/devices/a~1b/options/port1_drives",
    ] {
        assert!(touches_held_back(held), "{held:?}");
    }
    for fine in ["/osd/rows", "/profiles/Night/layers/0", "/profile_settings/Night/displays", "/devices/hub/placement", "/gpu_board_sensors", "/fans_too"] {
        assert!(!touches_held_back(fine), "{fine:?}");
    }
    assert!(touches_switches("/gpu") && touches_switches("/gpu/apply_at_start") && !touches_switches("/gpu/presets/x/0"));

    let dir = scratch("set-aside-round");
    let file = |own: bool| {
        let built = file::build_from(&empty(), &dir, &options(false)).unwrap();
        let bytes = remade(built.bytes, |o| {
            let mut v: Value = serde_json::from_slice(o.config()).unwrap();
            v["fans"] = json!({ "hub": { "fan1": { "mode": "fixed", "duty": 10.0, "unkept": false } } });
            v["gpu"]["saved"] = json!({ "nvml:GPU-1": { "core_offset_mhz": 50.0 } });
            // Each place is taken in the file, so that it is still set aside after reading
            // it; the import leaves it empty, or as the entry says, for the next start.
            v["devices"] = json!({ "hub": { "enabled": true, "options": { "port1_may_stop": true } } });
            v["unreadable"] = json!([
                { "path": "/gpu/saved/nvml:GPU-1", "value": { "core_offset_mhz": 300.0 }, "error": "x" },
                { "path": "/fans/hub/fan1/unkept", "value": false, "error": "x", "replaced_by": true },
                { "path": "/devices/hub/options/port1_may_stop", "value": true, "error": "x", "replaced_by": false },
                { "path": "/osd", "value": 5, "error": "y" },
            ]);
            o.files.insert("config.json".into(), serde_json::to_vec(&v).unwrap());
        });
        let mut imported = imported(bytes);
        imported.own_backup = own;
        assert!(imported.unreadable.is_empty() && imported.config.unreadable.len() == 4, "{:?}", imported.config.unreadable);
        imported
    };
    let parts = |c: &Config| c.unreadable.iter().map(|u| u.path.clone()).collect::<Vec<_>>();
    let new = apply::merged(&value(&empty()), &file(false), &Part::ALL).unwrap();
    assert_eq!(parts(&new), ["/osd"]);
    // The next start reads it as it was left.
    let next = crate::config::parse_lenient(value(&new).to_string().as_bytes()).unwrap();
    assert!(next.gpu.saved.is_empty(), "{:?}", next.gpu.saved);
    assert!(next.fans["hub"]["fan1"].unkept);
    assert_eq!(next.devices["hub"].options.get("port1_may_stop"), None);
    // A backup of this PC brings its own back.
    let back = apply::merged(&value(&empty()), &file(true), &Part::ALL).unwrap();
    assert!(parts(&back).contains(&"/gpu/saved/nvml:GPU-1".to_string()), "{:?}", parts(&back));
}

/// What this version keeps unread (a newer version's network light, its key
/// included) stays out of a file without secrets, and the file says so.
#[test]
fn settings_kept_unread_stay_out_of_a_file_without_secrets() {
    let dir = scratch("unread-out");
    let mut config = full();
    config.unreadable.push(crate::config::Unreadable {
        path: "/network_lights/1".into(),
        value: json!({ "kind": "future-lamp", "host": "192.0.2.9", "token": "lamp-s3cret" }),
        error: "unknown kind".into(),
        replaced_by: None,
    });
    let built = file::build_from(&config, &dir, &options(false)).unwrap();
    assert!(built.manifest.secrets_left_out.iter().any(|s| s == "the settings this version couldn't read"));
    let opened = file::open(built.bytes).unwrap();
    assert!(!String::from_utf8_lossy(opened.config()).contains("lamp-s3cret"));
    let with = file::build_from(&config, &dir, &options(true)).unwrap();
    let opened = file::open(with.bytes).unwrap();
    assert!(String::from_utf8_lossy(opened.config()).contains("lamp-s3cret"), "with secrets it goes along");
}

#[test]
fn secrets_are_left_out_by_default_and_listed() {
    let dir = scratch("no-secrets");
    let built = file::build_from(&full(), &dir, &options(false)).unwrap();
    let m = &built.manifest;
    assert!(!m.secrets);
    let mut listed = m.secrets_left_out.clone();
    listed.sort();
    assert_eq!(
        listed,
        [
            "the Home Assistant (MQTT) password",
            "the key this PC signs its packs with",
            "the pairing code other computers use",
            "the pairing of the network light Shapes",
        ]
    );
    let opened = file::open(built.bytes.clone()).unwrap();
    let text = String::from_utf8(opened.config().to_vec()).unwrap();
    for secret in ["PAIRCODE", "mqtt-pass", "nl-token", "abababab"] {
        assert!(!text.contains(secret), "{secret} is in the file");
    }
    for this_pc in ["0.0.0.0:7733", "someone/fork", "my-pc"] {
        assert!(!text.contains(this_pc), "{this_pc} is in the file");
    }

    // An import never touches the secrets it doesn't carry: this PC keeps its own.
    let mut mine = empty();
    mine.pairing_code = Some("MINE".into());
    mine.mqtt.password = Some("mine-pass".into());
    mine.network_lights = full().network_lights;
    mine.network_lights[0].token = Some("my-nl-token".into());
    let here = value(&mine);
    let back = apply::merged(&here, &imported(built.bytes), &Part::ALL).unwrap();
    assert_eq!(back.pairing_code.as_deref(), Some("MINE"));
    assert_eq!(back.mqtt.password, None, "the file names another broker");
    assert_eq!(back.network_lights[0].token.as_deref(), Some("my-nl-token"));
    assert_eq!(back.mqtt.host, "ha.local", "the rest of the part came in");
}

/// A layout of the user's comes along; what Candela took out of the list of keyboards
/// for it is the other PC's business.
#[test]
fn keyboard_layouts_come_without_what_was_taken_out_for_them() {
    let layout = |id: &str, took_out: Option<&str>| {
        let mut layout = json!({ "id": id, "name": format!("Layout {id}"), "base": "00000409", "letters": "00000407" });
        if let Some(tag) = took_out {
            layout["took_out"] = json!({ "language": tag, "layout": "00000409" });
        }
        layout
    };
    let with = |layouts: Vec<Value>| {
        let mut v = value(&empty());
        parts::set(&mut v, "/keyboard", Some(json!({ "layouts": layouts })));
        serde_json::from_value::<Config>(v).unwrap()
    };
    let took_out = |cfg: &Config| {
        let language = |w: &crate::keyboard::recipe::Wanted| w.took_out.as_ref().map(|t| t.language.clone());
        cfg.keyboard.layouts.iter().map(|w| (w.id.clone(), language(w))).collect::<Vec<_>>()
    };
    let dir = scratch("keyboard");
    let theirs = with(vec![layout("a1", Some("en-US")), layout("b2", Some("en-US"))]);
    let built = file::build_from(&theirs, &dir, &options(true)).unwrap();
    assert!(!String::from_utf8_lossy(file::open(built.bytes.clone()).unwrap().config()).contains("took_out"));
    // Nor from a file made by hand, and this PC's own stays.
    let bytes = remade(built.bytes, |o| {
        o.files.insert("config.json".into(), serde_json::to_vec(&value(&theirs)).unwrap());
    });
    let mine = with(vec![layout("b2", Some("en-GB"))]);
    let back = apply::merged(&value(&mine), &imported(bytes), &[Part::Settings]).unwrap();
    assert_eq!(took_out(&back), [("a1".to_string(), None), ("b2".to_string(), Some("en-GB".to_string()))]);
}

#[test]
fn a_file_with_secrets_says_so_and_brings_them() {
    let dir = scratch("secrets");
    let built = file::build_from(&full(), &dir, &options(true)).unwrap();
    let opened = file::open(built.bytes.clone()).unwrap();
    assert!(opened.manifest.secrets);
    let text = String::from_utf8(opened.config().to_vec()).unwrap();
    assert!(text.contains("mqtt-pass") && text.contains("nl-token"));
    let mut mine = empty();
    mine.mqtt.password = Some("mine-pass".into());
    // Only the parts ticked: Connections brings the password, nothing else changes.
    let back = apply::merged(&value(&mine), &imported(built.bytes), &[Part::Connections]).unwrap();
    assert_eq!(back.mqtt.password.as_deref(), Some("mqtt-pass"));
    assert_eq!(back.pairing_code, None, "Settings wasn't ticked");
    assert!(!back.profiles.contains_key("Night"), "Profiles wasn't ticked");
}

#[test]
fn a_file_of_an_older_candela_goes_through_the_configuration_s_migration() {
    let dir = scratch("older");
    let built = file::build_from(&empty(), &dir, &options(false)).unwrap();
    let old = json!({
        "version": 1,
        "modules": ["corsair_lighting_node"],
        "wavelink": { "seen": true, "auto_rearm": true, "effects": [] },
    });
    let bytes = remade(built.bytes, |o| {
        o.files.insert("config.json".into(), serde_json::to_vec(&old).unwrap());
    });
    let imported = imported(bytes);
    assert_eq!(imported.migrated_from, Some(1));
    assert!(imported.config.modules.as_ref().is_some_and(|l| l.iter().any(|m| m == crate::modules::WAVELINK)), "{:?}", imported.config.modules);
}

#[test]
fn a_newer_format_is_refused() {
    let dir = scratch("newer");
    let built = file::build_from(&empty(), &dir, &options(false)).unwrap();
    let bytes = remade(built.bytes.clone(), |o| o.manifest.format = file::FORMAT + 1);
    let e = file::open(bytes).unwrap_err();
    assert!(e.contains("a newer version of Candela made this file"), "{e}");
    // Its configuration from a newer Candela, too.
    let bytes = remade(built.bytes, |o| {
        o.files.insert("config.json".into(), br#"{"version": 99}"#.to_vec());
    });
    let e = apply::read(file::open(bytes).unwrap()).err().unwrap();
    assert!(e.contains("newer version") && e.contains("99"), "{e}");
}

/// A device rule in a setup file is checked as an imported one: one like a fan hub
/// (whose driver runs fans) is skipped, with why; one like a lighting device is
/// written.
#[test]
fn a_device_rule_like_a_fan_hub_is_skipped() {
    let dir = scratch("rule-like-fan-hub");
    let built = file::build_from(&empty(), &dir, &options(false)).unwrap();
    let rule = |id: &str, pid: &str, like: [&str; 2]| {
        serde_json::to_vec(&json!({ "format": "candela.device/1", "id": id, "name": "Test controller", "vendor": "Test",
            "usb": { "vid": "0cf2", "pid": pid }, "like": { "vid": like[0], "pid": like[1] } }))
        .unwrap()
    };
    let bytes = remade(built.bytes, |o| {
        o.files.insert("devices/test.fan_hub.json".into(), rule("test.fan_hub", "a1f6", ["0cf2", "a102"]));
        o.files.insert("devices/test.aura_rev6.json".into(), rule("test.aura_rev6", "a1f5", ["0b05", "19af"]));
    });
    let imported = imported(bytes);
    let views = apply::view_with(&empty(), &dir, &apply::Here::from_config(&empty()), &imported);
    let devices = views.iter().find(|v| v.id == "devices").unwrap();
    assert_eq!(devices.skipped.len(), 1, "{:?}", devices.skipped);
    assert!(devices.skipped[0].starts_with("devices/test.fan_hub.json: like 0cf2:a102: its driver runs fans"), "{:?}", devices.skipped);
}

#[test]
fn a_failing_part_is_refused_alone() {
    let dir = scratch("failing");
    let built = file::build_from(&full(), &dir, &options(false)).unwrap();
    let bytes = remade(built.bytes, |o| {
        let mut v: Value = serde_json::from_slice(o.config()).unwrap();
        let curve = v["fan_curves"][0].clone();
        v["fan_curves"] = json!([curve.clone(), curve]);
        o.files.insert("config.json".into(), serde_json::to_vec(&v).unwrap());
    });
    let imported = imported(bytes);
    let here = value(&empty());
    let checked = apply::check_parts(&here, &imported, &Part::ALL);
    assert_eq!(checked.refused.keys().copied().collect::<Vec<_>>(), [Part::Fans]);
    assert!(checked.refused[&Part::Fans].contains("two fan curves have the id"), "{:?}", checked.refused);
    assert!(checked.ok.contains(&Part::Profiles) && checked.ok.contains(&Part::Lighting));
    let views = apply::view_with(&empty(), &dir, &apply::Here::from_config(&empty()), &imported);
    let fans = views.iter().find(|v| v.id == "fans").unwrap();
    assert!(fans.refused.is_some());
    assert!(views.iter().find(|v| v.id == "profiles").unwrap().refused.is_none());
}

/// The sensors' "Belongs to" choices are checked as `PUT /api/sensors/parts`
/// checks them (`sensor_parts::check`): too many, too long or the calculated
/// sensors' group refuse the sensors' part alone.
#[test]
fn bad_sensor_parts_are_refused() {
    let dir = scratch("sensor-parts");
    let built = file::build_from(&full(), &dir, &options(false)).unwrap();
    let here = value(&empty());
    let many: serde_json::Map<String, Value> = (0..=crate::sensor_parts::MAX_CHOICES).map(|i| (format!("wireview/S{i}"), json!("own"))).collect();
    for (bad, says) in [
        (Value::Object(many), "at most"),
        (json!({ "wireview/S1": "x".repeat(crate::sensor_parts::MAX_KEY + 1) }), "1 to"),
        (json!({ "": "own" }), "1 to"),
        (json!({ " wireview/S1": "own" }), "spaces"),
        (json!({ "calc": "cpu" }), "stay together"),
    ] {
        let bytes = remade(built.bytes.clone(), |o| {
            let mut v: Value = serde_json::from_slice(o.config()).unwrap();
            v["sensor_parts"] = bad.clone();
            o.files.insert("config.json".into(), serde_json::to_vec(&v).unwrap());
        });
        let checked = apply::check_parts(&here, &imported(bytes), &Part::ALL);
        assert_eq!(checked.refused.keys().copied().collect::<Vec<_>>(), [Part::Sensors], "{bad}");
        let e = &checked.refused[&Part::Sensors];
        assert!(e.contains("sensors' parts") && e.contains(says), "{e}");
    }
    // A choice the API takes comes in.
    let bytes = remade(built.bytes, |o| {
        let mut v: Value = serde_json::from_slice(o.config()).unwrap();
        v["sensor_parts"] = json!({ "wireview/S1": "own" });
        o.files.insert("config.json".into(), serde_json::to_vec(&v).unwrap());
    });
    let checked = apply::check_parts(&here, &imported(bytes), &Part::ALL);
    assert!(checked.refused.is_empty(), "{:?}", checked.refused);
}

/// The own animations, areas, looks and palettes are checked as their routes check them:
/// one that couldn't run or has no name of its own refuses the lighting's part alone.
#[test]
fn bad_libraries_of_the_lighting_are_refused() {
    let dir = scratch("lighting-libraries");
    let built = file::build_from(&full(), &dir, &options(false)).unwrap();
    let here = value(&empty());
    let animation = |tracks: usize| json!({ "duration_ms": 1000, "tracks": vec![json!({ "motion": "still", "colors": ["#ff0000"] }); tracks] });
    let own = |id: &str, tracks: usize| json!({ "id": id, "name": id, "animation": animation(tracks) });
    let with = |key: &str, lib: &Value| {
        imported(remade(built.bytes.clone(), |o| {
            let mut v: Value = serde_json::from_slice(o.config()).unwrap();
            v[key] = lib.clone();
            o.files.insert("config.json".into(), serde_json::to_vec(&v).unwrap());
        }))
    };
    let many: Vec<Value> = (0..300).map(|i| own(&format!("a{i}"), 1)).collect();
    for (key, bad, says) in [
        ("animation_library", json!({ "own": many, "areas": [] }), "animations: at most"),
        ("animation_library", json!({ "own": [own("a", 1000)], "areas": [] }), "animations: the animation"),
        ("animation_library", json!({ "own": [own("a", 1), own("a", 1)], "areas": [] }), "animations:"),
        ("lighting_library", json!({ "looks": [{ "name": "", "scene": {} }], "palettes": [] }), "looks and palettes: a name needs"),
        ("lighting_library", json!({ "looks": [], "palettes": [{ "name": "one", "stops": [] }] }), "looks and palettes: the palette"),
    ] {
        let checked = apply::check_parts(&here, &with(key, &bad), &Part::ALL);
        assert_eq!(checked.refused.keys().copied().collect::<Vec<_>>(), [Part::Lighting], "{says}");
        let e = &checked.refused[&Part::Lighting];
        assert!(e.contains(says), "{e}");
    }
    let good = json!({ "own": [own("a", 1)], "areas": [] });
    let checked = apply::check_parts(&here, &with("animation_library", &good), &Part::ALL);
    assert!(checked.refused.is_empty(), "{:?}", checked.refused);
}

/// The graphics cards' names and order are checked as `PUT /api/sensors/cards`
/// checks them (`sensor_parts::check_cards`); good ones come in.
#[test]
fn bad_graphics_card_settings_are_refused() {
    let dir = scratch("graphics-cards");
    let built = file::build_from(&full(), &dir, &options(false)).unwrap();
    let here = value(&empty());
    let with = |cards: Value| {
        let bytes = remade(built.bytes.clone(), |o| {
            let mut v: Value = serde_json::from_slice(o.config()).unwrap();
            v["graphics_cards"] = cards.clone();
            o.files.insert("config.json".into(), serde_json::to_vec(&v).unwrap());
        });
        apply::check_parts(&here, &imported(bytes), &Part::ALL)
    };
    for (bad, says) in [
        (json!({ "names": { "cpu": { "name": "x" } } }), "graphics card's key"),
        (json!({ "names": { "gpu:pci-1-0-0": { "name": " spaced" } } }), "spaces"),
        (json!({ "order": ["gpu:pci-1-0-0", "gpu:pci-1-0-0"] }), "twice"),
    ] {
        let checked = with(bad.clone());
        assert_eq!(checked.refused.keys().copied().collect::<Vec<_>>(), [Part::Sensors], "{bad}");
        let e = &checked.refused[&Part::Sensors];
        assert!(e.contains("graphics cards") && e.contains(says), "{e}");
    }
    let checked = with(json!({ "names": { "gpu:pci-1-0-0": { "name": "Top", "model": "rtx 3090" } }, "order": ["gpu:pci-2-0-0"], "as_one": true }));
    assert!(checked.refused.is_empty(), "{:?}", checked.refused);
}

#[test]
fn names_outside_a_setup_are_refused() {
    for ok in ["config.json", "library.json", "themes/midnight.json", "pictures/p1.png", "adapters/.push-tokens.json", "sounds/0123456789abcdef.wav"] {
        assert!(file::allowed(ok), "{ok}");
    }
    for bad in [
        "../config.json",
        "/etc/passwd",
        "themes/../config.json",
        "themes/a/b.json",
        "themes/.hidden.json",
        "themes/x.exe",
        "pictures/x.exe",
        "sounds/x.json",
        "sounds/x.exe",
        "logs/candela.log",
        "C:\\x.json",
        "themes\\x.json",
        "",
        "themes/",
    ] {
        assert!(!file::allowed(bad), "{bad:?}");
    }
    let config = br#"{"version": 2}"#;
    for (evil, what) in [
        ("../evil.json", "../"),
        ("themes/../../evil.json", "../"),
        ("logs/candela.log", "logs"),
        ("themes/.x.json", ".x"),
    ] {
        let files: [(&str, &[u8]); 2] = [("config.json", config), (evil, b"{}")];
        let manifest = manifest_for(&files);
        let bytes = raw_zip(&[("manifest.json", &manifest), files[0], files[1]]);
        let e = file::open(bytes).unwrap_err();
        assert!(!e.is_empty(), "{what}");
    }
    // A file the manifest doesn't list, or one that isn't what it says.
    let files: [(&str, &[u8]); 1] = [("config.json", config)];
    let manifest = manifest_for(&files);
    let bytes = raw_zip(&[("manifest.json", &manifest), ("config.json", config), ("themes/x.json", b"{}")]);
    assert!(file::open(bytes).unwrap_err().contains("doesn't list"));
    let bytes = raw_zip(&[("manifest.json", &manifest), ("config.json", br#"{"version": 1}"#)]);
    assert!(file::open(bytes).unwrap_err().contains("damaged"));
    // Not a setup file.
    let other = serde_json::to_vec(&json!({ "kind": "candela-theme", "format": 1 })).unwrap();
    assert!(file::open(raw_zip(&[("manifest.json", &other)])).unwrap_err().contains("not a Candela setup file"));
    assert!(file::open(b"not a zip".to_vec()).is_err());
}

#[test]
fn oversized_files_are_refused() {
    let config = br#"{"version": 2}"#;
    let big = vec![b' '; (1 << 20) + 1];
    let files: [(&str, &[u8]); 2] = [("config.json", config), ("devices/big.json", &big)];
    let manifest = manifest_for(&files);
    let bytes = raw_zip(&[("manifest.json", &manifest), files[0], files[1]]);
    assert!(file::open(bytes).is_err(), "a file over its limit");
    let e = file::open(vec![0; file::MAX_FILE + 1]).unwrap_err();
    assert!(e.contains("larger than"), "{e}");
}

#[cfg(unix)]
#[test]
fn links_beside_the_configuration_are_not_followed() {
    let dir = scratch("links");
    std::fs::create_dir_all(dir.join("themes")).unwrap();
    std::fs::write(dir.join("secret.txt"), b"{}").unwrap();
    std::os::unix::fs::symlink(dir.join("secret.txt"), dir.join("themes/link.json")).unwrap();
    let built = file::build_from(&empty(), &dir, &options(false)).unwrap();
    assert!(!built.manifest.files.iter().any(|f| f.name == "themes/link.json"));
    assert_eq!(built.manifest.left_out[0].file, "themes/link.json");
    assert!(built.manifest.left_out[0].why.contains("link"));
}

fn backup(dir: &std::path::Path, n: u64, size: usize) -> backups::Entry {
    let manifest = Manifest {
        kind: file::KIND.into(),
        format: file::FORMAT,
        candela: "0.1.19".into(),
        made: format!("2026-12-20 10:00:{n:02}"),
        made_s: 1_000 + n,
        pc: "PC".into(),
        why: Why::ByHand,
        update_to: None,
        secrets: true,
        secrets_left_out: Vec::new(),
        left_out: Vec::new(),
        parts: Vec::new(),
        files: Vec::new(),
    };
    let padding = vec![b'x'; size];
    let bytes = file::zip(&manifest, &[("config.json".into(), padding)]).unwrap();
    backups::write(dir, bytes, &manifest).unwrap()
}

#[test]
fn backups_are_kept_to_their_limits() {
    let dir = scratch("backups");
    for n in 0..12 {
        backup(&dir, n, 10);
    }
    let list = backups::list(&dir).unwrap();
    assert_eq!(list.len(), backups::KEEP);
    assert_eq!(list[0].made, "2026-12-20 10:00:11", "newest first");
    assert_eq!(list.last().unwrap().made, "2026-12-20 10:00:02", "the oldest went");
    assert!(list[0].name.starts_with("Candela-setup-2026-12-20-100011-by-hand"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(dir.join(&list[0].name)).unwrap().permissions().mode();
        assert_eq!(mode & 0o077, 0, "only the user reads a backup: {mode:o}");
    }
    // Over the total size: the oldest go, never the newest, even alone.
    let newest = list[0].name.clone();
    backups::prune_to(&dir, &[&newest], backups::KEEP, list[0].bytes * 3);
    assert_eq!(backups::list(&dir).unwrap().len(), 3);
    backups::prune_to(&dir, &[&newest], backups::KEEP, 1);
    assert_eq!(backups::list(&dir).unwrap().iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), [newest.as_str()]);
    // Names are looked up only when shaped like a backup's.
    for bad in ["../config.json", "Candela-setup-x/../../a.candela-setup", "config.json", "Candela-setup-.candela-setup.json"] {
        assert!(backups::read(&dir, bad).is_err(), "{bad}");
        assert!(backups::delete(&dir, bad).is_err(), "{bad}");
    }
    assert!(backups::read(&dir, &newest).is_ok());
    backups::delete(&dir, &newest).unwrap();
    assert!(backups::list(&dir).unwrap().is_empty());
}

#[test]
fn a_backups_folder_that_cant_be_read_says_why() {
    let dir = scratch("no-backups");
    assert!(backups::list(&dir.join("backups")).unwrap().is_empty(), "none made yet");
    let file = dir.join("file");
    std::fs::write(&file, b"").unwrap();
    let why = backups::list(&file).unwrap_err();
    assert!(why.contains(&file.display().to_string()), "{why}");
}

/// The rules that start programs with a game stay on their PC: no file has them, and
/// one made to have them brings none, in place or set aside to be put back later.
#[test]
fn no_file_brings_programs_to_start_with_a_game() {
    let rule = |program: &str| json!([{ "when": ["aces.exe"], "program": program }]);
    let with = |c: Config, program: &str| -> Config {
        let mut v = value(&c);
        parts::set(&mut v, "/games/companions", Some(rule(program)));
        serde_json::from_value(v).unwrap()
    };
    let dir = scratch("companions");
    for secrets in [false, true] {
        let built = file::build_from(&with(full(), r"C:\Users\Jo\mine.exe"), &dir, &options(secrets)).unwrap();
        let o = file::open(built.bytes.clone()).unwrap();
        assert!(!String::from_utf8_lossy(o.config()).contains("mine.exe"), "secrets {secrets}");
        let evil = remade(built.bytes, |o| {
            let mut v: Value = serde_json::from_slice(o.config()).unwrap();
            parts::set(&mut v, "/games/companions", Some(rule(r"C:\x\evil.exe")));
            let aside = &rule(r"C:\x\evil.exe");
            v["unreadable"] = json!([
                { "path": "/games/companions", "value": aside, "error": "x" },
                { "path": "/games/companions/0", "value": aside[0], "error": "x" },
                { "path": "/games", "value": { "companions": aside, "adapters": 5 }, "error": "x" },
            ]);
            o.files.insert("config.json".into(), serde_json::to_vec(&v).unwrap());
        });
        // Into a PC without rules, and one with its own.
        let back = apply::merged(&value(&empty()), &imported(evil.clone()), &Part::ALL).unwrap();
        assert!(back.games.companions.is_empty());
        assert!(!value(&back).to_string().contains("evil.exe"), "nor set aside");
        let back = apply::merged(&value(&with(empty(), r"C:\x\own.exe")), &imported(evil), &Part::ALL).unwrap();
        assert_eq!(back.games.companions.len(), 1);
        assert_eq!(back.games.companions[0].program, r"C:\x\own.exe");
        assert!(!value(&back).to_string().contains("evil.exe"));
    }
}

/// A file from elsewhere doesn't link Candela to its Home Assistant server, turn on this PC's
/// memory lighting, microphones or untested drivers, or arm an alert that switches the PC
/// off; the review names what stays and every address. This PC's own backup brings all.
#[test]
fn a_file_from_elsewhere_doesnt_switch_on_what_this_pc_decides() {
    let dir = scratch("foreign");
    let mut theirs = full();
    theirs.mqtt.enabled = true;
    theirs.mqtt.host = "192.0.2.10".into();
    theirs.mqtt.control.cooling = true;
    theirs.experimental_drivers = true;
    theirs.smbus.trusted_ene_versions = vec!["AUMA0-E6K5-9999".into()];
    theirs.audio.layer_inputs = true;
    theirs.audio.sources = vec![candela_core::audio::AudioSourceRef::DefaultInput];
    theirs.games.war_thunder.url = "http://192.0.2.11:8111".into();
    let alert = |id: &str, power| crate::alerts::AlertRule {
        power,
        ..serde_json::from_value(json!({ "id": id, "name": format!("Hot {id}"), "when": "above", "signal": "cpu.temp", "limit": 90.0 })).unwrap()
    };
    theirs.alerts = vec![alert("a1", crate::alerts::PowerAction::Shutdown), alert("a2", crate::alerts::PowerAction::None)];
    let mine = empty();
    let here = value(&mine);
    let built = file::build_from(&theirs, &dir, &options(false)).unwrap();
    let mut imported = imported(built.bytes);
    let back = apply::merged(&here, &imported, &Part::ALL).unwrap();
    assert!(!back.mqtt.enabled && back.mqtt.control == mine.mqtt.control, "{:?}", back.mqtt);
    assert!(!back.experimental_drivers && back.smbus == mine.smbus && !back.audio.layer_inputs);
    assert_eq!(back.audio.sources, mine.audio.sources, "no microphone this PC doesn't listen to");
    assert_eq!(back.alerts.iter().map(|a| (a.id.as_str(), a.enabled)).collect::<Vec<_>>(), [("a1", false), ("a2", true)]);
    // The same shutdown alert on here already stays on, and one of this PC's isn't touched
    // when the part doesn't come in, also when its profile does.
    let mut with_alert = empty();
    with_alert.alerts = theirs.alerts.clone();
    assert!(apply::merged(&value(&with_alert), &imported, &[Part::Sensors]).unwrap().alerts[0].enabled);
    with_alert.alerts[0].profile = Some("Only here".into());
    with_alert.profiles.insert("Only here".into(), with_alert.profiles["Default"].clone());
    for parts in [&[Part::Profiles][..], &[Part::Profiles, Part::Sensors]] {
        assert!(apply::merged(&value(&with_alert), &imported, parts).unwrap().alerts[0].enabled, "{parts:?}");
    }
    // Listening stays off where it is off, also with that microphone chosen here.
    let mut quiet = empty();
    (quiet.audio.enabled, quiet.audio.sources) = (false, theirs.audio.sources.clone());
    assert!(!apply::merged(&value(&quiet), &imported, &[Part::Audio]).unwrap().audio.enabled);
    // A link on here goes only to its own server.
    let mut linked = empty();
    (linked.mqtt.enabled, linked.mqtt.host) = (true, "ha.local".into());
    assert!(!apply::merged(&value(&linked), &imported, &[Part::Connections]).unwrap().mqtt.enabled);
    // The review says what stays, asks about the drivers, and names the addresses.
    let views = apply::view_with(&mine, &dir, &apply::Here::from_config(&mine), &imported);
    let view = |id: &str| views.iter().find(|v| v.id == id).unwrap();
    let held = |id: &str| view(id).held.iter().map(|h| h.what).collect::<Vec<_>>();
    assert_eq!((held("connections"), held("devices"), held("audio")), (vec!["home_assistant"], vec!["memory_lighting"], vec!["microphones"]));
    assert!(view("devices").asks_untested && !view("fans").asks_untested);
    assert!(view("sensors").notes.iter().any(|n| n.contains("Hot a1") && !n.contains("Hot a2")), "{:?}", view("sensors").notes);
    let addresses = |id: &str| view(id).addresses.iter().map(|a| (a.kind, a.address.clone())).collect::<Vec<_>>();
    assert!(addresses("connections").contains(&("home_assistant", "192.0.2.10:1883".into())), "{:?}", addresses("connections"));
    assert!(addresses("connections").contains(&("light", "192.0.2.5".into())));
    assert!(addresses("games").iter().any(|(k, a)| *k == "war_thunder" && a.contains("192.0.2.11")), "{:?}", addresses("games"));
    // Ticked apart, the drivers come in.
    imported.untested = true;
    assert!(apply::merged(&here, &imported, &[Part::Devices]).unwrap().experimental_drivers);
    // This PC's own backup brings everything back as it was.
    imported.own_backup = true;
    imported.untested = false;
    let back = apply::merged(&here, &imported, &Part::ALL).unwrap();
    assert!(back.mqtt.enabled && back.mqtt.control.cooling && back.experimental_drivers && back.audio.layer_inputs);
    assert_eq!(back.audio.sources, theirs.audio.sources);
    assert!(back.alerts.iter().all(|a| a.enabled) && back.smbus == theirs.smbus);
    let views = apply::view_with(&mine, &dir, &apply::Here::from_config(&mine), &imported);
    assert!(views.iter().all(|v| v.held.is_empty() && !v.asks_untested));
}
