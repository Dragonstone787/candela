//! Presets that were applied to the card and kept, and those that weren't: a hotkey or a
//! profile has no trial, so it only applies the first (`GpuPreset::kept`). Fake cards only.

use super::*;
use crate::quick::Refused;
use candela_gpu::presets::GpuPreset;

const PRESETS: &str = "/api/gpu/nvml:GPU-1/presets";

fn card() -> FakeGpu {
    let mut g = FakeGpu::nvidia(GPU1, "NVIDIA GeForce RTX 5090");
    g.writes_need_admin = false;
    g
}

async fn ok(app: &App, method: &str, uri: &str, body: Option<Value>) -> Value {
    let (status, v) = app.call(method, uri, body, false).await;
    assert_eq!(status, StatusCode::OK, "{method} {uri}: {v}");
    v
}

/// What a hotkey for the preset does.
fn hotkey(app: &App, preset: &str) -> Result<String, String> {
    apply_known(&app.state, GPU1, preset).map_err(|e| match e {
        Refused::Unavailable(why) => why,
        other => panic!("{other:?}"),
    })
}

fn kept(app: &App, preset: &str) -> Option<bool> {
    app.saved_config().gpu.presets[GPU1].iter().find(|p| p.id == preset).unwrap().kept
}

async fn on_trial(app: &App, preset: &str) {
    let v = ok(app, "POST", &format!("{PRESETS}/{preset}/apply"), Some(json!({ "confirm_s": 30 }))).await;
    assert!(v["trial"]["seconds_left"].as_f64().is_some(), "{v}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_hotkey_applies_only_a_preset_that_was_applied_and_kept() {
    let app = App::new("kept-hotkey", vec![card()], Config::default());
    // Saved with the values on the sliders: never on the card.
    let v = ok(&app, "POST", PRESETS, Some(json!({ "name": "Wild", "values": { "core_offset_mhz": 400 } }))).await;
    assert_eq!(v["preset"]["kept"], false, "{v}");
    let not_before = || Err(refusals::NOT_BEFORE.to_string());
    assert_eq!(hotkey(&app, "wild"), not_before());
    assert!(app.log.writes().is_empty());
    // Tried and undone, by hand or as nobody kept it (the PC may have frozen): still not.
    on_trial(&app, "wild").await;
    assert_eq!(kept(&app, "wild"), Some(false), "on trial isn't kept");
    ok(&app, "POST", "/api/gpu/nvml:GPU-1/revert", None).await;
    assert_eq!(hotkey(&app, "wild"), not_before());
    // Another change joined the trial: what is kept isn't the preset.
    on_trial(&app, "wild").await;
    ok(&app, "PUT", "/api/gpu/nvml:GPU-1", Some(json!({ "core_offset_mhz": 50, "confirm_s": 30 }))).await;
    ok(&app, "POST", "/api/gpu/nvml:GPU-1/keep", None).await;
    assert_eq!(hotkey(&app, "wild"), not_before());
    // Kept: from now on.
    on_trial(&app, "wild").await;
    ok(&app, "POST", "/api/gpu/nvml:GPU-1/keep", None).await;
    assert_eq!(kept(&app, "wild"), Some(true));
    ok(&app, "POST", "/api/gpu/nvml:GPU-1/reset", None).await;
    assert_eq!(hotkey(&app, "wild"), Ok("Wild".into()));
    // Another name changes nothing, another value does.
    let one = format!("{PRESETS}/wild");
    assert_eq!(ok(&app, "PUT", &one, Some(json!({ "name": "Fast" }))).await["preset"]["kept"], true);
    let v = ok(&app, "PUT", &one, Some(json!({ "values": { "core_offset_mhz": 900 } }))).await;
    assert_eq!(v["preset"]["kept"], false, "{v}");
    let writes = app.log.writes().len();
    assert_eq!(hotkey(&app, "wild"), not_before());
    assert_eq!(app.log.writes().len(), writes);
}

/// Tuned on the page and kept, then saved as a preset, before or after: it was on the card.
#[tokio::test(flavor = "multi_thread")]
async fn values_kept_on_the_page_count_for_a_preset_with_them() {
    let app = App::new("kept-page", vec![card()], Config::default());
    let tuned = json!({ "core_offset_mhz": 120, "power_limit_w": 500 });
    let v = ok(&app, "POST", PRESETS, Some(json!({ "name": "Before", "values": tuned }))).await;
    assert_eq!(v["preset"]["kept"], false);
    let mut trial = tuned.clone();
    trial["confirm_s"] = json!(30);
    ok(&app, "PUT", "/api/gpu/nvml:GPU-1", Some(trial)).await;
    let v = ok(&app, "POST", PRESETS, Some(json!({ "name": "Meanwhile" }))).await;
    assert_eq!(v["preset"]["kept"], false, "the card has them, on trial");
    ok(&app, "POST", "/api/gpu/nvml:GPU-1/keep", None).await;
    let v = ok(&app, "POST", PRESETS, Some(json!({ "name": "After" }))).await;
    assert_eq!(v["preset"]["kept"], true, "{v}");
    assert_eq!(["before", "meanwhile", "after"].map(|p| kept(&app, p)), [Some(true); 3]);
}

/// Presets of an older version (no mark): what the user tuned and kept is known, what a
/// profile applies goes on, anything else is to be applied once more.
#[tokio::test(flavor = "multi_thread")]
async fn older_presets_are_sorted_once() {
    let mut cfg = Config::default();
    let preset = |id: &str, core: f64| GpuPreset {
        id: id.into(),
        name: id.into(),
        values: Values { core_offset_mhz: Some(core), ..Values::default() },
        made: Some(candela_gpu::MadeWith::of(&card().reading())),
        kept: None,
    };
    cfg.gpu.presets.insert(GPU1.into(), vec![preset("mine", 120.0), preset("games", 150.0), preset("other", 300.0)]);
    cfg.gpu.saved.insert(GPU1.into(), Values { core_offset_mhz: Some(120.0), ..Values::default() });
    cfg.profile_settings.insert(
        "Gaming".into(),
        crate::profile_settings::ProfileSettings { gpu: [(GPU1.to_string(), "games".to_string())].into(), ..Default::default() },
    );
    let mut g = card();
    g.core.current = 120.0;
    let app = App::new("kept-older", vec![g], cfg);
    let v = ok(&app, "GET", "/api/gpu", None).await;
    let seen: Vec<Value> = v["presets"][GPU1].as_array().unwrap()[1..].iter().map(|p| p["kept"].clone()).collect();
    assert_eq!(seen, [json!(true), Value::Null, json!(false)]);
    assert_eq!(hotkey(&app, "mine"), Ok("mine".into()));
    for p in ["games", "other"] {
        assert_eq!(hotkey(&app, p), Err(refusals::NOT_BEFORE.to_string()), "{p}");
    }
}
