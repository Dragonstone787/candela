//! The Keyboard layouts module over HTTP, on its made-up PC with a German and a US
//! keyboard (`keyboard/demo.rs`): what the page lists, the drawn keyboard, putting a
//! layout on the PC, changing it and taking it away.

use super::{BAD, NOT_FOUND, OK, TestApp};
use crate::config::Config;
use crate::keyboard::KeyboardService;
use crate::keyboard::demo::MadeUp;
use crate::keyboard::pc::System;
use crate::state::lock;
use serde_json::{Value, json};
use std::sync::Arc;

/// The service with the module installed, and the PC it works on.
async fn app(name: &str) -> (TestApp, MadeUp) {
    let pc = MadeUp::new();
    let on = Arc::new(pc.clone());
    let app = TestApp::made(name, move |state| state.keyboard = KeyboardService::on(Some(on)));
    let (status, v) = app.send("PUT", "/api/modules/keyboard_layouts", json!({ "installed": true })).await;
    assert_eq!(status, OK, "{v}");
    (app, pc)
}

/// The US layout with the letters where the German one has them.
fn us_with_german_letters() -> Value {
    json!({ "name": "US with German letters", "base": "00000409", "letters": "00000407", "language": "en-US" })
}

fn key<'a>(drawn: &'a Value, code: &str) -> &'a Value {
    drawn["keys"].as_array().unwrap().iter().find(|k| k["code"] == code).unwrap()
}

#[tokio::test]
async fn the_module_has_to_be_installed() {
    let app = TestApp::new("keyboard-module");
    for (method, uri) in [("GET", "/api/keyboard"), ("DELETE", "/api/keyboard/layouts/a1")] {
        let (status, v) = app.call(method, uri, None, &[]).await;
        assert_eq!(status, NOT_FOUND, "{method} {uri}: {v}");
        assert!(v["error"].as_str().unwrap().contains("is off"), "{v}");
    }
    let v = app.get("/api/modules").await;
    let module = v["modules"].as_array().unwrap().iter().find(|m| m["id"] == "keyboard_layouts").unwrap().clone();
    assert_eq!((module["kind"].as_str(), module["category"].as_str(), module["installed"].as_bool()), (Some("tool"), Some("Tools"), Some(false)));
}

#[tokio::test]
async fn off_windows_there_is_no_such_module() {
    let app = TestApp::made("keyboard-elsewhere", |state| state.keyboard = KeyboardService::on(None));
    let v = app.get("/api/modules").await;
    assert!(!v["modules"].as_array().unwrap().iter().any(|m| m["id"] == "keyboard_layouts"));
    // So the page doesn't offer to install it.
    let v = app.get("/api/keyboard").await;
    assert_eq!((v["available"].as_bool(), v["error"].is_null()), (Some(false), true));
    let (status, v) = app.send("POST", "/api/keyboard/layouts", us_with_german_letters()).await;
    assert_eq!((status, v["error"].as_str()), (BAD, Some("keyboard layouts are for Windows")));
}

#[tokio::test]
async fn the_page_lists_what_windows_has() {
    let (app, _) = app("keyboard-list").await;
    let v = app.get("/api/keyboard").await;
    assert_eq!((v["available"].as_bool(), v["error"].is_null(), v["busy"].as_bool()), (Some(true), true, Some(false)));
    assert_eq!(v["layouts"], json!([]));
    assert_eq!(v["languages"], json!([{ "tag": "de-DE", "layouts": ["00000407"] }, { "tag": "en-US", "layouts": ["00000409"] }]));
    let windows: Vec<_> = v["windows"].as_array().unwrap().iter().map(|w| (w["name"].as_str().unwrap(), w["mine"] == true, w["usable"] == true)).collect();
    assert_eq!(
        windows,
        [
            ("Colemak", false, true),
            ("German", true, true),
            ("Japanese", false, false),
            ("United States-Dvorak", false, true),
            ("United States-International", false, true),
            ("US", true, true),
        ]
    );
}

#[tokio::test]
async fn the_keyboard_is_drawn_before_anything_is_made() {
    let (app, pc) = app("keyboard-preview").await;
    let shape = json!({ "base": "00000409", "letters": "00000407", "swaps": [["BracketLeft", "BracketRight"]] });
    let (status, v) = app.send("POST", "/api/keyboard/preview", shape).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(key(&v, "KeyZ")["plain"], json!({ "text": "y" }));
    assert_eq!((&key(&v, "KeyZ")["shift"], &key(&v, "KeyZ")["changed"]), (&json!({ "text": "Y" }), &json!(true)));
    assert_eq!((&key(&v, "BracketLeft")["plain"], &key(&v, "KeyQ")["changed"]), (&json!({ "text": "]" }), &json!(false)));
    assert_eq!((&v["moved"], &v["accents"]), (&json!(["Y", "[", "]", "Z"]), &json!(false)));
    // German has AltGr and accents, which can type at once.
    let (_, v) = app.send("POST", "/api/keyboard/preview", json!({ "base": "00000407" })).await;
    assert_eq!((&key(&v, "KeyQ")["altgr"], &v["accents"], &v["moved"]), (&json!({ "text": "@" }), &json!(true), &json!([])));
    assert_eq!(key(&v, "Equal")["plain"], json!({ "text": "´", "accent": true }));
    let (_, v) = app.send("POST", "/api/keyboard/preview", json!({ "base": "00000407", "accents_at_once": true })).await;
    assert_eq!((&key(&v, "Equal")["plain"], &key(&v, "Equal")["changed"], &v["accents"]), (&json!({ "text": "´" }), &json!(true), &json!(true)));
    for bad in [
        json!({ "base": "00000411" }),
        json!({ "base": "0000040c" }),
        json!({ "base": "00000409", "letters": "00000411" }),
    ] {
        let (status, v) = app.send("POST", "/api/keyboard/preview", bad).await;
        assert_eq!(status, BAD, "{v}");
    }
    let (status, _) = app.send("POST", "/api/keyboard/preview", json!({ "base": "00000409", "swaps": [["KeyY", "Enter"]] })).await;
    assert!(status.is_client_error());
    assert_eq!(pc.leftovers(), Vec::<String>::new());
}

#[tokio::test]
async fn a_layout_is_made_changed_and_taken_away() {
    let (app, pc) = app("keyboard-layout").await;
    let (status, v) = app.send("POST", "/api/keyboard/layouts", us_with_german_letters()).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!((v["result"]["code"].as_str(), v["busy"].as_bool()), (Some("done"), Some(false)), "{v}");
    let layout = &v["layouts"][0];
    let id = layout["id"].as_str().unwrap().to_string();
    assert_eq!((layout["state"].as_str(), &layout["languages"], &layout["moved"]), (Some("on"), &json!(["en-US"]), &json!(["Y", "Z"])));
    assert_eq!(v["result"]["id"], id.as_str());
    assert_eq!(pc.list(), "de-DE: 00000407; en-US: 00000409 a0000409");
    assert!(!v["windows"].as_array().unwrap().iter().any(|w| w["id"] == "a0000409"), "Windows' own only");

    let mut other = us_with_german_letters();
    other["swaps"] = json!([["BracketLeft", "BracketRight"]]);
    other["instead"] = json!(true);
    let (status, v) = app.send("PUT", &format!("/api/keyboard/layouts/{id}"), other).await;
    assert_eq!((status, v["result"]["code"].as_str()), (OK, Some("done")), "{v}");
    assert_eq!(pc.list(), "de-DE: 00000407; en-US: a0010409");
    assert_eq!((v["layouts"].as_array().unwrap().len(), v["layouts"][0]["id"].as_str()), (1, Some(id.as_str())));
    // The settings say what it is made from, and what it stands in for.
    let kept = serde_json::to_value(&lock(&app.state.config).keyboard).unwrap();
    assert_eq!(kept["layouts"][0]["swaps"], json!([["BracketLeft", "BracketRight"]]), "{kept}");
    assert_eq!(kept["layouts"][0]["took_out"], json!({ "language": "en-US", "layout": "00000409" }));

    let (status, v) = app.call("DELETE", &format!("/api/keyboard/layouts/{id}"), None, &[]).await;
    assert_eq!((status, v["result"]["code"].as_str(), &v["layouts"]), (OK, Some("done"), &json!([])), "{v}");
    assert_eq!((pc.list().as_str(), pc.leftovers()), ("de-DE: 00000407; en-US: 00000409", vec![]));
    assert!(lock(&app.state.config).keyboard.is_empty());
    let (status, _) = app.call("DELETE", &format!("/api/keyboard/layouts/{id}"), None, &[]).await;
    assert_eq!(status, NOT_FOUND);
}

/// Where no key moves, accents that type at once are the change.
#[tokio::test]
async fn accents_that_type_at_once_make_a_layout_too() {
    let (app, pc) = app("keyboard-accents").await;
    let plain = |base: &str, at_once: bool| json!({ "name": "No dead keys", "base": base, "accents_at_once": at_once });
    for nothing in [plain("00000407", false), plain("00000409", true)] {
        let (status, v) = app.send("POST", "/api/keyboard/layouts", nothing).await;
        assert_eq!(status, BAD, "{v}");
        assert!(v["error"].as_str().unwrap().contains("nothing is different"), "{v}");
    }
    let (status, v) = app.send("POST", "/api/keyboard/layouts", plain("00000407", true)).await;
    assert_eq!((status, v["result"]["code"].as_str()), (OK, Some("done")), "{v}");
    let layout = &v["layouts"][0];
    assert_eq!((layout["state"].as_str(), &layout["accents_at_once"], &layout["moved"]), (Some("on"), &json!(true), &json!([])));
    assert_eq!(pc.list(), "de-DE: 00000407 a0000407; en-US: 00000409");
    // Without them: a change of the layout on the PC.
    let mut other = plain("00000407", false);
    other["swaps"] = json!([["KeyY", "KeyZ"]]);
    let (status, v) = app.send("PUT", &format!("/api/keyboard/layouts/{}", layout["id"].as_str().unwrap()), other).await;
    assert_eq!((status, &v["layouts"][0]["accents_at_once"], v["layouts"][0]["state"].as_str()), (OK, &json!(false), Some("on")), "{v}");
}

#[tokio::test]
async fn a_layout_isnt_lost_when_windows_prompt_is_declined() {
    let (app, pc) = app("keyboard-declined").await;
    pc.decline(true);
    let (status, v) = app.send("POST", "/api/keyboard/layouts", us_with_german_letters()).await;
    assert_eq!((status, v["result"]["code"].as_str()), (OK, Some("declined")), "{v}");
    let id = v["layouts"][0]["id"].as_str().unwrap().to_string();
    assert_eq!((v["layouts"][0]["state"].as_str(), pc.leftovers()), (Some("missing"), vec![]));
    // The same again, with a yes this time.
    pc.decline(false);
    let uri = format!("/api/keyboard/layouts/{id}");
    let (_, v) = app.send("PUT", &uri, us_with_german_letters()).await;
    assert_eq!((v["layouts"][0]["state"].as_str(), v["result"]["code"].as_str()), (Some("on"), Some("done")));
    // A change that is declined: what is on the PC stays, and the page says it differs.
    pc.decline(true);
    let mut other = us_with_german_letters();
    other["name"] = json!("Mine");
    let (_, v) = app.send("PUT", &uri, other).await;
    assert_eq!((v["layouts"][0]["state"].as_str(), v["layouts"][0]["name"].as_str()), (Some("changed"), Some("Mine")));
    assert_eq!(pc.list(), "de-DE: 00000407; en-US: 00000409 a0000409");
    // Taking it away asks too.
    let (_, v) = app.call("DELETE", &uri, None, &[]).await;
    assert_eq!((v["result"]["code"].as_str(), v["layouts"].as_array().unwrap().len()), (Some("declined"), 1));
}

#[tokio::test]
async fn a_layout_the_settings_dont_know_is_listed_all_the_same() {
    let (app, pc) = app("keyboard-unknown").await;
    app.send("POST", "/api/keyboard/layouts", us_with_german_letters()).await;
    // The settings were started anew.
    let modules = lock(&app.state.config).modules.clone();
    *lock(&app.state.config) = Config { modules, ..Config::default() };
    let v = app.get("/api/keyboard").await;
    let layout = &v["layouts"][0];
    assert_eq!((layout["name"].as_str(), layout["known"].as_bool(), layout["state"].as_str()), (Some("US with German letters"), Some(false), Some("on")));
    let uri = format!("/api/keyboard/layouts/{}", layout["id"].as_str().unwrap());
    let (_, v) = app.call("DELETE", &uri, None, &[]).await;
    assert_eq!((&v["layouts"], pc.leftovers()), (&json!([]), vec![]));
}

#[tokio::test]
async fn what_cant_be_a_layout_is_refused() {
    let (app, pc) = app("keyboard-refused").await;
    app.send("POST", "/api/keyboard/layouts", us_with_german_letters()).await;
    let before = pc.leftovers();
    let with = |change: Value| {
        let mut layout = us_with_german_letters();
        layout["name"] = json!("Another");
        layout.as_object_mut().unwrap().extend(change.as_object().unwrap().clone());
        layout
    };
    for (bad, why) in [
        (with(json!({ "name": "" })), "needs a name"),
        (with(json!({ "name": "x".repeat(61) })), "too long"),
        (with(json!({ "name": "us with german letters" })), "already"),
        (with(json!({ "name": "German" })), "already"),
        (with(json!({ "base": "00000411" })), "can't use the layout Japanese"),
        (with(json!({ "base": "0000040c" })), "no layout 0000040c"),
        (with(json!({ "base": "a0000409" })), "no layout a0000409"),
        (with(json!({ "letters": null })), "nothing is different"),
        (with(json!({ "letters": "00000409" })), "nothing is different"),
        (with(json!({ "swaps": [["KeyY", "KeyZ"]] })), "nothing is different"),
        (with(json!({ "language": "fr-FR" })), "isn't one of this account's languages"),
    ] {
        let (status, v) = app.send("POST", "/api/keyboard/layouts", bad).await;
        assert_eq!(status, BAD, "{v}");
        assert!(v["error"].as_str().unwrap().contains(why), "{why}: {v}");
    }
    let (status, _) = app.send("PUT", "/api/keyboard/layouts/nope", with(json!({}))).await;
    assert_eq!(status, NOT_FOUND);
    assert_eq!(pc.leftovers(), before, "nothing changed");
    assert_eq!(pc.made().unwrap().len(), 1);
}
