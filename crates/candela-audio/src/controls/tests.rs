//! The controls above the system, against made-up headsets (see `testing.rs`).

use super::testing::{Fake, container, control, db, fed, function, sidetone_headset};
use super::*;
use serde_json::{Value, json};
use std::path::PathBuf;
use Flow::{Capture, Playback};

fn option(c: &HeadsetControls, key: &str) -> DeviceOption {
    c.options().into_iter().find(|o| o.key == key).unwrap_or_else(|| panic!("no option {key}"))
}

fn keys(c: &HeadsetControls) -> Vec<&'static str> {
    let shown: Vec<String> = c.options().into_iter().map(|o| o.key).collect();
    Role::ALL.iter().map(|r| r.key()).filter(|k| shown.iter().any(|s| s == k)).collect()
}

fn controls(fake: &Fake) -> HeadsetControls {
    let f = fake.state().functions[0].clone();
    HeadsetControls::new(fake.boxed(), &f, &Role::ALL).expect("controls to show")
}

fn number(o: &DeviceOption) -> (f64, f64, f64, String) {
    match &o.kind {
        candela_core::OptionKind::Number { min, max, step, unit } => (*min, *max, *step, unit.clone()),
        k => panic!("{} is {k:?}", o.key),
    }
}

#[test]
fn a_headset_with_a_sidetone_shows_five_plain_options_and_not_the_endpoint_volume() {
    let fake = Fake::new(vec![sidetone_headset(container('a'))]);
    let c = controls(&fake);
    assert_eq!(keys(&c), ["uac_sidetone", "uac_sidetone_level", "uac_mic_level", "uac_mic_mute", "uac_mic_agc"]);
    let labels: Vec<String> = c.options().into_iter().map(|o| o.label).collect();
    assert_eq!(labels, ["Sidetone", "Sidetone level", "Microphone level", "Microphone muted", "Automatic gain"]);
    for o in c.options() {
        assert_eq!(o.group.as_deref(), Some(OPTION_GROUP_AUDIO), "{}", o.key);
        assert!(!o.on_device, "plain options, which the service keeps and applies again");
        assert!(!o.help.is_empty());
    }
    let s = option(&c, "uac_sidetone_level");
    assert_eq!(number(&s), (-30.0, 6.0, 1.5, "dB".into()));
    assert_eq!((s.value.clone(), s.default.clone()), (json!(-12.0), json!(-12.0)));
    assert_eq!(option(&c, "uac_sidetone").value, json!(false), "its mute is on: you don't hear yourself");
    assert_eq!(number(&option(&c, "uac_mic_level")), (-12.0, 12.0, 0.75, "dB".into()));
    assert_eq!(option(&c, "uac_mic_mute").value, json!(false));
    assert_eq!(option(&c, "uac_mic_agc").value, json!(true));
    assert!(fake.writes().is_empty(), "looking writes nothing");
}

#[test]
fn a_headset_without_a_sidetone_shows_only_its_mic() {
    let mut f = sidetone_headset(container('a'));
    f.controls.retain(|c| !c.id.starts_with("sidetone"));
    assert!(f.has_controls(&Role::ALL) && f.is_headset());
    let fake = Fake::new(vec![f]);
    assert_eq!(keys(&controls(&fake)), ["uac_mic_level", "uac_mic_mute", "uac_mic_agc"]);
}

#[test]
fn a_headset_with_only_a_mic_mute_has_one_option() {
    let f = function(container('a'), "Office Headset", vec![control("m", Capture, "Microphone", Kind::Mute, Reading::On(false))]);
    assert!(f.is_headset());
    let fake = Fake::new(vec![f]);
    let c = controls(&fake);
    assert_eq!(keys(&c), ["uac_mic_mute"]);
    // Only the endpoint's own volume: nothing to show, no device.
    let plain = function(container('b'), "Speakers", vec![fed(control("v", Playback, "Speakers", db(-60.0, 0.0, 1.0), Reading::Level(-6.0)), Feed::Stream)]);
    assert!(!plain.has_controls(&Role::ALL));
    assert!(HeadsetControls::new(Fake::default().boxed(), &plain, &Role::ALL).is_none());
    // A webcam: a mic with controls but no headphones is no headset.
    let mut cam = function(container('c'), "Webcam", vec![control("m", Capture, "Microphone", Kind::Mute, Reading::On(false))]);
    cam.playback = false;
    assert!(cam.has_controls(&Role::ALL) && !cam.is_headset());
    // Headphones and a mic that don't say "headset" (a sound card with jacks).
    let mut card = sidetone_headset(container('d'));
    card.headset = false;
    assert!(card.has_controls(&Role::ALL) && !card.is_headset());
}

#[test]
fn a_mixer_input_from_the_mic_is_the_sidetone_whatever_its_name() {
    // UAC 2: the sidetone is a mixer unit's input level, between the mic and the
    // headphones' mix; Windows names the part after the unit.
    let unit = |feed| fed(control("mix-in", Playback, "Mixer", db(-127.0, 0.0, 1.0), Reading::Level(-20.0)), feed);
    assert_eq!(Role::of(&unit(Feed::Input)), Some(Role::SidetoneLevel));
    // After the mix, or from the stream alone, it is the endpoint's own level.
    for feed in [Feed::Both, Feed::Stream, Feed::Unknown] {
        assert_eq!(Role::of(&unit(feed)), None, "{feed:?}");
    }
    // Named for the mic or the sidetone, a playback part is the sidetone too.
    for name in ["Sidetone", "Side Tone", "Microphone", "Mic", "Headset Mic Playback Volume"] {
        let c = control("x", Playback, name, Kind::Mute, Reading::On(false));
        assert_eq!(Role::of(&c), Some(Role::Sidetone), "{name}");
    }
    assert_eq!(Role::of(&control("x", Playback, "Microphone", Kind::Agc, Reading::On(true))), None);
}

#[test]
fn alsa_names_find_their_roles() {
    // Linux names say the source, the direction and the function.
    let alsa = |name: &str, flow, kind| Role::of(&control("x", flow, name, kind, Reading::On(true)));
    let vol = db(-20.0, 0.0, 1.0);
    assert_eq!(alsa("Sidetone Playback Volume", Playback, vol), Some(Role::SidetoneLevel));
    assert_eq!(alsa("Sidetone Playback Switch", Playback, Kind::Switch), Some(Role::Sidetone));
    assert_eq!(alsa("Mic Playback Volume", Playback, vol), Some(Role::SidetoneLevel));
    assert_eq!(alsa("Mic Capture Volume", Capture, vol), Some(Role::MicLevel));
    assert_eq!(alsa("Capture Switch", Capture, Kind::Switch), Some(Role::MicMute));
    assert_eq!(alsa("Auto Gain Control", Capture, Kind::Agc), Some(Role::MicAgc));
    assert_eq!(alsa("Mic Boost Capture Volume", Capture, vol), None, "a boost isn't the mic's level");
    for name in ["Headphone Playback Volume", "PCM Playback Volume", "Speaker Playback Switch"] {
        assert_eq!(alsa(name, Playback, vol), None, "{name}");
    }
}

#[test]
fn the_first_control_of_each_role_counts() {
    let f = function(
        container('a'),
        "Two mics",
        vec![
            control("a", Capture, "Microphone", db(-10.0, 10.0, 1.0), Reading::Level(0.0)),
            control("b", Capture, "Microphone", db(-20.0, 20.0, 1.0), Reading::Level(5.0)),
        ],
    );
    let fake = Fake::new(vec![f]);
    let mut c = controls(&fake);
    assert_eq!(number(&option(&c, "uac_mic_level")).1, 10.0);
    c.start();
    c.set_option("uac_mic_level", &json!(4.0)).unwrap();
    assert_eq!(fake.writes(), vec![("a".to_string(), Reading::Level(4.0))]);
}

#[test]
fn values_are_clamped_to_the_range_and_put_on_its_steps() {
    let fake = Fake::new(vec![sidetone_headset(container('a'))]);
    let mut c = controls(&fake);
    c.start();
    let mut set = |key: &str, v: Value| {
        c.set_option(key, &v).unwrap();
        fake.writes().last().cloned().map(|w| w.1)
    };
    // -30..6 dB in steps of 1.5.
    assert_eq!(set("uac_sidetone_level", json!(100)), Some(Reading::Level(6.0)));
    assert_eq!(set("uac_sidetone_level", json!(-100)), Some(Reading::Level(-30.0)));
    assert_eq!(set("uac_sidetone_level", json!(-10.4)), Some(Reading::Level(-10.5)));
    assert_eq!(set("uac_sidetone_level", json!(-9.6)), Some(Reading::Level(-9.0)));
    assert_eq!(set("uac_mic_level", json!(0.4)), Some(Reading::Level(0.75)), "-12..12 in steps of 0.75");
    let n = fake.writes().len();
    assert!(c.set_option("uac_sidetone_level", &json!("loud")).is_err());
    assert!(c.set_option("uac_sidetone", &json!(3)).is_err());
    assert!(c.set_option("uac_nope", &json!(1)).is_err());
    assert_eq!(fake.writes().len(), n, "a refused value writes nothing");
}

#[test]
fn odd_ranges_and_steps() {
    let shown = |r: Range| r.usable().map(Range::shown);
    // Ends the wrong way round, a step of nothing or bigger than the range.
    assert_eq!(shown(Range::Db { min: 6.0, max: -12.0, step: 3.0 }), Some((-12.0, 6.0, 3.0, "dB")));
    assert_eq!(shown(Range::Db { min: -50.0, max: 0.0, step: 0.0 }), Some((-50.0, 0.0, 0.5, "dB")));
    assert_eq!(shown(Range::Db { min: -1.0, max: 1.0, step: 5.0 }), Some((-1.0, 1.0, 2.0, "dB")));
    assert_eq!(shown(Range::Db { min: -1.0, max: 1.0, step: f64::NAN }), Some((-1.0, 1.0, 0.02, "dB")));
    // A range that doesn't move, or isn't a number, isn't shown.
    assert_eq!(Range::Db { min: 0.0, max: 0.0, step: 1.0 }.usable(), None);
    assert_eq!(Range::Db { min: f64::NEG_INFINITY, max: 0.0, step: 1.0 }.usable(), None);
    assert_eq!(Range::Steps { min: 3, max: 3, step: 1, db: None }.usable(), None);
    // A step that doesn't divide the range: the top step is the last one that fits.
    let r = Range::Db { min: -10.0, max: 6.0, step: 3.0 }.usable().unwrap();
    assert_eq!(r.to_raw(6.0), 5.0);
    assert_eq!(r.to_raw(-8.4), -7.0);
    // Raw steps without decibels show as percent; a step of 0 means any step.
    let p = Range::Steps { min: 0, max: 31, step: 0, db: None }.usable().unwrap();
    let (min, max, step, unit) = p.shown();
    assert_eq!((min, max, unit), (0.0, 100.0, "%"));
    assert!((step - 100.0 / 31.0).abs() < 1e-9);
    assert_eq!(p.to_shown(31.0), 100.0);
    assert_eq!(p.to_raw(50.0), 16.0);
    assert_eq!(p.to_raw(-5.0), 0.0);
    // With decibels they show as decibels, steps and all.
    let d = Range::Steps { min: 0, max: 40, step: 2, db: Some((-30.0, 10.0)) }.usable().unwrap();
    assert_eq!(d.shown(), (-30.0, 10.0, 2.0, "dB"));
    assert_eq!(d.to_shown(10.0), -20.0);
    assert_eq!(d.to_raw(-19.2), 10.0);
    assert_eq!(d.to_raw(-18.9), 12.0);
    assert_eq!(d.to_raw(99.0), 40.0);
    // Decibels that fall as the steps rise aren't believed: percent instead.
    let odd = Range::Steps { min: 0, max: 10, step: 1, db: Some((0.0, -10.0)) }.usable().unwrap();
    assert_eq!(odd.shown().3, "%");
    // A raw range the wrong way round.
    let back = Range::Steps { min: 10, max: -10, step: 5, db: None }.usable().unwrap();
    assert_eq!(back, Range::Steps { min: -10, max: 10, step: 5, db: None });
    assert_eq!(back.to_raw(60.0), 0.0);
}

#[test]
fn a_level_that_cant_be_shown_leaves_the_rest() {
    let f = function(
        container('a'),
        "Fixed",
        vec![
            control("fixed", Playback, "Sidetone", db(0.0, 0.0, 1.0), Reading::Level(0.0)),
            control("mute", Playback, "Sidetone", Kind::Mute, Reading::On(false)),
        ],
    );
    let fake = Fake::new(vec![f]);
    assert_eq!(keys(&controls(&fake)), ["uac_sidetone"]);
}

#[test]
fn switches_show_the_other_way_round() {
    let f = function(
        container('a'),
        "Linux headset",
        vec![
            control("side-sw", Playback, "Sidetone Playback Switch", Kind::Switch, Reading::On(true)),
            control("cap-sw", Capture, "Mic Capture Switch", Kind::Switch, Reading::On(true)),
        ],
    );
    let fake = Fake::new(vec![f]);
    let mut c = controls(&fake);
    assert_eq!(option(&c, "uac_sidetone").value, json!(true), "sound passes: the sidetone is on");
    assert_eq!(option(&c, "uac_mic_mute").value, json!(false));
    c.start();
    c.set_option("uac_mic_mute", &json!(true)).unwrap();
    c.set_option("uac_sidetone", &json!(false)).unwrap();
    assert_eq!(
        fake.writes(),
        vec![("cap-sw".to_string(), Reading::On(false)), ("side-sw".to_string(), Reading::On(false))]
    );
    assert_eq!(option(&c, "uac_mic_mute").value, json!(true));
}

#[test]
fn saved_values_go_out_at_the_start_and_only_where_they_differ() {
    let fake = Fake::new(vec![sidetone_headset(container('a'))]);
    let mut c = controls(&fake);
    // The service restores what the user set before the device starts: nothing
    // is written yet, and the options show the values to come.
    c.set_option("uac_sidetone_level", &json!(-6.0)).unwrap();
    c.set_option("uac_mic_mute", &json!(false)).unwrap();
    assert!(fake.writes().is_empty());
    assert_eq!(option(&c, "uac_sidetone_level").value, json!(-6.0));
    assert_eq!(option(&c, "uac_sidetone_level").default, json!(-12.0), "the default is what it had");
    c.start();
    // The mic wasn't muted already: only the sidetone is written.
    assert_eq!(fake.writes(), vec![("sidetone-vol".to_string(), Reading::Level(-6.0))]);
    assert_eq!(fake.value("sidetone-vol"), Some(Reading::Level(-6.0)));
    // Stopped and started again (a game paused it, the PC slept): nothing waits,
    // nothing is written.
    c.stop();
    c.start();
    assert_eq!(fake.writes().len(), 1);
}

#[test]
fn a_control_that_already_has_the_value_isnt_written() {
    let fake = Fake::new(vec![sidetone_headset(container('a'))]);
    let mut c = controls(&fake);
    c.start();
    // Windows put the value back itself: the saved one isn't written again.
    c.set_option("uac_sidetone_level", &json!(-12.0)).unwrap();
    c.set_option("uac_mic_agc", &json!(true)).unwrap();
    assert!(fake.writes().is_empty());
    // Changed elsewhere since the last look: the write goes out.
    fake.set_outside("sidetone-vol", Reading::Level(-3.0));
    c.set_option("uac_sidetone_level", &json!(-12.0)).unwrap();
    assert_eq!(fake.writes(), vec![("sidetone-vol".to_string(), Reading::Level(-12.0))]);
}

#[test]
fn a_refresh_reads_what_changed_outside_and_writes_nothing() {
    let fake = Fake::new(vec![sidetone_headset(container('a'))]);
    let mut c = controls(&fake);
    c.start();
    fake.set_outside("sidetone-vol", Reading::Level(1.5));
    fake.set_outside("mic-mute", Reading::On(true));
    assert_eq!(option(&c, "uac_sidetone_level").value, json!(-12.0), "not read yet");
    c.refresh().unwrap();
    assert_eq!(option(&c, "uac_sidetone_level").value, json!(1.5));
    assert_eq!(option(&c, "uac_sidetone_level").default, json!(-12.0), "the default stays what it first had");
    assert_eq!(option(&c, "uac_mic_mute").value, json!(true));
    assert!(fake.writes().is_empty());
}

#[test]
fn a_control_that_disappears_and_comes_back() {
    let fake = Fake::new(vec![sidetone_headset(container('a'))]);
    let mut c = controls(&fake);
    c.start();
    let mute = fake.remove("mic-mute");
    c.refresh().unwrap();
    assert!(!keys(&c).contains(&"uac_mic_mute"), "not offered while it isn't there");
    let err = c.set_option("uac_mic_mute", &json!(true)).unwrap_err();
    assert!(err.to_string().contains("isn't there"), "{err}");
    assert!(fake.writes().is_empty());
    // While stopped, a value for it waits.
    c.stop();
    c.set_option("uac_mic_mute", &json!(true)).unwrap();
    fake.restore(mute);
    c.refresh().unwrap();
    assert!(keys(&c).contains(&"uac_mic_mute"));
    assert_eq!(option(&c, "uac_mic_mute").value, json!(true), "the waiting value shows");
    c.start();
    assert_eq!(fake.writes(), vec![("mic-mute".to_string(), Reading::On(true))]);
}

#[test]
fn an_unplugged_headset_says_so_and_keeps_what_it_knew() {
    let fake = Fake::new(vec![sidetone_headset(container('a'))]);
    let mut c = controls(&fake);
    c.start();
    let unplugged = fake.state().functions.remove(0);
    assert!(c.refresh().unwrap_err().contains("isn't there"));
    assert!(c.options().is_empty());
    assert!(c.set_option("uac_sidetone_level", &json!(0.0)).is_err());
    // A list that fails changes nothing.
    fake.state().functions.push(unplugged);
    c.refresh().unwrap();
    assert_eq!(keys(&c).len(), 5);
    fake.state().refuse_list = true;
    assert!(c.refresh().is_err());
    assert_eq!(keys(&c).len(), 5);
}

#[test]
fn a_new_control_shows_after_a_refresh() {
    let mut f = sidetone_headset(container('a'));
    let agc = f.controls.pop().unwrap();
    let fake = Fake::new(vec![f]);
    let mut c = controls(&fake);
    assert!(!keys(&c).contains(&"uac_mic_agc"));
    fake.restore(agc);
    c.refresh().unwrap();
    assert!(keys(&c).contains(&"uac_mic_agc"));
}

#[test]
fn a_refused_write_is_an_error_and_the_value_stays() {
    let fake = Fake::new(vec![sidetone_headset(container('a'))]);
    let mut c = controls(&fake);
    c.start();
    fake.state().refuse_writes = true;
    assert!(c.set_option("uac_sidetone_level", &json!(0.0)).is_err());
    assert_eq!(option(&c, "uac_sidetone_level").value, json!(-12.0));
    // At the start a refused write doesn't stop the others.
    c.stop();
    c.set_option("uac_sidetone_level", &json!(0.0)).unwrap();
    c.set_option("uac_mic_mute", &json!(true)).unwrap();
    fake.state().refuse_writes = false;
    fake.remove("sidetone-vol");
    c.start();
    assert_eq!(fake.writes(), vec![("mic-mute".to_string(), Reading::On(true))]);
}

#[test]
fn a_control_that_cant_be_read_is_still_offered_and_set() {
    let mut f = sidetone_headset(container('a'));
    for c in &mut f.controls {
        c.value = None;
    }
    let fake = Fake::new(vec![f]);
    let mut c = controls(&fake);
    let s = option(&c, "uac_sidetone_level");
    assert_eq!((s.value, s.default), (json!(-30.0), json!(-30.0)), "the bottom, until read");
    c.start();
    c.set_option("uac_sidetone_level", &json!(-1.5)).unwrap();
    assert_eq!(fake.writes(), vec![("sidetone-vol".to_string(), Reading::Level(-1.5))]);
}

#[test]
fn devices_are_matched_to_hid_interfaces_through_the_system() {
    let a = container('a');
    let usb = Link::Usb(PathBuf::from("/sys/devices/pci0000:00/0000:00:14.0/usb1/1-2"));
    let fake = Fake::new(vec![sidetone_headset(a.clone()), sidetone_headset(usb.clone())]);
    fake.state().hid.insert(r"\\?\HID#VID_1B1C&PID_0A14&MI_03#7&1&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}".into(), a.clone());
    fake.state().hid.insert("/dev/hidraw3".into(), usb.clone());
    let mut system = fake.boxed();
    let functions = system.list().unwrap();
    let of = |path: &str, system: &mut Box<dyn System>| matching(system.link_of_hid(path).as_ref(), &functions).map(|f| f.link.clone());
    assert_eq!(of(r"\\?\HID#VID_1B1C&PID_0A14&MI_03#7&1&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}", &mut system), Some(a));
    assert_eq!(of("/dev/hidraw3", &mut system), Some(usb));
    assert_eq!(of("/dev/hidraw9", &mut system), None);
}

#[test]
fn windows_leaves_the_mic_level_and_mute_to_the_audio_page() {
    let mine = |r: Role| OFFERED.contains(&r);
    assert!(mine(Role::Sidetone) && mine(Role::SidetoneLevel) && mine(Role::MicAgc));
    assert_eq!(mine(Role::MicLevel), !cfg!(windows));
    assert_eq!(mine(Role::MicMute), !cfg!(windows));
    // Asked for fewer, it shows fewer.
    let fake = Fake::new(vec![sidetone_headset(container('a'))]);
    let f = fake.state().functions[0].clone();
    let c = HeadsetControls::new(fake.boxed(), &f, &[Role::Sidetone, Role::MicAgc]).unwrap();
    assert_eq!(keys(&c), ["uac_sidetone", "uac_mic_agc"]);
}

#[test]
fn a_brand_drivers_own_settings_cover_theirs() {
    // The headset drivers' own keys, as they stand in candela-drivers.
    let covered = |key: &str| Role::covered_by(key).to_vec();
    for key in ["sidetone", "sidetone_level", "sidetone_on_ear"] {
        assert_eq!(covered(key), [Role::Sidetone, Role::SidetoneLevel], "{key}");
    }
    assert_eq!(covered("mic_mute"), [Role::MicMute]);
    assert_eq!(covered("microphone_level"), [Role::MicLevel]);
    assert_eq!(covered("mic_agc"), [Role::MicAgc]);
    for key in ["mute_light", "noise_gate", "auto_off", "volume_limiter", "eq_preset", "voice_prompts", "anc_level", "sleep_timer"] {
        assert!(covered(key).is_empty(), "{key}");
    }
}
