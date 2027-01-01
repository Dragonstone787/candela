//! `GET` and `POST /api/audio/import`: another program's equalisers listed with
//! their translations and the device suggested; the chosen ones saved as saved
//! presets of the Audio effects, nothing applied, the other program's files left
//! as they were; `DELETE /api/micfx/saved` forgets one.

use super::{BAD, FORBIDDEN, OK, TestApp};
use crate::lighting_import::tests::Dir;
use crate::state::lock;
use serde_json::{Value, json};

/// `s` for a query string.
fn query(s: &str) -> String {
    s.bytes()
        .map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn chosen_equalisers_are_saved_as_presets_and_nothing_is_applied() {
    let dir = Dir::new("audio-api");
    let config = dir.file("config/config.txt", b"Preamp: -3 dB\r\nDevice: Headset Earphone\r\nFilter: ON PK Fc 1000 Hz Gain 3 dB BW Oct 1\r\n");
    let peace = dir.file("config/Bass.peace", b"[General]\nPreAmp=-4\n[Frequencies]\nFrequency1=60\n[Gains]\nGain1=4\n[Filters]\nFilter1=4\n");
    let folder = dir.0.join("config").display().to_string();
    let app = TestApp::new("audio-import");
    if !app.state.audio.demo_devices() {
        // The system's own sound devices (Windows): no headset here to go with the file's.
        return;
    }
    let uri = format!("/api/audio/import?folder={}", query(&folder));
    let (status, _) = app.lan_call("GET", &uri, None).await;
    assert_eq!(status, FORBIDDEN, "from this PC only");
    let v = app.get(&uri).await;
    let programs = v["programs"].as_array().unwrap();
    let keys: Vec<&str> = programs.iter().map(|p| p["program"].as_str().unwrap()).collect();
    assert_eq!(keys, ["equalizer_apo", "peace"], "{v:#}");
    let items = programs[0]["files"][0]["items"].as_array().unwrap();
    let names: Vec<&str> = items.iter().map(|i| i["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["For any output", "For Headset Earphone (USB Headset)"]);
    let headset = &items[1];
    assert_eq!((headset["match"]["device"].as_str(), headset["match"]["sure"].as_bool()), (Some("demo-out-headset"), Some(false)), "by name: Check");
    assert_eq!(headset["settings"]["eq"]["bands"][0]["q"], 1.41);
    assert_eq!(headset["lines"][1]["quality"], "exact");
    assert!(headset["notes"].as_array().unwrap().iter().any(|n| n.as_str().unwrap().contains("48 kHz")));
    assert!(v["outputs"].as_array().unwrap().iter().any(|d| d["id"] == "demo-out-speakers"));
    assert!(v["after"].as_array().unwrap().iter().any(|a| a.as_str().unwrap().contains("Configurator")));

    let before = (std::fs::read(&config).unwrap(), std::fs::metadata(&config).unwrap().modified().unwrap());
    let effects_before = lock(&app.state.config).micfx_outputs.clone();
    let item = |path: &std::path::Path, key: &str, device: Value| json!({"path": path.display().to_string(), "item": key, "device": device});
    let body = json!({"folder": folder, "items": [item(&config, "eapo:output:demo-out-headset", json!("demo-out-headset")), item(&peace, "peace:Bass", Value::Null)]});
    let (status, _) = app.lan_call("POST", "/api/audio/import", Some(body.clone())).await;
    assert_eq!(status, FORBIDDEN);
    let (status, v) = app.send("POST", "/api/audio/import", body.clone()).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["saved"], 2);
    assert_eq!(v["results"][0]["name"], "For Headset Earphone (USB Headset)");
    assert_eq!(v["results"][1]["name"], "Bass");
    {
        let cfg = lock(&app.state.config);
        assert_eq!(cfg.micfx_saved.len(), 2);
        let s = &cfg.micfx_saved[0];
        assert!(s.output);
        assert_eq!(s.device.as_deref(), Some("demo-out-headset"));
        assert_eq!(s.settings["pre_gain"], json!({"on": true, "db": -3.0}));
        assert_eq!(cfg.micfx_outputs, effects_before, "nothing applied");
    }
    // Again: a new name.
    let (status, v) = app.send("POST", "/api/audio/import", json!({"folder": folder, "items": [item(&peace, "peace:Bass", Value::Null)]})).await;
    assert_eq!((status, v["results"][0]["name"].as_str()), (OK, Some("Bass (2)")), "{v}");
    assert_eq!((std::fs::read(&config).unwrap(), std::fs::metadata(&config).unwrap().modified().unwrap()), before, "the file as it was");

    // A device that isn't an output, an item the file hasn't, a file the search doesn't find.
    for bad in [
        json!({"folder": folder, "items": [item(&peace, "peace:Bass", json!("demo-in-mic"))]}),
        json!({"folder": folder, "items": [item(&peace, "peace:Other", Value::Null)]}),
        json!({"items": [item(std::path::Path::new("/etc/passwd"), "x", Value::Null)]}),
        json!({"items": []}),
    ] {
        let (status, v) = app.send("POST", "/api/audio/import", bad).await;
        assert_eq!(status, BAD, "{v}");
    }

    // The saved presets are listed with the effects, and forgotten one by one.
    let fx = app.get("/api/micfx").await;
    let saved: Vec<&str> = fx["saved"].as_array().unwrap().iter().map(|s| s["name"].as_str().unwrap()).collect();
    assert_eq!(saved, ["For Headset Earphone (USB Headset)", "Bass", "Bass (2)"]);
    let (status, _) = app.lan_call("DELETE", "/api/micfx/saved", Some(json!({"name": "Bass"}))).await;
    assert_eq!(status, FORBIDDEN);
    let (status, v) = app.send("DELETE", "/api/micfx/saved", json!({"name": "Bass"})).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["saved"].as_array().unwrap().len(), 2);
    let (status, _) = app.send("DELETE", "/api/micfx/saved", json!({"name": "Bass"})).await;
    assert_eq!(status, super::NOT_FOUND);
}
