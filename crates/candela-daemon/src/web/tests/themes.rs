//! The themes over HTTP: a light and a dark theme that go together come as a pair
//! (`family` and `pair`): Candela's own, T3 Code's, the bundled VS Code themes and
//! the user's imports. Saved appearance settings keep naming a light and a dark
//! theme, as before.

use super::{LOOPBACK, OK, TestApp, peer};
use crate::state::lock;
use crate::web::router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use serde_json::{Value, json};
use std::sync::Arc;
use tower::ServiceExt;

/// `POST /api/themes/import?name=…` with a file's bytes, from this PC: the
/// import's answer.
async fn import(app: &TestApp, name: &str, bytes: Vec<u8>) -> Value {
    let mut req = Request::builder()
        .method("POST")
        .uri(format!("/api/themes/import?name={name}"))
        .header("host", "127.0.0.1:7733")
        .header("content-type", "application/octet-stream")
        .body(Body::from(bytes))
        .unwrap();
    peer(&mut req, LOOPBACK);
    let resp = router(Arc::clone(&app.state)).oneshot(req).await.unwrap();
    assert_eq!(resp.status(), OK);
    let body = axum::body::to_bytes(resp.into_body(), 1 << 22).await.unwrap();
    serde_json::from_slice(&body).unwrap()
}

async fn themes(app: &TestApp) -> Vec<Value> {
    app.get("/api/themes").await["themes"].as_array().unwrap().clone()
}

fn by_id<'a>(all: &'a [Value], id: &str) -> &'a Value {
    all.iter().find(|t| t["id"] == id).unwrap_or_else(|| panic!("no theme {id}"))
}

/// A theme's family and pair as the API gives them.
fn pair_of(t: &Value) -> (Option<&str>, Option<&str>) {
    (t.get("family").and_then(Value::as_str), t.get("pair").and_then(Value::as_str))
}

#[tokio::test]
async fn light_and_dark_themes_that_go_together_come_as_pairs() {
    let app = TestApp::new("theme-pairs");
    let all = themes(&app).await;
    let pairs = [
        ("candela-light", "candela-dark", "Candela"),
        ("t3-code-light", "t3-code-dark", "T3 Code"),
        ("t3-chat-light", "t3-chat-dark", "T3 Chat"),
        ("t3-grove-light", "t3-grove-dark", "Grove"),
        ("t3-ocean-light", "t3-ocean-dark", "Ocean"),
        ("t3-ember-light", "t3-ember-dark", "Ember"),
        ("t3-iris-light", "t3-iris-dark", "Iris"),
        ("catppuccin-latte", "catppuccin-mocha", "Catppuccin"),
        ("github-light", "github-dark", "GitHub"),
        ("solarized-light", "solarized-dark", "Solarized"),
        ("rose-pine-dawn", "rose-pine", "Rosé Pine"),
        ("gruvbox-light", "gruvbox-dark", "Gruvbox"),
    ];
    for (light, dark, family) in pairs {
        let (l, d) = (by_id(&all, light), by_id(&all, dark));
        assert_eq!((l["type"].as_str(), pair_of(l)), (Some("light"), (Some(family), Some(dark))), "{light}");
        assert_eq!((d["type"].as_str(), pair_of(d)), (Some("dark"), (Some(family), Some(light))), "{dark}");
    }
    for alone in ["candela-hc", "dracula", "one-dark-pro", "nord", "tokyo-night"] {
        assert_eq!(pair_of(by_id(&all, alone)), (None, None), "{alone}");
    }
    // The gallery's order: Candela's own, T3 Code's, then the VS Code themes.
    let ids: Vec<&str> = all.iter().map(|t| t["id"].as_str().unwrap()).collect();
    assert_eq!(&ids[..5], ["candela-dark", "candela-light", "candela-hc", "t3-code-light", "t3-code-dark"]);
    assert_eq!(ids[15], "dracula");
    assert!(all[3..15].iter().all(|t| t["origin"] == "bundled" && t["source"]["extension"] == "t3code"));
    // One theme read alone comes with its pair too.
    let one = app.get("/api/themes/t3-ocean-dark").await;
    assert_eq!(pair_of(&one), (Some("Ocean"), Some("t3-ocean-light")));
    assert_eq!(one["copyright"], "Copyright (c) 2026 T3 Tools Inc.");
}

#[tokio::test]
async fn an_imported_light_and_dark_theme_are_saved_as_a_pair() {
    let app = TestApp::new("theme-import-pairs");
    let twins = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../web/test/fixtures/theme-import/twins.vsix")).unwrap();
    let staged = import(&app, "twins.vsix", twins.clone()).await;
    let found = staged["themes"].as_array().unwrap();
    let index = |name: &str| found.iter().find(|t| t["name"] == name).unwrap_or_else(|| panic!("no {name}"))["index"].as_u64().unwrap();
    let (light, dark, dusk) = (index("Twins Light"), index("Twins Dark"), index("Twins Dusk"));
    // Before they are saved: the other half by its place, and the family.
    let l = &found[light as usize];
    assert_eq!((l["pair"].as_u64(), l["family"].as_str()), (Some(dark), Some("Twins")));
    assert_eq!(pair_of(&found[dusk as usize]), (None, None));

    let token = staged["import"].as_str().unwrap();
    let (status, saved) = app.send("POST", &format!("/api/themes/import/{token}"), json!({"pick": [light, dark, dusk]})).await;
    assert_eq!(status, OK, "{saved}");
    assert_eq!(saved["ids"], json!(["twins-light", "twins-dark", "twins-dusk"]));
    let all = themes(&app).await;
    assert_eq!(pair_of(by_id(&all, "twins-light")), (Some("Twins"), Some("twins-dark")));
    assert_eq!(pair_of(by_id(&all, "twins-dark")), (Some("Twins"), Some("twins-light")));
    assert_eq!(pair_of(by_id(&all, "twins-dusk")), (None, None));
    assert_eq!(pair_of(&app.get("/api/themes/twins-light").await), (Some("Twins"), Some("twins-dark")));
    // The files say so, as T3 Code's and the bundled ones do.
    let file: Value = serde_json::from_slice(&std::fs::read(app.dir.join("themes/twins-dark.json")).unwrap()).unwrap();
    assert_eq!((file["family"].as_str(), file["pair"].as_str()), (Some("Twins"), Some("twins-light")));

    // One half alone has no pair.
    let staged = import(&app, "twins.vsix", twins).await;
    let token = staged["import"].as_str().unwrap();
    let (status, saved) = app.send("POST", &format!("/api/themes/import/{token}"), json!({"pick": [light]})).await;
    assert_eq!((status, &saved["ids"]), (OK, &json!(["twins-light-2"])));
    let file: Value = serde_json::from_slice(&std::fs::read(app.dir.join("themes/twins-light-2.json")).unwrap()).unwrap();
    assert!(file.get("family").is_none() && file.get("pair").is_none(), "{file}");

    // A theme naming one that doesn't name it back, or of the same mode, has none.
    let theme = |name: &str, kind: &str, pair: &str| {
        json!({"name": name, "type": kind, "family": "Mine", "pair": pair, "colors": {"editor.background": "#202020"}})
    };
    let (status, _) = app.send("PUT", "/api/themes/my-half", theme("My half", "light", "twins-dark")).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(pair_of(&app.get("/api/themes/my-half").await), (None, None));
    assert_eq!(pair_of(&app.get("/api/themes/twins-dark").await), (Some("Twins"), Some("twins-light")));
    app.send("PUT", "/api/themes/same-a", theme("Same A", "dark", "same-b")).await;
    app.send("PUT", "/api/themes/same-b", theme("Same B", "dark", "same-a")).await;
    assert_eq!(pair_of(&app.get("/api/themes/same-a").await), (None, None));
    // A pair that isn't an id is refused.
    let (status, v) = app.send("PUT", "/api/themes/bad-pair", theme("Bad", "dark", "../x")).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{v}");
}

#[tokio::test]
async fn saved_appearance_settings_still_name_a_light_and_a_dark_theme() {
    let app = TestApp::new("theme-pairs-settings");
    // As 0.1.19-beta.2 saved them: a light and a dark theme, not a pair.
    let saved = json!({"mode": "system", "light": "github-light", "dark": "dracula", "accent": "theme", "exact": ["dracula"],
        "custom_css": false, "lighting_from_theme": false, "density": "comfortable", "parts": {"dracula": {"candela.accent": "#ff79c6ff"}}});
    lock(&app.state.config).appearance = serde_json::from_value(saved).unwrap();
    let a = app.get("/api/appearance").await;
    assert_eq!((a["light"].as_str(), a["dark"].as_str(), a["exact"].clone()), (Some("github-light"), Some("dracula"), json!(["dracula"])));
    assert_eq!(a["parts"]["dracula"]["candela.accent"], "#ff79c6ff");
    // Both halves of a pair are set as before: one theme for light, one for dark.
    let (status, a) = app.send("PUT", "/api/appearance", json!({"light": "t3-ocean-light", "dark": "t3-ocean-dark"})).await;
    assert_eq!(status, OK, "{a}");
    assert_eq!((a["light"].as_str(), a["dark"].as_str()), (Some("t3-ocean-light"), Some("t3-ocean-dark")));
    // Halves of different pairs too.
    let (status, a) = app.send("PUT", "/api/appearance", json!({"light": "t3-grove-light", "dark": "rose-pine"})).await;
    assert_eq!((status, a["light"].as_str(), a["dark"].as_str()), (OK, Some("t3-grove-light"), Some("rose-pine")));
}

#[tokio::test]
async fn the_time_mode_is_saved_with_its_two_times_and_wrong_times_are_refused() {
    let app = TestApp::new("appearance-time");
    let a = app.get("/api/appearance").await;
    assert_eq!((a["mode"].as_str(), a["light_from"].as_str(), a["dark_from"].as_str()), (Some("system"), Some("07:00"), Some("19:00")));
    let (status, a) = app.send("PUT", "/api/appearance", json!({"mode": "time", "light_from": "6:45", "dark_from": "20:30"})).await;
    assert_eq!(status, OK, "{a}");
    assert_eq!((a["mode"].as_str(), a["light_from"].as_str(), a["dark_from"].as_str()), (Some("time"), Some("06:45"), Some("20:30")));
    let kept = lock(&app.state.config).appearance.clone();
    assert_eq!((kept.light_from.as_str(), kept.dark_from.as_str()), ("06:45", "20:30"));
    for bad in [json!({"light_from": "25:00"}), json!({"dark_from": "06:45"}), json!({"mode": "dusk"})] {
        let (status, v) = app.send("PUT", "/api/appearance", bad.clone()).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{bad}: {v}");
    }
    // Nothing changed by the refused ones; the reset keeps the times.
    let (status, a) = app.send("POST", "/api/appearance/reset", json!({})).await;
    assert_eq!(status, OK, "{a}");
    assert_eq!((a["mode"].as_str(), a["light_from"].as_str(), a["dark_from"].as_str()), (Some("system"), Some("06:45"), Some("20:30")));
}
