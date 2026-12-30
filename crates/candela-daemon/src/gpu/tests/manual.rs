//! The Performance page's own changes, by the review's findings (2026-12-17):
//! NVIDIA's explicit "no limit" (A), trials on disk (D), the stock-back note
//! and trials (E), write-backs read back (F), one change per card at a time
//! (G) and Reset with a trial (H); and a change of several values as one unit
//! (the review of 2026-12-18). Fake cards only.

use super::*;

/// The RTX 3090 of Candela's hardware test (a clock limit span of 240..2130
/// MHz at +0 that moves with the offset), changeable without admin mode.
fn rtx3090() -> FakeGpu {
    let mut g = FakeGpu::nvidia_3090(GPU1, "NVIDIA GeForce RTX 3090");
    g.writes_need_admin = false;
    g
}

/// The clock limit as `GET /api/gpu` shows it: (current, max, no_limit).
async fn limit(app: &App) -> (Value, Value, Value) {
    let (_, v) = app.call("GET", "/api/gpu", None, false).await;
    let c = &v["gpus"][0]["core_clock_max"];
    (c["current"].clone(), c["max"].clone(), c["no_limit"].clone())
}

async fn put(app: &App, body: Value) -> Value {
    let (status, v) = app.call("PUT", "/api/gpu/nvml:GPU-1", Some(body), false).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["ok"], true, "{v}");
    v
}

/// A: a limit of 2130 MHz set at +15 (span 255..2145) and saved stays a limit
/// when applied again from offset 0 (where 2130 is the top): "Apply at start"
/// writes it before the offset, and the card isn't left at +15 without a cap.
#[tokio::test(flavor = "multi_thread")]
async fn a_limit_at_the_old_top_comes_back_as_a_limit_at_start() {
    let mut cfg = Config::default();
    cfg.gpu.apply_at_start = true;
    cfg.gpu.saved.insert(
        GPU1.into(),
        Values { core_offset_mhz: Some(15.0), core_clock_max_mhz: Some(2130.0), ..Values::default() },
    );
    let app = App::new("manual-a-start", vec![rtx3090()], cfg);
    let saved = lock(&app.state.config).gpu.saved.clone();
    apply_at_start(&app.state, saved, &[Duration::ZERO]);
    assert_eq!(
        app.log.writes(),
        [(GPU1.to_string(), Setting::CoreClockMax, 2130.0), (GPU1.to_string(), Setting::CoreOffset, 15.0)]
    );
    assert_eq!(limit(&app).await, (json!(2130.0), json!(2145.0), Value::Null), "a limit under +15, below the top");
}

/// A: the undo of a trial from (+15, limit 2130) puts the limit back, not no
/// limit; and "no limit" is `null` both ways.
#[tokio::test(flavor = "multi_thread")]
async fn a_trials_undo_puts_a_limit_at_the_old_top_back_as_a_limit() {
    let app = App::new("manual-a-trial", vec![rtx3090()], Config::default());
    put(&app, json!({ "core_offset_mhz": 15, "core_clock_max_mhz": 2130 })).await;
    let saved = app.saved_config().gpu.saved[GPU1].clone();
    assert_eq!((saved.core_offset_mhz, saved.core_clock_max_mhz), (Some(15.0), Some(2130.0)));
    put(&app, json!({ "core_offset_mhz": 0, "core_clock_max_mhz": 2000, "confirm_s": 30 })).await;
    assert_eq!(limit(&app).await, (json!(2000.0), json!(2130.0), Value::Null));
    let n = app.log.writes().len();
    let (status, v) = app.call("POST", "/api/gpu/nvml:GPU-1/revert", None, false).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    // The limit before the raised offset, a number: a limit.
    assert_eq!(
        app.log.writes()[n..],
        [(GPU1.to_string(), Setting::CoreClockMax, 2130.0), (GPU1.to_string(), Setting::CoreOffset, 15.0)]
    );
    assert_eq!(limit(&app).await, (json!(2130.0), json!(2145.0), Value::Null));
    // No limit, as the page sends it: null; saved as nothing (the default).
    put(&app, json!({ "core_clock_max_mhz": null })).await;
    assert_eq!(limit(&app).await, (json!(2145.0), json!(2145.0), json!(true)));
    assert_eq!(app.saved_config().gpu.saved[GPU1].core_clock_max_mhz, None);
    // A number at the top is a limit there, not no limit.
    put(&app, json!({ "core_clock_max_mhz": 2145 })).await;
    assert_eq!(limit(&app).await, (json!(2145.0), json!(2145.0), Value::Null));
}

/// A: a preset taken from the card holds no limit as `null`, and applying it
/// writes no limit explicitly; presets of an older configuration move once:
/// the number at the top of the span at the preset's offset is no limit,
/// anything below a limit.
#[tokio::test(flavor = "multi_thread")]
async fn presets_hold_no_limit_explicitly_and_old_ones_move_once() {
    let mut cfg = Config::default();
    let preset = |id: &str, core: f64, max: f64| candela_gpu::presets::GpuPreset {
        id: id.into(),
        name: id.into(),
        values: Values { core_offset_mhz: Some(core), core_clock_max_mhz: Some(max), ..Values::default() },
        made: None,
        kept: None,
    };
    cfg.gpu.presets.insert(GPU1.into(), vec![preset("free", 15.0, 2145.0), preset("capped", 15.0, 2130.0)]);
    let app = App::new("manual-a-presets", vec![rtx3090()], cfg);
    let (_, v) = app.call("GET", "/api/gpu", None, false).await;
    let list = &v["presets"][GPU1];
    assert_eq!(list[1]["values"]["core_clock_max_mhz"], Value::Null, "{list}");
    assert_eq!(list[2]["values"]["core_clock_max_mhz"], json!(2130.0), "{list}");
    let cfg = app.saved_config();
    assert!(cfg.gpu.no_limit_explicit);
    assert_eq!(cfg.gpu.presets[GPU1][0].values.core_clock_max_mhz, Some(candela_gpu::NO_LIMIT));
    // Once only: a preset saved since keeps its number.
    lock(&app.state.config).gpu.presets.get_mut(GPU1).unwrap()[1].values.core_clock_max_mhz = Some(2145.0);
    app.call("GET", "/api/gpu", None, false).await;
    assert_eq!(lock(&app.state.config).gpu.presets[GPU1][1].values.core_clock_max_mhz, Some(2145.0));
    // Applied: no limit after the offset.
    let (status, v) = app.call("POST", "/api/gpu/nvml:GPU-1/presets/free/apply", None, false).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(
        app.log.writes(),
        [(GPU1.to_string(), Setting::CoreOffset, 15.0), (GPU1.to_string(), Setting::CoreClockMax, candela_gpu::NO_LIMIT)]
    );
    // A preset taken from the card now: no limit as null.
    let (status, v) = app.call("POST", "/api/gpu/nvml:GPU-1/presets", Some(json!({ "name": "Now" })), false).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["preset"]["values"]["core_clock_max_mhz"], Value::Null, "{v}");
    assert_eq!(v["preset"]["values"]["core_offset_mhz"], json!(15.0), "{v}");
}

/// The journal's file in the app's folder.
fn journal_of(app: &App) -> Option<Value> {
    let bytes = std::fs::read(app.dir.join(journal::FILE)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// D: what a trial writes back is on disk before the change goes out, and
/// goes when the trial is kept or undone.
#[tokio::test(flavor = "multi_thread")]
async fn a_trial_is_on_disk_until_kept_or_undone() {
    let app = App::new("manual-d-journal", vec![rtx()], Config::default());
    assert!(journal_of(&app).is_none());
    // The driver refuses the change: the note goes again.
    app.log.refuse_value(Some((Setting::PowerLimit, 590.0)));
    let (_, v) = app.call("PUT", "/api/gpu/nvml:GPU-1", Some(json!({ "power_limit_w": 590, "confirm_s": 30 })), false).await;
    assert_eq!(v["ok"], false, "{v}");
    assert!(journal_of(&app).is_none(), "nothing went on trial");
    app.log.refuse_value(None);
    put(&app, json!({ "power_limit_w": 590, "core_offset_mhz": 100, "confirm_s": 30 })).await;
    let j = journal_of(&app).unwrap();
    assert_eq!(j["trials"][GPU1], json!({ "power_limit_w": 575.0, "core_offset_mhz": 0.0 }));
    // A second change joins it: its own values from before are added.
    put(&app, json!({ "mem_offset_mhz": 200, "confirm_s": 30 })).await;
    assert_eq!(journal_of(&app).unwrap()["trials"][GPU1]["mem_offset_mhz"], json!(0.0));
    let (status, _) = app.call("POST", "/api/gpu/nvml:GPU-1/keep", None, false).await;
    assert_eq!(status, StatusCode::OK);
    assert!(journal_of(&app).is_none(), "kept: nothing to write back");
    put(&app, json!({ "power_limit_w": 580, "confirm_s": 30 })).await;
    assert!(journal_of(&app).is_some());
    let (status, _) = app.call("POST", "/api/gpu/nvml:GPU-1/revert", None, false).await;
    assert_eq!(status, StatusCode::OK);
    assert!(journal_of(&app).is_none(), "undone: nothing to write back");
}

/// D: Candela is killed during a trial's countdown; its next start in the
/// same boot writes the values from before back, the offset first and the
/// limit as it was, and says so. A journal from an earlier boot is dropped.
#[tokio::test(flavor = "multi_thread")]
async fn a_start_after_a_kill_during_a_trial_writes_the_values_from_before_back() {
    let app = App::new("manual-d-crash", vec![rtx3090()], Config::default());
    put(&app, json!({ "core_offset_mhz": 15, "core_clock_max_mhz": 2000, "confirm_s": 30 })).await;
    let journal = std::fs::read(app.dir.join(journal::FILE)).unwrap();
    // The card as Candela left it, and a new Candela (no trial in memory).
    let mut left = rtx3090();
    left.core.current = 15.0;
    left.value_mut(Setting::CoreClockMax).unwrap().current = 2000.0;
    let again = App::new("manual-d-crash-2", vec![left.clone()], Config::default());
    std::fs::create_dir_all(&again.dir).unwrap();
    std::fs::write(again.dir.join(journal::FILE), &journal).unwrap();
    start(&again.state);
    assert_eq!(
        again.log.writes(),
        [(GPU1.to_string(), Setting::CoreOffset, 0.0), (GPU1.to_string(), Setting::CoreClockMax, candela_gpu::NO_LIMIT)]
    );
    assert!(journal_of(&again).is_none());
    let (_, v) = again.call("GET", "/api/gpu", None, false).await;
    assert!(v["journal_restored"].as_str().unwrap().contains("are back"), "{v}");
    assert_eq!(v["gpus"][0]["core_clock_max"]["no_limit"], true);
    // From another boot: dropped, nothing written.
    let other = App::new("manual-d-crash-3", vec![left], Config::default());
    std::fs::create_dir_all(&other.dir).unwrap();
    let mut j: Value = serde_json::from_slice(&journal).unwrap();
    j["boot"] = json!({ "id": "an earlier boot", "started_ms": 1 });
    std::fs::write(other.dir.join(journal::FILE), j.to_string()).unwrap();
    start(&other.state);
    assert!(other.log.writes().is_empty());
    assert!(journal_of(&other).is_none());
    assert_eq!(*lock(&other.state.gpu_tuning.journal_restored), None);
}

/// A stock-back note on GPU1, as after a driver reset.
fn stock_back_note(app: &App) {
    lock(&app.state.gpu_tuning.stock_back.notes).insert(
        GPU1.into(),
        stock_back::Note {
            card_name: "NVIDIA GeForce RTX 5090".into(),
            cause: "driver_reset".into(),
            heading: "Stock clocks are back after a driver reset; apply again?".into(),
            detail: None,
            at_ms: 0,
            restored: true,
            error: None,
            values: Values { core_offset_mhz: Some(100.0), ..Values::default() },
            preset: None,
            confirm: None,
        },
    );
}

/// E: tuned values on trial don't answer the stock-back question until kept;
/// undone, the question stays. Applied for good, they answer it.
#[tokio::test(flavor = "multi_thread")]
async fn a_trial_answers_a_stock_back_note_only_once_kept() {
    let app = App::new("manual-e", vec![rtx()], Config::default());
    stock_back_note(&app);
    put(&app, json!({ "core_offset_mhz": 100, "confirm_s": 30 })).await;
    assert!(stock_back::pending_on(&app.state, GPU1), "still asked while on trial");
    app.call("POST", "/api/gpu/nvml:GPU-1/revert", None, false).await;
    assert!(stock_back::pending_on(&app.state, GPU1), "undone: still asked");
    // A preset on trial, the same.
    lock(&app.state.config).gpu.presets.insert(
        GPU1.into(),
        vec![candela_gpu::presets::GpuPreset {
            id: "oc".into(),
            name: "OC".into(),
            values: Values { core_offset_mhz: Some(100.0), ..Values::default() },
            made: None,
            kept: None,
        }],
    );
    let (status, v) = app
        .call("POST", "/api/gpu/nvml:GPU-1/presets/oc/apply", Some(json!({ "confirm_s": 30 })), false)
        .await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert!(stock_back::pending_on(&app.state, GPU1));
    app.call("POST", "/api/gpu/nvml:GPU-1/keep", None, false).await;
    assert!(!stock_back::pending_on(&app.state, GPU1), "kept: answered");
    // A plain change answers it at once.
    stock_back_note(&app);
    put(&app, json!({ "core_offset_mhz": 50 })).await;
    assert!(!stock_back::pending_on(&app.state, GPU1));
}

/// F: a write-back the driver takes without an error but the card doesn't
/// read back as asked (it rounds offsets to 50 MHz bins) isn't taken for
/// done: it is listed under `revert_failed` with the numbers.
#[tokio::test(flavor = "multi_thread")]
async fn a_write_back_that_reads_back_otherwise_is_a_failure() {
    // Another program left +20 on a card that takes offsets in 50 MHz bins:
    // written back, +20 reads as 0.
    let mut card = rtx();
    card.core.current = 20.0;
    card.core_bins = Some(50.0);
    let app = App::new("manual-f", vec![card], Config::default());
    put(&app, json!({ "core_offset_mhz": 100, "confirm_s": 30 })).await;
    let (status, v) = app.call("POST", "/api/gpu/nvml:GPU-1/revert", None, false).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY, "{v}");
    let error = v["error"].as_str().unwrap();
    assert!(error.contains("core clock offset: the card reads 0 MHz after 20 MHz was written"), "{error}");
    let (_, v) = app.call("GET", "/api/gpu", None, false).await;
    assert!(v["revert_failed"][GPU1]["error"].as_str().unwrap().contains("reads 0 MHz"), "{v}");
    // Still to go back, so still on disk.
    assert_eq!(journal_of(&app).unwrap()["trials"][GPU1]["core_offset_mhz"], json!(20.0));
}

/// G: a change waits while another change, undo, reset or profile's preset
/// of the same card runs: the check that a trial waits and the change it
/// allows can't be split.
#[tokio::test(flavor = "multi_thread")]
async fn changes_of_one_card_go_one_after_the_other() {
    let app = App::new("manual-g", vec![rtx()], Config::default());
    let st = Arc::clone(&app.state);
    let (inside_tx, inside_rx) = std::sync::mpsc::channel();
    let holder = std::thread::spawn(move || {
        with_card(&st, GPU1, || {
            inside_tx.send(()).unwrap();
            std::thread::sleep(Duration::from_millis(300));
            // A trial starts meanwhile (as a concurrent request would).
            let done = st.gpu.change(GPU1, &Values { power_limit_w: Some(590.0), ..Values::default() }, context(&st)).unwrap();
            try_out(&st, GPU1, done, 30, false);
        });
    });
    inside_rx.recv().unwrap();
    // A plain change asked now waits, then sees the trial: refused, not mixed in.
    let (status, v) = app.call("PUT", "/api/gpu/nvml:GPU-1", Some(json!({ "power_limit_w": 600 })), false).await;
    holder.join().unwrap();
    assert_eq!(status, StatusCode::CONFLICT, "{v}");
    assert_eq!(app.log.writes(), [(GPU1.to_string(), Setting::PowerLimit, 590.0)]);
    // A card of its own isn't held up by another's lock.
    let other = Arc::clone(&app.state);
    let ran = with_card(&app.state, "nvml:GPU-2", || with_card(&other, GPU1, || true));
    assert!(ran);
}

/// H: Reset puts back the target temperature first read in this boot (NVML
/// states no default) after a trial raised it; and a reset that fails leaves
/// the trial, whose undo still comes.
#[tokio::test(flavor = "multi_thread")]
async fn reset_puts_the_target_temperature_back_and_keeps_a_trial_it_couldnt_replace() {
    let app = App::new("manual-h", vec![rtx()], Config::default());
    let (_, v) = app.call("GET", "/api/gpu", None, false).await;
    assert_eq!(v["gpus"][0]["temp_target"]["default"], json!(83.0), "the value first read");
    put(&app, json!({ "temp_target_c": 87, "confirm_s": 30 })).await;
    let (status, v) = app.call("POST", "/api/gpu/nvml:GPU-1/reset", None, false).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert!(app.log.writes().contains(&(GPU1.to_string(), Setting::TempTarget, 83.0)), "{:?}", app.log.writes());
    let (_, v) = app.call("GET", "/api/gpu", None, false).await;
    assert_eq!(v["gpus"][0]["temp_target"]["current"], json!(83.0));
    assert_eq!(v["trials"], json!({}), "replaced by the defaults");
    assert!(journal_of(&app).is_none());
    // A reset the driver refuses part of: the trial stays.
    put(&app, json!({ "power_limit_w": 590, "confirm_s": 30 })).await;
    app.log.refuse_value(Some((Setting::PowerLimit, 575.0)));
    let (_, v) = app.call("POST", "/api/gpu/nvml:GPU-1/reset", None, false).await;
    assert_eq!(v["ok"], false, "{v}");
    let (_, v) = app.call("GET", "/api/gpu", None, false).await;
    assert!(v["trials"][GPU1]["seconds_left"].as_f64().is_some(), "{v}");
    assert!(journal_of(&app).is_some(), "still to write back");
}

/// A change of a clock limit and a raised offset is one unit, by hand, on
/// trial and at start: when the driver refuses either write, the offset isn't
/// on the card without its limit, and nothing is saved or put on trial.
#[tokio::test(flavor = "multi_thread")]
async fn a_change_the_driver_takes_in_part_is_put_back_whole() {
    let app = App::new("manual-unit", vec![rtx3090()], Config::default());
    let tuned = json!({ "core_clock_max_mhz": 1950, "core_offset_mhz": 150 });
    let offset = |v: &Value| v["gpu"]["core_offset"]["current"].clone();
    // The limit's write fails: the offset is never sent.
    app.log.refuse_value(Some((Setting::CoreClockMax, 1950.0)));
    let (status, v) = app.call("PUT", "/api/gpu/nvml:GPU-1", Some(tuned.clone()), false).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["ok"], false, "{v}");
    assert!(app.log.writes().is_empty(), "{:?}", app.log.writes());
    assert_eq!(offset(&v), json!(0.0));
    assert!(v["results"][1]["error"].as_str().unwrap().starts_with("not written"), "{v}");
    assert!(lock(&app.state.config).gpu.saved.is_empty(), "nothing saved");
    // The offset's write fails: the limit is taken off again, on trial too.
    app.log.refuse_value(Some((Setting::CoreOffset, 150.0)));
    for body in [tuned.clone(), json!({ "core_clock_max_mhz": 1950, "core_offset_mhz": 150, "confirm_s": 30 })] {
        let n = app.log.writes().len();
        let (_, v) = app.call("PUT", "/api/gpu/nvml:GPU-1", Some(body), false).await;
        assert_eq!(v["ok"], false, "{v}");
        assert_eq!(v["trial"], Value::Null, "{v}");
        assert_eq!(v["results"][0]["undone"], true, "{v}");
        assert_eq!(
            app.log.writes()[n..],
            [(GPU1.to_string(), Setting::CoreClockMax, 1950.0), (GPU1.to_string(), Setting::CoreClockMax, candela_gpu::NO_LIMIT)]
        );
        assert_eq!(limit(&app).await.2, json!(true), "no limit, as before");
    }
    let (_, v) = app.call("GET", "/api/gpu", None, false).await;
    assert_eq!(v["trials"], json!({}), "{v}");
    assert_eq!(v["revert_failed"], json!({}), "{v}");
    assert!(lock(&app.state.config).gpu.saved.is_empty(), "nothing saved");
    assert!(journal_of(&app).is_none(), "nothing left to write back");
    assert!(!app.dir.join(marker::FILE).exists(), "no tuned values are on the card");

    // At start: the kept limit's write fails, and +150 doesn't go on uncapped.
    let mut cfg = Config::default();
    cfg.gpu.apply_at_start = true;
    cfg.gpu.saved.insert(
        GPU1.into(),
        Values { core_offset_mhz: Some(150.0), core_clock_max_mhz: Some(1950.0), ..Values::default() },
    );
    let app = App::new("manual-unit-start", vec![rtx3090()], cfg);
    app.log.refuse_value(Some((Setting::CoreClockMax, 1950.0)));
    let saved = lock(&app.state.config).gpu.saved.clone();
    apply_at_start(&app.state, saved, &[Duration::ZERO]);
    assert!(app.log.writes().is_empty(), "{:?}", app.log.writes());
    let (_, v) = app.call("GET", "/api/gpu", None, false).await;
    assert_eq!(v["gpus"][0]["core_offset"]["current"], json!(0.0), "{v}");
    assert!(!app.dir.join(marker::FILE).exists() || marker::start_of(&app.dir).is_none(), "nothing noted as applied");
    // The saved values stay saved: the user's, for the next start.
    assert_eq!(lock(&app.state.config).gpu.saved.len(), 1);
}

/// A value the roll-back can't put back is noted like a write-back that
/// failed, tried again, and "Undo" tries it at once.
#[tokio::test(flavor = "multi_thread")]
async fn a_value_that_cant_be_put_back_is_tried_again() {
    let mut card = rtx();
    card.refuse = Some((Setting::MemOffset, candela_gpu::WriteError::Failed("the driver refused the value".into())));
    let app = App::new("manual-unit-left", vec![card], Config::default());
    // 590 W is taken, the memory offset refused, and 575 W (the way back) too.
    app.log.refuse_value(Some((Setting::PowerLimit, 575.0)));
    let (_, v) = app.call("PUT", "/api/gpu/nvml:GPU-1", Some(json!({ "power_limit_w": 590, "mem_offset_mhz": 100 })), false).await;
    assert_eq!(v["ok"], false, "{v}");
    assert_eq!(v["results"][0]["undone"], false, "{v}");
    assert!(v["results"][0]["error"].as_str().unwrap().starts_with("still on the card"), "{v}");
    assert_eq!(v["gpu"]["power_limit"]["current"], json!(590.0));
    assert!(lock(&app.state.config).gpu.saved.is_empty(), "nothing saved");
    let (_, v) = app.call("GET", "/api/gpu", None, false).await;
    assert!(v["revert_failed"][GPU1]["error"].as_str().unwrap().contains("power limit"), "{v}");
    assert_eq!(journal_of(&app).unwrap()["trials"][GPU1]["power_limit_w"], json!(575.0));
    // The driver takes it again: "Undo" writes it back.
    app.log.refuse_value(None);
    let (status, v) = app.call("POST", "/api/gpu/nvml:GPU-1/revert", None, false).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["gpu"]["power_limit"]["current"], json!(575.0));
    let (_, v) = app.call("GET", "/api/gpu", None, false).await;
    assert_eq!(v["revert_failed"], json!({}), "{v}");
    assert!(journal_of(&app).is_none());
}
