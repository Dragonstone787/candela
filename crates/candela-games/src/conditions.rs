//! What an auto-profile rule may wait for besides a program and a time: a game that
//! fills the screen, a microphone in use, a device that is plugged in.
//!
//! **Older versions.** They don't know these conditions. Reading such a rule as they
//! read the others, they would follow what is left of it (a rule for a program *and*
//! a device would switch without the device) and drop the rest when they save. So in
//! files a rule with one of the [`NEWER`] conditions names its profile `switch_to`
//! instead of `profile` ([`for_file`]): an older version can't read that one rule,
//! sets it aside in the file (`unreadable`) and leaves the other rules as they are,
//! and it is back once a version that knows it reads the file. The API always says
//! `profile`; both names are read everywhere. A profile file, which an older version
//! refuses whole over one rule it can't read, has them in a list of their own.

use crate::LocalTime;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The conditions that came after a program and a time, as rules spell them.
pub const NEWER: [&str; 3] = ["fullscreen_game", "microphone", "device"];
/// The longest device name kept with a rule.
const MAX_NAME: usize = 128;

/// A device a rule waits for: which model, never which unit (no serial number).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluggedDevice {
    /// Its USB vendor and product ids, `"044f:0402"` (Bluetooth devices have them too).
    pub usb: String,
    /// What it was called when it was chosen, to show it by while it isn't there.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
}

impl PluggedDevice {
    /// What is wrong with it, if anything.
    pub fn check(&self) -> Result<(), String> {
        if usb_ids(&self.usb).is_none_or(|(vid, pid)| usb_key(vid, pid) != self.usb) {
            return Err(format!(
                "device.usb must be the device's vendor and product id such as \"044f:0402\", not {:?}",
                self.usb
            ));
        }
        if self.name.chars().count() > MAX_NAME {
            return Err(format!("device.name may have at most {MAX_NAME} characters"));
        }
        Ok(())
    }
}

/// A vendor and product id as rules write them: `"044f:0402"`.
pub fn usb_key(vid: u16, pid: u16) -> String {
    format!("{vid:04x}:{pid:04x}")
}

/// The vendor and product id `key` names (see [`usb_key`]).
fn usb_ids(key: &str) -> Option<(u16, u16)> {
    let (vid, pid) = key.split_once(':')?;
    let id = |s: &str| (s.len() == 4).then(|| u16::from_str_radix(s, 16).ok()).flatten();
    Some((id(vid)?, id(pid)?))
}

/// What the rules' conditions are held against: how things are at one moment.
pub struct Moment<'a> {
    /// Whether a process of this name runs.
    pub running: &'a dyn Fn(&str) -> bool,
    /// The PC's local time.
    pub time: LocalTime,
    /// A game fills the screen.
    pub fullscreen_game: bool,
    /// A program records from a microphone.
    pub microphone: bool,
    /// Whether a device with these ids is plugged in (see [`usb_key`]).
    pub plugged_in: &'a dyn Fn(&str) -> bool,
}

/// Whether a rule, as JSON, has a condition older versions don't know.
fn is_newer(rule: &Value) -> bool {
    NEWER.iter().any(|k| rule.get(k).is_some_and(|v| !v.is_null() && *v != Value::Bool(false)))
}

/// `rules` (`games.auto_profiles` as JSON) as files have them, so that an older
/// version keeps the rules it can't follow (see the module notes).
pub fn for_file(rules: &mut Value) {
    for rule in rules.as_array_mut().into_iter().flatten().filter(|r| is_newer(r)) {
        if let Some(rule) = rule.as_object_mut()
            && let Some(profile) = rule.remove("profile")
        {
            rule.insert("switch_to".into(), profile);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::AutoProfileRule;
    use serde_json::json;

    fn rule(v: Value) -> AutoProfileRule {
        serde_json::from_value(v).unwrap()
    }

    /// Nothing runs, nothing is plugged in, at noon.
    const NOTHING: Moment = Moment {
        running: &|_| false,
        time: LocalTime { weekday: 0, minute: 12 * 60 },
        fullscreen_game: false,
        microphone: false,
        plugged_in: &|_| false,
    };

    #[test]
    fn each_condition_alone_makes_a_rule() {
        let game = rule(json!({ "profile": "Game", "fullscreen_game": true }));
        let mic = rule(json!({ "profile": "Call", "microphone": true }));
        let stick = rule(json!({ "profile": "Fly", "device": { "usb": "044f:0402", "name": "HOTAS Warthog" } }));
        for r in [&game, &mic, &stick] {
            assert_eq!(r.check(), Ok(()));
            assert!(!r.applies(&NOTHING), "{r:?}");
        }
        assert!(game.applies(&Moment { fullscreen_game: true, ..NOTHING }));
        assert!(mic.applies(&Moment { microphone: true, ..NOTHING }));
        assert!(stick.applies(&Moment { plugged_in: &|d| d == "044f:0402", ..NOTHING }));
        assert!(!stick.applies(&Moment { plugged_in: &|d| d == "044f:0404", ..NOTHING }));
        // Off is off.
        assert!(!AutoProfileRule { enabled: false, ..mic }.applies(&Moment { microphone: true, ..NOTHING }));
        // One that says no to everything has no condition.
        let none = rule(json!({ "profile": "X", "fullscreen_game": false, "microphone": false, "device": null }));
        assert!(!none.has_condition() && none.check().is_err());
    }

    #[test]
    fn with_several_conditions_all_must_hold() {
        let all = rule(json!({
            "process": "dcs.exe", "profile": "Fly", "time": { "from": "18:00", "to": "23:00" },
            "fullscreen_game": true, "microphone": true, "device": { "usb": "044f:0402" }
        }));
        let evening = LocalTime::new(0, 20, 0);
        let yes = || Moment { running: &|_| true, time: evening, fullscreen_game: true, microphone: true, plugged_in: &|_| true };
        assert!(all.applies(&yes()));
        assert!(!all.applies(&Moment { running: &|_| false, ..yes() }));
        assert!(!all.applies(&Moment { time: NOTHING.time, ..yes() }));
        assert!(!all.applies(&Moment { fullscreen_game: false, ..yes() }));
        assert!(!all.applies(&Moment { microphone: false, ..yes() }));
        assert!(!all.applies(&Moment { plugged_in: &|_| false, ..yes() }));
    }

    #[test]
    fn a_device_is_named_by_its_ids() {
        assert_eq!(usb_key(0x044f, 0x0402), "044f:0402");
        let check = |usb: &str, name: &str| PluggedDevice { usb: usb.into(), name: name.into() }.check();
        assert_eq!(check("044f:0402", "HOTAS Warthog"), Ok(()));
        for bad in ["", "044f", "44f:402", "044F:0402", "044f:0402:SERIAL", "+44f:0402", "044f:04zz"] {
            assert!(check(bad, "").unwrap_err().contains("vendor and product id"), "{bad:?}");
        }
        assert!(check("044f:0402", &"x".repeat(129)).is_err());
        let e = rule(json!({ "profile": "X", "process": "a", "device": { "usb": "nope" } })).check();
        assert!(e.unwrap_err().starts_with("device.usb"));
    }

    /// What versions up to 0.2.0-beta.2 read a rule as.
    #[derive(Debug, Deserialize)]
    struct Before {
        #[serde(default)]
        process: String,
        profile: String,
    }

    #[test]
    fn older_versions_read_their_own_rules_and_none_of_the_newer() {
        let old = [json!({ "process": "aces.exe", "profile": "WT" }), json!({ "profile": "Night", "time": { "from": "22:00", "to": "07:00" } })];
        let new = [
            json!({ "profile": "Game", "fullscreen_game": true }),
            json!({ "process": "dcs.exe", "profile": "Fly", "device": { "usb": "044f:0402" } }),
        ];
        let rules: Vec<AutoProfileRule> = old.iter().chain(&new).cloned().map(rule).collect();
        let mut file = serde_json::to_value(&rules).unwrap();
        for_file(&mut file);
        let read: Vec<_> = file.as_array().unwrap().iter().map(|r| serde_json::from_value::<Before>(r.clone())).collect();
        assert_eq!((read[0].as_ref().unwrap().process.as_str(), read[0].as_ref().unwrap().profile.as_str()), ("aces.exe", "WT"));
        assert!(read[1].is_ok());
        assert!(read[2].as_ref().unwrap_err().to_string().contains("missing field `profile`"));
        assert!(read[3].is_err(), "not followed without its device");
        // This version reads all of them back.
        assert_eq!(serde_json::from_value::<Vec<AutoProfileRule>>(file).unwrap(), rules);
        // Rules an older version could have made are written as it wrote them.
        let mut plain = serde_json::to_value(&rules[..2]).unwrap();
        let before = plain.clone();
        for_file(&mut plain);
        assert_eq!(plain, before);
        assert_eq!(before[0], json!({ "enabled": true, "process": "aces.exe", "profile": "WT", "pause_devices": [] }));
    }
}
