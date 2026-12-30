//! The games catalogue and game icons over HTTP.

use super::{NOT_FOUND, TestApp};

#[tokio::test]
async fn the_catalogue_lists_templates_with_what_finds_their_game() {
    let app = TestApp::new("games-catalog");
    let v = app.get("/api/games/catalog").await;
    let games = v["games"].as_array().unwrap();
    let cs2 = games.iter().find(|g| g["id"] == "cs2").expect("the CS2 template");
    assert_eq!((&cs2["source"], &cs2["process"], &cs2["steam_app"]), (&"template".into(), &"cs2.exe".into(), &730.into()));
    assert_eq!(cs2["enabled"], false);
    for g in games {
        assert!(g["installed"].is_boolean(), "{g}");
        // Only the service's own icon address, never a path of the PC.
        assert!(g["icon"].is_null() || g["icon"] == format!("/api/games/icons/{}", g["id"].as_str().unwrap()), "{g}");
    }
}

#[tokio::test]
async fn icons_are_only_of_known_games() {
    let app = TestApp::new("games-icons");
    for uri in ["/api/games/icons/no_such_game", "/api/games/icons/BAD", "/api/games/icons/..%2F..%2Fetc"] {
        let (status, v) = app.call("GET", uri, None, &[]).await;
        assert_eq!(status, NOT_FOUND, "{uri}: {v}");
    }
}

#[tokio::test]
async fn war_thunder_is_a_game_to_add_until_its_module_is_installed() {
    use super::OK;
    use serde_json::json;
    let app = TestApp::new("games-wt-module");
    let wt = |v: &serde_json::Value| v["games"].as_array().unwrap().iter().find(|g| g["id"] == "wt").cloned().expect("War Thunder");
    // Not installed: offered, and nothing of it runs or is listed.
    let g = wt(&app.get("/api/games/catalog").await);
    assert_eq!((&g["source"], &g["module"], &g["module_installed"]), (&json!("module"), &json!("war_thunder"), &json!(false)));
    assert_eq!((&g["enabled"], &g["needs_setup"], &g["steam_app"]), (&json!(false), &json!(false), &json!(236_390)));
    let adapters = app.get("/api/adapters").await;
    assert!(!adapters["adapters"].as_array().unwrap().iter().any(|a| a["id"] == "wt"), "{adapters}");
    assert!(!app.get("/api/status").await["optional_modules"].as_array().unwrap().iter().any(|m| m == "war_thunder"));
    let settings = app.get("/api/settings").await;
    assert_eq!(settings["optional_modules"], json!([]));
    // Installed: the built-in integration, on, waiting for the player's name.
    let (status, v) = app.call("PUT", "/api/modules/war_thunder", Some(json!({ "installed": true })), &[]).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!((&v["module"]["kind"], &v["module"]["category"], &v["notes"]), (&json!("game"), &json!("Games"), &json!([])));
    let g = wt(&app.get("/api/games/catalog").await);
    assert_eq!((&g["source"], &g["module_installed"], &g["enabled"], &g["needs_setup"]), (&json!("builtin"), &json!(true), &json!(true), &json!(true)));
    assert_eq!(app.get("/api/status").await["optional_modules"], json!(["war_thunder"]));
    // ...and the selected profile its reactions, once.
    let reactions = |app: &TestApp| {
        let cfg = crate::state::lock(&app.state.config);
        cfg.profiles[&cfg.active_profile].reactions.iter().filter(|r| r.event.starts_with("wt.")).count()
    };
    assert_eq!(reactions(&app), candela_core::scene::war_thunder_reactions().len());
    // Uninstalled again: gone from the integrations.
    let (status, _) = app.call("PUT", "/api/modules/war_thunder", Some(json!({ "installed": false })), &[]).await;
    assert_eq!(status, OK);
    assert_eq!(wt(&app.get("/api/games/catalog").await)["source"], "module");
    let (status, _) = app.call("PUT", "/api/modules/war_thunder", Some(json!({ "installed": true })), &[]).await;
    assert_eq!(status, OK);
    assert_eq!(reactions(&app), candela_core::scene::war_thunder_reactions().len(), "not twice");
}

#[tokio::test]
async fn library_art_is_only_of_known_games_and_kinds() {
    let app = TestApp::new("games-art");
    for uri in ["/api/games/art/wt/cover", "/api/games/art/wt/banner", "/api/games/art/nope/cover", "/api/games/art/..%2F/cover"] {
        let (status, v) = app.call("GET", uri, None, &[]).await;
        assert_eq!(status, NOT_FOUND, "{uri}: {v}");
    }
    let v = app.get("/api/games/catalog").await;
    for g in v["games"].as_array().unwrap() {
        for kind in ["cover", "hero", "logo"] {
            assert!(g[kind].is_null() || g[kind] == format!("/api/games/art/{}/{kind}", g["id"].as_str().unwrap()), "{g}");
        }
    }
}

#[tokio::test]
async fn start_up_settings_are_kept_and_checked() {
    use super::{BAD, OK};
    use serde_json::json;
    let app = TestApp::new("startup-settings");
    assert_eq!(app.get("/api/settings").await["startup"], json!({ "open_window": false, "delay_s": 0 }));
    let (status, v) = app.call("PATCH", "/api/settings", Some(json!({ "startup": { "open_window": true, "delay_s": 15 } })), &[]).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(app.get("/api/status").await["startup"], json!({ "open_window": true, "delay_s": 15 }));
    let (status, _) = app.call("PATCH", "/api/settings", Some(json!({ "startup": { "delay_s": 600 } })), &[]).await;
    assert_eq!(status, BAD);
    assert_eq!(app.get("/api/settings").await["startup"]["delay_s"], 15);
}

#[tokio::test]
async fn the_overspeed_warning_is_added_and_turned_on_and_off_in_the_active_profile() {
    use super::{BAD, OK};
    use serde_json::json;
    let app = TestApp::new("games-wt-overspeed");
    // War Thunder's reactions, which come without the warning.
    let mut scene = app.get("/api/scene").await;
    scene["reactions"] = serde_json::to_value(candela_core::scene::war_thunder_reactions()).unwrap();
    let (status, v) = app.call("PUT", "/api/scene", Some(scene), &[]).await;
    assert_eq!(status, OK, "{v}");
    let active = app.get("/api/status").await["active_profile"].clone();
    let v = app.get("/api/games/wt/overspeed-warning").await;
    assert_eq!(v, json!({ "profile": active, "event": "wt.overspeed", "reactions": 0, "enabled": 0 }));

    // Off: nothing to add.
    let (status, v) = app.call("PUT", "/api/games/wt/overspeed-warning", Some(json!({ "enabled": false })), &[]).await;
    assert_eq!((status, &v["reactions"]), (OK, &json!(0)), "{v}");
    // On: Candela's, red over everything while the state lasts.
    let (status, v) = app.call("PUT", "/api/games/wt/overspeed-warning", Some(json!({ "enabled": true })), &[]).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!((&v["reactions"], &v["enabled"]), (&json!(1), &json!(1)));
    let held = |scene: &serde_json::Value| scene["reactions"].as_array().unwrap().iter().filter(|r| r["event"] == "wt.overspeed").cloned().collect::<Vec<_>>();
    let list = held(&app.get("/api/scene").await);
    assert_eq!(list, vec![serde_json::to_value(candela_core::scene::war_thunder_overspeed_reaction()).unwrap()]);
    assert_eq!((&list[0]["hold"], &list[0]["effect"]["type"]), (&json!("wt.overspeed"), &json!("flash")));
    // Saved into the profile.
    let saved = app.get(&format!("/api/profiles/{}", active.as_str().unwrap())).await;
    assert_eq!(held(&saved).len(), 1);

    // Off and on again: the same reaction (edits to it stay), never a second one.
    let (_, v) = app.call("PUT", "/api/games/wt/overspeed-warning", Some(json!({ "enabled": false })), &[]).await;
    assert_eq!((&v["reactions"], &v["enabled"]), (&json!(1), &json!(0)));
    assert_eq!(held(&app.get("/api/scene").await)[0]["enabled"], false);
    let (_, v) = app.call("PUT", "/api/games/wt/overspeed-warning", Some(json!({ "enabled": true })), &[]).await;
    assert_eq!((&v["reactions"], &v["enabled"]), (&json!(1), &json!(1)));

    let (status, _) = app.call("PUT", "/api/games/wt/overspeed-warning", Some(json!({ "enabled": "yes" })), &[]).await;
    assert!(status == BAD || status.as_u16() == 422, "{status}");

    // A profile full of reactions has no room for it.
    let mut scene = app.get("/api/scene").await;
    let other = json!({ "enabled": true, "event": "wt.kill", "effect": { "type": "flash", "color": "#ffffff", "duration_ms": 300 } });
    scene["reactions"] = json!(vec![other; candela_core::scene::limits::MAX_REACTIONS]);
    let (status, v) = app.call("PUT", "/api/scene", Some(scene), &[]).await;
    assert_eq!(status, OK, "{v}");
    let (status, v) = app.call("PUT", "/api/games/wt/overspeed-warning", Some(json!({ "enabled": true })), &[]).await;
    assert_eq!(status, BAD, "{v}");
    assert!(v.to_string().contains("reactions"), "{v}");
}

#[tokio::test]
async fn the_over_g_warning_is_a_steady_amber_added_and_turned_on_and_off() {
    use super::OK;
    use serde_json::json;
    let app = TestApp::new("games-wt-overg");
    // War Thunder's reactions with the overspeed warning turned on.
    let mut scene = app.get("/api/scene").await;
    let mut reactions = candela_core::scene::war_thunder_reactions();
    reactions.push(candela_core::scene::war_thunder_overspeed_reaction());
    scene["reactions"] = serde_json::to_value(reactions).unwrap();
    let (status, v) = app.call("PUT", "/api/scene", Some(scene), &[]).await;
    assert_eq!(status, OK, "{v}");
    let active = app.get("/api/status").await["active_profile"].clone();
    let v = app.get("/api/games/wt/overg-warning").await;
    assert_eq!(v, json!({ "profile": active, "event": "wt.overg", "reactions": 0, "enabled": 0 }));
    let (status, v) = app.call("PUT", "/api/games/wt/overg-warning", Some(json!({ "enabled": true })), &[]).await;
    assert_eq!((status, &v["reactions"], &v["enabled"]), (OK, &json!(1), &json!(1)), "{v}");
    let scene = app.get("/api/scene").await;
    let held: Vec<_> = scene["reactions"].as_array().unwrap().iter().filter(|r| r["event"] == "wt.overg").collect();
    assert_eq!(held.len(), 1);
    assert_eq!(
        held[0]["effect"],
        json!({ "type": "solid", "color": "#ffb000", "duration_ms": 1000, "fade_ms": 150 }),
        "a steady amber"
    );
    assert_eq!(held[0]["hold"], "wt.overg");
    // The overspeed warning is another reaction, left as it was.
    assert_eq!(app.get("/api/games/wt/overspeed-warning").await["enabled"], 1);
    let (_, v) = app.call("PUT", "/api/games/wt/overg-warning", Some(json!({ "enabled": false })), &[]).await;
    assert_eq!((&v["reactions"], &v["enabled"]), (&json!(1), &json!(0)));
    assert_eq!(app.get("/api/games/wt/overspeed-warning").await["enabled"], 1);
}

#[tokio::test]
async fn the_reaction_catalog_offers_a_steady_colour() {
    let app = TestApp::new("reaction-catalog");
    let v = app.get("/api/effects").await;
    let solid = v["reactions"].as_array().unwrap().iter().find(|r| r["kind"] == "solid").cloned().unwrap();
    assert_eq!(solid["name"], "Steady colour");
    let keys: Vec<&str> = solid["params"].as_array().unwrap().iter().map(|p| p["key"].as_str().unwrap()).collect();
    assert_eq!(keys, ["color", "duration_ms", "fade_ms"]);
    assert_eq!(solid["example"]["fade_ms"], 150);
    // The example is a reaction the scene takes.
    let mut scene = app.get("/api/scene").await;
    scene["reactions"] = serde_json::json!([{ "event": "x", "hold": "x", "effect": solid["example"] }]);
    let (status, body) = app.call("PUT", "/api/scene", Some(scene), &[]).await;
    assert_eq!(status, super::OK, "{body}");
}

#[tokio::test]
async fn the_program_picker_lists_known_programs_without_paths() {
    use serde_json::json;
    let app = TestApp::new("programs");
    crate::state::lock(&app.state.config).games.auto_profiles.push(candela_games::AutoProfileRule {
        process: "MyGame.exe".into(),
        profile: "Default".into(),
        ..Default::default()
    });
    let v = app.get("/api/programs?refresh=1").await;
    assert!(v["front"].is_null() || v["front"]["process"].is_string(), "{v}");
    assert!(v["running"].is_array(), "{v}");
    let games = v["games"].as_array().unwrap();
    let mine = games.iter().find(|g| g["process"] == "MyGame.exe").expect("the rule's program");
    assert_eq!((&mine["name"], &mine["sources"]), (&json!("MyGame.exe"), &json!(["profiles"])));
    let cs2 = games.iter().find(|g| g["process"] == "cs2.exe").expect("the CS2 template");
    assert_eq!(cs2["name"], "Counter-Strike 2");
    assert_eq!((&cs2["kind"], &mine["kind"]), (&json!("game"), &json!(null)));
    assert!(cs2["sources"].as_array().unwrap().contains(&json!("candela")), "{cs2}");
    for g in games {
        // Only the service's own icon addresses, never a path of the PC.
        let icon = &g["icon"];
        assert!(icon.is_null() || icon.as_str().is_some_and(|i| i.starts_with("/api/games/icons/") || i.starts_with("/api/programs/icons/steam/")), "{g}");
        assert!(g["running"].is_boolean() && g["front"].is_boolean() && g["others"].is_array(), "{g}");
    }
    // Running programs come first.
    let flags: Vec<bool> = games.iter().map(|g| g["running"].as_bool().unwrap()).collect();
    assert!(flags.windows(2).all(|w| w[0] >= w[1]), "{flags:?}");
    for uri in ["/api/programs/icons/steam/nope", "/api/programs/icons/steam/-1", "/api/programs/icons/steam/4294967296"] {
        let (status, v) = app.call("GET", uri, None, &[]).await;
        assert_eq!(status, NOT_FOUND, "{uri}: {v}");
    }
}

#[tokio::test]
async fn adding_minecraft_gives_it_lighting_and_its_mod_a_way_in() {
    use super::OK;
    use crate::state::lock;
    use serde_json::{Value, json};
    let app = TestApp::new("games-minecraft");
    // Where the mod looks (the account's local data folder, for the own service).
    let local = app.dir.join("local");
    app.state.minecraft_file.set_place(Some(&local), std::net::SocketAddr::from(([0, 0, 0, 0], 7733)));
    let file = local.join("candela").join("minecraft.json");
    let lighting = |app: &TestApp| {
        let cfg = lock(&app.state.config);
        let scene = &cfg.profiles[&cfg.active_profile];
        let reactions = scene.reactions.iter().filter(|r| r.event.starts_with("minecraft.")).count();
        let layers = scene.layers.iter().filter(|l| l.name.starts_with("Minecraft: ")).count();
        (reactions, layers)
    };
    assert_eq!(lighting(&app), (0, 0));
    assert!(!file.exists());

    // Added from the Games page: the example saved as the user's adapter.
    let template = candela_games::adapter_templates().into_iter().find(|t| t["id"] == "minecraft").unwrap();
    let (status, v) = app.call("PUT", "/api/adapters/minecraft", Some(template.clone()), &[]).await;
    assert_eq!(status, OK, "{v}");
    let defaults = (
        candela_core::scene::minecraft::reactions().len(),
        candela_core::scene::minecraft::layers().len(),
    );
    assert_eq!(lighting(&app), defaults);
    // The selected profile is the one running.
    let running = lock(&app.state.engine).scene().layers.iter().filter(|l| l.name.starts_with("Minecraft: ")).count();
    assert_eq!(running, defaults.1);

    // The mod's file: this service's address and the adapter's token, which work.
    let written: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(written["format"], "candela.minecraft/1");
    assert_eq!(written["url"], "http://127.0.0.1:7733/api/adapters/minecraft/push");
    let token = app.state.game_ctx.push.token("minecraft").expect("a token");
    assert_eq!(written["token"], token.as_str());
    let push = format!("/api/adapters/minecraft/push?token={token}");
    let (status, v) = app.call("POST", &push, Some(json!({ "format": 1, "in_world": false })), &[]).await;
    assert_eq!(status, OK, "{v}");

    // Saved again (edited): nothing added twice, nor again once the user removed it.
    {
        let mut cfg = lock(&app.state.config);
        let name = cfg.active_profile.clone();
        cfg.profiles.get_mut(&name).unwrap().reactions.retain(|r| !r.event.starts_with("minecraft."));
    }
    let (status, _) = app.call("PUT", "/api/adapters/minecraft", Some(template), &[]).await;
    assert_eq!(status, OK);
    assert_eq!(lighting(&app), (0, defaults.1));
    assert!(file.exists());

    // Removed from Candela: the mod finds no way in any more.
    let (status, _) = app.call("DELETE", "/api/adapters/minecraft", None, &[]).await;
    assert_eq!(status, OK);
    assert!(!file.exists());
}
