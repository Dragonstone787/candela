//! What profiles set on the monitors: pure steps, and the demo's two monitors.

use super::*;
use candela_displays::{Light, Lights, Monitor, NO_ANSWER};

const ONE: &str = "demo-display-1";
const TWO: &str = "demo-display-2";

fn want(list: &[(&str, Option<bool>, Option<u32>)]) -> ProfileDisplays {
    list.iter().map(|(id, hdr, refresh)| (id.to_string(), ProfileDisplay { hdr: *hdr, refresh: *refresh, ..Default::default() })).collect()
}

/// A profile that sets the brightness of the first monitor, and maybe HDR.
fn bright(percent: u32, hdr: Option<bool>) -> ProfileDisplays {
    ProfileDisplays::from([(ONE.to_string(), ProfileDisplay { hdr, brightness: Some(percent), ..Default::default() })])
}

fn apply(d: &DisplayProfiles, w: &ProfileDisplays) -> bool {
    d.apply(w)
}

/// The service's part with the test's monitors.
fn start(m: &Fake, journal: Option<PathBuf>, session: Option<i64>) -> DisplayProfiles {
    let light = MonitorLight::with(Arc::new(m.clone()), Duration::from_secs(20), Duration::ZERO);
    DisplayProfiles::with(Box::new(m.clone()), light, (Duration::ZERO, Duration::ZERO), journal, session)
}

fn now(d: &DisplayProfiles) -> (Option<bool>, u32) {
    let one = d.list().into_iter().find(|x| x.id == ONE).unwrap();
    (one.hdr, one.refresh)
}

#[test]
fn a_value_goes_back_unless_somebody_changed_it() {
    let c = |before, set| Some(Changed::new(before, set));
    let n = |set, keep| Next { set, keep, theirs: false };
    assert_eq!(next(Some(60), None, 165), n(Some(60), c(165, 60)));
    assert_eq!(next(Some(165), None, 165), n(None, None), "already so: nothing to put back");
    assert_eq!(next(Some(60), c(165, 60), 60), n(None, c(165, 60)), "settled");
    assert_eq!(next(Some(120), c(165, 60), 60), n(Some(120), c(165, 120)), "another profile");
    assert_eq!(next(Some(165), c(165, 60), 60), n(Some(165), None), "another profile wants what it was");
    assert_eq!(next(None, c(165, 60), 60), n(Some(165), None));
    assert_eq!(next(None, c(165, 60), 100), n(None, None), "the user's stays");
    assert_eq!(next(Some(60), c(165, 60), 100), Next { set: None, keep: c(165, 60), theirs: true });
    assert_eq!(next(Some(120), c(165, 60), 100), n(Some(120), c(100, 120)), "another profile, over the user's");
    assert_eq!(next(None, None, 100), n(None, None));
    // 60 Hz were asked for, and Windows calls what it has 59.
    let c = Some(Changed { before: 165, set: 59, asked: Some(60) });
    assert_eq!(next(Some(60), c, 59), n(None, c), "settled");
    assert_eq!(next(None, c, 59), n(Some(165), None));
    assert_eq!(next(Some(60), c, 100), Next { set: None, keep: c, theirs: true });
    assert_eq!(next(Some(120), c, 59), n(Some(120), Some(Changed::new(165, 120))));
}

/// The demo's monitors, which come and go and give a refresh rate their own name, as
/// the test says. It keeps a second handle to them.
#[derive(Clone, Default)]
struct Fake(Arc<Mutex<Monitors>>);

#[derive(Default)]
struct Monitors {
    demo: candela_displays::Demo,
    /// Off or unplugged.
    away: Vec<&'static str>,
    /// What Windows calls a rate that was asked for.
    called: BTreeMap<u32, u32>,
    /// It doesn't answer for its brightness.
    silent: bool,
    /// How far above a brightness it was given it says it is.
    above: u32,
    /// How often it was asked for its brightness, and what it was given, each with
    /// whether HDR was on.
    reads: u32,
    given: Vec<(u32, bool)>,
}

impl Lights for Fake {
    fn monitors(&self) -> Vec<Monitor> {
        lock(&self.0).demo.monitors()
    }
    fn read(&self, id: &str) -> Result<Light, String> {
        let mut m = lock(&self.0);
        m.reads += 1;
        if m.silent { Err(NO_ANSWER.into()) } else { m.demo.read(id) }
    }
    fn write(&self, id: &str, value: u32) -> Result<(), String> {
        let mut m = lock(&self.0);
        let hdr = m.demo.clone().list()[0].hdr == Some(true);
        m.given.push((value, hdr));
        m.demo.write(id, value + m.above)
    }
}

impl Displays for Fake {
    fn list(&mut self) -> Vec<Display> {
        let m = lock(&self.0);
        let there = m.demo.clone().list().into_iter().filter(|d| !m.away.contains(&d.id.as_str()));
        there.map(|d| Display { refresh: *m.called.get(&d.refresh).unwrap_or(&d.refresh), ..d }).collect()
    }
    fn set_hdr(&mut self, id: &str, on: bool) -> Result<(), String> {
        lock(&self.0).demo.set_hdr(id, on)
    }
    fn set_refresh(&mut self, id: &str, hz: u32) -> Result<(), String> {
        lock(&self.0).demo.set_refresh(id, hz)
    }
}

/// An empty folder for a journal.
fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("candela-displays-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The journal is written after the monitors' notes are let go: while a write waits for
/// a slow disk, the page and the profiles' settings are answered.
#[test]
fn a_slow_journal_write_holds_nobody_up() {
    let dir = folder("slow");
    let path = dir.join(JOURNAL_FILE);
    let d = Arc::new(start(&Fake::default(), Some(path.clone()), None));
    let disk = lock(&d.written);
    let other = Arc::clone(&d);
    let profile = std::thread::spawn(move || apply(&other, &want(&[(ONE, Some(true), Some(60))])));
    let (tx, rx) = std::sync::mpsc::channel();
    let other = Arc::clone(&d);
    std::thread::spawn(move || {
        while !lock(&other.inner).on.contains_key(ONE) {
            std::thread::sleep(Duration::from_millis(5));
        }
        let _ = tx.send(other.status());
    });
    let answered = rx.recv_timeout(Duration::from_secs(30));
    drop(disk);
    profile.join().unwrap();
    assert!(answered.is_ok(), "the page waited for the disk");
    assert_eq!(read_journal(&path).displays.len(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_refresh_rate_is_set_again_after_another_sign_in() {
    let dir = folder("session");
    let journal = Some(dir.join(JOURNAL_FILE));
    let start = |session| {
        let m = Fake::default();
        (super::tests::start(&m, journal.clone(), Some(session)), m)
    };
    let game = want(&[(ONE, Some(true), Some(60))]);
    let (d, _) = start(1);
    apply(&d, &game);
    d.end(true);

    // The PC was restarted: Windows kept HDR and has its own refresh rate again.
    let (d, m) = start(2);
    lock(&m.0).demo.set_hdr(ONE, true).unwrap();
    apply(&d, &game);
    assert_eq!((now(&d), d.status()[ONE]["state"].clone()), ((Some(true), 60), json!("applied")));
    d.end(true);

    // Candela alone started again: the rate is still the profile's, and goes back.
    let (d, m) = start(2);
    lock(&m.0).demo.set_hdr(ONE, true).unwrap();
    lock(&m.0).demo.set_refresh(ONE, 60).unwrap();
    apply(&d, &ProfileDisplays::new());
    assert_eq!(now(&d), (Some(false), 165));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_rate_windows_calls_otherwise_goes_back_all_the_same() {
    let m = Fake::default();
    lock(&m.0).called.insert(60, 59);
    let d = start(&m, None, None);
    let game = want(&[(ONE, None, Some(60))]);
    apply(&d, &game);
    apply(&d, &game);
    assert_eq!((now(&d).1, d.status()[ONE]["state"].clone()), (59, json!("applied")));
    apply(&d, &ProfileDisplays::new());
    assert_eq!(now(&d).1, 165);
}

#[test]
fn a_monitor_that_was_away_gets_its_own_values_when_it_is_back() {
    let m = Fake::default();
    let d = start(&m, None, None);
    apply(&d, &want(&[(ONE, Some(true), None)]));
    lock(&m.0).away.push(ONE);
    let nothing = ProfileDisplays::new();
    assert!(apply(&d, &nothing), "it is to be looked for");
    assert_eq!(d.status(), json!({}), "no profile sets it any more");
    lock(&m.0).away.clear();
    assert!(!apply(&d, &nothing));
    assert_eq!(now(&d).0, Some(false));
}

#[test]
fn monitors_follow_the_profile_and_go_back() {
    let d = DisplayProfiles::new(true, None);
    assert!(!apply(&d, &want(&[(ONE, Some(true), Some(120))])));
    assert_eq!(now(&d), (Some(true), 120));
    assert_eq!(d.status()[ONE]["state"], "applied");
    // The next one sets the rate only: HDR goes back.
    apply(&d, &want(&[(ONE, None, Some(60))]));
    assert_eq!(now(&d), (Some(false), 60));
    apply(&d, &ProfileDisplays::new());
    assert_eq!(now(&d), (Some(false), 165));
    assert!(lock(&d.inner).on.is_empty());
    assert_eq!(d.status(), json!({}));
}

#[test]
fn what_cant_be_set_is_said_and_not_tried_again() {
    let d = DisplayProfiles::new(true, None);
    assert!(apply(&d, &want(&[(TWO, Some(true), Some(240)), ("gone", None, Some(60)), (ONE, None, Some(100))])), "one is to be looked for again");
    let s = d.status();
    assert_eq!((s[TWO]["state"].as_str(), s["gone"]["state"].as_str(), s[ONE]["state"].as_str()), (Some("failed"), Some("not_connected"), Some("applied")));
    let why = s[TWO]["error"].as_str().unwrap().to_string();
    assert!(why.contains(candela_displays::NO_HDR) && why.contains(candela_displays::NO_RATE), "{why}");
    assert_eq!(lock(&d.inner).refused.len(), 1);
    assert!(!lock(&d.inner).on.contains_key(TWO), "nothing was changed there");
    apply(&d, &want(&[(TWO, None, Some(240))]));
    assert_eq!(d.status()[TWO]["state"], "failed", "still said");
}

#[test]
fn a_change_by_the_user_stays() {
    let d = DisplayProfiles::new(true, None);
    let game = want(&[(ONE, Some(true), None)]);
    apply(&d, &game);
    lock(&d.backend).set_hdr(ONE, false).unwrap();
    apply(&d, &game);
    assert_eq!((now(&d).0, d.status()[ONE]["state"].clone()), (Some(false), json!("changed")));
    apply(&d, &ProfileDisplays::new());
    assert_eq!(now(&d).0, Some(false));
}

#[test]
fn the_journal_puts_monitors_back_after_a_crash_or_a_shutdown() {
    let dir = folder("journal");
    let path = dir.join(JOURNAL_FILE);
    let d = DisplayProfiles::new(true, Some(path.clone()));
    apply(&d, &want(&[(ONE, Some(true), Some(60))]));
    assert!(path.exists());
    // The session ends: they stay as they are, and so does the note.
    d.end(true);
    assert_eq!(now(&d), (Some(true), 60));

    let again = DisplayProfiles::new(true, Some(path.clone()));
    assert!(lock(&again.inner).changed, "there is something to look at");
    // Windows kept HDR on and dropped the refresh rate.
    lock(&again.backend).set_hdr(ONE, true).unwrap();
    apply(&again, &ProfileDisplays::new());
    assert_eq!(now(&again), (Some(false), 165));
    assert!(!path.exists(), "nothing left to put back");

    // The service stops by itself: back at once.
    apply(&again, &want(&[(ONE, Some(true), None)]));
    again.end(false);
    assert_eq!(now(&again).0, Some(false));
    std::fs::write(&path, "not json").unwrap();
    assert!(read_journal(&path).displays.is_empty() && path.with_extension("json.bad").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_profiles_monitors_are_checked() {
    let one = |id: &str, d: ProfileDisplay| check(ProfileDisplays::from([(id.to_string(), d)]));
    let hz = |refresh| ProfileDisplay { refresh: Some(refresh), ..Default::default() };
    assert_eq!(one(ONE, hz(144)).unwrap().len(), 1);
    assert!(one(ONE, ProfileDisplay { name: "Ultrawide".into(), ..Default::default() }).unwrap().is_empty(), "it sets nothing");
    assert!(one(ONE, hz(1)).is_err() && one(ONE, hz(5000)).is_err());
    let brightness = |b| ProfileDisplay { brightness: Some(b), ..Default::default() };
    assert_eq!(one(ONE, brightness(0)).unwrap().len(), 1);
    assert!(one(ONE, brightness(101)).is_err());
    assert!(one(" ", hz(60)).is_err() && one(&"x".repeat(MAX_ID + 1), hz(60)).is_err());
    assert!(one(ONE, ProfileDisplay { name: "n".repeat(MAX_NAME + 1), ..hz(60) }).is_err());
    let many = (0..=MAX_DISPLAYS).map(|i| (format!("m{i}"), hz(60))).collect();
    assert!(check(many).is_err());
}

/// The first monitor's brightness.
fn light(m: &Fake) -> u32 {
    lock(&m.0).demo.read(ONE).unwrap().percent()
}

#[test]
fn a_profiles_brightness_goes_back_unless_the_user_changed_it() {
    let m = Fake::default();
    let d = start(&m, None, None);
    apply(&d, &want(&[(ONE, None, Some(60))]));
    assert_eq!(lock(&m.0).reads, 0, "a monitor whose brightness nobody sets isn't asked");
    assert!(!apply(&d, &bright(30, None)));
    assert_eq!((light(&m), d.status()[ONE]["state"].clone()), (30, json!("applied")));
    apply(&d, &bright(30, None));
    apply(&d, &bright(45, None));
    apply(&d, &ProfileDisplays::new());
    assert_eq!(light(&m), 70);
    assert_eq!(lock(&m.0).given, [(30, false), (45, false), (70, false)], "one write for each change");
    assert!(lock(&d.inner).on.is_empty());

    // With its own buttons, or a slider here.
    apply(&d, &bright(30, None));
    d.light().set(ONE, 55).unwrap();
    apply(&d, &bright(30, None));
    assert_eq!((light(&m), d.status()[ONE]["state"].clone()), (55, json!("changed")));
    apply(&d, &ProfileDisplays::new());
    assert_eq!(light(&m), 55);
}

#[test]
fn a_brightness_the_monitor_makes_another_of_goes_back_too() {
    let m = Fake::default();
    lock(&m.0).above = 1;
    let d = start(&m, None, None);
    apply(&d, &bright(30, None));
    apply(&d, &bright(30, None));
    assert_eq!((light(&m), d.status()[ONE]["state"].clone()), (31, json!("applied")));
    lock(&m.0).above = 0;
    apply(&d, &ProfileDisplays::new());
    assert_eq!(light(&m), 70);
    assert_eq!(lock(&m.0).given, [(30, false), (70, false)]);
}

#[test]
fn the_brightness_goes_back_before_hdr_changes_and_is_set_after() {
    let m = Fake::default();
    let d = start(&m, None, None);
    apply(&d, &bright(30, None));
    apply(&d, &bright(90, Some(true)));
    assert_eq!(now(&d).0, Some(true));
    apply(&d, &ProfileDisplays::new());
    assert_eq!((now(&d).0, light(&m)), (Some(false), 70));
    assert_eq!(lock(&m.0).given, [(30, false), (70, false), (90, true), (70, true)]);
}

#[test]
fn a_monitor_that_doesnt_answer_is_asked_a_few_times_only() {
    let m = Fake::default();
    let d = start(&m, None, None);
    lock(&m.0).silent = true;
    let game = bright(30, Some(true));
    assert_eq!([(); 4].map(|()| apply(&d, &game)), [true, true, false, false]);
    assert_eq!((now(&d).0, d.status()[ONE]["state"].clone(), d.status()[ONE]["error"].clone()), (Some(true), json!("failed"), json!(NO_ANSWER)));
    assert_eq!(lock(&m.0).reads, TRIES);
    // Another change of the profile: from the start, and this time it answers.
    lock(&d.inner).refused.clear();
    lock(&d.inner).tries.clear();
    lock(&m.0).silent = false;
    assert!(!apply(&d, &game));
    assert_eq!((light(&m), d.status()[ONE]["state"].clone()), (30, json!("applied")));

    // Silent as the profile ends: it keeps what it is owed, and gets it once it is back.
    lock(&m.0).silent = true;
    let nothing = ProfileDisplays::new();
    assert_eq!([(); 4].map(|()| apply(&d, &nothing)), [true, true, false, false]);
    assert!(lock(&d.inner).on[ONE].brightness.is_some());
    lock(&m.0).away.push(ONE);
    assert!(apply(&d, &nothing), "it is looked for");
    lock(&m.0).silent = false;
    lock(&m.0).away.clear();
    assert!(!apply(&d, &nothing));
    assert_eq!(light(&m), 70);
}

#[test]
fn a_sleeping_monitor_gets_its_brightness_once_it_is_on() {
    let m = Fake::default();
    let d = start(&m, None, None);
    d.screens_off(true);
    assert!(!apply(&d, &bright(30, None)));
    assert_eq!(lock(&m.0).reads, 0, "asking would wake it");
    assert_eq!(light(&m), 70);
    lock(&d.inner).changed = false;
    d.screens_off(false);
    assert!(lock(&d.inner).changed);
    apply(&d, &bright(30, None));
    assert_eq!(light(&m), 30);
    d.screens_off(true);
    apply(&d, &ProfileDisplays::new());
    d.screens_off(false);
    apply(&d, &ProfileDisplays::new());
    assert_eq!(light(&m), 70);
}

#[test]
fn the_journal_has_the_brightness_over_a_restart_and_another_sign_in() {
    let dir = folder("brightness");
    let journal = Some(dir.join(JOURNAL_FILE));
    let m = Fake::default();
    let d = start(&m, journal.clone(), Some(1));
    apply(&d, &bright(30, None));
    d.end(true);
    assert_eq!(light(&m), 30, "the session ends: it is left for the next start");
    // The monitor keeps it, so it is the profile's in the next session too.
    let d = start(&m, journal.clone(), Some(2));
    apply(&d, &bright(30, None));
    assert_eq!(d.status()[ONE]["state"], "applied");
    d.end(false);
    assert_eq!(light(&m), 70);
    assert!(!dir.join(JOURNAL_FILE).exists());
    let _ = std::fs::remove_dir_all(&dir);
}
