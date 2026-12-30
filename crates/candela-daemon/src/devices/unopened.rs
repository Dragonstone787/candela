//! Devices that were found and couldn't be opened: another program held the lock of
//! their bus, an answer got lost, or they weren't ready yet (the PC just started). They
//! aren't in the list, so nothing else would try them again, and a cooler would keep the
//! speeds a killed Candela left it at. So the presence check (`hotplug.rs`) has each
//! opened again while it stays plugged in: after 10 s, then after pauses that grow to an
//! hour, or only to two minutes where fan control sets its fans. A user's search tries it
//! at once and starts afresh.
//!
//! What another program may have is left to it: a device the user turned off isn't tried
//! again, and one that goes to a program while that runs (`handoff.rs`) not until it
//! ends. Corsair's hubs are taken from whatever program runs them each time they are
//! opened (`candela_drivers::opening_takes`): they aren't tried while their maker's
//! program runs, and only three times, unless fan control sets their fans. A keyboard
//! whose opening was given up because another program uses it
//! (`candela_drivers::opens_later`) is tried every 15 s while that goes on. Such a try
//! comes after the pause that program began has ended: what keeps it from sending is that
//! it listens 2 s before its first request, and is given up again, with nothing sent, when
//! it hears the program.
//!
//! What was found and not opened, and why, is kept for the Devices page too
//! (`GET /api/devices/unopened`): in the list it isn't.

use super::{DeviceManager, ScanKind};
use crate::config::Config;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::MutexGuard;
use std::time::{Duration, Instant};

/// Stands for the wireless controller, whose devices are opened together.
pub(super) const WIRELESS: &str = "usb:wireless";
/// Each pause is this many times the one before, up to [`LONGEST`] times the first, or
/// [`LONGEST_FANS`] times where fan control sets the device's fans.
const GROWS: u32 = 3;
const LONGEST: u32 = 360;
const LONGEST_FANS: u32 = 12;
/// How often a device is tried again that each try takes from another program.
const TAKES: u32 = 3;
/// The pause before a device another program uses is tried again; it doesn't grow.
const BUSY: Duration = Duration::from_secs(15);

/// What is remembered of them, by path.
#[derive(Default)]
pub(super) struct Unopened {
    again: HashMap<String, Again>,
    /// Those the log has a warning of, also devices in the list that are tried again.
    warned: HashSet<String>,
    /// What the user hears of those a driver knows.
    said: BTreeMap<String, Said>,
}

/// A device that was found and not opened, as the Devices page shows it.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct Said {
    pub name: String,
    pub why: String,
    /// Another program uses it, so it was left alone; it is opened once that ends.
    pub busy: bool,
}

/// When such a device is opened again, the pause that led there, and how often it was.
struct Again {
    due: Instant,
    pause: Duration,
    tries: u32,
    known: Known,
}

/// What a scan knows of a device it couldn't open.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Known {
    /// The user turned it off.
    pub off: bool,
    /// The program it goes to while that runs (`DeviceSettings::hand_to`).
    pub goes_to: Option<String>,
    /// Fan control sets its fans.
    pub fans: bool,
    /// Its maker, if opening it takes it from a program that runs it.
    pub takes: Option<&'static str>,
    /// Its opening was given up because another program uses it.
    pub busy: bool,
}

impl Known {
    /// From the settings of the ids it may have.
    pub fn by_ids(cfg: &Config, ids: &[String]) -> Self {
        let settings = || ids.iter().filter_map(|id| cfg.devices.get(id));
        let whole = settings().filter_map(|d| d.hand_to.as_ref()).find(|h| h.parts.is_empty());
        Self {
            off: settings().any(|d| !d.enabled),
            goes_to: whole.map(|h| h.app.clone()),
            fans: cfg.fans.iter().any(|(id, fans)| ids.contains(id) && managed(fans)),
            takes: None,
            busy: false,
        }
    }

    /// Of a device of `driver` whose id can't be told: fan control may set its fans if it
    /// sets those of one by this driver that doesn't run now.
    pub fn by_driver(cfg: &Config, driver: &str, running: &HashSet<String>) -> Self {
        let missing = |id: &str| id.split(':').next() == Some(driver) && !running.contains(id);
        Self { fans: cfg.fans.iter().any(|(id, fans)| missing(id) && managed(fans)), ..Self::default() }
    }
}

fn managed(fans: &BTreeMap<String, crate::fans::FanConfig>) -> bool {
    fans.values().any(crate::fans::FanConfig::managed)
}

/// One device a scan tried to open.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Try {
    pub path: String,
    pub opened: bool,
    /// `None`: the scan couldn't even see what it is.
    pub known: Option<Known>,
}

/// Whether an automatic scan for `new` paths looks for this one. The wireless
/// controller's come under the paths of its two dongles.
pub(super) fn asked(new: &BTreeSet<String>, path: &str) -> bool {
    new.contains(path) || (path == WIRELESS && new.iter().any(|p| p.starts_with("usb:")))
}

impl DeviceManager {
    fn unopened(&self) -> MutexGuard<'_, Unopened> {
        self.unopened.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Says why a device wasn't opened: a warning the first time and at a user's search,
    /// as it may go on for long. Whether it was one.
    pub(super) fn log_unopened(&self, kind: &ScanKind, name: &str, path: &str, why: &str) -> bool {
        let news = self.unopened().warned.insert(path.to_string()) || *kind == ScanKind::User;
        if news {
            tracing::warn!("{name} at {path}: {why}");
        } else {
            tracing::debug!("{name} at {path}: {why}");
        }
        news
    }

    /// Keeps what the user hears of a device that wasn't opened.
    pub(super) fn say_unopened(&self, path: &str, name: &str, why: &str, busy: bool) {
        // Many drivers begin with its name.
        let why = why.strip_prefix(name).and_then(|w| w.strip_prefix(": ")).unwrap_or(why);
        let said = Said { name: name.to_string(), why: why.to_string(), busy };
        self.unopened().said.insert(path.to_string(), said);
    }

    /// The devices that are plugged in and that Candela couldn't open. One in the list,
    /// which tells of its trouble there, isn't among them.
    pub fn unopened_now(&self) -> Vec<Said> {
        let said = self.unopened().said.clone();
        let devices = self.lock();
        let listed: HashSet<&str> = devices.iter().filter_map(|d| d.origin.usb_path()).collect();
        said.into_iter().filter(|(path, _)| !listed.contains(path.as_str())).map(|(_, s)| s).collect()
    }

    /// Takes what a scan tried to open and whether that worked. `left`: the paths it left
    /// alone because their device runs, is turned off or is handed back.
    pub(super) fn tried(&self, tried: &[Try], left: &dyn Fn(&str) -> bool, kind: &ScanKind, now: Instant) {
        let opened: BTreeSet<&str> = tried.iter().filter(|t| t.opened).map(|t| t.path.as_str()).collect();
        let user = *kind == ScanKind::User;
        let wanted = |path: &str| match kind {
            ScanKind::User => true,
            ScanKind::Auto { new } => asked(new, path),
        };
        let mut unopened = self.unopened();
        let Unopened { again, warned, said } = &mut *unopened;
        warned.retain(|p| !opened.contains(p.as_str()));
        // (A user's search tries everything: what it didn't try has no driver any more.)
        let failed = |p: &str| tried.iter().any(|t| t.path == p && t.known.as_ref().is_none_or(|k| !k.off));
        said.retain(|p, _| !opened.contains(p.as_str()) && !(wanted(p) && left(p)) && (!user || failed(p)));
        // One that was looked for and not even tried stays, unless it was left alone: this
        // scan's own list may have missed it for a moment.
        again.retain(|p, _| !opened.contains(p.as_str()) && !(wanted(p) && left(p)));
        let first = self.timing.not_answering / 3;
        // (An automatic scan also tries whatever has the ids of a listed device that went
        // away. That one has pauses of its own.)
        for t in tried.iter().filter(|t| !opened.contains(t.path.as_str()) && wanted(&t.path)) {
            let path = &t.path;
            let before = again.remove(path).filter(|_| !user);
            let known = t.known.clone().or_else(|| before.as_ref().map(|b| b.known.clone())).unwrap_or_default();
            if known.off {
                tracing::debug!("{path}: turned off; not tried again until the next search");
                said.remove(path);
                continue;
            }
            let next = match before {
                Some(b) if known.takes.is_some() && !known.fans && b.tries >= TAKES => {
                    tracing::info!("{path}: not opened; not tried again until the next search, as that would take it from another program each time");
                    continue;
                }
                _ if known.busy => {
                    if !before.as_ref().is_some_and(|b| b.known.busy) {
                        tracing::info!(
                            "{path}: not opened while another program uses it; trying again every {} s",
                            BUSY.as_secs()
                        );
                    }
                    let tries = before.map_or(0, |b| b.tries);
                    Again { due: now + BUSY, pause: BUSY, tries, known }
                }
                Some(b) => Again { known, ..b },
                None => {
                    tracing::info!("{path}: not opened; trying again in {} s, then less and less often", first.as_secs());
                    Again { due: now + first, pause: first, tries: 0, known }
                }
            };
            again.insert(path.clone(), next);
        }
    }

    /// The devices to be opened again now, by path, for the next automatic scan. Each has
    /// its next, longer pause from here on. One that isn't plugged in any more (`there`,
    /// and `wireless` for the wireless controller) is forgotten: when it is back it is
    /// new. One that another program has by now waits until it ends (`runs`: whether a
    /// lighting program runs, by its name).
    pub fn unopened_due(
        &self,
        now: Instant,
        there: &BTreeSet<String>,
        wireless: bool,
        runs: &dyn Fn(&str) -> bool,
    ) -> BTreeSet<String> {
        let first = self.timing.not_answering / 3;
        let mut unopened = self.unopened();
        let still = |path: &str| if path == WIRELESS { wireless } else { there.contains(path) };
        unopened.again.retain(|p, _| still(p));
        unopened.warned.retain(|p| still(p));
        unopened.said.retain(|p, _| still(p));
        let elsewhere = |k: &Known| {
            k.goes_to.as_deref().is_some_and(runs) || k.takes.is_some_and(|maker| self.managed_by(maker).is_some())
        };
        let due = unopened.again.iter_mut().filter(|(_, a)| a.due <= now && !elsewhere(&a.known));
        due.map(|(path, a)| {
            let longest = first * if a.known.fans { LONGEST_FANS } else { LONGEST };
            if !a.known.busy {
                a.pause = (a.pause * GROWS).min(longest);
            }
            a.due = now + a.pause;
            a.tries += 1;
            path.clone()
        })
        .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{DeviceSettings, HandTo};
    use crate::fans::{FanConfig, FanMode};

    const S: Duration = Duration::from_secs(1);
    /// Every pause is as it is for the user; nothing is left alone.
    const NONE: &dyn Fn(&str) -> bool = &|_| false;

    fn set(paths: &[&str]) -> BTreeSet<String> {
        paths.iter().map(|p| p.to_string()).collect()
    }

    fn auto(new: &[&str]) -> ScanKind {
        ScanKind::Auto { new: set(new) }
    }

    fn results(tried: &[(&str, bool)]) -> Vec<Try> {
        tried.iter().map(|(p, ok)| Try { path: p.to_string(), opened: *ok, known: Some(Known::default()) }).collect()
    }

    /// A cooler that wasn't opened, of which this is known.
    fn known(known: Known) -> Vec<Try> {
        vec![Try { path: "cooler".into(), opened: false, known: Some(known) }]
    }

    /// Everything plugged in, the seconds after `t0` at which "cooler" is opened again,
    /// looking every 2.5 s, when no try gets anywhere.
    fn tries_of(m: &DeviceManager, t0: Instant, until: u64, failed: &[Try]) -> Vec<u64> {
        let looks = (1..).map(|n| S * 5 * n / 2).take_while(|t| *t <= S * until as u32);
        let mut out = Vec::new();
        for t in looks {
            let due = m.unopened_due(t0 + t, &set(&["cooler"]), false, NONE);
            if !due.is_empty() {
                assert_eq!(due, set(&["cooler"]));
                m.tried(failed, NONE, &ScanKind::Auto { new: due }, t0 + t);
                out.push(t.as_secs());
            }
        }
        out
    }

    fn tries(m: &DeviceManager, t0: Instant, until: u64) -> Vec<u64> {
        tries_of(m, t0, until, &results(&[("cooler", false)]))
    }

    #[test]
    fn one_that_was_not_opened_is_tried_again_and_less_and_less_often() {
        let (m, t0) = (DeviceManager::default(), Instant::now());
        m.tried(&results(&[("cooler", false), ("mouse", true)]), NONE, &ScanKind::User, t0);
        assert_eq!(tries(&m, t0, 5 * 3600), [10, 40, 130, 400, 1210, 3640, 7240, 10840, 14440]);
        // The user looks for devices: it was tried just now, and soon again.
        let t1 = t0 + S * 20_000;
        m.tried(&results(&[("cooler", false)]), NONE, &ScanKind::User, t1);
        assert_eq!(tries(&m, t1, 60), [10, 40]);
    }

    #[test]
    fn once_opened_unplugged_or_left_alone_it_is_not_tried_again() {
        let (m, t0) = (DeviceManager::default(), Instant::now());
        let failed = results(&[("cooler", false)]);
        m.tried(&failed, NONE, &ScanKind::User, t0);
        m.tried(&results(&[("cooler", true)]), NONE, &auto(&["cooler"]), t0 + S * 10);
        assert!(tries(&m, t0, 600).is_empty(), "opened");
        // Another part of the same device had the same trouble, and the device runs.
        m.tried(&results(&[("cooler", false), ("cooler", true)]), NONE, &ScanKind::User, t0);
        assert!(tries(&m, t0, 600).is_empty(), "opened by another driver");
        m.tried(&failed, NONE, &ScanKind::User, t0);
        assert!(m.unopened_due(t0 + S * 60, &set(&["mouse"]), true, NONE).is_empty());
        assert!(tries(&m, t0, 600).is_empty(), "unplugged");
        // Plugged in again it is new, and tried by its path.
        m.tried(&failed, NONE, &auto(&["cooler"]), t0);
        assert_eq!(tries(&m, t0, 60), [10, 40]);
        // Handed back or turned off meanwhile, or another part of it runs.
        m.tried(&[], &|p| p == "cooler", &auto(&["cooler"]), t0 + S * 60);
        assert!(tries(&m, t0 + S * 60, 600).is_empty());
    }

    #[test]
    fn what_was_not_opened_is_told_until_it_is_opened_unplugged_or_turned_off() {
        let (m, t0) = (DeviceManager::default(), Instant::now());
        let names = || m.unopened_now().iter().map(|s| s.name.clone()).collect::<Vec<_>>();
        let failed = |known: Known| vec![Try { path: "keyboard".into(), opened: false, known: Some(known) }];
        let say = || m.say_unopened("keyboard", "Keychron Q6 HE 8K", "Keychron Q6 HE 8K: no reply", false);
        say();
        m.tried(&failed(Known::default()), NONE, &ScanKind::User, t0);
        let said = Said { name: "Keychron Q6 HE 8K".into(), why: "no reply".into(), busy: false };
        assert_eq!(m.unopened_now(), [said], "its name isn't said twice");
        // A search for something else says nothing of it.
        m.tried(&results(&[("mouse", true)]), NONE, &auto(&["mouse"]), t0);
        assert_eq!(names(), ["Keychron Q6 HE 8K"]);
        m.tried(&results(&[("keyboard", true)]), NONE, &auto(&["keyboard"]), t0);
        assert!(names().is_empty(), "opened");
        say();
        m.unopened_due(t0, &set(&["mouse"]), false, NONE);
        assert!(names().is_empty(), "unplugged");
        say();
        m.tried(&failed(Known { off: true, ..Known::default() }), NONE, &ScanKind::User, t0);
        assert!(names().is_empty(), "turned off");
        // Its module was turned off, so no driver looks at it any more.
        say();
        m.tried(&[], NONE, &ScanKind::User, t0);
        assert!(names().is_empty(), "nothing drives it");
    }

    /// A search's own list can miss a device for a moment, or there is none at all: it is
    /// still plugged in, and still tried.
    #[test]
    fn one_a_search_did_not_see_is_not_forgotten() {
        let (m, t0) = (DeviceManager::default(), Instant::now());
        m.tried(&results(&[("cooler", false)]), NONE, &ScanKind::User, t0);
        let there = set(&["cooler", "mouse"]);
        let due = m.unopened_due(t0 + S * 10, &there, false, NONE);
        assert_eq!(due, set(&["cooler"]));
        m.tried(&[], NONE, &ScanKind::Auto { new: due }, t0 + S * 10);
        assert_eq!(tries(&m, t0, 200), [40, 130]);
        // The user's search has no list of what is on USB.
        m.tried(&[], NONE, &ScanKind::User, t0 + S * 200);
        assert_eq!(tries(&m, t0, 401), [400], "as if it had not been");
        // An automatic one hasn't: what was plugged in just now is looked at soon.
        let blind = |p: &str| Try { path: p.into(), opened: false, known: None };
        m.tried(&[blind("cooler")], NONE, &auto(&["cooler"]), t0);
        assert!(!tries(&m, t0, 4000).is_empty());
    }

    /// Turned off it may be another program's: only a search the user asks for tries it.
    #[test]
    fn one_that_is_turned_off_is_left_alone() {
        let (m, t0) = (DeviceManager::default(), Instant::now());
        let mut cfg = Config::default();
        cfg.devices.insert("cooler:by-port".into(), DeviceSettings { enabled: false, ..Default::default() });
        let ids = ["cooler:serial".to_string(), "cooler:by-port".to_string()];
        m.tried(&known(Known::by_ids(&cfg, &ids)), NONE, &ScanKind::User, t0);
        assert!(tries(&m, t0, 4000).is_empty());
        // (Only the cooler: another one of its kind isn't.)
        m.tried(&known(Known::by_ids(&cfg, &ids[..1])), NONE, &ScanKind::User, t0);
        assert_eq!(tries(&m, t0, 60), [10, 40]);
    }

    /// "Hand it to iCUE": not while that runs, and at once when it ends.
    #[test]
    fn one_that_goes_to_a_program_waits_until_it_ends() {
        let (m, t0) = (DeviceManager::default(), Instant::now());
        let mut cfg = Config::default();
        let hand_to = Some(HandTo { app: "iCUE".into(), ..Default::default() });
        cfg.devices.insert("cooler".into(), DeviceSettings { hand_to, ..Default::default() });
        let failed = known(Known::by_ids(&cfg, &["cooler".to_string()]));
        m.tried(&failed, NONE, &ScanKind::User, t0);
        let there = set(&["cooler"]);
        assert!(m.unopened_due(t0 + S * 100, &there, false, &|app| app == "iCUE").is_empty());
        assert_eq!(m.unopened_due(t0 + S * 100, &there, false, &|app| app == "Other"), there);
        // Only some of its parts go there: the device stays with Candela.
        let parts = cfg.devices.get_mut("cooler").and_then(|d| d.hand_to.as_mut()).unwrap();
        parts.parts = vec!["s19".into()];
        assert_eq!(Known::by_ids(&cfg, &["cooler".to_string()]), Known::default());
    }

    fn fixed_fan() -> BTreeMap<String, FanConfig> {
        let one = |mode| FanConfig { mode, duty: Some(50.0), ..Default::default() };
        [("fan1".to_string(), one(FanMode::Unmanaged)), ("pump".to_string(), one(FanMode::Fixed))].into()
    }

    /// A pump that follows no temperature until its device is opened doesn't wait an hour.
    #[test]
    fn one_whose_fans_candela_sets_is_tried_every_two_minutes() {
        let (m, t0) = (DeviceManager::default(), Instant::now());
        let mut cfg = Config::default();
        cfg.fans.insert("nzxt:cooler".into(), fixed_fan());
        let failed = known(Known::by_ids(&cfg, &["nzxt:cooler".to_string()]));
        assert!(failed[0].known.as_ref().unwrap().fans);
        m.tried(&failed, NONE, &ScanKind::User, t0);
        assert_eq!(tries_of(&m, t0, 650, &failed), [10, 40, 130, 250, 370, 490, 610]);
        // Its id isn't known: any device by its driver that doesn't run.
        let runs = |ids: &[&str]| ids.iter().map(|i| i.to_string()).collect::<HashSet<_>>();
        assert!(Known::by_driver(&cfg, "nzxt", &runs(&["nzxt:other"])).fans);
        assert!(!Known::by_driver(&cfg, "nzxt", &runs(&["nzxt:cooler"])).fans);
        assert!(!Known::by_driver(&cfg, "nz", &runs(&[])).fans);
        cfg.fans.get_mut("nzxt:cooler").unwrap().remove("pump");
        assert!(!Known::by_driver(&cfg, "nzxt", &runs(&[])).fans, "none is set");
    }

    /// A Corsair hub leaves iCUE, or FanControl, each time it is opened.
    #[test]
    fn one_that_is_taken_from_another_program_each_time_is_tried_three_times() {
        let (mut m, t0) = (DeviceManager::default(), Instant::now());
        let hub = |fans| known(Known { takes: Some("Corsair"), fans, ..Known::default() });
        m.tried(&hub(false), NONE, &ScanKind::User, t0);
        assert_eq!(tries_of(&m, t0, 20_000, &hub(false)), [10, 40, 130]);
        // Candela drives its fans: on and on.
        m.tried(&hub(true), NONE, &ScanKind::User, t0);
        assert_eq!(tries_of(&m, t0, 500, &hub(true)), [10, 40, 130, 250, 370, 490]);
        // Not while iCUE runs, and at once when it ends.
        m = DeviceManager::default();
        m.tried(&hub(true), NONE, &ScanKind::User, t0);
        let icue = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        let runs = std::sync::Arc::clone(&icue);
        m.set_managed_by(std::sync::Arc::new(move |vendor: &str| {
            (vendor == "Corsair" && runs.load(std::sync::atomic::Ordering::SeqCst)).then_some("iCUE")
        }));
        assert!(tries_of(&m, t0, 3000, &hub(true)).is_empty());
        icue.store(false, std::sync::atomic::Ordering::SeqCst);
        assert_eq!(m.unopened_due(t0 + S * 3001, &set(&["cooler"]), false, NONE), set(&["cooler"]));
    }

    /// A keyboard another program talks to: tried again soon, at a pace that doesn't grow
    /// while that goes on, and less and less often after, when it fails otherwise.
    #[test]
    fn one_another_program_uses_is_tried_every_15_s() {
        let (m, t0) = (DeviceManager::default(), Instant::now());
        let busy = known(Known { busy: true, ..Known::default() });
        m.tried(&busy, NONE, &ScanKind::User, t0);
        assert_eq!(tries_of(&m, t0, 100, &busy), [15, 30, 45, 60, 75, 90]);
        let failed = known(Known::default());
        assert_eq!(tries_of(&m, t0, 400, &failed), [105, 120, 165, 300]);
        // It fails otherwise first, then another program uses it.
        let m = DeviceManager::default();
        m.tried(&failed, NONE, &ScanKind::User, t0);
        assert_eq!(tries_of(&m, t0, 50, &failed), [10, 40]);
        m.tried(&busy, NONE, &auto(&["cooler"]), t0 + S * 50);
        assert_eq!(tries_of(&m, t0 + S * 50, 50, &busy), [15, 30, 45]);
    }

    /// A listed device that went away is tried again by its ids, with its own pauses.
    #[test]
    fn a_device_in_the_list_is_not_tried_twice_as_often() {
        let (m, t0) = (DeviceManager::default(), Instant::now());
        m.tried(&results(&[("cooler", false)]), NONE, &auto(&["mouse"]), t0);
        assert!(tries(&m, t0, 600).is_empty());
        // Its twin that never was opened keeps its turn meanwhile.
        m.tried(&results(&[("cooler", false)]), NONE, &ScanKind::User, t0);
        for n in 1..4 {
            m.tried(&results(&[("cooler", false)]), NONE, &auto(&[]), t0 + S * n);
        }
        assert_eq!(tries(&m, t0, 60), [10, 40]);
    }

    #[test]
    fn the_log_warns_once_until_it_opens_or_is_plugged_in_again() {
        let (m, t0) = (DeviceManager::default(), Instant::now());
        let warns = |kind: &ScanKind| m.log_unopened(kind, "Cooler", "cooler", "timed out");
        assert!(warns(&auto(&[])) && !warns(&auto(&[])) && !warns(&auto(&["cooler"])));
        assert!(warns(&ScanKind::User), "the user looks for it");
        assert!(!warns(&auto(&["cooler"])));
        m.tried(&results(&[("cooler", true)]), NONE, &auto(&["cooler"]), t0);
        assert!(warns(&auto(&[])) && !warns(&auto(&[])), "it ran meanwhile");
        m.unopened_due(t0, &set(&["mouse"]), false, NONE);
        assert!(warns(&auto(&["cooler"])), "it was unplugged meanwhile");
    }

    #[test]
    fn the_wireless_controller_counts_as_one() {
        let (m, t0) = (DeviceManager::default(), Instant::now());
        let (failed, none) = (results(&[(WIRELESS, false)]), BTreeSet::new());
        // Plugged in just now: its fans aren't heard yet.
        m.tried(&failed, NONE, &auto(&["usb:0416:8040:1-2"]), t0);
        assert!(m.unopened_due(t0 + S * 5, &none, true, NONE).is_empty());
        let due = m.unopened_due(t0 + S * 10, &none, true, NONE);
        assert_eq!(due, set(&[WIRELESS]));
        assert!(asked(&due, WIRELESS) && !asked(&set(&["COM5"]), WIRELESS));
        m.tried(&results(&[(WIRELESS, true)]), NONE, &ScanKind::Auto { new: due }, t0 + S * 10);
        assert!(m.unopened_due(t0 + S * 600, &none, true, NONE).is_empty());
        m.tried(&failed, NONE, &ScanKind::User, t0);
        assert!(m.unopened_due(t0 + S * 600, &none, false, NONE).is_empty(), "unplugged");
    }
}
