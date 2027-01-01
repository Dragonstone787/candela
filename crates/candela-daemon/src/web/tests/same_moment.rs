//! Two changes of one part of the settings at the same moment: both stay, as each
//! was answered "ok".

use super::{OK, TestApp};
use crate::config::LcdSettings;
use crate::lcd::testing::{Call, FakeLcd};
use crate::state::lock;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Sends every request at once, each on a thread of the runtime, and waits for all.
async fn at_once(app: &Arc<TestApp>, requests: Vec<(&'static str, &'static str, Value)>) {
    let start = Arc::new(tokio::sync::Barrier::new(requests.len()));
    let mut sent = Vec::new();
    for (method, uri, body) in requests {
        let (app, start) = (Arc::clone(app), Arc::clone(&start));
        sent.push(tokio::spawn(async move {
            start.wait().await;
            app.send(method, uri, body).await
        }));
    }
    for answer in sent {
        let (status, v) = answer.await.unwrap();
        assert_eq!(status, OK, "{v}");
    }
}

const ROUNDS: usize = 200;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn alerts_added_and_changed_at_once_all_stay() {
    let app = Arc::new(TestApp::new("at-once-alerts"));
    let rule = |n: usize, limit: usize| json!({ "name": format!("Warm {n}"), "when": "above", "signal": "cpu.temp", "limit": limit, "notify": false });
    let before = lock(&app.state.config).alerts.len();
    at_once(&app, (0..4).map(|n| ("POST", "/api/alerts", rule(n, 70))).collect()).await;
    let ids: Vec<String> = lock(&app.state.config).alerts[before..].iter().map(|a| a.id.clone()).collect();
    assert_eq!(ids.len(), 4, "every one added");
    let uris: Vec<&'static str> = ids.iter().map(|id| &*String::leak(format!("/api/alerts/{id}"))).collect();
    for round in 0..ROUNDS {
        // Another limit each round, and always one a PC can reach (150 °C at most).
        let limit = 71 + round % 70;
        at_once(&app, uris.iter().enumerate().map(|(n, uri)| ("PUT", *uri, rule(n, limit))).collect()).await;
        let limits: Vec<f64> = lock(&app.state.config).alerts[before..].iter().map(|a| a.limit).collect();
        assert_eq!(limits, vec![limit as f64; 4], "round {round}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn osd_settings_changed_at_once_all_stay() {
    let app = Arc::new(TestApp::new("at-once-osd"));
    for round in 0..ROUNDS {
        let (on, refresh) = (round % 2 == 0, 250 * (1 + round as u64 % 4));
        at_once(&app, vec![
            ("PUT", "/api/osd", json!({ "fps_signals": on })),
            ("PUT", "/api/osd", json!({ "refresh_ms": refresh })),
            ("PUT", "/api/osd", json!({ "grave_alerts": on })),
            ("PUT", "/api/osd", json!({ "allow": [format!("game{round}.exe")] })),
        ])
        .await;
        let osd = lock(&app.state.config).osd.clone();
        assert_eq!((osd.fps_signals, u64::from(osd.refresh_ms), osd.grave_alerts), (on, refresh, on), "round {round}");
        assert_eq!(osd.allow.len(), 1, "round {round}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn chatmix_and_game_profiles_changed_at_once_all_stay() {
    let app = Arc::new(TestApp::new("at-once-audio"));
    for round in 0..ROUNDS {
        let (on, value) = (round % 2 == 0, (round % 100) as i64 - 50);
        at_once(&app, vec![
            ("PATCH", "/api/audio/chatmix", json!({ "enabled": on })),
            ("PATCH", "/api/audio/chatmix", json!({ "value": value })),
            ("PATCH", "/api/audio/chatmix", json!({ "dial": on })),
            ("PATCH", "/api/audio/chatmix", json!({ "quiet_music": { "level": round % 100 } })),
        ])
        .await;
        at_once(&app, vec![
            ("PATCH", "/api/audio/game-profiles", json!({ "enabled": on })),
            ("PATCH", "/api/audio/game-profiles", json!({ "everything_else": if on { json!({ "chatmix": value }) } else { Value::Null } })),
        ])
        .await;
        let cfg = lock(&app.state.config);
        let (mix, profiles) = (&cfg.audio_apps.chatmix, &cfg.audio_apps.game_profiles);
        assert_eq!((mix.enabled, i64::from(mix.value), mix.dial, usize::from(mix.quiet_music.level)), (on, value, on, round % 100), "round {round}");
        assert_eq!((profiles.enabled, profiles.everything_else.is_some()), (on, on), "round {round}");
    }
}

/// A brightness set while an option is sent to the screen stays.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_screens_brightness_set_while_an_option_is_sent_stays() {
    let app = Arc::new(TestApp::new("at-once-lcd"));
    let dev = FakeLcd::aio("fake:both");
    let h = dev.handle.clone();
    app.state.lcds.adopt_for_test(Box::new(dev), &LcdSettings::default(), &app.state.lcd_env());
    let url = "/api/lcds/fake%3Aboth";
    let deadline = Instant::now() + Duration::from_secs(30);
    while app.get(url).await["status"]["state"] != "running" {
        assert!(Instant::now() < deadline, "never ran");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    h.hold_options();
    let option = {
        let app = Arc::clone(&app);
        tokio::spawn(async move { app.send("PATCH", url, json!({ "options": { "on_stop": "Screen off" } })).await })
    };
    while !h.calls().contains(&Call::Option("on_stop".into(), json!("Screen off"))) {
        assert!(Instant::now() < deadline, "{:?}", h.calls());
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let (status, v) = app.send("PATCH", url, json!({ "brightness": 30 })).await;
    assert_eq!(status, OK, "{v}");
    h.release_options();
    let (status, v) = option.await.unwrap();
    assert_eq!(status, OK, "{v}");
    let saved = lock(&app.state.config).lcd("fake:both");
    assert_eq!((saved.brightness, saved.options["on_stop"].clone()), (Some(30), json!("Screen off")));
}
