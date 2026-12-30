//! The routes of a game's keys in the demo, the answers for a made-up PC (which must
//! never hold a path), what a hotkey does in a game, and `candela keys check`.

use super::find::tests::{env, put};
use super::*;
use crate::web::tests::TestApp;
use axum::http::StatusCode;
use std::fs;

async fn get(app: &TestApp, uri: &str) -> (StatusCode, Value) {
    app.call("GET", uri, None, &[]).await
}

#[tokio::test]
async fn the_demo_lists_its_made_up_games_in_each_state() {
    let app = TestApp::made("game-keys-list", |_| {});
    let (status, v) = get(&app, "/api/games/keys").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(v, json!({ "games": [
        { "id": "demo_rally", "name": "Lumen Rally", "state": "read", "experimental": true,
          "complete": true, "holds": "all", "actions": 19, "bound": 18,
          "file": { "name": "controls.cfg", "changed": 1_798_128_000 } },
        { "id": "demo_patrol", "name": "Harbor Patrol", "state": "read", "experimental": true,
          "complete": false, "holds": "changes", "actions": 8, "bound": 7,
          "file": { "name": "settings.blk", "changed": 1_798_124_400, "from": "TEST" } },
        { "id": "demo_quarry", "name": "Quarry Tycoon", "state": "cant_read", "experimental": true,
          "error": { "text": "The file ends in the middle of a binding.", "line": 212 } },
    ] }));
    // Paired computers read it, like the keyboards.
    let (status, _) = app.lan_call("GET", "/api/games/keys", None).await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn one_game_comes_with_its_keys_and_an_unknown_one_is_not_found() {
    let app = TestApp::made("game-keys-one", |_| {});
    let (status, v) = get(&app, "/api/games/keys/demo_patrol").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!((v["state"].as_str(), v["complete"].as_bool(), v["holds"].as_str(), v["preset"].as_str(), v["layout"].as_str()), (Some("read"), Some(false), Some("changes"), Some("standard_v2"), Some("de-DE")));
    assert_eq!(v["groups"], json!([{ "id": "ship", "name": "Ship" }, { "id": "crew", "name": "Crew" }]));
    let torpedo = v["actions"].as_array().unwrap().iter().find(|a| a["id"] == "torpedo").unwrap();
    assert_eq!(torpedo, &json!({ "id": "torpedo", "name": "Torpedo", "group": "ship", "changed": true,
        "bindings": [[{ "key": "KeyQ" }, { "key": "KeyE" }]] }));
    let flags = v["actions"].as_array().unwrap().iter().find(|a| a["id"] == "signal_flags").unwrap();
    assert_eq!(flags["bindings"], json!([[{ "other": "Key 250" }]]));
    assert_eq!(v["unknown"], 1);
    assert_eq!(v["file"], json!({ "name": "settings.blk", "changed": 1_798_124_400, "from": "TEST" }));
    // Another state: the same fields, empty.
    let (_, v) = get(&app, "/api/games/keys/demo_quarry").await;
    assert_eq!(v, json!({ "id": "demo_quarry", "name": "Quarry Tycoon", "state": "cant_read", "experimental": true,
        "complete": false, "holds": "all", "preset": null, "layout": null, "groups": [], "actions": [], "unknown": 0, "file": null,
        "error": { "text": "The file ends in the middle of a binding.", "line": 212 } }));
    let (status, _) = get(&app, "/api/games/keys/war_thunder").await;
    assert_eq!(status, StatusCode::NOT_FOUND, "the demo has its made-up games only");
    let (status, _) = get(&app, "/api/games/keys/nope").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

/// A made-up PC whose user is called `Ann-Secret-Name`; Star Citizen in two installs, War
/// Thunder read, Elite's file broken.
fn made_up_pc(name: &str) -> (PathBuf, Env) {
    let dir = std::env::temp_dir().join(format!("candela-game-keys-{name}-{}", std::process::id())).join("Ann-Secret-Name");
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let e = env(&dir);
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../candela-games/tests/fixtures/keys");
    let sc = dir.join("Program Files/Roberts Space Industries/StarCitizen");
    for install in ["LIVE", "PTU"] {
        put(&sc.join(install).join("Data.p4k"), "p4k");
        let maps = sc.join(install).join("USER/Client/0/Profiles/default/actionmaps.xml");
        fs::create_dir_all(maps.parent().unwrap()).unwrap();
        fs::copy(fixtures.join("star_citizen_actionmaps.xml"), &maps).unwrap();
    }
    // PTU's changed last.
    fs::File::options().write(true).open(sc.join("LIVE/USER/Client/0/Profiles/default/actionmaps.xml")).unwrap().set_modified(UNIX_EPOCH + std::time::Duration::from_secs(1_790_000_000)).unwrap();
    let wt = e.documents[1].join("My Games/WarThunder/Saves/last/production/machine.blk");
    fs::create_dir_all(wt.parent().unwrap()).unwrap();
    fs::copy(fixtures.join("war_thunder_machine.blk"), &wt).unwrap();
    put(&e.vars["LOCALAPPDATA"].join("Frontier Developments/Elite Dangerous/Options/Bindings/Custom.4.2.binds"), "<Root");
    (dir, e)
}

#[test]
fn no_answer_holds_a_path() {
    let (dir, e) = made_up_pc("no-path");
    let letters = Letters::american();
    let seen: Vec<Seen> = keys::builtin().iter().map(|d| see(&e, d, &letters)).collect();
    let sc = seen.iter().find(|s| s.id == "star_citizen").unwrap();
    assert_eq!((sc.state, sc.file.as_ref().and_then(|f| f.from.as_deref())), (GameState::Read, Some("PTU")), "the install changed last");
    assert_eq!(seen.iter().find(|s| s.id == "war_thunder").unwrap().state, GameState::Read);
    assert_eq!(seen.iter().find(|s| s.id == "elite").unwrap().state, GameState::CantRead);
    let mut answers: Vec<Value> = seen.iter().map(listed).collect();
    answers.extend(seen.iter().map(whole));
    let text = serde_json::to_string(&answers).unwrap();
    assert!(text.contains(r#""from":"PTU""#), "{text}");
    for word in ["Ann-Secret-Name", "Program Files", "USER", "My Games", "Frontier", "candela-game-keys", "Users"] {
        assert!(!text.contains(word), "{word} in an answer");
    }
    // A file is named by its last part; `from` is a word of the description's.
    for s in &seen {
        if let Some(f) = &s.file {
            assert!(!f.name.contains(['/', '\\']), "{}", f.name);
            assert!(f.from.as_ref().is_none_or(|w| keys::by_id(&s.id).unwrap().installs.contains(w)));
        }
    }
    let _ = fs::remove_dir_all(dir.parent().unwrap());
}

/// War Thunder's file in the folder of an account, named by its number, whose preset is a
/// path with the user's name: neither the number nor the name is in an answer, an error
/// or a line of `candela keys check`.
#[test]
fn an_account_s_number_and_the_user_s_name_stay_out_of_every_answer() {
    let (dir, e) = made_up_pc("account");
    let letters = Letters::american();
    let desc = keys::by_id("war_thunder").unwrap();
    let saves = e.documents[1].join("My Games/WarThunder/Saves");
    let file = saves.join("90817263/production/machine.blk");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    let fixture = fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../candela-games/tests/fixtures/keys/war_thunder_machine.blk")).unwrap();
    let preset = "config/hotkeys/hotkey.keyboard_shooter_ver3.blk";
    assert!(fixture.contains(preset));
    fs::write(&file, fixture.replace(preset, "C:/Users/Ann-Secret-Name/Documents/90817263/hotkey.mine.blk")).unwrap();
    put(&saves.join("lastlogin.blk"), "uid:i64=90817263\r\n");
    let clean = |what: &str, text: &str| {
        for word in ["90817263", "Ann-Secret-Name", "Users", "Documents"] {
            assert!(!text.contains(word), "{word} in {what}: {text}");
        }
    };
    let s = see(&e, desc, &letters);
    assert_eq!((s.state, s.file.as_ref().map(|f| f.name.as_str())), (GameState::Read, Some("machine.blk")));
    assert_eq!(s.keys.as_ref().unwrap().preset, None, "a preset that is a path is left out");
    clean("the list", &listed(&s).to_string());
    clean("the game", &whole(&s).to_string());
    let path = file.to_str().unwrap();
    let (code, out, err) = run_cli(&["check", "war_thunder", path]);
    assert_eq!((code, err.as_str()), (0, ""));
    assert!(out.starts_with("War Thunder (war_thunder), machine.blk\n") && out.contains("Preset: -\n"), "{out}");
    clean("keys check", &out);
    // Broken, and gone.
    fs::write(&file, "content{\n  controls{\n    hotkeys{\n      ID_BAILOUT{\n").unwrap();
    let s = see(&e, desc, &letters);
    assert_eq!(s.state, GameState::CantRead);
    clean("an error", &listed(&s).to_string());
    clean("an error", &whole(&s).to_string());
    let (code, out, err) = run_cli(&["check", "war_thunder", path]);
    assert_eq!((code, out.as_str()), (1, ""));
    assert!(err.starts_with("War Thunder can't read machine.blk: "), "{err}");
    clean("keys check", &err);
    fs::remove_file(&file).unwrap();
    let (code, _, err) = run_cli(&["check", "war_thunder", path]);
    assert_eq!((code, err.as_str()), (2, "error: machine.blk can't be read: The file can't be opened.\n"));
    let (code, _, err) = run_cli(&["check", saves.join("90817263/mine.json").to_str().unwrap(), path]);
    assert_eq!((code, err.as_str()), (2, "error: the description mine.json can't be read: The file can't be opened.\n"));
    let _ = fs::remove_dir_all(dir.parent().unwrap());
}

#[test]
fn a_link_is_told_by_its_kind_in_the_answer() {
    let link = candela_core::files::link_error(std::path::Path::new("C:/Users/Ann-Secret-Name/link.blk"));
    assert_eq!(read_error(&link), "The file is a link, which Candela doesn't follow with administrator rights.");
    // Words about a link, or a folder named so, don't make one.
    assert_eq!(read_error(&std::io::Error::other("D:/links/machine.blk is not a file")), "The file can't be opened.");
    assert_eq!(read_error(&std::io::Error::from(std::io::ErrorKind::PermissionDenied)), "Candela may not open the file.");
}

#[test]
fn a_file_is_read_again_only_when_it_changed() {
    let (dir, e) = made_up_pc("again");
    let letters = Letters::american();
    let desc = keys::by_id("war_thunder").unwrap();
    let first = see(&e, desc, &letters);
    let file = e.documents[1].join("My Games/WarThunder/Saves/last/production/machine.blk");
    // The same time and size: what was read stays, though the bytes changed.
    let modified = fs::metadata(&file).unwrap().modified().unwrap();
    let mut bytes = fs::read(&file).unwrap();
    let at = bytes.windows(2).position(|w| w == b"36").unwrap();
    bytes[at..at + 2].copy_from_slice(b"37");
    fs::write(&file, &bytes).unwrap();
    fs::File::options().write(true).open(&file).unwrap().set_modified(modified).unwrap();
    assert_eq!(see(&e, desc, &letters).keys, first.keys);
    // Another time: read again.
    fs::File::options().write(true).open(&file).unwrap().set_modified(modified + std::time::Duration::from_secs(5)).unwrap();
    assert_ne!(see(&e, desc, &letters).keys, first.keys);
    let _ = fs::remove_dir_all(dir.parent().unwrap());
}

#[test]
fn a_hotkey_matches_a_binding_of_exactly_its_keys() {
    let k = |p: &'static str| Part::Key(p);
    let m = |b: &str| Part::Mouse(b.into());
    let j = Input::Key("KeyJ");
    let none = [false; 4];
    assert!(is_exactly(&[k("KeyJ")], j, none));
    assert!(!is_exactly(&[k("KeyJ")], j, [true, true, false, false]), "Ctrl+Alt+J isn't a plain J");
    assert!(!is_exactly(&[k("ControlLeft"), k("AltLeft"), k("KeyJ")], j, none));
    assert!(is_exactly(&[k("ControlRight"), k("AltLeft"), k("KeyJ")], j, [true, true, false, false]), "either side's Ctrl");
    assert!(!is_exactly(&[k("ControlLeft"), k("ControlRight"), k("KeyJ")], j, [true, false, false, false]));
    assert!(!is_exactly(&[k("KeyQ"), k("KeyE")], Input::Key("KeyE"), none), "two keys held together");
    assert!(!is_exactly(&[k("KeyJ"), Part::Other("held".into())], j, none));
    assert!(!is_exactly(&[m("back")], j, none));
    assert!(!is_exactly(&[], j, none));
    // A button of the mouse, as a hotkey can be one.
    let back = Input::Mouse("back");
    assert!(is_exactly(&[m("back")], back, none));
    assert!(is_exactly(&[k("ControlLeft"), m("back")], back, [true, false, false, false]));
    assert!(!is_exactly(&[k("ControlLeft"), m("back")], back, none), "Ctrl+Back isn't a plain Back");
    assert!(!is_exactly(&[m("forward")], back, none));
    assert!(!is_exactly(&[m("back"), m("forward")], back, none), "two buttons held together");
    assert!(!is_exactly(&[k("KeyJ"), m("back")], back, none));
    assert!(!is_exactly(&[k("back")], back, none), "a key isn't a button of the same name");
    assert!(!is_exactly(&[m("KeyJ")], j, none));
}

#[test]
fn the_demo_s_games_say_what_a_key_does_there() {
    let app = TestApp::made("game-keys-doing", |_| {});
    let doing = |input, held| doing(&app.state, input, held);
    let (none, ctrl, shift) = ([false; 4], [true, false, false, false], [false, false, true, false]);
    assert_eq!(doing(Input::Key("KeyW"), none), vec![json!({ "id": "demo_rally", "name": "Lumen Rally", "actions": ["Accelerate"] })]);
    assert_eq!(doing(Input::Key("KeyI"), ctrl), vec![json!({ "id": "demo_rally", "name": "Lumen Rally", "actions": ["Telemetry"] })]);
    assert!(doing(Input::Key("KeyI"), none).is_empty(), "Telemetry is Ctrl+I");
    assert_eq!(doing(Input::Key("KeyW"), shift), vec![json!({ "id": "demo_patrol", "name": "Harbor Patrol", "actions": ["Full ahead"] })]);
    let ids: Vec<String> = doing(Input::Key("KeyL"), none).iter().map(|g| g["id"].as_str().unwrap().to_string()).collect();
    assert_eq!(ids, ["demo_patrol"]);
    assert!(doing(Input::Key("F12"), none).is_empty());
    // A button of the mouse.
    assert_eq!(doing(Input::Mouse("back"), none), vec![json!({ "id": "demo_rally", "name": "Lumen Rally", "actions": ["Boost"] })]);
    assert!(doing(Input::Mouse("back"), ctrl).is_empty());
    assert!(doing(Input::Mouse("middle"), none).is_empty());
}

#[test]
fn a_key_with_many_actions_in_a_game_says_how_many_more() {
    let names = ["a", "b", "c", "d", "e", "f", "g", "h"];
    assert_eq!(told("g", "G", names.to_vec()), json!({ "id": "g", "name": "G", "actions": ["a", "b", "c", "d", "e", "f"], "more": 2 }));
    assert_eq!(told("g", "G", names[..6].to_vec()), json!({ "id": "g", "name": "G", "actions": ["a", "b", "c", "d", "e", "f"] }));
}

fn run_cli(args: &[&str]) -> (i32, String, String) {
    let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
    let (mut out, mut err) = (String::new(), String::new());
    let code = cli::run(&args, &mut out, &mut err);
    (code, out, err)
}

#[test]
fn keys_check_prints_what_a_file_holds() {
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../candela-games/tests/fixtures/keys");
    let file = fixtures.join("star_citizen_actionmaps.xml");
    let (code, out, err) = run_cli(&["check", "star_citizen", file.to_str().unwrap()]);
    assert_eq!((code, err.as_str()), (0, ""));
    assert!(out.starts_with("Star Citizen (star_citizen), star_citizen_actionmaps.xml\n"), "{out}");
    assert!(out.contains("Complete: no"), "{out}");
    assert!(out.contains("Unknown key names (1): oem_102\n"), "{out}");
    assert!(out.contains("\nShip\n"), "{out}");
    assert!(out.contains("* spaceship_movement/v_toggle_landing_system  \"Landing gear\": AltLeft+KeyG\n"), "{out}");
    assert!(!out.contains("v_power_toggle"), "no defaults built in: {out}");
    assert!(out.contains("* spaceship_movement/v_autoland  \"Auto land\": nothing\n"), "{out}");
    // A description file with defaults (the tests' Star Citizen, with made-up ones).
    let with_defaults = fixtures.join("star_citizen_with_defaults.json");
    let (code, out, _) = run_cli(&["check", with_defaults.to_str().unwrap(), file.to_str().unwrap()]);
    assert_eq!(code, 0);
    assert!(out.contains("  spaceship_power/v_power_toggle  \"Power on/off\": F11\n"), "a default: {out}");
    // A description file instead of a game's id.
    let desc = std::env::temp_dir().join(format!("candela-keys-check-{}.json", std::process::id()));
    fs::write(&desc, r#"{"id":"mine","name":"Mine","files":["~/k.txt"],"format":"lines","lines":{"separator":"="},"holds":"all","keys":{"by":"letter"}}"#).unwrap();
    let keys = std::env::temp_dir().join(format!("candela-keys-check-{}.txt", std::process::id()));
    fs::write(&keys, "jump=z\n").unwrap();
    let (code, out, _) = run_cli(&["check", desc.to_str().unwrap(), keys.to_str().unwrap(), "--layout", "de-DE"]);
    assert_eq!(code, 0);
    assert!(out.contains("  jump  \"Jump\": KeyY\n"), "the German Z is where the American Y is: {out}");
    assert!(out.contains("Complete: yes"), "{out}");
    let _ = (fs::remove_file(&desc), fs::remove_file(&keys));
    // Broken, unknown, wrong.
    let (code, _, err) = run_cli(&["check", "war_thunder", fixtures.join("war_thunder_cut.blk").to_str().unwrap()]);
    assert_eq!(code, 1);
    assert!(err.contains("(line 30)"), "{err}");
    let (code, _, err) = run_cli(&["check", "nope", file.to_str().unwrap()]);
    assert_eq!(code, 2);
    assert!(err.contains("war_thunder"), "{err}");
    assert_eq!(run_cli(&["check", "star_citizen"]).0, 2);
    assert_eq!(run_cli(&["check", "star_citizen", file.to_str().unwrap(), "--layout", "xx-XX"]).0, 2);
    assert_eq!(run_cli(&["check", "star_citizen", "/nowhere/at/all.xml"]).0, 2);
    assert_eq!(run_cli(&["--help"]).0, 0);
    assert_eq!(run_cli(&[]).0, 2);
}

#[tokio::test]
async fn the_hotkey_check_says_what_the_key_does_in_the_games() {
    let app = TestApp::made("game-keys-check", |_| {});
    let check = |body: Value| async { app.call("POST", "/api/hotkeys/check", Some(body), &[]).await };
    let (status, v) = check(json!({ "code": "KeyW" })).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["games"], json!([{ "id": "demo_rally", "name": "Lumen Rally", "actions": ["Accelerate"] }]));
    // Written out, the key's place is found with the layout in use.
    let (_, v) = check(json!({ "key": "Ctrl+I" })).await;
    assert_eq!(v["games"], json!([{ "id": "demo_rally", "name": "Lumen Rally", "actions": ["Telemetry"] }]));
    let (_, v) = check(json!({ "code": "KeyJ", "ctrl": true, "alt": true })).await;
    assert!(v.get("games").is_none(), "left out when no game has it: {v}");
}
