//! A channel that follows several curves: which of them counts, what goes when one of
//! them goes, and what a profile makes of it.

use super::*;

/// A rig with the shared curves c1 (`cpu.temp`) and c2 (`gpu.temp`): 20 % at 30 °C to
/// 100 % at 70 °C, at once.
fn two_curves(name: &str) -> (Rig, Log) {
    let rig = Rig::new(name);
    let (rec, log) = Recorder::new("test:rec");
    rig.adopt(rec);
    for sensor in ["cpu.temp", "gpu.temp"] {
        let body = json!({
            "name": sensor, "sensors": [sensor], "points": [[30, 20], [70, 100]],
            "smooth": false, "response_s": 0, "hysteresis": 0,
        });
        create_curve(&rig.state, body.as_object().unwrap()).unwrap();
    }
    (rig, log)
}

fn temps(rig: &Rig, cpu: f32, gpu: f32) {
    let mut bus = lock(&rig.state.signals);
    bus.set("cpu.temp", cpu);
    bus.set("gpu.temp", gpu);
}

/// Follows c1 and c2, with 50 % for a lost sensor.
fn both() -> FanConfig {
    FanConfig {
        mode: FanMode::Curve,
        curve: Some("c1".into()),
        curves: Some(vec!["c2".into()]),
        fallback_duty: Some(50.0),
        ..Default::default()
    }
}

fn followed(rig: &Rig) -> Vec<String> {
    let cfg = lock(&rig.state.config);
    cfg.fans["test:rec"]["fans"].followed().cloned().collect()
}

#[test]
fn a_fan_on_two_curves_runs_at_the_higher_one() {
    let (rig, log) = two_curves("several");
    rig.set("test:rec", "fans", both());
    temps(&rig, 40.0, 55.0);
    tick(&rig.state);
    assert_eq!(taken(&log), [set("fans", FanSet::Duty(70.0))]);
    let st = rig.status("test:rec", "fans");
    assert_eq!((st.state, st.temp, st.error), (FanState::Ok, Some(55.0), None));
    assert_eq!(st.curves.iter().map(|c| (c.curve.as_deref(), c.duty)).collect::<Vec<_>>(), [(Some("c1"), 40.0), (Some("c2"), 70.0)]);
    temps(&rig, 60.0, 55.0);
    tick(&rig.state);
    assert_eq!(taken(&log), [set("fans", FanSet::Duty(80.0))]);
    // The graphics card's temperature is gone: its curve asks for 50 %, the
    // processor's for more. It is said, and too hot counts for both.
    lock(&rig.state.signals).remove_prefix("gpu.");
    lock(&rig.state.fans.controllers).clear();
    tick(&rig.state);
    assert_eq!(taken(&log), [set("fans", FanSet::Duty(80.0))]);
    let st = rig.status("test:rec", "fans");
    assert_eq!(st.state, FanState::Degraded);
    assert!(st.error.unwrap().contains("no value from GPU"), "says which");
    // The processor cooler than that (44 % there): the fallback speed leads, once the
    // graphics card's curve counts as lost.
    waited(&rig.state);
    lock(&rig.state.signals).set("cpu.temp", 42.0);
    tick(&rig.state);
    assert_eq!(taken(&log), [set("fans", FanSet::Duty(50.0))]);
    let st = rig.status("test:rec", "fans");
    assert_eq!((st.state, st.temp), (FanState::Fallback, None));
}

/// A coolant only the second curve follows trips the override as well.
#[test]
fn the_override_judges_what_every_curve_follows() {
    let (rig, _log) = two_curves("several-critical");
    update_curve(&rig.state, "c2", json!({ "sensors": ["aio.coolant_temp"] }).as_object().unwrap()).unwrap();
    rig.set("test:rec", "fans", both());
    lock(&rig.state.signals).set("cpu.temp", 40.0);
    lock(&rig.state.signals).set("aio.coolant_temp", 58.0);
    tick(&rig.state);
    assert_eq!(rig.status("test:rec", "fans").state, FanState::Ok);
    lock(&rig.state.signals).set("aio.coolant_temp", 62.0);
    tick(&rig.state);
    assert_eq!(rig.status("test:rec", "fans").state, FanState::Critical);
}

#[test]
fn a_curve_taken_away_leaves_the_others() {
    let (rig, log) = two_curves("several-unfollow");
    rig.set("test:rec", "fans", both());
    temps(&rig, 40.0, 55.0);
    tick(&rig.state);
    taken(&log);
    let fans = json!([{ "device": "test:rec", "channel": "fans" }]);
    // Listed again among the followers of one of them: both stay.
    update_curve(&rig.state, "c2", json!({ "channels": fans }).as_object().unwrap()).unwrap();
    assert_eq!(followed(&rig), ["c1", "c2"]);
    // Not listed: only that one goes.
    update_curve(&rig.state, "c1", json!({ "channels": [] }).as_object().unwrap()).unwrap();
    assert_eq!(followed(&rig), ["c2"]);
    // Listed by one it doesn't follow: it switches to that one.
    update_curve(&rig.state, "c1", json!({ "channels": fans }).as_object().unwrap()).unwrap();
    assert_eq!(followed(&rig), ["c1"]);
    // A deleted curve: asked about while a channel follows it, then the other one runs.
    rig.set("test:rec", "fans", both());
    assert!(matches!(delete_curve(&rig.state, "c2", false), Err(PutError::Invalid(_))));
    taken(&log);
    assert_eq!(delete_curve(&rig.state, "c2", true).unwrap()["released"], 0, "still managed");
    assert_eq!(followed(&rig), ["c1"]);
    assert_eq!(taken(&log), [set("fans", FanSet::Duty(40.0))]);
    // The last one: let go of, with its exit setting.
    assert_eq!(delete_curve(&rig.state, "c1", true).unwrap()["released"], 1);
    assert_eq!(taken(&log), [set("fans", FanSet::Hardware), set("fans", FanSet::Release)]);
}

/// A profile that names a curve names all of them; one that names none leaves them.
#[test]
fn a_profile_replaces_all_the_curves() {
    let (rig, log) = two_curves("several-profile");
    rig.set("test:rec", "fans", both());
    temps(&rig, 40.0, 55.0);
    let run = |fields: Value| {
        let active = rig.state.active_profile();
        let fans = BTreeMap::from([("test:rec".to_string(), BTreeMap::from([("fans".to_string(), fields.as_object().unwrap().clone())]))]);
        let settings = crate::profile_settings::ProfileSettings { fans, ..Default::default() };
        lock(&rig.state.config).profile_settings.insert(active, settings);
        taken(&log);
        tick(&rig.state);
        taken(&log)
    };
    assert_eq!(run(json!({ "mode": "curve", "curve": "c1" })), [set("fans", FanSet::Duty(40.0))]);
    assert_eq!(run(json!({ "mode": "curve", "curve": "c1", "curves": ["c2"] })), [set("fans", FanSet::Duty(70.0))]);
    // Its own points, 30 to 100 % here, and the graphics card's curve on top.
    let own = FanConfig { points: Some(vec![[30.0, 30.0], [80.0, 30.0]]), response_s: Some(0.0), ..both() };
    rig.set("test:rec", "fans", own);
    assert_eq!(run(json!({ "mode": "curve", "curve": null })), [set("fans", FanSet::Duty(30.0))]);
    assert_eq!(run(json!({ "mode": "curve", "curve": null, "curves": ["c2"] })), [set("fans", FanSet::Duty(70.0))]);
    // One of them deleted: the channel's own settings run.
    assert_eq!(run(json!({ "mode": "curve", "curve": "c1", "curves": ["c9"] })), [set("fans", FanSet::Duty(70.0))]);
    assert_eq!(view_all(&rig.state)["channels"][1]["profile"]["lost"], true);
}

/// The other curves go on while the device one of them follows is handed back.
#[test]
fn a_device_handed_back_says_what_the_fan_does_meanwhile() {
    let (rig, _log) = two_curves("several-handback");
    update_curve(&rig.state, "c2", json!({ "sensors": ["sensor:test:aio/coolant"] }).as_object().unwrap()).unwrap();
    rig.set("test:rec", "fans", both());
    let ids = std::collections::BTreeSet::from(["test:aio".to_string()]);
    let f = sensor_followers(&rig.state, &ids);
    assert_eq!((f.len(), f[0].after, f[0].duty), (1, "fallback", Some(50.0)));
    assert!(f[0].text.contains("50 % (its speed for a lost sensor) or faster, as its other curves ask"), "{}", f[0].text);
}
