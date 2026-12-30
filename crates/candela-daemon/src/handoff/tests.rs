use super::*;
use crate::handback::{Kind, Member};

fn rule(app: &str, parts: &[&str]) -> HandTo {
    HandTo {
        app: app.into(),
        parts: parts.iter().map(|p| p.to_string()).collect(),
        confirmed: false,
    }
}

fn listed(id: &str, handed: bool) -> Listed {
    Listed { id: id.into(), handed, lit_by: Vec::new() }
}

fn kit(sticks: &[(&str, &str)]) -> Listed {
    Listed {
        id: "ram".into(),
        handed: false,
        lit_by: sticks.iter().map(|(s, v)| (lit_by_key(s), v.to_string())).collect(),
    }
}

fn unit(id: &str, by: By, app: Option<&str>, ticket: u64) -> Unit {
    Unit {
        members: vec![Member { id: id.into(), name: id.into(), kind: Kind::Device }],
        since_ms: 0,
        by,
        app: app.map(str::to_string),
        paths: BTreeSet::new(),
        keys: BTreeSet::new(),
        tickets: BTreeSet::from([ticket]),
        models: Vec::new(),
    }
}

fn running(apps: &[&str]) -> BTreeSet<String> {
    apps.iter().map(|a| a.to_string()).collect()
}

#[test]
fn nothing_happens_while_the_program_isnt_running() {
    let f = Facts {
        rules: BTreeMap::from([("kb".into(), rule("iCUE", &[]))]),
        devices: vec![listed("kb", false)],
        ..Facts::default()
    };
    assert!(plan(&f).is_empty());
}

#[test]
fn a_device_goes_to_its_program_while_it_runs_and_comes_back_after() {
    let mut f = Facts {
        rules: BTreeMap::from([("kb".into(), rule("iCUE", &[]))]),
        running: running(&["iCUE"]),
        devices: vec![listed("kb", false), listed("mouse", false)],
        ..Facts::default()
    };
    assert_eq!(
        plan(&f),
        vec![Step::HandBack { id: "kb".into(), app: "iCUE".into(), confirmed: false }]
    );
    // Handed: nothing more while iCUE runs.
    f.devices[0].handed = true;
    f.units = vec![unit("kb", By::App, Some("iCUE"), 7)];
    assert!(plan(&f).is_empty());
    // iCUE ends: taken back.
    f.running.clear();
    assert_eq!(
        plan(&f),
        vec![Step::TakeBack { tickets: BTreeSet::from([7]), app: "iCUE".into() }]
    );
    // The choice is "Keep it" again while iCUE runs: taken back too.
    f.running = running(&["iCUE"]);
    f.rules.clear();
    assert_eq!(
        plan(&f),
        vec![Step::TakeBack { tickets: BTreeSet::from([7]), app: "iCUE".into() }]
    );
}

#[test]
fn the_users_and_a_captures_hand_backs_are_never_taken_back() {
    let f = Facts {
        rules: BTreeMap::from([("kb".into(), rule("iCUE", &[]))]),
        units: vec![unit("kb", By::User, None, 1), unit("pad", By::Capture, None, 2)],
        devices: vec![listed("kb", true), listed("pad", true)],
        ..Facts::default()
    };
    assert!(plan(&f).is_empty());
}

#[test]
fn taken_back_by_hand_it_stays_until_the_program_ends() {
    let mut f = Facts {
        rules: BTreeMap::from([("kb".into(), rule("iCUE", &[]))]),
        running: running(&["iCUE"]),
        devices: vec![listed("kb", false)],
        declined: BTreeMap::from([("kb".into(), "iCUE".into())]),
        ..Facts::default()
    };
    assert!(plan(&f).is_empty());
    // Another program's rule isn't held back by it.
    f.rules.insert("kb".into(), rule("SignalRGB", &[]));
    f.running.insert("SignalRGB".into());
    assert_eq!(
        plan(&f),
        vec![Step::HandBack { id: "kb".into(), app: "SignalRGB".into(), confirmed: false }]
    );
}

#[test]
fn only_the_sticks_named_are_left_and_they_come_back_as_saved() {
    let mut f = Facts {
        rules: BTreeMap::from([("ram".into(), rule("iCUE", &["s1b"]))]),
        running: running(&["iCUE"]),
        devices: vec![kit(&[("s18", "Candela"), ("s1b", "Candela")])],
        ..Facts::default()
    };
    // Parts only: the kit itself is never handed back.
    assert_eq!(
        plan(&f),
        vec![Step::Set { id: "ram".into(), key: "s1b_lit_by".into(), value: "Another program".into() }]
    );
    // Left: nothing more while iCUE runs.
    f.devices = vec![kit(&[("s18", "Candela"), ("s1b", "Another program")])];
    f.left.insert(("ram".into(), "s1b_lit_by".into()));
    assert!(plan(&f).is_empty());
    // Opened again (a rescan put the saved value back): left again.
    f.devices = vec![kit(&[("s18", "Candela"), ("s1b", "Candela")])];
    assert_eq!(plan(&f).len(), 1);
    // iCUE ends: back to the saved value.
    f.devices = vec![kit(&[("s18", "Candela"), ("s1b", "Another program")])];
    f.running.clear();
    assert_eq!(
        plan(&f),
        vec![Step::Set { id: "ram".into(), key: "s1b_lit_by".into(), value: "Candela".into() }]
    );
    // A stick the user left for good stays left.
    f.saved.insert(("ram".into(), "s1b_lit_by".into()), "Another program".into());
    assert_eq!(
        plan(&f),
        vec![Step::Set { id: "ram".into(), key: "s1b_lit_by".into(), value: "Another program".into() }]
    );
    // Sticks it didn't leave are never touched.
    f.left.clear();
    f.devices = vec![kit(&[("s18", "Another program"), ("s1b", "Another program")])];
    assert!(plan(&f).is_empty());
}
