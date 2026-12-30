//! The safety measures for tuned values (docs/protocols/gpu-tuning-safety-survey.md):
//! values made with another driver, the start guard (the wait, the watch
//! window, the lock-out), the crash watcher while values are tuned, a driver
//! install or a card restart, "GPU to stock" and the start switch. Fake cards
//! only; driver changes, restarts, crashes and unclean ends are simulated.

use super::*;
use stock_back::Event;

/// An RTX card whose changes need no admin mode.
fn card() -> FakeGpu {
    rtx()
}

fn tuned_config() -> Config {
    let mut cfg = Config::default();
    cfg.gpu.apply_at_start = true;
    cfg.gpu.saved.insert(GPU1.into(), Values { core_offset_mhz: Some(100.0), ..Values::default() });
    cfg
}

/// The GPU service's readings are cached a moment: a change of the fake card
/// shows once that passed.
fn after_cache() {
    std::thread::sleep(candela_gpu::CACHE_FOR + Duration::from_millis(50));
}

fn earlier() -> marker::Boot {
    marker::Boot { id: Some("an earlier boot".into()), started_ms: Some(1), ..Default::default() }
}

/// The marker of an earlier boot in which "Apply at start" wrote GPU1, its
/// window open or passed.
fn crashed_boot(app: &App, window_open: bool) {
    marker::write_start(&app.dir, &earlier(), &[GPU1.to_string()]).unwrap();
    if !window_open {
        marker::close_window(&app.dir, false);
    }
}

/// Saved values made with another driver aren't applied at start: the card's
/// note asks (with "Re-run the confirmation" when a search found them); the
/// answer "Apply anyway" notes the driver now, and the next start applies them.
#[tokio::test(flavor = "multi_thread")]
async fn saved_values_made_with_another_driver_wait_for_an_answer() {
    let app = App::new("safety-driver", vec![card()], tuned_config());
    let g = app.state.gpu.list(context(&app.state)).gpus.remove(0);
    let mut made = candela_gpu::MadeWith::of(&g);
    made.driver = Some("fake 0.9".into());
    lock(&app.state.config).gpu.made.insert(GPU1.into(), made);
    let saved = lock(&app.state.config).gpu.saved.clone();
    apply_at_start(&app.state, saved.clone(), &[Duration::ZERO]);
    assert!(app.log.writes().is_empty(), "nothing written");
    let (_, v) = app.call("GET", "/api/gpu", None, false).await;
    let note = &v["stock_back"][GPU1];
    assert_eq!(note["cause"], "driver_changed", "{v}");
    assert!(note["heading"].as_str().unwrap().contains("driver fake 0.9 → fake 1.0"), "{note}");
    assert_eq!(note["values"]["core_offset_mhz"], json!(100.0));
    assert!(note.get("confirm").is_none_or(Value::is_null), "no search found them: {note}");
    assert!(marker::start_of(&app.dir).is_none(), "nothing noted as written");

    // "Apply anyway": the driver now is theirs.
    let (status, v) = app.call("POST", "/api/gpu/nvml:GPU-1/accept-driver", None, false).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["stock_back"], json!({}));
    assert_eq!(app.saved_config().gpu.made[GPU1].driver.as_deref(), Some("fake 1.0"));
    let (status, _) = app.call("POST", "/api/gpu/nvml:GPU-1/accept-driver", None, false).await;
    assert_eq!(status, StatusCode::CONFLICT, "no question waits any more");
    apply_at_start(&app.state, saved, &[Duration::ZERO]);
    assert_eq!(app.log.writes(), [(GPU1.to_string(), Setting::CoreOffset, 100.0)]);

    // A different card in the slot counts too.
    let mut other = candela_gpu::MadeWith::of(&g);
    other.card = "NVIDIA GeForce RTX 4090".into();
    assert!(other.differs(&g).unwrap().contains("a different card"), "{:?}", other.differs(&g));
}

/// Values applied by hand note the driver and card; a reset forgets them.
#[tokio::test(flavor = "multi_thread")]
async fn values_applied_by_hand_note_their_driver() {
    let app = App::new("safety-stamp", vec![card()], Config::default());
    let (status, v) = app.call("PUT", "/api/gpu/nvml:GPU-1", Some(json!({ "core_offset_mhz": 60 })), false).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let made = app.saved_config().gpu.made[GPU1].clone();
    assert_eq!((made.driver.as_deref(), made.card.as_str()), (Some("fake 1.0"), "NVIDIA GeForce RTX 5090"));
    let (status, v) = app.call("POST", "/api/gpu/nvml:GPU-1/reset", None, false).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert!(!app.saved_config().gpu.made.contains_key(GPU1));
}

/// Two unclean ends after "Apply at start" wrote the card switch it off, with
/// a note, until the user turns it on again; a clean end in between starts
/// the count again.
#[tokio::test(flavor = "multi_thread")]
async fn two_unclean_ends_after_apply_at_start_switch_it_off() {
    let app = App::new("safety-lockout", vec![card()], tuned_config());
    watch::know(&app.state);
    crashed_boot(&app, false);
    start(&app.state);
    assert!(lock(&app.state.config).gpu.apply_at_start, "one isn't enough");
    let (_, v) = app.call("GET", "/api/gpu", None, false).await;
    assert_eq!(v["start_unclean"], json!({ GPU1: 1 }));
    assert_eq!(v["start_off"], Value::Null);

    // A clean end of a boot that applied them: the count starts again.
    start_guard::clean_end(&app.state, Some(&marker::StartApply { cards: vec![GPU1.into()], window_open: false }));
    let (_, v) = app.call("GET", "/api/gpu", None, false).await;
    assert_eq!(v["start_unclean"], json!({}));

    for _ in 0..2 {
        crashed_boot(&app, false);
        *lock(&app.state.gpu_tuning.start_skipped) = None;
        start(&app.state);
    }
    assert!(!lock(&app.state.config).gpu.apply_at_start);
    assert!(!app.saved_config().gpu.apply_at_start, "saved off");
    let (_, v) = app.call("GET", "/api/gpu", None, false).await;
    let why = v["start_off"]["reason"].as_str().unwrap();
    assert!(why.contains("2 times"), "{why}");
    assert_eq!(v["start_off"]["cards"], json!([GPU1]));

    // Off means off: the next start applies nothing.
    let n = app.log.writes().len();
    start(&app.state);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(app.log.writes().len(), n);

    // Turned on again by the user: the note and the counts go.
    let (status, v) = app.call("PUT", "/api/gpu", Some(json!({ "apply_at_start": true })), false).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let (_, v) = app.call("GET", "/api/gpu", None, false).await;
    assert_eq!((&v["start_off"], &v["start_unclean"]), (&Value::Null, &json!({})));
}

/// The PC went down within the watch window after "Apply at start" wrote:
/// off at once, not just skipped once.
#[tokio::test(flavor = "multi_thread")]
async fn the_pc_going_down_in_the_watch_window_switches_it_off() {
    let app = App::new("safety-window-crash", vec![card()], tuned_config());
    watch::know(&app.state);
    crashed_boot(&app, true);
    start(&app.state);
    assert!(!lock(&app.state.config).gpu.apply_at_start);
    let (_, v) = app.call("GET", "/api/gpu", None, false).await;
    assert!(v["start_off"]["reason"].as_str().unwrap().contains("within 1 s after Candela applied"), "{v}");
    assert_eq!(v["apply_at_start"], false, "{v}");
}

/// "Apply at start" waits, notes the cards and the open window before it
/// writes, and a driver reset within the window switches it off and puts
/// stock back; once the window passed the marker says so.
#[tokio::test(flavor = "multi_thread")]
async fn a_driver_reset_in_the_watch_window_switches_it_off() {
    let app = App::new("safety-window-reset", vec![card()], tuned_config());
    watch::know(&app.state);
    start(&app.state);
    wait_for("the saved offset", || !app.log.writes().is_empty());
    let start_note = marker::start_of(&app.dir).unwrap();
    assert_eq!((start_note.cards.clone(), start_note.window_open), (vec![GPU1.to_string()], true));
    assert_eq!(start_guard::in_window(&app.state), Some(vec![GPU1.to_string()]));
    stock_back::seen(&app.state, Some(GPU1), Event::DriverReset("NVIDIA Xid 13".into()));
    assert!(!lock(&app.state.config).gpu.apply_at_start);
    let (_, v) = app.call("GET", "/api/gpu", None, false).await;
    assert!(v["start_off"]["reason"].as_str().unwrap().contains("a driver reset within 1 s"), "{v}");
    wait_for("stock back", || stock_back::pending_on(&app.state, GPU1));

    // Without trouble the window closes and the marker says so.
    let app = App::new("safety-window-quiet", vec![card()], tuned_config());
    watch::know(&app.state);
    start(&app.state);
    wait_for("the saved offset", || !app.log.writes().is_empty());
    wait_for("the window to pass", || marker::start_of(&app.dir).is_some_and(|s| !s.window_open));
    stock_back::seen(&app.state, Some(GPU1), Event::DriverReset("NVIDIA Xid 13".into()));
    assert!(lock(&app.state.config).gpu.apply_at_start, "after the window a reset only puts stock back");
}

/// The crash watcher runs while Candela has tuned values on a card, without
/// the stability test module, and stops once the card is back at stock.
#[tokio::test(flavor = "multi_thread")]
async fn the_crash_watcher_runs_while_values_are_tuned() {
    let app = App::new("safety-watcher", vec![card()], Config::default());
    watch::know(&app.state);
    crate::gpu_test::sync(&app.state);
    assert!(!crate::gpu_test::watching(&app.state), "nothing tuned, module not installed");
    apply_tuned(&app, GPU1).await;
    assert!(crate::gpu_test::watching(&app.state), "started before the values went out");
    let (_, v) = app.call("GET", "/api/gpu", None, false).await;
    assert_eq!(v["watching"], true, "{v}");
    let (status, v) = app.call("POST", "/api/gpu/nvml:GPU-1/reset", None, false).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    wait_for("the watcher to stop", || !crate::gpu_test::watching(&app.state));
}

/// A driver installed while values are tuned (its version changes between
/// readings) counts like a driver reset: stock back offset first, and the
/// page asks; so does a card gone from the readings and back.
#[tokio::test(flavor = "multi_thread")]
async fn a_driver_install_or_a_card_restart_puts_stock_back() {
    let app = App::new("safety-install", vec![card()], Config::default());
    watch::know(&app.state);
    apply_tuned(&app, GPU1).await;
    watch::tick(&app.state);
    assert_eq!(watch::seen(&app.state)[GPU1].as_deref(), Some("fake 1.0"));
    let n = app.log.writes().len();
    app.log.set_driver(GPU1, "fake 2.0");
    after_cache();
    watch::tick(&app.state);
    wait_for("the note", || stock_back::pending_on(&app.state, GPU1));
    wait_for("stock back", || app.log.writes().len() >= n + 2);
    assert_eq!(
        writes_since(&app, n),
        [(GPU1.to_string(), Setting::CoreOffset, 0.0), (GPU1.to_string(), Setting::CoreClockMax, candela_gpu::NO_LIMIT)],
        "the offset first, then the limit"
    );
    let (_, v) = app.call("GET", "/api/gpu", None, false).await;
    assert_eq!(v["stock_back"][GPU1]["cause"], "driver_install", "{v}");
    assert!(v["stock_back"][GPU1]["detail"].as_str().unwrap().contains("driver fake 1.0 → fake 2.0"), "{v}");

    // Applied again, then the card goes away and comes back.
    apply_tuned(&app, GPU1).await;
    let (_, v) = app.call("GET", "/api/gpu", None, false).await;
    assert_eq!(v["stock_back"], json!({}));
    watch::tick(&app.state);
    let n = app.log.writes().len();
    app.log.hide_gpu(GPU1, true);
    after_cache();
    // The watch asks the driver which cards are there and its version, not for
    // readings: none while it watches for two cache times.
    let reads = app.log.reads();
    after_cache();
    after_cache();
    watch::tick(&app.state);
    assert_eq!(app.log.reads(), reads, "no reading for the watch");
    assert_eq!(app.log.writes().len(), n, "a card that isn't there isn't written");
    app.log.hide_gpu(GPU1, false);
    after_cache();
    watch::tick(&app.state);

    wait_for("the restart note", || stock_back::pending_on(&app.state, GPU1));
    let (_, v) = app.call("GET", "/api/gpu", None, false).await;
    assert_eq!(v["stock_back"][GPU1]["cause"], "device_restart", "{v}");
    wait_for("stock back", || app.log.writes().len() >= n + 2);
    assert_eq!(writes_since(&app, n)[0], (GPU1.to_string(), Setting::CoreOffset, 0.0));
}

/// "GPU to stock": every card with tuned values back to stock, the offset
/// first, the page asks before anything goes on again; a card at stock is left
/// alone. Without the service the command writes through the GPU service
/// itself, the offset first too.
#[tokio::test(flavor = "multi_thread")]
async fn gpu_to_stock_puts_every_card_back_offset_first() {
    let mut second = FakeGpu::nvidia("nvml:GPU-2", "NVIDIA GeForce RTX 5080");
    second.writes_need_admin = false;
    let app = App::new("safety-emergency", vec![card(), second], Config::default());
    apply_tuned(&app, GPU1).await;
    let n = app.log.writes().len();
    let (status, v) = app.call("POST", "/api/gpu/stock", None, true).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "this PC only: {v}");
    let (status, v) = app.call("POST", "/api/gpu/stock", None, false).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let cards = v["cards"].as_array().unwrap();
    let one = cards.iter().find(|c| c["id"] == GPU1).unwrap();
    assert_eq!(one["ok"], true, "{v}");
    let two = cards.iter().find(|c| c["id"] == "nvml:GPU-2").unwrap();
    assert_eq!(two["note"], "already at stock", "{v}");
    assert_eq!(
        writes_since(&app, n),
        [(GPU1.to_string(), Setting::CoreOffset, 0.0), (GPU1.to_string(), Setting::CoreClockMax, candela_gpu::NO_LIMIT)]
    );
    let (_, v) = app.call("GET", "/api/gpu", None, false).await;
    assert_eq!(v["stock_back"][GPU1]["cause"], "emergency", "{v}");
    assert!(stock_back::pending_on(&app.state, GPU1), "nothing goes on again by itself");
    let lines = emergency::lines(&json!({ "cards": cards }));
    assert!(lines.iter().any(|l| l.contains("already at stock")), "{lines:?}");

    // The quick action does the same.
    apply_tuned(&app, GPU1).await;
    let n = app.log.writes().len();
    crate::quick::run(&app.state, &crate::quick::Action::GpuStock).unwrap();
    assert_eq!(writes_since(&app, n)[0], (GPU1.to_string(), Setting::CoreOffset, 0.0));

    // Without the service: straight through a GPU service of its own.
    let mut tuned = card();
    tuned.writes_need_admin = false;
    let backend = FakeBackend::new(vec![tuned]);
    let log = backend.log();
    let slot = Mutex::new(Some(backend));
    let opener: candela_gpu::Opener = Box::new(move |_demo| Opened {
        backends: slot.lock().unwrap().take().map(|b| vec![Box::new(b) as Box<dyn candela_gpu::GpuBackend>]).unwrap_or_default(),
        notes: Vec::new(),
    });
    let svc = Arc::new(Service::new(opener));
    let ctx = context(&app.state);
    let values = Values { core_offset_mhz: Some(90.0), core_clock_max_mhz: Some(1900.0), ..Values::default() };
    svc.change(GPU1, &values, ctx).unwrap();
    let n = log.writes().len();
    let out = emergency::direct(&svc, ctx);
    assert_eq!(out.len(), 1);
    assert!(out[0].as_ref().unwrap().contains("back to its stock clocks"), "{out:?}");
    assert_eq!(
        log.writes()[n..],
        [(GPU1.to_string(), Setting::CoreOffset, 0.0), (GPU1.to_string(), Setting::CoreClockMax, candela_gpu::NO_LIMIT)]
    );
    let again = emergency::direct(&svc, ctx);
    assert!(again[0].as_ref().unwrap().contains("already at stock"), "{again:?}");
}

/// The start switch: a file named no-gpu-apply next to the configuration (or
/// `--no-gpu-apply`) keeps every GPU value off the cards at start; the
/// setting itself stays on.
#[tokio::test(flavor = "multi_thread")]
async fn the_start_switch_applies_nothing_at_start() {
    let app = App::new("safety-switch", vec![card()], tuned_config());
    watch::know(&app.state);
    std::fs::create_dir_all(&app.dir).unwrap();
    std::fs::write(app.dir.join("no-gpu-apply"), "").unwrap();
    start(&app.state);
    std::thread::sleep(Duration::from_millis(100));
    assert!(app.log.writes().is_empty());
    let (_, v) = app.call("GET", "/api/gpu", None, false).await;
    assert!(v["start_skipped"].as_str().unwrap().starts_with("the start switch is on"), "{v}");
    assert!(v["start_switch"].as_str().unwrap().contains("no-gpu-apply"), "{v}");
    assert!(v["start_switch_file"].as_str().unwrap().ends_with("no-gpu-apply"), "{v}");
    assert!(lock(&app.state.config).gpu.apply_at_start, "the setting stays");

    // The option.
    let overrides = Overrides { no_gpu_apply: true, ..Overrides::default() };
    let st = AppState::new(Config::default(), app.dir.join("other").join("config.json"), overrides);
    assert_eq!(start_guard::switch(&st).as_deref(), Some("Candela was started with --no-gpu-apply"));
    let st = AppState::new(Config::default(), app.dir.join("other").join("config.json"), Overrides::default());
    assert_eq!(start_guard::switch(&st), None);
}

/// "Apply again after sleep" (off by default): after a wake, stock goes back
/// first (the offset, then the limit), then the saved values go on again
/// through the steps of "Apply at start" (the limit before the offset), under
/// its watch window; the note goes and the page says what happened. Off, the
/// wake ends with stock on the card and the question.
#[tokio::test(flavor = "multi_thread")]
async fn a_wake_applies_the_saved_values_again_when_asked_to() {
    let app = App::new("safety-wake", vec![card()], Config::default());
    watch::know(&app.state);
    apply_tuned(&app, GPU1).await;
    // Off: stock back, and the page asks.
    let (_, v) = app.call("GET", "/api/gpu", None, false).await;
    assert_eq!(v["apply_after_sleep"], false, "{v}");
    let n = app.log.writes().len();
    stock_back::seen(&app.state, None, Event::Resumed);
    wait_for("the note", || stock_back::pending_on(&app.state, GPU1));
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(
        writes_since(&app, n),
        [(GPU1.to_string(), Setting::CoreOffset, 0.0), (GPU1.to_string(), Setting::CoreClockMax, candela_gpu::NO_LIMIT)]
    );
    let (_, v) = app.call("GET", "/api/gpu", None, false).await;
    assert_eq!(v["stock_back"][GPU1]["cause"], "resume", "{v}");
    assert_eq!(v["after_sleep"], Value::Null, "{v}");

    // On: the same wake ends with the saved values on the card again.
    apply_tuned(&app, GPU1).await;
    let (status, v) = app.call("PUT", "/api/gpu", Some(json!({ "apply_after_sleep": true })), false).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["apply_after_sleep"], true, "{v}");
    assert!(app.saved_config().gpu.apply_after_sleep);
    let n = app.log.writes().len();
    stock_back::seen(&app.state, None, Event::Resumed);
    wait_for("the values again", || app.log.writes().len() >= n + 4);
    assert_eq!(
        writes_since(&app, n),
        [
            (GPU1.to_string(), Setting::CoreOffset, 0.0),
            (GPU1.to_string(), Setting::CoreClockMax, candela_gpu::NO_LIMIT),
            (GPU1.to_string(), Setting::CoreClockMax, 1905.0),
            (GPU1.to_string(), Setting::CoreOffset, 150.0),
        ],
        "stock first, then the limit before the offset"
    );
    wait_for("the note to go", || !stock_back::pending_on(&app.state, GPU1));
    wait_for("the page's line", || lock(&app.state.gpu_tuning.after_sleep).is_some());
    let (_, v) = app.call("GET", "/api/gpu", None, false).await;
    assert_eq!(v["after_sleep"]["applied"], true, "{v}");
    assert!(v["after_sleep"]["text"].as_str().unwrap().contains("applied again"), "{v}");
    // The start guard watches it: the cards and the open window are on disk,
    // and a driver reset within the window switches both settings off.
    assert_eq!(start_guard::in_window(&app.state), Some(vec![GPU1.to_string()]));
    assert!(marker::start_of(&app.dir).is_some_and(|s| s.window_open && s.cards == [GPU1.to_string()]));
    stock_back::seen(&app.state, Some(GPU1), Event::DriverReset("NVIDIA Xid 13".into()));
    assert!(!lock(&app.state.config).gpu.apply_after_sleep);
    let (_, v) = app.call("GET", "/api/gpu", None, false).await;
    assert!(v["start_off"]["reason"].as_str().unwrap().contains("again after sleep"), "{v}");
    wait_for("stock back", || stock_back::pending_on(&app.state, GPU1));
}

/// "Apply again after sleep" with a limit the driver no longer takes: the
/// offset doesn't go on without it, stock stays, and the note says why.
#[tokio::test(flavor = "multi_thread")]
async fn a_wake_leaves_stock_when_the_values_dont_take_whole() {
    let mut cfg = Config::default();
    cfg.gpu.apply_after_sleep = true;
    let app = App::new("safety-wake-refused", vec![card()], cfg);
    watch::know(&app.state);
    apply_tuned(&app, GPU1).await;
    app.log.refuse_value(Some((Setting::CoreClockMax, 1905.0)));
    let n = app.log.writes().len();
    stock_back::seen(&app.state, None, Event::Resumed);
    wait_for("the note's reason", || {
        lock(&app.state.gpu_tuning.stock_back.notes).get(GPU1).is_some_and(|note| note.detail.is_some())
    });
    assert_eq!(
        writes_since(&app, n),
        [(GPU1.to_string(), Setting::CoreOffset, 0.0), (GPU1.to_string(), Setting::CoreClockMax, candela_gpu::NO_LIMIT)],
        "stock, and nothing after it"
    );
    wait_for("the page's line", || lock(&app.state.gpu_tuning.after_sleep).is_some());
    let (_, v) = app.call("GET", "/api/gpu", None, false).await;
    let note = &v["stock_back"][GPU1];
    assert_eq!(note["restored"], true, "{v}");
    assert!(note["detail"].as_str().unwrap().contains("didn't apply your values: the driver didn't take them whole"), "{note}");
    assert_eq!(v["after_sleep"]["applied"], false, "{v}");
    assert_eq!(v["gpus"][0]["core_offset"]["current"], json!(0.0), "{v}");
}

/// A core voltage the driver states no stock value for (AMD on Windows
/// without the newer tuning interface) doesn't fail the stock-back: the
/// clocks go back, and the note says the voltage needs AMD Software's reset.
#[tokio::test(flavor = "multi_thread")]
async fn a_voltage_without_a_stock_value_is_left_to_amd_software() {
    let mut amd = FakeGpu::amd(GPU1, "AMD Radeon RX 6800 XT");
    amd.experimental = false;
    amd.value_mut(Setting::Voltage).unwrap().no_default = true;
    let app = App::new("safety-no-volt-default", vec![amd], Config::default());
    watch::know(&app.state);
    let (status, v) = app
        .call("PUT", "/api/gpu/nvml:GPU-1", Some(json!({ "voltage_mv": 1100, "core_offset_mhz": 50 })), false)
        .await;
    assert_eq!((status, &v["ok"]), (StatusCode::OK, &json!(true)), "{v}");
    let n = app.log.writes().len();
    stock_back::seen(&app.state, Some(GPU1), Event::DriverReset("amdgpu reset".into()));
    wait_for("the note", || stock_back::pending_on(&app.state, GPU1));
    assert_eq!(writes_since(&app, n), [(GPU1.to_string(), Setting::CoreOffset, 0.0)]);
    let (_, v) = app.call("GET", "/api/gpu", None, false).await;
    let note = &v["stock_back"][GPU1];
    assert_eq!(note["restored"], true, "{v}");
    let detail = note["detail"].as_str().unwrap();
    assert!(detail.contains("amdgpu reset") && detail.contains("Reset it in AMD Software"), "{detail}");
    // "GPU to stock" says the same, and doesn't count the card as failed.
    let (status, v) = app.call("POST", "/api/gpu/stock", None, false).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert!(v["cards"].as_array().unwrap().iter().all(|c| c["ok"] == true), "{v}");
    // A lowered clock is left with the voltage.
    let g = app.state.gpu.list(context(&app.state)).gpus.remove(0);
    let settings = [Setting::Voltage, Setting::CoreOffset].into_iter().collect();
    let mut lowered = g.clone();
    if let candela_gpu::Control::Supported { range, .. } = &mut lowered.core_offset {
        range.current = -100.0;
    }
    let err = stock_back::stock_of(&lowered, &settings).unwrap_err();
    assert!(err.contains("The lowered core clock offset is left too"), "{err}");
    let (stock, remark) = stock_back::stock_of(&g, &settings).unwrap();
    assert!(stock.limits.contains_key(&Setting::CoreOffset) && !stock.limits.contains_key(&Setting::Voltage));
    assert!(remark.is_some());
}
