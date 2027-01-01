//! The alerts in the service: rounds on a clock the test sets, a fake that
//! records shutdowns, profiles switched while an alert lasts.

use super::*;
use crate::config::{Config, Overrides};
use std::path::PathBuf;

mod language;
mod offered;

struct Rig {
    state: Arc<AppState>,
    dir: PathBuf,
    fake: Arc<power::Fake>,
    t0: Instant,
}

impl Rig {
    fn new(name: &str, demo: bool, rules: Vec<AlertRule>) -> Self {
        let dir = std::env::temp_dir().join(format!("candela-alerts-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut cfg = Config::default();
        cfg.ensure_profiles();
        cfg.profiles.insert("Red".into(), cfg.profiles["Default"].clone());
        cfg.alerts = rules;
        let overrides = Overrides {
            demo,
            no_hid: true,
            ..Default::default()
        };
        let state = AppState::new(cfg, dir.join("config.json"), overrides);
        let fake = Arc::new(power::Fake::default());
        state.alerts.set_power(fake.clone());
        Self {
            state,
            dir,
            fake,
            t0: Instant::now(),
        }
    }

    /// A round `s` seconds into the test, the service up for 10 minutes, with
    /// `test.temp` at `v` (none: no value).
    fn round(&self, s: u64, v: Option<f32>) {
        {
            let mut bus = lock(&self.state.signals);
            match v {
                Some(v) => bus.set("test.temp", v),
                None => bus.remove_prefix("test.temp"),
            }
        }
        let up = Duration::from_secs(600 + s);
        tick_at(&self.state, self.t0 + Duration::from_secs(s), up);
    }

    fn log(&self) -> Vec<&'static str> {
        lock(&self.state.alerts.log).iter().map(|e| e.what).collect()
    }

    /// The sounds played since the last call.
    fn heard(&self) -> Vec<String> {
        std::mem::take(&mut *lock(&self.state.sounds.played)).into_iter().map(|(s, v)| format!("{s} {v}")).collect()
    }

    fn asked(&self) -> Vec<PowerAction> {
        self.fake.asked.lock().unwrap().clone()
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.state.shutdown.store(true, Ordering::SeqCst);
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

pub(super) fn hot_rule(power: PowerAction) -> AlertRule {
    AlertRule {
        id: "a1".into(),
        name: "Loop too warm".into(),
        enabled: true,
        when: Condition::Above,
        signal: "test.temp".into(),
        limit: 45.0,
        for_s: 5.0,
        hysteresis: 2.0,
        channels: Vec::new(),
        notify: true,
        sound: "ariel".into(),
        sound_volume: 70,
        profile: None,
        power,
        countdown_s: 10.0,
    }
}

#[test]
fn a_shutdown_waits_for_its_countdown_and_goes_through_the_power() {
    let rig = Rig::new("shutdown", false, vec![hot_rule(PowerAction::Shutdown)]);
    rig.round(0, Some(46.0));
    rig.round(4, Some(46.0));
    assert!(rig.log().is_empty(), "waiting its 5 s");
    rig.round(5, Some(46.0));
    assert_eq!(rig.log(), ["started", "countdown"]);
    let live = live_view(&rig.state);
    assert_eq!(live["active"][0]["name"], "Loop too warm");
    assert_eq!(live["active"][0]["text"], "test.temp at 46, above 45 for 5 s");
    assert_eq!((live["countdown"]["action"].clone(), live["countdown"]["left_s"].clone()), (json!("shutdown"), json!(10.0)));
    rig.round(14, Some(46.0));
    assert!(rig.asked().is_empty(), "not before the countdown runs out");
    rig.round(15, Some(46.0));
    assert_eq!(rig.asked(), [PowerAction::Shutdown]);
    assert_eq!(rig.log(), ["started", "countdown", "shutdown"]);
    assert!(live_view(&rig.state)["countdown"].is_null());
    // Once per time on.
    rig.round(40, Some(46.0));
    assert_eq!(rig.asked().len(), 1);
}

#[test]
fn a_countdown_can_be_cancelled_and_stops_when_the_alert_ends() {
    let rig = Rig::new("cancel", false, vec![hot_rule(PowerAction::Suspend)]);
    rig.round(0, Some(50.0));
    rig.round(5, Some(50.0));
    assert!(!live_view(&rig.state)["countdown"].is_null());
    assert!(cancel(&rig.state, Canceller::ThisPc));
    assert!(!cancel(&rig.state, Canceller::ThisPc), "nothing left to cancel");
    rig.round(30, Some(50.0));
    assert!(rig.asked().is_empty());
    assert_eq!(rig.log(), ["started", "countdown", "cancelled"]);
    // Ends (below 45 - 2), starts again, and ends before the countdown runs out.
    rig.round(31, Some(42.0));
    rig.round(32, Some(50.0));
    rig.round(37, Some(50.0));
    assert!(!live_view(&rig.state)["countdown"].is_null());
    rig.round(40, Some(42.5));
    assert_eq!(rig.log(), ["started", "countdown", "cancelled", "ended", "started", "countdown", "ended", "stopped"]);
    rig.round(60, Some(42.5));
    assert!(rig.asked().is_empty(), "the PC stays on");
}

#[test]
fn the_demo_mode_only_logs() {
    let rig = Rig::new("demo", true, vec![hot_rule(PowerAction::Shutdown)]);
    rig.round(0, Some(50.0));
    rig.round(5, Some(50.0));
    rig.round(15, Some(50.0));
    assert!(rig.asked().is_empty(), "the fake was never asked");
    let log = lock(&rig.state.alerts.log).back().cloned().unwrap();
    assert_eq!((log.what, log.text.as_str()), ("shutdown", "Shuts the PC down now (demo mode: only logged)"));
}

/// A shutdown closes programs by force, which no write can refuse: while a screen's
/// memory is written it waits for the write, then happens if the alert is still on.
#[test]
fn a_shutdown_waits_while_a_screens_memory_is_written() {
    use crate::lcd::firmware::JobState;
    let rig = Rig::new("flash", false, vec![hot_rule(PowerAction::Shutdown)]);
    rig.state.lcds.firmware.pretend(JobState::Running);
    rig.round(0, Some(50.0));
    rig.round(5, Some(50.0));
    rig.round(15, Some(50.0));
    assert!(rig.asked().is_empty(), "not while the memory is written");
    assert_eq!(rig.log(), ["started", "countdown", "waiting"]);
    let waits = lock(&rig.state.alerts.log).back().cloned().unwrap();
    assert!(waits.text.starts_with("Waits until a screen's memory is written (at most "), "{}", waits.text);
    let history = rig.state.history.queued();
    assert!(history.iter().any(|e| e.what == "waiting" && e.text.starts_with("Loop too warm: Waits until")), "{history:?}");
    rig.round(16, Some(50.0));
    assert!(rig.asked().is_empty());
    // On show at 0 while it waits, wherever a countdown is, so it can be cancelled.
    let countdown = live_view(&rig.state)["countdown"].clone();
    assert_eq!((&countdown["action"], &countdown["left_s"], &countdown["total_s"]), (&json!("shutdown"), &json!(0.0), &json!(10.0)));
    let notice = on_screen(&rig.state).remove(0);
    assert_eq!((notice.countdown.map(|c| c.0), notice.grave), (Some(PowerAction::Shutdown), true));
    rig.state.lcds.firmware.pretend(JobState::Done);
    rig.round(17, Some(50.0));
    assert_eq!(rig.asked(), [PowerAction::Shutdown]);
    assert_eq!(rig.log(), ["started", "countdown", "waiting", "shutdown"]);
    assert!(live_view(&rig.state)["countdown"].is_null());
    rig.round(18, Some(50.0));
    assert_eq!(rig.asked().len(), 1, "once");
}

#[test]
fn a_shutdown_that_waits_for_a_write_stays_off_when_the_alert_ends_or_is_cancelled() {
    use crate::lcd::firmware::JobState;
    let rig = Rig::new("flash-ends", false, vec![hot_rule(PowerAction::Shutdown)]);
    rig.state.lcds.firmware.pretend(JobState::Running);
    rig.round(0, Some(50.0));
    rig.round(5, Some(50.0));
    rig.round(15, Some(50.0));
    rig.round(16, Some(40.0));
    rig.state.lcds.firmware.pretend(JobState::Done);
    rig.round(17, Some(40.0));
    assert!(rig.asked().is_empty(), "the alert ended meanwhile");
    assert_eq!(rig.log(), ["started", "countdown", "waiting", "ended", "stopped"]);
    // Cancelled while it waits.
    rig.state.lcds.firmware.pretend(JobState::Running);
    rig.round(20, Some(50.0));
    rig.round(25, Some(50.0));
    rig.round(35, Some(50.0));
    assert_eq!(rig.log().last(), Some(&"waiting"));
    assert!(!live_view(&rig.state)["countdown"].is_null());
    assert!(cancel(&rig.state, Canceller::ThisPc));
    assert!(live_view(&rig.state)["countdown"].is_null());
    rig.state.lcds.firmware.pretend(JobState::Done);
    rig.round(36, Some(50.0));
    assert!(rig.asked().is_empty());
    assert_eq!(rig.log().last(), Some(&"cancelled"));
}

/// A write that never ends doesn't keep the PC on for good: after the longest wait
/// for it (as the service's own stop) the shutdown happens.
#[test]
fn a_shutdown_waits_for_a_write_at_most_as_long_as_the_service_would() {
    use crate::lcd::firmware::JobState;
    let rig = Rig::new("flash-hangs", false, vec![hot_rule(PowerAction::Shutdown)]);
    rig.state.lcds.firmware.pretend(JobState::Running);
    rig.round(0, Some(50.0));
    rig.round(5, Some(50.0));
    rig.round(15, Some(50.0));
    let waited = crate::lcd::FLASH_WAIT.as_secs();
    rig.round(15 + waited - 1, Some(50.0));
    assert!(rig.asked().is_empty());
    rig.round(15 + waited, Some(50.0));
    assert_eq!(rig.asked(), [PowerAction::Shutdown]);
}

/// A PC still on two minutes after the order says so, once, with what the system
/// answered.
#[test]
fn a_pc_still_on_after_the_order_to_shut_down_says_so_once() {
    let rig = Rig::new("still-on", false, vec![hot_rule(PowerAction::Shutdown)]);
    rig.round(0, Some(50.0));
    rig.round(5, Some(50.0));
    rig.round(15, Some(50.0));
    assert_eq!(rig.asked(), [PowerAction::Shutdown]);
    rig.round(134, Some(50.0));
    assert_eq!(rig.log().last(), Some(&"shutdown"), "not yet");
    rig.round(135, Some(50.0));
    assert_eq!(rig.log().last(), Some(&"still_on"));
    let said = lock(&rig.state.alerts.log).back().cloned().unwrap();
    assert_eq!(said.text, "The PC is still on 2 min after the order to shut down, which was accepted");
    rig.round(400, Some(50.0));
    assert_eq!(rig.log().iter().filter(|w| **w == "still_on").count(), 1, "not again and again");
    // Refused: Windows' own words.
    let rig = Rig::new("refused", false, vec![hot_rule(PowerAction::Shutdown)]);
    *rig.fake.refusal.lock().unwrap() = Some("Windows refused to shut down: Access is denied.".into());
    rig.round(0, Some(50.0));
    rig.round(5, Some(50.0));
    rig.round(15, Some(50.0));
    rig.round(135, Some(50.0));
    assert_eq!(rig.log(), ["started", "countdown", "shutdown", "failed", "still_on"]);
    let said = lock(&rig.state.alerts.log).back().cloned().unwrap();
    assert_eq!(said.text, "The PC is still on 2 min after the order to shut down: Windows refused to shut down: Access is denied.");
    // The demo mode gives no order, so nothing is still on.
    let rig = Rig::new("still-demo", true, vec![hot_rule(PowerAction::Shutdown)]);
    rig.round(0, Some(50.0));
    rig.round(5, Some(50.0));
    rig.round(15, Some(50.0));
    rig.round(200, Some(50.0));
    assert_eq!(rig.log(), ["started", "countdown", "shutdown"]);
}

#[test]
fn a_missing_value_neither_starts_nor_ends_an_alert() {
    let rig = Rig::new("missing", false, vec![hot_rule(PowerAction::None)]);
    rig.round(0, Some(50.0));
    rig.round(3, None);
    rig.round(5, Some(50.0));
    assert!(rig.log().is_empty(), "the wait started again");
    rig.round(10, Some(50.0));
    assert_eq!(rig.log(), ["started"]);
    rig.round(11, None);
    rig.round(20, None);
    assert_eq!(live_view(&rig.state)["active"].as_array().unwrap().len(), 1);
    rig.round(21, Some(40.0));
    assert_eq!(rig.log(), ["started", "ended"]);
    let ended = lock(&rig.state.alerts.log).back().cloned().unwrap();
    assert_eq!(ended.text, "test.temp back at 40");
}

#[test]
fn an_alert_switches_the_profile_while_it_lasts() {
    let mut rule = hot_rule(PowerAction::None);
    rule.profile = Some("Red".into());
    let rig = Rig::new("profile", false, vec![rule]);
    rig.round(0, Some(50.0));
    rig.round(5, Some(50.0));
    assert_eq!(rig.state.active_profile(), "Red");
    let view = rig.state.profile_view(true);
    assert_eq!((view["auto"]["alert"].clone(), view["auto"]["profile"].clone()), (json!("Loop too warm"), json!("Red")));
    assert_eq!(view["selected"], "Default");
    // The auto-profile thread's own check keeps it.
    crate::profiles::check(&rig.state, |_| false, &mut None);
    assert_eq!(rig.state.active_profile(), "Red");
    rig.round(6, Some(40.0));
    assert_eq!(rig.state.active_profile(), "Default");
    assert!(rig.state.profile_view(true)["auto"].is_null());
    // The history keeps the alert and the switches as events.
    let events: Vec<(String, String, String)> = rig
        .state
        .history
        .queued()
        .into_iter()
        .map(|e| (serde_json::to_value(e.kind).unwrap().as_str().unwrap().to_string(), e.what, e.text))
        .collect();
    let has = |kind: &str, what: &str, text: &str| events.iter().any(|e| e.0 == kind && e.1 == what && e.2.starts_with(text));
    assert!(has("alert", "raised", "Loop too warm: "), "{events:?}");
    assert!(has("profile", "switched", "Profile Red: an alert is on"), "{events:?}");
    assert!(has("alert", "cleared", "Loop too warm ended: "), "{events:?}");
    assert!(has("profile", "switched", "Profile Default: back to the selected profile"), "{events:?}");
}

#[test]
fn rules_are_checked_before_they_are_saved() {
    let ok = hot_rule(PowerAction::Shutdown);
    let profiles = |p: &str| p == "Default";
    assert_eq!(check_all(std::slice::from_ref(&ok), profiles), Ok(()));
    let mut quick = ok.clone();
    quick.for_s = 2.0;
    assert!(check_all(&[quick.clone()], profiles).unwrap_err().contains("at least 5 seconds"));
    quick.power = PowerAction::None;
    assert_eq!(check_all(&[quick], profiles), Ok(()), "a notification may be quick");
    let mut short = ok.clone();
    short.countdown_s = 5.0;
    assert!(check_all(&[short], profiles).is_err());
    let mut unknown = ok.clone();
    unknown.profile = Some("Nope".into());
    assert!(check_all(&[unknown], profiles).unwrap_err().contains("no profile"));
    let mut blind = ok.clone();
    blind.signal = " ".into();
    assert!(check_all(&[blind], profiles).is_err());
    let mut twin = ok.clone();
    twin.name = "Other".into();
    assert!(check_all(&[ok.clone(), twin], profiles).unwrap_err().contains("taken"));
    let mut stalled = ok.clone();
    stalled.when = Condition::Stalled;
    stalled.signal.clear();
    assert_eq!(check_all(&[stalled.clone()], profiles), Ok(()));
    for when in [Condition::NoControl, Condition::Slower] {
        stalled.when = when;
        assert_eq!(check_all(&[stalled.clone()], profiles), Ok(()));
    }
    stalled.channels = vec![ChannelRef { device: "hub".into(), channel: String::new() }];
    assert!(check_all(&[stalled], profiles).is_err());
    assert_eq!(next_id(&default_rules()), "a5");
    assert_eq!(next_id(&[]), "a1");
}

/// The WireView's own faults alert, and end with the fault.
#[test]
fn a_wireview_fault_alerts() {
    let rig = Rig::new("wireview", false, default_rules());
    rig.round(0, None);
    assert!(rig.log().is_empty(), "no WireView");
    lock(&rig.state.signals).set("wireview.fault", 1.0);
    rig.round(1, None);
    assert_eq!(rig.log(), ["started"]);
    let text = || live_view(&rig.state)["active"][0]["text"].clone();
    assert_eq!(text(), "a fault at the graphics card's power connector. Close the game, shut the PC down and check that the power plug sits fully home.");
    // Which one, as its reading has it (bits 2 and 5).
    let id = "wireview/1/fault_status".to_string();
    let reading = candela_core::SensorReading::new(id.clone(), "WireView", candela_core::SensorKind::Other, "Active faults", 36.0);
    lock(&rig.state.sensors).entries.insert(id, (crate::state::SensorEntry::new(reading), 0));
    rig.round(2, None);
    assert_eq!(text(), "over-current, current imbalance at the graphics card's power connector. Close the game, shut the PC down and check that the power plug sits fully home.");
    lock(&rig.state.signals).set("wireview.fault", 0.0);
    rig.round(3, None);
    assert_eq!(rig.log(), ["started", "ended"]);
}

/// An alert that ended stays in the live view for a while, for the tray app's next
/// look; on again meanwhile, it is there twice.
#[test]
fn an_alert_that_ended_shows_for_a_while() {
    let rig = Rig::new("ended", false, vec![hot_rule(PowerAction::None)]);
    let seen = |list: &str| {
        let live = live_view(&rig.state);
        let list = live[list].as_array().unwrap().clone();
        list.iter().map(|a| (a["since_s"].as_u64().unwrap(), a["ended_s"].as_u64())).collect::<Vec<_>>()
    };
    rig.round(0, Some(50.0));
    rig.round(5, Some(50.0));
    assert_eq!((seen("active"), seen("ended")), (vec![(0, None)], vec![]));
    rig.round(8, Some(40.0));
    assert_eq!((seen("active"), seen("ended")), (vec![], vec![(3, Some(0))]));
    let live = live_view(&rig.state);
    assert_eq!((live["ended"][0]["name"].clone(), live["ended"][0]["notify"].clone()), (json!("Loop too warm"), json!(true)));
    assert_eq!(live["ended"][0]["text"], "test.temp at 50, above 45 for 5 s", "as it was while on");
    rig.round(20, Some(50.0));
    rig.round(25, Some(50.0));
    assert_eq!((seen("active"), seen("ended")), (vec![(0, None)], vec![(20, Some(17))]));
    rig.round(37, Some(50.0));
    assert_eq!(seen("ended"), [(32, Some(29))]);
    rig.round(38, Some(50.0));
    assert_eq!((seen("active"), seen("ended")), (vec![(13, None)], vec![]));
}

/// Once each time it comes on, not each time a value goes up and down around its
/// limit; and with the sound its rule names, which the tray app is told of.
#[test]
fn an_alert_is_heard_once_each_time_it_comes_on() {
    let rig = Rig::new("heard", false, vec![hot_rule(PowerAction::None)]);
    let on = |s: u64| {
        rig.round(s, Some(50.0));
        rig.round(s + 5, Some(50.0));
    };
    on(0);
    assert_eq!(rig.heard(), ["ariel 70"]);
    let live = |what: &str| live_view(&rig.state)["active"][0][what].clone();
    assert_eq!((live("sound"), live("edits")), (json!("ariel"), json!(0)));
    // Off and on again within two minutes: the same trouble going on.
    rig.round(10, Some(40.0));
    on(20);
    rig.round(30, Some(40.0));
    on(145);
    assert_eq!((rig.log(), rig.heard()), (vec!["started", "ended", "started", "ended", "started"], vec![]));
    // Two minutes after it ended last: news.
    rig.round(160, Some(40.0));
    on(276);
    assert_eq!(rig.heard(), ["ariel 70"]);
    // Its rule changed while it is on: whoever tries another sound hears it, and the
    // tray app is told that this is news.
    assert_eq!(live("edits"), 0);
    lock(&rig.state.config).alerts[0].sound = "io".into();
    on(290);
    assert_eq!((rig.heard(), live("edits")), (vec!["io 70".to_string()], json!(1)));
}

/// On Linux the desktop shows the notification, once each time the alert is news as
/// its sound is, and a countdown in one that stays until it is closed.
#[cfg(target_os = "linux")]
#[test]
fn on_linux_an_alert_and_its_countdown_reach_the_desktop() {
    let quiet = AlertRule { id: "a2".into(), notify: false, ..hot_rule(PowerAction::None) };
    let rig = Rig::new("desktop", false, vec![hot_rule(PowerAction::Shutdown), quiet]);
    let notified = || std::mem::take(&mut *lock(&rig.state.alerts.notified));
    rig.round(0, Some(50.0));
    rig.round(5, Some(50.0));
    assert_eq!(notified(), [
        "Loop too warm: test.temp at 50, above 45 for 5 s",
        "Loop too warm: Shuts the PC down in 10 s unless cancelled (stays)",
    ]);
    // Off and on again within two minutes: no new notification, but a new countdown.
    assert!(cancel(&rig.state, Canceller::ThisPc));
    rig.round(10, Some(40.0));
    rig.round(20, Some(50.0));
    rig.round(25, Some(50.0));
    assert_eq!(notified(), ["Loop too warm: Shuts the PC down in 10 s unless cancelled (stays)"]);
}

#[test]
fn quiet_alerts_and_windows_sound_arent_played_by_candela() {
    let quiet = AlertRule { notify: false, ..hot_rule(PowerAction::None) };
    let with = |id: &str, sound: &str| AlertRule { id: id.into(), sound: sound.into(), ..hot_rule(PowerAction::None) };
    let rig = Rig::new("quiet", false, vec![quiet, with("a2", "windows"), with("a3", "none")]);
    rig.round(0, Some(50.0));
    rig.round(5, Some(50.0));
    assert_eq!((rig.log().len(), rig.heard()), (3, vec![]));
    // The default alerts sound as Windows' notifications do.
    assert!(default_rules().iter().all(|r| r.sound == "windows" && r.sound_volume == 80));
}

/// A controller named `name` with one channel, called `label`, at a fixed speed.
/// Returns its log, which can make it fail.
fn controller(rig: &Rig, id: &str, name: &str, label: &str) -> crate::devices::testing::SharedLog {
    use crate::fans::{FanConfig, FanMode};
    let (dev, log) = crate::devices::testing::Flaky::new(id);
    rig.state.devices.adopt(Box::new(dev), &Default::default());
    let mut cfg = lock(&rig.state.config);
    let fan = FanConfig {
        mode: FanMode::Fixed,
        label: Some(label.into()),
        ..Default::default()
    };
    cfg.fans.entry(id.into()).or_default().insert("pump".into(), fan);
    cfg.devices.entry(id.into()).or_default().name = Some(name.into());
    log
}

/// A hub that is gone alerts by the names the user gave its channels and itself.
#[test]
fn a_fan_controller_that_went_away_alerts() {
    let mut rule = no_control_rule("a1");
    rule.for_s = 0.0;
    let rig = Rig::new("no-control", false, vec![rule]);
    let log = controller(&rig, "test:hub", "Hub", "Top");
    let round = |s| {
        crate::fans::tick(&rig.state);
        rig.round(s, None);
    };
    round(0);
    assert!(rig.log().is_empty());
    log.lock().unwrap().fail_fans = Some(|| candela_core::DeviceError::Timeout);
    round(1);
    let live = live_view(&rig.state);
    assert_eq!(live["active"][0]["when"], "no_control");
    assert_eq!(live["active"][0]["text"], "can't control Top (Hub): timed out waiting for the device. Press “Reconnect” on the device’s page.");
    log.lock().unwrap().fail_fans = None;
    round(2);
    assert_eq!(rig.log(), ["started", "ended"]);
    rig.state.devices.stop_all();
}

/// The pump's controller goes while a hub is gone already: said too, with the time
/// for the tray app's notification.
#[test]
fn a_second_controller_that_went_away_alerts_too() {
    let mut rule = no_control_rule("a1");
    (rule.for_s, rule.sound) = (0.0, "tethys".into());
    let rig = Rig::new("no-control-two", false, vec![rule]);
    let hub = controller(&rig, "test:hub", "Hub", "Top");
    let aio = controller(&rig, "test:aio", "AIO", "Pump");
    let round = |s| {
        crate::fans::tick(&rig.state);
        rig.round(s, None);
        live_view(&rig.state)["active"].as_array().unwrap().first().cloned().unwrap_or_default()
    };
    round(0);
    hub.lock().unwrap().fail_fans = Some(|| candela_core::DeviceError::Timeout);
    assert_eq!(round(1)["joined_s"], Value::Null);
    aio.lock().unwrap().fail_fans = Some(|| candela_core::DeviceError::Disconnected);
    round(30);
    let on = round(34);
    assert_eq!((&on["since_s"], &on["joined_s"]), (&json!(33), &json!(4)));
    let text = on["text"].as_str().unwrap();
    assert!(text.contains("Top (Hub)") && text.contains("Pump (AIO)"), "{text}");
    assert_eq!(rig.log(), ["started", "started"]);
    assert_eq!(rig.heard(), ["tethys 80", "tethys 80"], "heard again");
    rig.state.devices.stop_all();
}

#[test]
fn a_device_with_several_fans_out_of_control_is_named_once() {
    let fault = |device: &str, name: &str, why: &str| engine::Fault {
        device: device.into(),
        channel: name.to_lowercase(),
        name: name.into(),
        device_name: device.to_uppercase(),
        why: why.into(),
    };
    let faults = [
        fault("hub", "Front", "device disconnected"),
        fault("aio", "Pump", "I/O error: pipe"),
        fault("hub", "Rear", "device disconnected"),
        fault("aio", "Fans", "device disconnected"),
    ];
    assert_eq!(
        faults_text(Lang::En, &faults),
        "Front, Rear (HUB): device disconnected; Pump (AIO): I/O error: pipe; Fans (AIO): device disconnected"
    );
}

/// A file with rules of its own gets each alert that joined the default ones since
/// once: deleted, it stays away.
#[test]
fn files_with_alerts_get_the_new_default_alerts_once() {
    let load = |file: serde_json::Value| {
        let dir = std::env::temp_dir().join(format!("candela-alerts-migrate-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.json");
        std::fs::write(&path, file.to_string()).unwrap();
        let cfg = Config::load(&path).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        cfg.alerts
    };
    let hot = serde_json::to_value(hot_rule(PowerAction::None)).unwrap();
    let names = |version: u32| {
        let alerts = load(json!({ "version": version, "alerts": [hot] }));
        alerts.iter().map(|a| format!("{} {}", a.id, a.name)).collect::<Vec<_>>()
    };
    assert_eq!(names(2), ["a1 Loop too warm", "a2 WireView fault", "a3 Fan control lost"]);
    assert_eq!(names(3), ["a1 Loop too warm", "a2 Fan control lost"]);
    assert_eq!(names(4), ["a1 Loop too warm"]);
    // Without rules of its own: the default ones, each once.
    assert_eq!(load(json!({ "version": 2 })), default_rules());
}

#[test]
fn files_without_alerts_get_notifications_only() {
    let cfg: Config = serde_json::from_str("{}").unwrap();
    assert_eq!(cfg.alerts.len(), 4);
    assert!(cfg.alerts.iter().all(|r| r.enabled && r.notify && r.power == PowerAction::None));
    assert_eq!(check_all(&cfg.alerts, |_| false), Ok(()));
    // A list emptied by the user stays empty.
    let cfg: Config = serde_json::from_str(r#"{"alerts": []}"#).unwrap();
    assert!(cfg.alerts.is_empty());
    let back: Config = serde_json::from_str(&serde_json::to_string(&cfg).unwrap()).unwrap();
    assert!(back.alerts.is_empty());
    // A rule with only what it needs.
    let r: AlertRule = serde_json::from_value(json!({
        "name": "Hot", "when": "above", "signal": "cpu.temp", "limit": 90
    }))
    .unwrap();
    assert_eq!((r.for_s, r.hysteresis, r.countdown_s, r.notify, r.power), (10.0, 2.0, 60.0, true, PowerAction::None));
    assert_eq!((r.sound.as_str(), r.sound_volume), ("windows", 80), "as before there was a choice");
    // A sound this version doesn't know (a later one's) takes nothing from the rule.
    let odd = AlertRule { sound: "theremin".into(), sound_volume: 0, ..r };
    assert_eq!(odd.check(), Ok(()));
}

#[test]
fn hardware_readings_are_guarded_even_with_nothing_connected() {
    // No screen and no GPU here: the names they would report are refused all the
    // same while a "critical temperature" rule may shut the PC down.
    let critical = AlertRule {
        when: Condition::Critical,
        signal: String::new(),
        ..hot_rule(PowerAction::Shutdown)
    };
    let rig = Rig::new("guard", false, vec![critical.clone()]);
    for name in ["aio.coolant_temp", "aio.pump_rpm", "gpu.hotspot", "gpu.vram_temp", "cpu.temp", "sensor:calc/x"] {
        assert!(check_push(&rig.state, false, [name]).is_err(), "{name}");
        assert_eq!(check_push(&rig.state, true, [name]), Ok(()), "{name}");
    }
    assert_eq!(check_push(&rig.state, false, ["mine", "game.fps"]), Ok(()));
}

#[test]
fn other_computers_never_set_hardware_readings() {
    // No alert turns the PC off: the fans still follow these, so they stay this PC's.
    let rig = Rig::new("guard-off", false, vec![hot_rule(PowerAction::None)]);
    for name in ["cpu.temp", "gpu.hotspot", "gpu.fan", "aio.coolant_temp", "aio.pump_rpm", "sensor:hwmon/k10temp/temp1"] {
        assert!(check_push(&rig.state, false, [name]).is_err(), "{name}");
        assert_eq!(check_push(&rig.state, true, [name]), Ok(()), "{name}");
    }
    assert!(check_push(&rig.state, false, ["mine", "cpu.temp"]).is_err());
    // Values under names of their own, which a curve may follow.
    assert_eq!(check_push(&rig.state, false, ["mine", "game.fps", "room.temp"]), Ok(()));
}

fn critical(power: PowerAction) -> AlertRule {
    AlertRule { when: Condition::Critical, signal: String::new(), ..hot_rule(power) }
}

/// "A part gets critically hot" judges the temperatures itself: with no fan managed,
/// with the fan safety switched off. A temperature that vanishes while too hot keeps
/// it on.
#[test]
fn a_critical_temperature_alerts_without_fans_and_with_the_safety_off() {
    let rig = Rig::new("critical-alone", false, vec![AlertRule { for_s: 0.0, ..critical(PowerAction::None) }]);
    lock(&rig.state.config).fan_safety.enabled = false;
    let gpu = |v: Option<f32>| {
        let mut bus = lock(&rig.state.signals);
        match v {
            Some(v) => bus.set("gpu.temp", v),
            None => bus.remove_prefix("gpu.temp"),
        }
    };
    gpu(Some(85.0));
    rig.round(0, None);
    assert!(rig.log().is_empty());
    gpu(Some(91.0));
    rig.round(1, None);
    assert_eq!(rig.log(), ["started"]);
    let live = live_view(&rig.state);
    let text = live["active"][0]["text"].as_str().unwrap().replace('\u{a0}', " ");
    assert_eq!(text, "too hot (GPU 91 °C). Close what loads the PC. If it stays hot, shut it down.");
    assert_eq!(live["active"][0]["full_speed"], false);
    gpu(None);
    rig.round(2, None);
    assert_eq!(rig.log(), ["started"], "gone while too hot");
    gpu(Some(84.0));
    rig.round(3, None);
    assert_eq!(rig.log(), ["started", "ended"]);
    assert_eq!(lock(&rig.state.alerts.log)[1].text, "cooled down", "no fans were at full speed");
}

/// A processor holding itself at its limit under full load notifies, saying that may
/// be normal, but never shuts the PC down; the graphics card does once it joins.
#[test]
fn the_processor_alone_notifies_but_never_shuts_down() {
    let rig = Rig::new("critical-cpu", false, vec![critical(PowerAction::Shutdown)]);
    let set = |name: &str, v: f32| lock(&rig.state.signals).set(name, v);
    for s in 0..=70 {
        set("cpu.temp", [94.6, 94.9, 95.1, 94.4, 94.8][s as usize % 5]);
        rig.round(s, None);
    }
    assert_eq!(rig.log(), ["started"]);
    let text = live_view(&rig.state)["active"][0]["text"].as_str().unwrap().replace('\u{a0}', " ");
    assert_eq!(text, "too hot (CPU 95.1 °C). Some processors run this hot at full load. Otherwise, check the cooler and the pump.");
    set("gpu.temp", 90.5);
    rig.round(71, None);
    assert_eq!(rig.log(), ["started", "countdown"]);
    rig.round(81, None);
    assert_eq!(rig.asked(), [PowerAction::Shutdown]);
}

/// The tray app is started for an alert that notifies or a countdown; not for one
/// that only switches a profile or plays a sound.
#[test]
fn the_tray_app_is_wanted_for_a_notification_or_a_countdown() {
    use engine::{Event, Seen};
    let started = |notify| Event::Started { rule: AlertRule { notify, ..hot_rule(PowerAction::None) }, seen: Seen::Missing };
    assert!(wants_app(&[started(true)]));
    assert!(!wants_app(&[started(false)]));
    let countdown = Event::Countdown { rule: AlertRule { notify: false, ..hot_rule(PowerAction::Shutdown) }, seconds: 60.0 };
    assert!(wants_app(&[started(false), countdown]));
    assert!(!wants_app(&[Event::Ended { rule: hot_rule(PowerAction::None), last: None, changed: false }]));
}

/// A game's rule that keeps Candela off PawnIO stops the CPU temperature on purpose: an
/// own "no value" alert stays quiet then, and for the grace time after, so it never
/// shuts the PC down in the game.
#[test]
fn a_cpu_temperature_a_games_rule_pauses_isnt_lost() {
    let lost = AlertRule { when: Condition::Lost, signal: "cpu.temp".into(), ..hot_rule(PowerAction::Shutdown) };
    let rig = Rig::new("kernel-paused", false, vec![lost]);
    rig.state.fans.set_game_cpu(true);
    for s in [0, 10, 30] {
        rig.round(s, None);
    }
    assert!(rig.log().is_empty(), "paused on purpose");
    rig.state.fans.set_game_cpu(false);
    rig.round(31, None);
    rig.round(40, None);
    assert!(rig.log().is_empty(), "the grace time after the pause");
    rig.round(62, None);
    rig.round(67, None);
    assert_eq!(rig.log()[0], "started", "lost for real after it");
}

/// A pump its cooler reports failing is a stopped pump, once, also where it is no
/// fan channel.
#[test]
fn a_pump_fault_counts_as_a_stopped_pump() {
    let key = |d: &str, c: &str| (d.to_string(), c.to_string());
    let mut stalled = vec![key("hub", "fan1"), key("kraken", "pump")];
    let failing = [("kraken".to_string(), Some("pump".to_string())), ("h150i".to_string(), None), ("x".to_string(), Some("p".to_string()))];
    let apart = with_failing_pumps(&mut stalled, &failing);
    assert_eq!(stalled, [key("hub", "fan1"), key("kraken", "pump"), key("x", "p")]);
    assert_eq!(apart, [key("h150i", "pump")]);
}

/// A device that warns of danger is said by its name with its driver's sentence.
#[test]
fn the_danger_alert_names_the_device() {
    use engine::{Danger, Seen};
    let rig = Rig::new("danger-text", false, Vec::new());
    let rule = AlertRule { when: Condition::Danger, signal: String::new(), ..hot_rule(PowerAction::None) };
    let d = |name: &str, text: &str| Danger { device: name.into(), device_name: name.into(), text: text.into() };
    let seen = Seen::Dangers(vec![d("MPG A1000GS", "12V-2x6 connector 1: one pin carries more than its limit."), d("MAG CoreLiquid", "The liquid is hot.")]);
    assert_eq!(
        started_text(&rig.state, Lang::En, &rule, &seen),
        "MPG A1000GS: 12V-2x6 connector 1: one pin carries more than its limit.; MAG CoreLiquid: The liquid is hot."
    );
    assert!(grave(&rule));
    assert_eq!(ended_text(&rig.state, Lang::De, &rule, None), "kein Gerät warnt mehr vor Gefahr");
}

/// Candela's own alerts say what to do now, after what happened, unless both don't fit
/// a notification: then what to do comes first. The user's own on a reading don't.
#[test]
fn safety_alerts_say_what_to_do_now() {
    use engine::Seen;
    let rig = Rig::new("advice", false, Vec::new());
    let said = |lang, rule: &AlertRule, seen: &Seen| advised_text(&rig.state, lang, rule, seen).replace('\u{a0}', " ");
    let stalled = AlertRule { when: Condition::Stalled, signal: String::new(), ..hot_rule(PowerAction::None) };
    let one = Seen::Channels(vec!["Pump (Galahad II LCD)".into()]);
    assert_eq!(
        said(Lang::En, &stalled, &one),
        "Pump (Galahad II LCD) stopped. Check its plug and that nothing blocks it. If it is the pump, shut the PC down."
    );
    assert_eq!(said(Lang::De, &stalled, &one), "steht still: Pump (Galahad II LCD). Prüfe den Stecker und ob etwas im Weg ist. Ist es die Pumpe, fahre den PC herunter.");
    let many = Seen::Channels((1..=12).map(|n| format!("Front fan {n} (Lian Li UNI HUB SL-INF)")).collect());
    for lang in Lang::ALL {
        let text = said(lang, &stalled, &many);
        assert!(text.starts_with(lang.of_text(&words::DO_STOPPED)), "{text}");
    }
    let pin = AlertRule { signal: super::offered::PIN_MAX.into(), limit: 9.2, ..hot_rule(PowerAction::None) };
    assert!(said(Lang::Fr, &pin, &Seen::Value(10.4)).ends_with(". Fermez le jeu, éteignez le PC et vérifiez que le connecteur d’alimentation est enfoncé à fond."));
    let lost = AlertRule { when: Condition::NoControl, signal: String::new(), ..hot_rule(PowerAction::None) };
    assert!(said(Lang::Es, &lost, &Seen::Faults(Vec::new())).ends_with(". Pulsa “Reconectar” en la página del dispositivo."));
    // The user's own, on a reading: only what happened.
    assert_eq!(said(Lang::En, &hot_rule(PowerAction::None), &Seen::Value(46.0)), "test.temp at 46, above 45 for 5 s");
}

#[test]
fn what_alerts_reported_is_shown_again_after_a_restart() {
    let rig = Rig::new("restored", true, vec![hot_rule(PowerAction::None)]);
    let history = rig.dir.join("history");
    assert!(rig.state.history.open(&history, &crate::history::HistorySettings::default()));
    let event = |what: &str, text: &str| rig.state.history.event(crate::history::EventKind::Alert, what, text, Some("a1"));
    event("raised", "Loop too warm: test.temp is 61 °C");
    event("shutdown", "Loop too warm: Shutting down now");
    event("profile", "not one of the log's");
    rig.state.history.write_now();
    // The service starts again: its log is empty until the history is read.
    assert!(lock(&rig.state.alerts.log).is_empty());
    // A round of the service reads it (and doesn't hang on a lock of its own).
    let (done, finished) = std::sync::mpsc::channel();
    let state = Arc::clone(&rig.state);
    std::thread::spawn(move || {
        tick(&state);
        let _ = done.send(());
    });
    finished.recv_timeout(Duration::from_secs(20)).expect("a round ends");
    let log: Vec<(String, &str, String)> =
        lock(&rig.state.alerts.log).iter().take(2).map(|e| (e.name.clone(), e.what, e.text.clone())).collect();
    assert_eq!(
        log,
        [
            ("Loop too warm".to_string(), "started", "test.temp is 61 °C".to_string()),
            ("Loop too warm".to_string(), "shutdown", "Shutting down now".to_string()),
        ]
    );
    let before = lock(&rig.state.alerts.log).len();
    restore_log(&rig.state, Lang::En);
    assert_eq!(lock(&rig.state.alerts.log).len(), before, "once");
}

#[test]
fn a_forgotten_controller_is_no_fan_fault_any_more() {
    let rig = Rig::new("forgotten", true, Vec::new());
    lock(&rig.state.config).fans.entry("test:gone".into()).or_default().insert(
        "port1".into(),
        crate::fans::FanConfig { mode: crate::fans::FanMode::Fixed, duty: Some(40.0), ..Default::default() },
    );
    let faults = || {
        let missing = crate::fans::missing(&lock(&rig.state.config), &rig.state.devices.snapshot());
        fan_faults_with(&rig.state, missing).into_iter().map(|f| (f.device, f.channel)).collect::<Vec<_>>()
    };
    assert_eq!(faults(), [("test:gone".to_string(), "port1".to_string())]);
    crate::fans::forget_missing(&rig.state, "test:gone").unwrap();
    assert_eq!(faults(), []);
}
