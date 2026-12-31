//! Games that light through a maker's program as games of their own: `GET /api/games`,
//! `GET /api/games/{id}/names` and `POST /api/games/{id}/names/try`.

use super::*;
use candela_games::maker_games::{Maker, Said, Who};

const FAR_CRY: Who<'static> = Who { maker: Maker::Corsair, calls_itself: "FarCry6", title: "", app: "FarCry6" };

/// The service with Corsair's source on, and Far Cry 6 saying something.
fn far_cry(name: &str) -> TestApp {
    let app = TestApp::new(name);
    {
        let mut cfg = lock(&app.state.config);
        cfg.games.corsair.enabled = true;
    }
    let lighting = lock(&app.state.config).games.game_lighting();
    app.state.chroma.apply(&lighting);
    let now = Instant::now();
    app.state.chroma.makers.hear(&FAR_CRY, &Said::State("SDKL_Night"), now);
    app.state.chroma.makers.hear(&FAR_CRY, &Said::Event("FC6_Spotted", None), now);
    crate::chroma::makers::sync(&app.state);
    crate::chroma::makers::list(&app.state);
    app
}

fn game<'a>(v: &'a Value, id: &str) -> Option<&'a Value> {
    v["games"].as_array().unwrap().iter().find(|g| g["id"] == id)
}

#[tokio::test]
async fn a_game_that_tells_icue_what_happens_is_a_game_of_its_own() {
    let app = far_cry("maker-games-list");
    let v = app.get("/api/games").await;
    let g = game(&v, "icue_farcry6").expect("listed");
    assert_eq!((&g["source"], &g["maker"], &g["kind"], &g["name"]), (&json!("maker"), &json!("corsair"), &json!("maker"), &json!("Far Cry 6")));
    assert_eq!((&g["status"]["running"], &g["steam_app"], &g["calls_itself"]), (&json!(true), &json!(2_369_390), &json!("FarCry6")));
    assert!(g["status"].get("info").is_none(), "what it holds is at the top");
    let events: Vec<&str> = g["events"].as_array().unwrap().iter().map(|e| e["name"].as_str().unwrap()).collect();
    assert!(events.contains(&"icue_farcry6.fc6_spotted") && events.contains(&"icue_farcry6.sdkl_night"));
    let night = g["events"].as_array().unwrap().iter().find(|e| e["name"] == "icue_farcry6.sdkl_night").unwrap();
    assert_eq!(night["state"], "icue_farcry6.sdkl_night");
    assert_eq!(g["values"]["icue_farcry6.sdkl_night"], 1.0);
    // On the bus, and among the events for the reactions.
    assert_eq!(lock(&app.state.signals).get("icue_farcry6.sdkl_night"), Some(1.0));
    let pending: Vec<String> = lock(&app.state.pending_events).iter().map(|e| e.name.clone()).collect();
    assert!(pending.contains(&"icue_farcry6.fc6_spotted".to_string()), "{pending:?}");
    // In the signals' catalogue, as other games' signals are.
    let signals = app.get("/api/signals").await;
    assert!(signals.to_string().contains("icue_farcry6.sdkl_night"));
}

#[tokio::test]
async fn its_names_are_listed_and_can_be_tried() {
    let app = far_cry("maker-games-names");
    let v = app.get("/api/games/icue_farcry6/names").await;
    assert_eq!((&v["maker"], &v["calls_itself"], &v["sends"]), (&json!("corsair"), &json!("FarCry6"), &json!("names")));
    assert!(v["seen"].as_str().is_some_and(|s| s.ends_with('Z')));
    let names = v["names"].as_array().unwrap();
    let spotted = names.iter().find(|n| n["name"] == "FC6_Spotted").unwrap();
    assert_eq!((&spotted["event"], &spotted["kind"], &spotted["heard"], &spotted["label"]), (&json!("icue_farcry6.fc6_spotted"), &json!("event"), &json!(1), &json!("Spotted")));
    let night = names.iter().find(|n| n["name"] == "SDKL_Night").unwrap();
    assert_eq!((&night["on"], &night["under"]), (&json!(true), &json!(true)));
    assert!(night["animation"]["tracks"][0]["motion"].is_string(), "{night}");
    assert!(names.iter().any(|n| n["heard"] == 0), "the names it has a look for, before it says them");
    let (status, _) = app.call("GET", "/api/games/icue_nothing/names", None, &[]).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    lock(&app.state.pending_events).clear();
    let (status, tried) = app.send("POST", "/api/games/icue_farcry6/names/try", json!({ "name": "SDKL_Night" })).await;
    assert_eq!(status, StatusCode::OK, "{tried}");
    assert_eq!((&tried["event"], &tried["taken"], &tried["lit"]), (&json!("icue_farcry6.sdkl_night"), &json!(false), &json!(true)));
    assert_eq!(lock(&app.state.pending_events).last().map(|e| e.name.clone()).as_deref(), Some("icue_farcry6.sdkl_night"));
    let chroma = app.get("/api/chroma").await;
    assert!(chroma["apps"].as_array().unwrap().iter().any(|a| a["name"] == "Far Cry 6"), "{chroma}");
    let (status, _) = app.send("POST", "/api/games/icue_farcry6/names/try", json!({ "name": "Nothing_Here" })).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_blocked_game_leaves_the_bus_and_another_computer_sees_no_installed_one() {
    let app = far_cry("maker-games-blocked");
    lock(&app.state.config).games.chroma.blocked = vec!["farcry6".into()];
    let lighting = lock(&app.state.config).games.game_lighting();
    app.state.chroma.apply(&lighting);
    crate::chroma::makers::sync(&app.state);
    crate::chroma::makers::list(&app.state);
    assert_eq!(lock(&app.state.signals).get("icue_farcry6.sdkl_night"), None);
    let v = app.get("/api/games").await;
    assert_eq!(game(&v, "icue_farcry6").unwrap()["status"]["running"], false);
    // A game it never heard isn't shown elsewhere; one it heard is.
    app.state.chroma.makers.leave(Maker::Corsair, "FarCry6");
    let (_, lan) = app.lan_call("GET", "/api/games", None).await;
    assert!(game(&lan, "icue_farcry6").is_some());
}

#[tokio::test]
async fn a_name_the_profile_reacts_to_is_the_profiles() {
    let app = far_cry("maker-games-taken");
    let scene = json!({ "reactions": [
        { "event": "icue_farcry6.sdkl_night", "effect": { "type": "flash", "color": "#ffffff" } },
        { "event": "icue_farcry6.*", "effect": { "type": "flash", "color": "#ffffff" } },
    ] });
    lock(&app.state.engine).set_scene(serde_json::from_value(scene).unwrap()).unwrap();
    let mut seen = None;
    crate::chroma::makers::take_over(&app.state, &mut seen);
    let makers = &app.state.chroma.makers;
    assert!(makers.is_taken("icue_farcry6.sdkl_night"));
    assert!(!makers.is_taken("icue_farcry6.fc6_spotted"), "a pattern takes nothing over");
    assert!(makers.taken().under("icue_farcry6"), "the night lay beneath: the rest lets the scene show");
    let (status, tried) = app.send("POST", "/api/games/icue_farcry6/names/try", json!({ "name": "SDKL_Night" })).await;
    assert_eq!(status, StatusCode::OK, "{tried}");
    assert_eq!((&tried["taken"], &tried["lit"]), (&json!(true), &json!(false)), "the profile shows it, not Candela's look");
    // The same scene again changes nothing; another one gives it back.
    let changes = makers.taken().changes();
    crate::chroma::makers::take_over(&app.state, &mut seen);
    assert_eq!(makers.taken().changes(), changes);
    lock(&app.state.engine).set_scene(Default::default()).unwrap();
    crate::chroma::makers::take_over(&app.state, &mut seen);
    assert!(!makers.is_taken("icue_farcry6.sdkl_night"));
}

#[tokio::test]
async fn the_demo_has_a_game_of_icues_and_one_of_steelseries_with_their_names() {
    let app = TestApp::new("maker-games-demo");
    crate::chroma::makers::demo(&app.state.chroma.makers, Instant::now());
    crate::chroma::makers::list(&app.state);
    let v = app.get("/api/games").await;
    for (id, maker, name) in [("icue_farcry6", "corsair", "Far Cry 6"), ("steelseries_demoracer", "steelseries", "Demo Racer")] {
        let g = game(&v, id).unwrap_or_else(|| panic!("{id} in {v}"));
        assert_eq!((&g["maker"], &g["name"], &g["status"]["running"]), (&json!(maker), &json!(name), &json!(false)), "{g}");
        let names = app.get(&format!("/api/games/{id}/names")).await;
        assert!(names["names"].as_array().unwrap().iter().filter(|n| n["heard"].as_u64() > Some(0)).count() >= 4, "{names}");
    }
    let racer = app.get("/api/games/steelseries_demoracer/names").await;
    let health = racer["names"].as_array().unwrap().iter().find(|n| n["name"] == "HEALTH").cloned().unwrap();
    assert_eq!((&health["kind"], &health["range"]), (&json!("value"), &json!([0.0, 100.0])), "{health}");
    // Started again, it keeps what it heard.
    crate::chroma::makers::demo(&app.state.chroma.makers, Instant::now());
    let again = app.get("/api/games/steelseries_demoracer/names").await;
    assert_eq!(again["names"], racer["names"]);
}
