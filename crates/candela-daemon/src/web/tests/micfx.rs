//! Candela's audio effects over HTTP: the Audio effects module (Modules → Audio)
//! and the status and changes of the Audio page's device pages. First without
//! the module, when
//! nothing of it shows; then installed: microphones and outputs listed and
//! remembered, a preset, some settings (an older client's four bands too), the
//! effects on, what is refused, and removing the module; the audio plugin's route,
//! which refuses everything where there is no plugin (here: not Windows); and the
//! demo's pretended plugin, which takes the buttons in demo mode. Nothing opens a
//! sound device (the demo's sound devices where the system's can't be listed, as
//! here on Linux).

use super::{BAD, FORBIDDEN, NOT_FOUND, OK, TestApp};
use crate::micfx::{MAX_MICROPHONES, MAX_OUTPUTS, NOT_INSTALLED};
use crate::state::lock;
use axum::http::StatusCode;
use candela_micfx::{OutputPreset, OutputSettings, Preset, Settings};
use serde_json::{Value, json};

const UNPROCESSABLE: StatusCode = StatusCode::UNPROCESSABLE_ENTITY;

/// The module as the Modules page lists it.
async fn module(app: &TestApp) -> Value {
    let v = app.get("/api/modules").await;
    v["modules"].as_array().unwrap().iter().find(|m| m["id"] == "micfx").cloned().expect("the Audio effects module")
}

/// Installs or removes the module as the Modules page does.
async fn install(app: &TestApp, on: bool) {
    let (status, v) = app.send("PUT", "/api/modules/micfx", json!({"installed": on})).await;
    assert_eq!((status, v["module"]["installed"].clone(), v["notes"].clone()), (OK, json!(on), json!([])), "{v}");
}

/// A device of `GET /api/micfx`'s list `list` (`microphones` or `outputs`).
fn device<'a>(v: &'a Value, list: &str, id: &str) -> &'a Value {
    v[list].as_array().unwrap().iter().find(|m| m["id"] == id).unwrap_or_else(|| panic!("no {list} {id}: {v}"))
}

/// A microphone of `GET /api/micfx`.
fn mic<'a>(v: &'a Value, id: &str) -> &'a Value {
    device(v, "microphones", id)
}

/// An output of `GET /api/micfx`.
fn output<'a>(v: &'a Value, id: &str) -> &'a Value {
    device(v, "outputs", id)
}

/// The ids of a list, in the order listed.
fn ids_of(v: &Value, list: &str) -> Vec<String> {
    v[list].as_array().unwrap().iter().map(|m| m["id"].as_str().unwrap().to_string()).collect()
}

/// The microphones' ids, in the order listed.
fn ids(v: &Value) -> Vec<String> {
    ids_of(v, "microphones")
}

/// Settings as the service writes them.
fn written<T: serde::Serialize>(s: &T) -> Value {
    serde_json::from_str(&serde_json::to_string(s).unwrap()).unwrap()
}

/// What the host line says where there is no plugin: none in a test build (its
/// hash isn't pinned), none on Linux yet.
fn why_not() -> &'static str {
    match std::env::consts::OS {
        "windows" => "This build of Candela has no audio plugin (a development build)",
        "linux" => "Not available on Linux yet",
        _ => "Not available on this system yet",
    }
}

/// The host as `GET /api/micfx` gives it without a plugin.
fn no_host() -> Value {
    json!({"available": false, "why": why_not(), "busy": false, "outputs": false, "outputs_why": why_not(), "demo": false, "status": null})
}

/// Whether the demo's sound devices stand in for the system's here (not
/// Windows), and with them the demo's pretended plugin.
fn demo() -> bool {
    !candela_audio::capture_supported()
}

/// The host as `GET /api/micfx` gives it here, in demo mode.
fn host_here() -> Value {
    if demo() {
        json!({"available": true, "why": null, "busy": false, "outputs": true, "outputs_why": null, "demo": true, "status": crate::micfx_host::demo::STATUS})
    } else {
        no_host()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn without_the_module_nothing_of_the_microphone_effects_shows() {
    let app = TestApp::new("micfx-off");
    let v = app.get("/api/micfx").await;
    assert_eq!((v["installed"].clone(), v["microphones"].clone(), v["devices_error"].clone()), (json!(false), json!([]), Value::Null), "{v}");
    assert_eq!(v["outputs"], json!([]));
    assert_eq!(v["host"], host_here());
    // Changes: 404, as the module isn't installed; nothing saved.
    let (status, v) = app.send("PATCH", "/api/micfx", json!({"microphone": "demo-in-mic", "enabled": true})).await;
    assert_eq!((status, v["error"].as_str()), (NOT_FOUND, Some(NOT_INSTALLED)), "{v}");
    assert!(lock(&app.state.config).micfx.is_empty(), "nothing saved");
    // Other computers may look, not change: refused first, as with the module.
    let (status, v) = app.lan_call("GET", "/api/micfx", None).await;
    assert_eq!((status, v["installed"].clone()), (OK, json!(false)));
    let (status, v) = app.lan_call("PATCH", "/api/micfx", Some(json!({"microphone": "demo-in-mic", "enabled": true}))).await;
    assert_eq!(status, FORBIDDEN, "{v}");
    let (status, v) = app.send("PATCH", "/api/micfx", json!({"output": "demo-out-speakers", "enabled": true})).await;
    assert_eq!((status, v["error"].as_str()), (NOT_FOUND, Some(NOT_INSTALLED)), "{v}");
    assert!(lock(&app.state.config).micfx_outputs.is_empty(), "nothing saved");
    // The plugin's route alike.
    for plugin in [
        json!({"microphone": "{0.0.1.00000000}.{5e0c7a12-8b34-4f6d-9c21-0a7d3e6b4f58}", "action": "add"}),
        json!({"output": "demo-out-speakers", "action": "add"}),
    ] {
        let (status, v) = app.send("POST", "/api/micfx/plugin", plugin.clone()).await;
        assert_eq!((status, v["error"].as_str()), (NOT_FOUND, Some(NOT_INSTALLED)), "{v}");
        let (status, v) = app.lan_call("POST", "/api/micfx/plugin", Some(plugin)).await;
        assert_eq!(status, FORBIDDEN, "{v}");
    }
    // The Modules page: Candela's own audio effects, not installed, with no
    // hardware to find, under Audio.
    let m = module(&app).await;
    assert_eq!((m["name"].clone(), m["vendor"].clone(), m["kind"].clone()), (json!("Audio effects"), json!("Candela"), json!("mic_effect")));
    assert_eq!((m["category"].clone(), m["installed"].clone(), m["found"].clone()), (json!("Audio"), json!(false), json!(0)), "{m}");
    for key in ["devices", "connected", "adds", "rules"] {
        assert_eq!(m[key], json!([]), "{key}");
    }
    let status = app.get("/api/status").await;
    assert!(!status["optional_modules"].as_array().unwrap().contains(&json!("micfx")), "{status}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn each_microphone_keeps_its_effects() {
    let app = TestApp::new("micfx");
    install(&app, true).await;
    let status = app.get("/api/status").await;
    assert!(status["optional_modules"].as_array().unwrap().contains(&json!("micfx")), "{status}");
    let v = app.get("/api/micfx").await;
    assert_eq!(v["installed"], true);
    assert_eq!(v["host"], host_here());
    assert_eq!(v["presets"], json!([{"id": "off", "name": "Off"}, {"id": "clean_voice", "name": "Clean voice"}, {"id": "broadcast", "name": "Broadcast"}]));
    assert_eq!(v["limits"]["gate.threshold_db"], json!({"min": -80.0, "max": 0.0, "step": 1.0, "unit": "dB"}));
    assert_eq!(v["limits"]["eq.q"], json!({"min": 0.1, "max": 10.0, "step": 0.01, "unit": ""}));
    assert_eq!(v["limits"]["eq.hz"], json!({"min": 20.0, "max": 20000.0, "step": 1.0, "unit": "Hz"}));
    assert_eq!((v["low_cut_hz"].clone(), v["max_bands"].clone()), (json!([80, 120]), json!(10)));
    // Where the demo's sound devices stand in for the system's (not Windows): its
    // microphones, with Clean voice and their effects off until changed.
    let demo = demo();
    if demo {
        assert_eq!(ids(&v), ["demo-in-mic", "demo-in-headset", "demo-in-line", "demo-in-cable"]);
        let m = mic(&v, "demo-in-mic");
        assert_eq!((m["name"].clone(), m["connected"].clone(), m["default"].clone()), (json!("Microphone (USB Audio Device)"), json!(true), json!(true)));
        assert_eq!((m["enabled"].clone(), m["preset"].clone()), (json!(false), json!("clean_voice")));
        assert_eq!(m["settings"], written(&Settings::default()));
        assert_eq!(m["settings"]["eq"]["bands"][0], json!({"type": "low_shelf", "on": true, "hz": 120.0, "gain_db": 0.0, "q": 0.71}), "as written");
        assert_eq!(m["settings"]["eq"]["bands"].as_array().map(Vec::len), Some(4));
        assert_eq!(m["plugin"]["state"], "not_added", "the demo's pretended plugin");
        assert_eq!(v["devices_error"], Value::Null);
    }

    // A preset for a microphone that isn't connected: remembered by its id.
    let (status, v) = app.send("PATCH", "/api/micfx", json!({"microphone": "usb-mic", "preset": "broadcast"})).await;
    assert_eq!(status, OK, "{v}");
    let m = mic(&v, "usb-mic");
    assert_eq!((m["connected"].clone(), m["enabled"].clone(), m["preset"].clone(), m["name"].clone()), (json!(false), json!(false), json!("broadcast"), json!("")));
    assert_eq!(m["settings"], written(&Preset::Broadcast.settings()));
    // Some settings over it, and the effects on: the rest stays, and no preset is
    // quite it any more.
    let body = json!({"microphone": "usb-mic", "enabled": true, "settings": {"gate": {"threshold_db": -40}, "noise": {"mode": "light"}, "eq": {"peak_2": {"gain_db": 4.5}}}});
    let (status, v) = app.send("PATCH", "/api/micfx", body).await;
    assert_eq!(status, OK, "{v}");
    let m = mic(&v, "usb-mic");
    assert_eq!((m["enabled"].clone(), m["preset"].clone()), (json!(true), Value::Null));
    let mut want = Preset::Broadcast.settings();
    want.gate.threshold_db = -40.0;
    want.noise.mode = candela_micfx::NoiseMode::Light;
    // An older client's change to one of the four fixed bands goes to its band.
    want.eq.bands.as_mut_slice()[2].gain_db = 4.5;
    assert_eq!(m["settings"], written(&want));
    // Bands come and go whole: one more, a high cut.
    let mut bands = m["settings"]["eq"]["bands"].as_array().unwrap().clone();
    bands.push(json!({"type": "high_cut", "on": true, "hz": 9000, "gain_db": 0, "q": 0.71}));
    let (status, v) = app.send("PATCH", "/api/micfx", json!({"microphone": "usb-mic", "settings": {"eq": {"bands": bands}}})).await;
    assert_eq!(status, OK, "{v}");
    want.eq.bands.push(candela_micfx::eq::Band::new(candela_micfx::eq::BandKind::HighCut, 9000.0, 0.0, 0.71));
    assert_eq!(mic(&v, "usb-mic")["settings"], written(&want));
    // A preset with settings: they go over the preset.
    let (status, v) = app.send("PATCH", "/api/micfx", json!({"microphone": "usb-mic", "preset": "off", "settings": {"limiter": {"on": true}}})).await;
    assert_eq!(status, OK, "{v}");
    let mut want = Preset::Off.settings();
    want.limiter.on = true;
    assert_eq!(mic(&v, "usb-mic")["settings"], written(&want));
    // Saved in the configuration file.
    let file: Value = serde_json::from_slice(&std::fs::read(app.dir.join("config.json")).unwrap()).unwrap();
    assert_eq!(file["micfx"]["usb-mic"], json!({"name": "", "enabled": true, "settings": written(&want)}));
    // A connected microphone keeps the name it is listed by; the listed ones come
    // first, then those remembered.
    if demo {
        let (status, v) = app.send("PATCH", "/api/micfx", json!({"microphone": "demo-in-mic", "enabled": true})).await;
        assert_eq!(status, OK, "{v}");
        assert_eq!(lock(&app.state.config).micfx["demo-in-mic"].name, "Microphone (USB Audio Device)");
        assert_eq!(ids(&v), ["demo-in-mic", "demo-in-headset", "demo-in-line", "demo-in-cable", "usb-mic"]);
        assert_eq!(mic(&v, "demo-in-mic")["enabled"], true);
    }

    // Refused, and nothing saved.
    let before = lock(&app.state.config).micfx.clone();
    let refused = [
        (json!({"enabled": true}), BAD, "micfx.microphone is missing"),
        (json!({"microphone": " ", "enabled": true}), BAD, "micfx.microphone must be a microphone's id"),
        (json!({"microphone": "usb-mic", "output": "demo-out-speakers", "enabled": true}), BAD, "micfx: name one microphone or one output"),
        (json!({"microphone": "usb-mic", "enabled": "yes"}), BAD, "micfx.enabled must be true or false"),
        (json!({"microphone": "usb-mic", "preset": "loud"}), BAD, r#"micfx.preset must be "off", "clean_voice" or "broadcast""#),
        (json!({"microphone": "usb-mic", "preset": "night"}), BAD, r#"micfx.preset must be "off", "clean_voice" or "broadcast""#),
        (json!({"microphone": "usb-mic", "volume": 3}), BAD, r#"unknown audio effects setting "volume""#),
        (json!({"microphone": "usb-mic", "settings": {"eq": {"bands": [{"type": "notch"}]}}}), UNPROCESSABLE, "eq.bands[0].type: "),
        (json!({"microphone": "usb-mic", "settings": {"eq": {"bands": [{"hz": 5}]}}}), BAD, "micfx.settings.eq.bands.0.hz must be between 20 and 20000 Hz"),
        (json!({"microphone": "usb-mic", "settings": 3}), BAD, "micfx.settings must be an object"),
        (json!({"microphone": "usb-mic", "settings": {"gate": {"threshold_db": -90}}}), BAD, "micfx.settings.gate.threshold_db must be between -80 and 0 dB"),
        (json!({"microphone": "usb-mic", "settings": {"low_cut": {"hz": 100}}}), BAD, "micfx.settings.low_cut.hz must be 80 or 120, not 100"),
        (json!({"microphone": "usb-mic", "settings": {"compressor": {"ratio": 1e39}}}), BAD, "compressor.ratio: "),
        (json!({"microphone": "usb-mic", "settings": {"gate": {"loud": 1}}}), BAD, r#"unknown microphone effects setting "settings.gate.loud""#),
        (json!({"microphone": "usb-mic", "settings": {"echo": {}}}), BAD, r#"unknown microphone effects setting "settings.echo""#),
        (json!({"microphone": "usb-mic", "settings": {"gate": 3}}), BAD, "micfx.settings.gate must be an object"),
        (json!({"microphone": "usb-mic", "settings": {"gate": {"on": "yes"}}}), UNPROCESSABLE, "gate.on: "),
        (json!({"microphone": "usb-mic", "settings": {"noise": {"mode": "loud"}}}), UNPROCESSABLE, "noise.mode: "),
    ];
    for (body, want, error) in refused {
        let (status, v) = app.send("PATCH", "/api/micfx", body.clone()).await;
        assert_eq!(status, want, "{body}: {v}");
        assert!(v["error"].as_str().is_some_and(|e| e.starts_with(error)), "{body}: {v}");
    }
    assert_eq!(lock(&app.state.config).micfx, before, "nothing saved");
    // Other computers may look, not change.
    let (status, v) = app.lan_call("GET", "/api/micfx", None).await;
    assert_eq!((status, mic(&v, "usb-mic")["enabled"].clone()), (OK, json!(true)));
    let (status, _) = app.lan_call("PATCH", "/api/micfx", Some(json!({"microphone": "usb-mic", "enabled": false}))).await;
    assert_eq!(status, FORBIDDEN);

    // At most MAX_MICROPHONES remembered; those remembered still change.
    let mut n = lock(&app.state.config).micfx.len();
    while n < MAX_MICROPHONES {
        let (status, v) = app.send("PATCH", "/api/micfx", json!({"microphone": format!("mic-{n}"), "enabled": true})).await;
        assert_eq!(status, OK, "{v}");
        n += 1;
    }
    let (status, v) = app.send("PATCH", "/api/micfx", json!({"microphone": "one-more", "enabled": true})).await;
    assert_eq!((status, v["error"].as_str()), (BAD, Some("Candela remembers the effects of at most 64 microphones")), "{v}");
    let (status, _) = app.send("PATCH", "/api/micfx", json!({"microphone": "usb-mic", "enabled": false})).await;
    assert_eq!(status, OK);

    // Removed, the module shows nothing and takes no change; the settings stay
    // for when it comes back.
    install(&app, false).await;
    let v = app.get("/api/micfx").await;
    assert_eq!((v["installed"].clone(), v["microphones"].clone()), (json!(false), json!([])));
    let (status, v) = app.send("PATCH", "/api/micfx", json!({"microphone": "usb-mic", "enabled": true})).await;
    assert_eq!((status, v["error"].as_str()), (NOT_FOUND, Some(NOT_INSTALLED)));
    assert_eq!(lock(&app.state.config).micfx.len(), MAX_MICROPHONES);
    install(&app, true).await;
    let v = app.get("/api/micfx").await;
    assert_eq!(mic(&v, "usb-mic")["settings"], written(&want));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn each_output_keeps_its_effects() {
    let app = TestApp::new("micfx-outputs");
    install(&app, true).await;
    let v = app.get("/api/micfx").await;
    assert_eq!(
        v["output_presets"],
        json!([{"id": "flat", "name": "Flat"}, {"id": "bass_boost", "name": "Bass boost"}, {"id": "clear_voices", "name": "Clear voices"}, {"id": "night", "name": "Night"}])
    );
    // An output's limits: the plugin's clamps for the gain and the bands, a
    // microphone's for the rest.
    assert_eq!(v["output_limits"]["gain.db"], json!({"min": -30.0, "max": 12.0, "step": 0.5, "unit": "dB"}));
    assert_eq!(v["output_limits"]["eq.gain_db"], json!({"min": -12.0, "max": 12.0, "step": 0.5, "unit": "dB"}));
    assert_eq!(v["output_limits"]["eq.hz"], v["limits"]["eq.hz"]);
    // The demo's outputs, Flat and off until changed.
    if demo() {
        assert_eq!(ids_of(&v, "outputs"), ["demo-out-speakers", "demo-out-headset", "demo-out-monitor", "demo-out-cable"]);
        let o = output(&v, "demo-out-speakers");
        assert_eq!((o["connected"].clone(), o["default"].clone(), o["enabled"].clone(), o["preset"].clone()), (json!(true), json!(true), json!(false), json!("flat")));
        assert_eq!(o["settings"], written(&OutputSettings::default()));
        assert!(o["settings"].get("noise").is_none() && o["settings"].get("gate").is_none(), "an output's chain: {o}");
        assert_eq!(o["plugin"]["state"], "not_added");
    }
    // A preset and some settings for an output that isn't connected.
    let (status, v) = app.send("PATCH", "/api/micfx", json!({"output": "usb-speaker", "preset": "bass_boost", "enabled": true})).await;
    assert_eq!(status, OK, "{v}");
    let o = output(&v, "usb-speaker");
    assert_eq!((o["connected"].clone(), o["enabled"].clone(), o["preset"].clone()), (json!(false), json!(true), json!("bass_boost")));
    let body = json!({"output": "usb-speaker", "settings": {"limiter": {"ceiling_db": -3}, "eq": {"bands": [{"type": "low_shelf", "hz": 80, "gain_db": 8, "q": 0.71}]}}});
    let (status, v) = app.send("PATCH", "/api/micfx", body).await;
    assert_eq!(status, OK, "{v}");
    let mut want = OutputPreset::BassBoost.settings();
    want.limiter.ceiling_db = -3.0;
    want.eq.bands = candela_micfx::eq::Bands::from_slice(&[candela_micfx::eq::Band::new(candela_micfx::eq::BandKind::LowShelf, 80.0, 8.0, 0.71)]).unwrap();
    let o = output(&v, "usb-speaker");
    assert_eq!((o["settings"].clone(), o["preset"].clone()), (written(&want), Value::Null));
    // Saved apart from the microphones.
    let file: Value = serde_json::from_slice(&std::fs::read(app.dir.join("config.json")).unwrap()).unwrap();
    assert_eq!(file["micfx_outputs"]["usb-speaker"], json!({"name": "", "enabled": true, "settings": written(&want)}));
    assert!(file.get("micfx").is_none(), "no microphone changed");
    // A connected one takes its listed name.
    if demo() {
        let (status, v) = app.send("PATCH", "/api/micfx", json!({"output": "demo-out-headset", "preset": "night"})).await;
        assert_eq!(status, OK, "{v}");
        assert_eq!(lock(&app.state.config).micfx_outputs["demo-out-headset"].name, "Headset Earphone (USB Headset)");
        assert_eq!(ids_of(&v, "outputs"), ["demo-out-speakers", "demo-out-headset", "demo-out-monitor", "demo-out-cable", "usb-speaker"]);
    }
    // Refused, and nothing saved.
    let before = lock(&app.state.config).micfx_outputs.clone();
    let refused = [
        (json!({"output": "", "enabled": true}), BAD, "micfx.output must be an output's id"),
        (json!({"output": "usb-speaker", "preset": "broadcast"}), BAD, r#"micfx.preset must be "flat", "bass_boost", "clear_voices" or "night" for an output"#),
        (json!({"output": "usb-speaker", "settings": {"noise": {"mode": "light"}}}), BAD, r#"unknown output effects setting "settings.noise""#),
        (json!({"output": "usb-speaker", "settings": {"eq": {"peak_1": {"gain_db": 3}}}}), BAD, r#"unknown output effects setting "settings.eq.peak_1""#),
        (json!({"output": "usb-speaker", "settings": {"gain": {"db": 30}}}), BAD, "micfx.settings.gain.db must be between -30 and 12 dB"),
        (json!({"output": "usb-speaker", "settings": {"eq": {"bands": [{"gain_db": 15}]}}}), BAD, "micfx.settings.eq.bands.0.gain_db must be between -12 and 12 dB"),
        (json!({"output": "usb-speaker", "settings": {"eq": {"bands": vec![json!({}); 11]}}}), UNPROCESSABLE, "eq.bands: an equaliser has at most 10 bands"),
    ];
    for (body, want, error) in refused {
        let (status, v) = app.send("PATCH", "/api/micfx", body.clone()).await;
        assert_eq!(status, want, "{body}: {v}");
        assert!(v["error"].as_str().is_some_and(|e| e.starts_with(error)), "{body}: {v}");
    }
    assert_eq!(lock(&app.state.config).micfx_outputs, before, "nothing saved");
    let (status, _) = app.lan_call("PATCH", "/api/micfx", Some(json!({"output": "usb-speaker", "enabled": false}))).await;
    assert_eq!(status, FORBIDDEN);
    // At most MAX_OUTPUTS remembered.
    let mut n = lock(&app.state.config).micfx_outputs.len();
    while n < MAX_OUTPUTS {
        let (status, v) = app.send("PATCH", "/api/micfx", json!({"output": format!("out-{n}"), "enabled": true})).await;
        assert_eq!(status, OK, "{v}");
        n += 1;
    }
    let (status, v) = app.send("PATCH", "/api/micfx", json!({"output": "one-more", "enabled": true})).await;
    assert_eq!((status, v["error"].as_str()), (BAD, Some("Candela remembers the effects of at most 64 outputs")), "{v}");
    // Removed, the outputs go from the page and stay in the settings.
    install(&app, false).await;
    let v = app.get("/api/micfx").await;
    assert_eq!(v["outputs"], json!([]));
    install(&app, true).await;
    let v = app.get("/api/micfx").await;
    assert_eq!(output(&v, "usb-speaker")["settings"], written(&want));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_plugins_route_takes_a_device_and_an_action() {
    // The service where Candela's audio plugin isn't available (a development
    // build, Linux), without the demo's pretended one.
    let app = TestApp::without_demo_plugin("micfx-plugin");
    install(&app, true).await;
    let id = "{0.0.1.00000000}.{5e0c7a12-8b34-4f6d-9c21-0a7d3e6b4f58}";
    let refused = [
        (json!({"action": "add"}), "micfx.microphone is missing"),
        (json!({"microphone": id}), "micfx.action is missing"),
        (json!({"microphone": " ", "action": "add"}), "micfx.microphone must be a microphone's id"),
        (json!({"microphone": id, "output": "speakers", "action": "add"}), "micfx: name one microphone or one output"),
        (json!({"microphone": id, "action": "install"}), r#"micfx.action must be "add", "remove" or "allow_unsigned""#),
        (json!({"microphone": id, "action": true}), r#"micfx.action must be "add""#),
        (json!({"microphone": id, "action": "add", "now": true}), r#"unknown audio effects plugin setting "now""#),
    ];
    for (body, error) in refused {
        let (status, v) = app.send("POST", "/api/micfx/plugin", body.clone()).await;
        assert_eq!(status, BAD, "{body}: {v}");
        assert!(v["error"].as_str().is_some_and(|e| e.starts_with(error)), "{body}: {v}");
    }
    // Where there is no plugin (here), every action is refused with the host's
    // reason, before anything runs, for outputs too; nothing is remembered.
    for action in ["add", "remove", "allow_unsigned"] {
        for body in [json!({"microphone": id, "action": action}), json!({"output": "{0.0.0.00000000}.{5e0c7a12-8b34-4f6d-9c21-0a7d3e6b4f58}", "action": action})] {
            let (status, v) = app.send("POST", "/api/micfx/plugin", body.clone()).await;
            assert_eq!((status, v["error"].as_str()), (BAD, Some(why_not())), "{body}: {v}");
        }
    }
    assert!(lock(&app.state.config).micfx.is_empty());
    assert!(!crate::micfx_host::busy());
    let v = app.get("/api/micfx").await;
    assert_eq!(v["host"], no_host());
    // No plugin, no plugin state.
    for list in ["microphones", "outputs"] {
        assert!(v[list].as_array().unwrap().iter().all(|d| d["plugin"].is_null()), "{v}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_demos_plugin_goes_on_and_off_and_touches_nothing() {
    if !demo() {
        // Windows lists its own sound devices, demo or not: no pretended plugin.
        assert!(TestApp::new("micfx-demo").state.micfx_demo.is_none());
        return;
    }
    let app = TestApp::new("micfx-demo");
    install(&app, true).await;
    let post = |body: Value| {
        let app = &app;
        async move { app.send("POST", "/api/micfx/plugin", body).await }
    };
    // Added: it runs, as if an app recorded through it.
    let (status, v) = post(json!({"microphone": "demo-in-mic", "action": "add"})).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["job"], json!({"microphone": "demo-in-mic", "action": "add", "result": "done", "message": "Done"}));
    let p = &mic(&v, "demo-in-mic")["plugin"];
    assert_eq!((p["state"].clone(), p["added"].clone(), p["processing"].clone(), p["noise"].clone()), (json!("running"), json!(true), json!(true), json!("off")), "{p}");
    assert_eq!(v["host"]["busy"], false);
    // The headset's microphone: Windows' protected audio keeps it out until
    // unsigned plugins are allowed.
    let (_, v) = post(json!({"microphone": "demo-in-headset", "action": "add"})).await;
    assert_eq!(v["job"]["result"], "blocked");
    assert_eq!(mic(&v, "demo-in-headset")["plugin"]["state"], "blocked");
    let (_, v) = post(json!({"microphone": "demo-in-headset", "action": "allow_unsigned"})).await;
    assert_eq!(v["job"]["result"], "done");
    assert_eq!(mic(&v, "demo-in-headset")["plugin"]["state"], "running");
    // Outputs take it too in the demo, without delay.
    let (status, v) = post(json!({"output": "demo-out-speakers", "action": "add"})).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(v["job"], json!({"output": "demo-out-speakers", "action": "add", "result": "done", "message": "Done"}));
    let p = &output(&v, "demo-out-speakers")["plugin"];
    assert_eq!((p["state"].clone(), p["latency_ms"].clone()), (json!("running"), Value::Null));
    // Removed: off again. A device the demo doesn't have isn't connected.
    let (_, v) = post(json!({"microphone": "demo-in-mic", "action": "remove"})).await;
    assert_eq!(mic(&v, "demo-in-mic")["plugin"]["state"], "not_added");
    let (_, v) = post(json!({"output": "usb-speaker", "action": "add"})).await;
    assert_eq!((v["job"]["result"].as_str(), v["job"]["message"].as_str()), (Some("no_endpoint"), Some("This output isn't connected")));
    // One job at a time.
    let another = app.state.micfx_demo.as_ref().unwrap().start().unwrap();
    let (status, v) = post(json!({"microphone": "demo-in-line", "action": "add"})).await;
    assert_eq!(status, StatusCode::CONFLICT, "{v}");
    drop(another);
    let (status, v) = post(json!({"output": "demo-out-monitor", "action": "add"})).await;
    assert_eq!(status, OK, "{v}");
    // Nothing of it reached the settings, and no real job ran.
    assert!(lock(&app.state.config).micfx.is_empty() && lock(&app.state.config).micfx_outputs.is_empty());
    assert!(!crate::micfx_host::busy());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_microphones_mute_switch_is_read_when_asked_and_turned_from_its_page() {
    let app = TestApp::new("micfx-mute");
    install(&app, true).await;
    let patch = |body: Value| {
        let app = &app;
        async move { app.send("PATCH", "/api/micfx", body).await }
    };
    // Refused before anything is turned: an output's switch, a word, a
    // microphone that isn't connected.
    let refused = [
        (json!({"output": "demo-out-speakers", "muted": true}), "micfx.muted is a microphone's mute switch"),
        (json!({"microphone": "demo-in-mic", "muted": "yes"}), "micfx.muted must be true or false"),
        (json!({"microphone": "usb-mic", "muted": false}), "micfx.muted: that microphone isn't connected now"),
    ];
    for (body, error) in refused {
        let (status, v) = patch(body.clone()).await;
        assert_eq!(status, BAD, "{body}: {v}");
        assert!(v["error"].as_str().is_some_and(|e| e.starts_with(error)), "{body}: {v}");
    }
    if !demo() {
        return;
    }
    // Each connected microphone's switch, read as the page asks; a remembered
    // one's isn't known. None of the demo's is by Bluetooth.
    let (_, v) = patch(json!({"microphone": "usb-mic", "enabled": true})).await;
    assert_eq!((mic(&v, "demo-in-mic")["muted"].clone(), mic(&v, "usb-mic")["muted"].clone()), (json!(false), Value::Null));
    assert_eq!(mic(&v, "demo-in-mic")["bluetooth"], false);
    // Muted and unmuted: Windows' switch, so nothing is remembered for it.
    let (status, v) = patch(json!({"microphone": "demo-in-mic", "muted": true})).await;
    assert_eq!((status, mic(&v, "demo-in-mic")["muted"].clone()), (OK, json!(true)), "{v}");
    assert!(app.get("/api/micfx").await["microphones"].as_array().unwrap().iter().any(|m| m["id"] == "demo-in-mic" && m["muted"] == true));
    assert!(!lock(&app.state.config).micfx.contains_key("demo-in-mic"));
    // With a change, both.
    let (status, v) = patch(json!({"microphone": "demo-in-mic", "muted": false, "enabled": true})).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!((mic(&v, "demo-in-mic")["muted"].clone(), mic(&v, "demo-in-mic")["enabled"].clone()), (json!(false), json!(true)));
}

/// Hold to talk mutes the microphone in Windows on purpose while its key is up: the
/// service says so, so the page doesn't show it as a fault to undo.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_microphone_hold_to_talk_keeps_muted_is_told_from_one_the_user_muted() {
    let app = TestApp::new("micfx-hold");
    install(&app, true).await;
    // (The tests' own switches: a microphone "calls".)
    let held = |v: &Value| mic(v, "calls")["hold_to_talk"].clone();
    let (status, v) = app.send("PATCH", "/api/micfx", json!({"microphone": "calls", "enabled": true})).await;
    assert_eq!((status, held(&v)), (OK, json!(false)), "{v}");
    app.state.microphone.open().unwrap();
    app.state.microphone.close().unwrap();
    assert_eq!(held(&app.get("/api/micfx").await), true);
    app.state.microphone.put_back();
    assert_eq!(held(&app.get("/api/micfx").await), false);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_microphones_noise_removal_has_four_strengths_and_an_exact_value() {
    let app = TestApp::new("micfx-strength");
    install(&app, true).await;
    let v = app.get("/api/micfx").await;
    assert_eq!(
        v["noise_strengths"],
        json!([
            {"id": "off", "name": "Off", "mode": "off", "reduction_db": null, "pause_db": null, "expand_db": null},
            {"id": "low", "name": "Low", "mode": "strong", "reduction_db": 12.0, "pause_db": 12.0, "expand_db": 15.0},
            {"id": "medium", "name": "Medium", "mode": "strong", "reduction_db": 24.0, "pause_db": 24.0, "expand_db": 25.0},
            {"id": "high", "name": "High", "mode": "strong", "reduction_db": 40.0, "pause_db": 40.0, "expand_db": 40.0}
        ])
    );
    let patch = |body: Value| {
        let app = &app;
        async move { app.send("PATCH", "/api/micfx", body).await }
    };
    // Clean voice's is Medium.
    let (status, v) = patch(json!({"microphone": "usb-mic", "enabled": true})).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(mic(&v, "usb-mic")["noise_strength"], "medium");
    // High: DeepFilterNet at 40 dB, and in pauses 40 dB deeper still, what is
    // left between words up to 40 dB down, saved as the mode and the reductions.
    let (_, v) = patch(json!({"microphone": "usb-mic", "noise_strength": "high"})).await;
    let m = mic(&v, "usb-mic");
    assert_eq!(
        (m["noise_strength"].clone(), m["settings"]["noise"].clone()),
        (json!("high"), json!({"mode": "strong", "reduction_db": 40.0, "pause_db": 40.0, "expand_db": 40.0}))
    );
    assert_eq!(lock(&app.state.config).micfx["usb-mic"].settings.noise.reduction_db, 40.0);
    // Off keeps the reductions; Low after it is 12 dB.
    let (_, v) = patch(json!({"microphone": "usb-mic", "noise_strength": "off"})).await;
    assert_eq!(mic(&v, "usb-mic")["settings"]["noise"], json!({"mode": "off", "reduction_db": 40.0, "pause_db": 40.0, "expand_db": 40.0}));
    assert_eq!(mic(&v, "usb-mic")["noise_strength"], "off");
    let (_, v) = patch(json!({"microphone": "usb-mic", "noise_strength": "low"})).await;
    assert_eq!(mic(&v, "usb-mic")["settings"]["noise"], json!({"mode": "strong", "reduction_db": 12.0, "pause_db": 12.0, "expand_db": 15.0}));
    // The exact value stays: any other reduction is custom, and settings in the
    // same request go over the strength.
    let (_, v) = patch(json!({"microphone": "usb-mic", "noise_strength": "medium", "settings": {"noise": {"reduction_db": 20}}})).await;
    let m = mic(&v, "usb-mic");
    assert_eq!(
        (m["noise_strength"].clone(), m["settings"]["noise"].clone()),
        (json!("custom"), json!({"mode": "strong", "reduction_db": 20.0, "pause_db": 24.0, "expand_db": 25.0}))
    );
    // A preset sets its own strength; the strength goes over the preset.
    let (_, v) = patch(json!({"microphone": "usb-mic", "preset": "broadcast", "noise_strength": "low"})).await;
    let m = mic(&v, "usb-mic");
    assert_eq!((m["noise_strength"].clone(), m["preset"].clone()), (json!("low"), Value::Null));
    // Refused: another word, an output's.
    let (status, v) = patch(json!({"microphone": "usb-mic", "noise_strength": "max"})).await;
    assert_eq!((status, v["error"].as_str()), (BAD, Some(r#"micfx.noise_strength must be "off", "low", "medium" or "high""#)));
    let (status, v) = patch(json!({"microphone": "usb-mic", "noise_strength": 2})).await;
    assert_eq!(status, BAD, "{v}");
    let (status, v) = patch(json!({"output": "usb-speaker", "noise_strength": "low"})).await;
    assert_eq!((status, v["error"].as_str()), (BAD, Some("micfx.noise_strength is a microphone's; an output has no noise removal")));
    assert!(lock(&app.state.config).micfx_outputs.is_empty());
    // Settings saved before the strengths read as they were, and say which they
    // are: 24 dB is custom.
    let old: Settings = serde_json::from_value(json!({"input_gain": {"on": true, "db": 0.0}, "noise": {"mode": "strong", "reduction_db": 24.0}})).unwrap();
    assert_eq!(old.noise.strength(), None);
    lock(&app.state.config).micfx.insert("old-mic".into(), crate::micfx::Microphone { settings: old, ..Default::default() });
    assert_eq!(mic(&app.get("/api/micfx").await, "old-mic")["noise_strength"], "custom");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_demos_noise_removal_says_it_works() {
    if !demo() {
        return;
    }
    let app = TestApp::new("micfx-health");
    install(&app, true).await;
    let (status, v) = app.send("POST", "/api/micfx/plugin", json!({"microphone": "demo-in-mic", "action": "add"})).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(mic(&v, "demo-in-mic")["plugin"]["noise_health"]["state"], "off", "the effects are off");
    let (_, v) = app.send("PATCH", "/api/micfx", json!({"microphone": "demo-in-mic", "enabled": true})).await;
    let h = &mic(&v, "demo-in-mic")["plugin"]["noise_health"];
    assert_eq!(*h, json!({"state": "working", "problem": null, "message": null, "restarts": 0, "last_restart": null}));
}

/// The test recording's status, once it stops recording and playing.
async fn settled(app: &TestApp) -> Value {
    for _ in 0..3000 {
        let v = app.get("/api/micfx/test-recording").await;
        if !matches!(v["state"].as_str(), Some("recording" | "playing")) {
            return v;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("the test recording never finished");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_test_recording_is_made_compared_played_and_discarded() {
    if !demo() {
        // Windows records real microphones: not in the tests.
        return;
    }
    let app = TestApp::new("micfx-record");
    let url = "/api/micfx/test-recording";
    // The module first.
    let (status, v) = app.send("POST", url, json!({"microphone": "demo-in-mic"})).await;
    assert_eq!((status, v["error"].as_str()), (NOT_FOUND, Some(NOT_INSTALLED)));
    install(&app, true).await;
    let v = app.get(url).await;
    assert_eq!((v["available"].clone(), v["state"].clone(), v["takes"].clone()), (json!(true), json!("idle"), json!([])), "{v}");
    // Refused: no microphone, too long, a comparison with the effects off,
    // unknown keys, other computers.
    for (body, error) in [
        (json!({}), "micfx.microphone is missing: the id of the microphone to record"),
        (json!({"microphone": "demo-in-mic", "seconds": 20}), "micfx.seconds must be between 1 and 10"),
        (json!({"microphone": "demo-in-mic", "compare": "yes"}), "micfx.compare must be true or false"),
        (json!({"microphone": "demo-in-mic", "play_on": 3}), r#"micfx.play_on must be an output's id, as the sound devices list it, or "default""#),
        (json!({"microphone": "demo-in-mic", "compare": true}), "This microphone's effects are off, so there is nothing to compare: switch them on first"),
        (json!({"microphone": "demo-in-mic", "loud": true}), r#"unknown test recording setting "loud""#),
    ] {
        let (status, v) = app.send("POST", url, body.clone()).await;
        assert_eq!((status, v["error"].as_str()), (BAD, Some(error)), "{body}");
    }
    for (method, path) in [("GET", url.to_string()), ("POST", url.to_string()), ("DELETE", url.to_string()), ("GET", format!("{url}/effects.wav"))] {
        let (status, _) = app.lan_call(method, &path, (method == "POST").then(|| json!({"microphone": "demo-in-mic"}))).await;
        assert_eq!(status, FORBIDDEN, "{method} {path}");
    }
    // With the effects on, two takes: with them, then without.
    app.send("PATCH", "/api/micfx", json!({"microphone": "demo-in-mic", "enabled": true})).await;
    let (status, v) = app.send("POST", url, json!({"microphone": "demo-in-mic", "compare": true})).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!((v["state"].clone(), v["phase"].clone(), v["microphone"].clone()), (json!("recording"), json!("effects"), json!("demo-in-mic")));
    // One at a time.
    let again = json!({"microphone": "demo-in-mic", "compare": true});
    refused_meanwhile(&app, (url, again), (url, json!({"microphone": "demo-in-line"}))).await;
    let v = settled(&app).await;
    assert_eq!((v["state"].clone(), v["error"].clone()), (json!("ready"), Value::Null), "{v}");
    let takes = v["takes"].as_array().unwrap();
    assert_eq!(takes.len(), 2);
    assert_eq!((takes[0]["id"].clone(), takes[0]["seconds"].clone(), takes[0]["rate"].clone()), (json!("effects"), json!(5.0), json!(48000)));
    // Each recording's takes at their own address, so a player never keeps an
    // earlier one.
    let first = takes[1]["url"].as_str().unwrap().to_string();
    assert_eq!(takes[1]["id"], "effects_off");
    assert!(first.starts_with("/api/micfx/test-recording/effects_off.wav?recording="), "{first}");
    let (status, _) = app.call("GET", &first, None, &[]).await;
    assert_eq!(status, OK);
    assert!(v["expires_in_ms"].as_u64().unwrap() > 9 * 60 * 1000);
    // The page plays it: a WAV file.
    let (status, _) = app.call("GET", &format!("{url}/effects.wav"), None, &[]).await;
    assert_eq!(status, OK);
    let (status, _) = app.call("GET", &format!("{url}/other.wav"), None, &[]).await;
    assert_eq!(status, NOT_FOUND);
    // Or an output does.
    let (status, v) = app.send("POST", &format!("{url}/play"), json!({"take": "effects_off", "output": "default"})).await;
    assert_eq!((status, v["state"].clone(), v["playing"].clone()), (OK, json!("playing"), json!("effects_off")), "{v}");
    assert_eq!(settled(&app).await["state"], "ready");
    let (status, v) = app.send("POST", &format!("{url}/play"), json!({"take": "effects"})).await;
    assert_eq!((status, v["error"].as_str()), (BAD, Some(r#"micfx.output is missing: an output's id, or "default""#)));
    // Recorded and played at once, on a chosen output.
    let (status, v) = app.send("POST", url, json!({"microphone": "demo-in-mic", "seconds": 2, "play_on": "demo-out-speakers"})).await;
    assert_eq!(status, OK, "{v}");
    let v = settled(&app).await;
    assert_eq!((v["state"].clone(), v["takes"].as_array().map(Vec::len)), (json!("ready"), Some(1)), "{v}");
    assert_eq!(v["takes"][0]["seconds"], 2.0);
    assert_ne!(v["takes"][0]["url"].as_str().unwrap().replace("effects.wav", "effects_off.wav"), first, "a new address");
    let (status, v) = app.send("POST", &format!("{url}/play"), json!({"take": "effects_off", "output": "default"})).await;
    assert_eq!((status, v["error"].as_str()), (NOT_FOUND, Some("there is no effects_off take to play")));
    // Plain, as on a microphone without the plugin: one take, without
    // Candela's effects, and nothing to compare.
    let (status, v) = app.send("POST", url, json!({"microphone": "demo-in-mic", "plain": true, "compare": true})).await;
    assert_eq!((status, v["error"].as_str()), (BAD, Some("A recording without Candela's effects has nothing to compare: ask for one or the other")));
    let (status, v) = app.send("POST", url, json!({"microphone": "demo-in-mic", "plain": "yes"})).await;
    assert_eq!((status, v["error"].as_str()), (BAD, Some("micfx.plain must be true or false")));
    let (status, v) = app.send("POST", url, json!({"microphone": "demo-in-mic", "plain": true})).await;
    assert_eq!((status, v["phase"].clone(), v["plain"].clone()), (OK, json!("plain"), json!(true)), "{v}");
    let v = settled(&app).await;
    assert_eq!((v["state"].clone(), v["takes"].as_array().map(Vec::len)), (json!("ready"), Some(1)), "{v}");
    assert_eq!((v["takes"][0]["id"].clone(), v["takes"][0]["name"].clone()), (json!("plain"), json!("Without Candela's effects")));
    let (status, _) = app.call("GET", &format!("{url}/plain.wav"), None, &[]).await;
    assert_eq!(status, OK);
    let (status, v) = app.send("POST", &format!("{url}/play"), json!({"take": "plain", "output": "default"})).await;
    assert_eq!((status, v["playing"].clone()), (OK, json!("plain")), "{v}");
    assert_eq!(settled(&app).await["state"], "ready");
    // Discarded: gone.
    let (status, v) = app.call("DELETE", url, None, &[]).await;
    assert_eq!((status, v["state"].clone(), v["takes"].clone()), (OK, json!("idle"), json!([])));
    let (status, _) = app.call("GET", &format!("{url}/effects.wav"), None, &[]).await;
    assert_eq!(status, NOT_FOUND);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn without_a_plugin_there_is_no_test_recording() {
    if !demo() {
        return;
    }
    let app = TestApp::without_demo_plugin("micfx-record-none");
    install(&app, true).await;
    let v = app.get("/api/micfx/test-recording").await;
    assert_eq!(v["available"], false);
    let (status, v) = app.send("POST", "/api/micfx/test-recording", json!({"microphone": "demo-in-mic"})).await;
    assert_eq!(status, BAD, "{v}");
    assert!(v["error"].as_str().unwrap().starts_with("Test recordings need Candela's audio plugin"), "{v}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_game_profiles_preset_shows_and_a_change_by_hand_ends_it() {
    let app = TestApp::new("micfx-profile");
    install(&app, true).await;
    let (status, v) = app.send("PATCH", "/api/micfx", json!({"microphone": "profile-mic", "preset": "clean_voice"})).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(mic(&v, "profile-mic")["profile_preset"], Value::Null);
    // A game profile runs Broadcast on it: the page sees which, over its own
    // settings, which stay as they are.
    assert!(crate::micfx::overlay(&app.state, false, "profile-mic", "broadcast"));
    let v = app.get("/api/micfx").await;
    assert_eq!(mic(&v, "profile-mic")["profile_preset"], "broadcast");
    assert_eq!(mic(&v, "profile-mic")["preset"], "clean_voice");
    // The user changes something: their settings are what then runs.
    let (status, v) = app.send("PATCH", "/api/micfx", json!({"microphone": "profile-mic", "noise_strength": "high"})).await;
    assert_eq!(status, OK, "{v}");
    assert_eq!(mic(&v, "profile-mic")["profile_preset"], Value::Null);
    // Put back when the game closes: nothing more to end.
    assert!(crate::micfx::overlay(&app.state, false, "profile-mic", "broadcast"));
    crate::micfx::put_back_settings(&app.state, false, "profile-mic");
    assert_eq!(mic(&app.get("/api/micfx").await, "profile-mic")["profile_preset"], Value::Null);
    assert_eq!(lock(&app.state.config).micfx["profile-mic"].settings.noise.reduction_db, 40.0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn who_hears_a_microphone_is_listed_with_its_effects() {
    if !demo() {
        // Windows lists the real programs recording: not in the tests.
        return;
    }
    let app = TestApp::new("micfx-listeners");
    let url = "/api/micfx/listeners?microphone=demo-in-mic";
    let (status, v) = app.call("GET", url, None, &[]).await;
    assert_eq!((status, v["error"].as_str()), (NOT_FOUND, Some(NOT_INSTALLED)));
    install(&app, true).await;
    let (status, v) = app.call("GET", "/api/micfx/listeners", None, &[]).await;
    assert_eq!(status, BAD, "{v}");
    let (status, _) = app.lan_call("GET", url, None).await;
    assert_eq!(status, FORBIDDEN);
    // The demo's Discord records it, without the plugin: around nothing, as it is.
    let v = app.get(url).await;
    assert_eq!((v["microphone"].clone(), v["listed"].clone()), (json!("demo-in-mic"), json!(true)), "{v}");
    let programs = v["programs"].as_array().unwrap();
    assert_eq!(programs.len(), 1, "{v}");
    assert_eq!((programs[0]["exe"].clone(), programs[0]["through"].clone(), programs[0]["chat"].clone()), (json!("discord.exe"), json!("no_plugin"), json!(true)));
    // Nothing elsewhere matters while its effects are off.
    assert_eq!(v["elsewhere"], json!([]));
    // The plugin and the effects on: Discord hears them; OBS records another
    // input, whose plugin could be added.
    app.send("POST", "/api/micfx/plugin", json!({"microphone": "demo-in-mic", "action": "add"})).await;
    app.send("PATCH", "/api/micfx", json!({"microphone": "demo-in-mic", "enabled": true})).await;
    let v = app.get(url).await;
    assert_eq!(v["programs"][0]["through"], "effects", "{v}");
    let elsewhere = v["elsewhere"].as_array().unwrap();
    assert_eq!(elsewhere.len(), 1, "{v}");
    assert_eq!((elsewhere[0]["exe"].clone(), elsewhere[0]["input"].clone(), elsewhere[0]["plugin"].clone()), (json!("obs64.exe"), json!("demo-in-cable"), json!("can_add")));
}

/// While `running` (a recording or a measurement, just started) goes on, `other` is
/// refused. The tests' takes last a tenth of a second: on a busy computer they may be
/// over before `other` is asked for, and then `running` is started again.
async fn refused_meanwhile(app: &TestApp, running: (&str, Value), other: (&str, Value)) {
    for _ in 0..50 {
        if app.send("POST", other.0, other.1.clone()).await.0 == StatusCode::CONFLICT {
            return;
        }
        settled(app).await;
        measured(app).await;
        let (status, v) = app.send("POST", running.0, running.1.clone()).await;
        assert_eq!(status, OK, "{v}");
    }
    panic!("{other:?} was never refused");
}

/// The measurement's status, once it stops measuring.
async fn measured(app: &TestApp) -> Value {
    for _ in 0..3000 {
        let v = app.get("/api/micfx/measure").await;
        if !matches!(v["state"].as_str(), Some("quiet" | "voice")) {
            return v;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("the measurement never finished");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_microphone_is_measured_and_the_advice_applied_as_one_change() {
    if !demo() {
        return;
    }
    let app = TestApp::new("micfx-measure");
    let url = "/api/micfx/measure";
    let (status, v) = app.send("POST", url, json!({"microphone": "demo-in-mic"})).await;
    assert_eq!((status, v["error"].as_str()), (NOT_FOUND, Some(NOT_INSTALLED)));
    install(&app, true).await;
    let v = app.get(url).await;
    assert_eq!((v["available"].clone(), v["state"].clone(), v["quiet_ms"].clone(), v["voice_ms"].clone()), (json!(true), json!("idle"), json!(4000), json!(6000)), "{v}");
    for (body, error) in [
        (json!({}), "micfx.microphone is missing: the id of the microphone to measure"),
        (json!({"microphone": "demo-in-mic", "loud": true}), r#"unknown measuring setting "loud""#),
    ] {
        let (status, v) = app.send("POST", url, body.clone()).await;
        assert_eq!((status, v["error"].as_str()), (BAD, Some(error)), "{body}");
    }
    for method in ["GET", "POST", "DELETE"] {
        let (status, _) = app.lan_call(method, url, (method == "POST").then(|| json!({"microphone": "demo-in-mic"}))).await;
        assert_eq!(status, FORBIDDEN, "{method}");
    }
    // With the plugin and its effects on, it is measured with them off.
    app.send("POST", "/api/micfx/plugin", json!({"microphone": "demo-in-mic", "action": "add"})).await;
    app.send("PATCH", "/api/micfx", json!({"microphone": "demo-in-mic", "enabled": true})).await;
    let (status, v) = app.send("POST", url, json!({"microphone": "demo-in-mic"})).await;
    assert_eq!((status, v["state"].clone(), v["bypass"].clone(), v["phase_ms"].clone()), (OK, json!("quiet"), json!(true), json!(4000)), "{v}");
    // One at a time, and never with a test recording.
    for other in [(url, json!({"microphone": "demo-in-line"})), ("/api/micfx/test-recording", json!({"microphone": "demo-in-mic"}))] {
        refused_meanwhile(&app, (url, json!({"microphone": "demo-in-mic"})), other).await;
    }
    let v = measured(&app).await;
    assert_eq!((v["state"].clone(), v["error"].clone(), v["bypass"].clone()), (json!("done"), Value::Null, json!(false)), "{v}");
    let r = &v["result"];
    assert_eq!(r["gain"]["place"], "windows", "{r}");
    assert_eq!(r["advice"]["too_far"], false, "{r}");
    let to = r["apply"]["microphone_gain_db"].as_f64().unwrap();
    assert!(to > 10.0, "{r}");
    // Applied as one change: the settings and the microphone's own gain.
    let mut change = r["apply"].as_object().unwrap().clone();
    change.insert("microphone".into(), json!("demo-in-mic"));
    let (status, v) = app.send("PATCH", "/api/micfx", Value::Object(change)).await;
    assert_eq!(status, OK, "{v}");
    let m = mic(&v, "demo-in-mic");
    assert_eq!((m["settings"]["input_gain"]["auto"].clone(), m["noise_strength"].clone()), (json!(true), r["apply"]["noise_strength"].clone()), "{m}");
    assert_eq!(m["settings"]["gate"]["on"], r["apply"]["settings"]["gate"]["on"]);
    let (status, _) = app.send("POST", url, json!({"microphone": "demo-in-mic"})).await;
    assert_eq!(status, OK);
    let v = measured(&app).await;
    assert_eq!(v["result"]["gain"]["now_db"].as_f64().unwrap(), to.clamp(-10.0, 30.0), "{v}");
    // A gain that isn't a number is refused, and nothing is saved.
    let before = app.get("/api/micfx").await;
    let (status, v) = app.send("PATCH", "/api/micfx", json!({"microphone": "demo-in-mic", "noise_strength": "high", "microphone_gain_db": "loud"})).await;
    assert_eq!((status, v["error"].as_str()), (BAD, Some("micfx.microphone_gain_db must be a number of decibels")));
    let after = app.get("/api/micfx").await;
    assert_eq!((&mic(&after, "demo-in-mic")["settings"], &mic(&after, "demo-in-mic")["noise_strength"]), (&mic(&before, "demo-in-mic")["settings"], &mic(&before, "demo-in-mic")["noise_strength"]));
    let (status, _) = app.send("PATCH", "/api/micfx", json!({"output": "demo-out-speakers", "microphone_gain_db": 3})).await;
    assert_eq!(status, BAD);
    // Forgotten.
    let (status, v) = app.call("DELETE", url, None, &[]).await;
    assert_eq!((status, v["state"].clone(), v["result"].clone()), (OK, json!("idle"), Value::Null));
}
