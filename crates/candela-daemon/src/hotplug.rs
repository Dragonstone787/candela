//! The presence check: every few seconds, while the native drivers are on, the USB
//! device lists tell what is plugged in (no driver opens a device for it, see
//! [`crate::devices::DeviceManager::presence`]):
//!
//! - a running device whose interface is gone is told it was unplugged: its worker
//!   hands back what it can and ends, and the device shows as reconnecting;
//! - hardware that appeared, and devices that went away and are due to be looked
//!   for again (after a pause that grows with every attempt, and only while their
//!   hardware is there), bring an automatic rescan, which opens just those (and
//!   new LCD screens), never disturbing what runs;
//! - a Corsair hub that stopped taking commands has its USB connection reset
//!   (`usb_reset.rs`, Windows);
//! - devices that were found and couldn't be opened are opened again, less and less
//!   often (`devices/unopened.rs`), by an automatic rescan too, and so are LCD screens
//!   ([`crate::lcd::LcdManager::reopen_due`]), and the ASUS motherboard's
//!   panel ten times (`lcd/panel.rs`);
//! - Corsair memory sticks that didn't answer are looked for again a while later
//!   (`devices/ram_retry.rs`); when one answers, an automatic rescan opens the
//!   memory sticks again with it.
//!
//! On Windows, reading the HID list opens every HID device for a moment to ask what
//! it is. So there that is done only when the interfaces Windows lists changed (see
//! [`crate::devices::DeviceManager::presence`]), and the lists are read again only when Windows says a HID interface
//! or a USB device came or went (device-change notifications to the session window,
//! see `session_events.rs`), every [`FALLBACK`] in case one was missed, and at the
//! next look after a reading that missed a running device (an unplugging brings its
//! notifications at once, but it counts as unplugged only when a second reading
//! misses it too: without this that second reading waited for the fallback); the
//! other checks (devices due to be opened again, LCD screens, memory sticks) go on
//! every few seconds with the lists last read. Without the notifications (the
//! window couldn't be made, or Windows refused them) the lists are read every few
//! seconds, as elsewhere.
//!
//! Elsewhere than Windows (whose session window reports sleep and waking, see
//! `session_events.rs`) the same thread notices that the system slept: the wall
//! clock jumped further than the time that passed for the process.

use crate::config::{Config, Overrides};
use crate::devices::DeviceManager;
use crate::state::{AppState, lock};
use crate::supervise::sleep_unless_shutdown;
use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// How often the presence check looks (and, without device-change notifications,
/// reads the device lists).
pub const EVERY: Duration = Duration::from_millis(2500);
/// With device-change notifications (Windows): how often the device lists are read
/// even though none came, in case one was missed.
pub const FALLBACK: Duration = Duration::from_secs(45);

/// Device-change notifications that came (a count, see [`devices_changed`]).
static CHANGES: AtomicU64 = AtomicU64::new(0);
/// Device-change notifications come (see [`notifications_on`]).
static NOTIFIED: AtomicBool = AtomicBool::new(false);

/// A HID interface or a USB device came or went (Windows' device-change
/// notification): the next look reads the device lists.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn devices_changed() {
    CHANGES.fetch_add(1, Ordering::SeqCst);
}

/// Device-change notifications come from now on: the device lists are read when
/// one comes and every [`FALLBACK`], no longer at every look.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn notifications_on() {
    NOTIFIED.store(true, Ordering::SeqCst);
}

/// The device-change notifications so far, and whether they come at all: for a
/// [`Lookout`] of one's own.
pub fn changes() -> (u64, bool) {
    (CHANGES.load(Ordering::SeqCst), NOTIFIED.load(Ordering::SeqCst))
}

/// When the device lists are read: at the first look, at every look without
/// device-change notifications, and with them when one came since the last
/// reading or [`FALLBACK`] has passed.
#[derive(Clone, Copy, Debug, Default)]
pub struct Lookout {
    /// When the lists were last read, and the count of notifications then.
    read: Option<(Instant, u64)>,
}

impl Lookout {
    /// Whether to read the lists now, with `changes` notifications so far, and
    /// `notified` whether they come at all.
    pub fn due(&self, now: Instant, changes: u64, notified: bool) -> bool {
        match self.read {
            None => true,
            Some(_) if !notified => true,
            Some((at, seen)) => seen != changes || now.saturating_duration_since(at) >= FALLBACK,
        }
    }

    /// The lists are read now, with `changes` notifications so far (taken before
    /// reading, so one that comes meanwhile brings another reading).
    pub fn read(&mut self, now: Instant, changes: u64) {
        self.read = Some((now, changes));
    }
}

/// What the last reading of the device lists found, for the looks in between.
#[derive(Default)]
pub struct Seen {
    /// What was plugged in (`None` until the first reading).
    supported: Option<BTreeSet<String>>,
    ids: HashSet<(u16, u16)>,
    wireless: bool,
    lookout: Lookout,
    /// A running device was missing from the last reading, but not yet often enough
    /// to count as unplugged: the next look reads the lists again, notification or
    /// not (see [`crate::devices::DeviceManager::mark_vanished`]).
    recheck: bool,
}

/// The device-change notifications so far, and whether they come at all.
#[derive(Clone, Copy, Debug, Default)]
struct Notices {
    changes: u64,
    on: bool,
}

impl Seen {
    /// What is plugged in now, before the first search.
    fn before_the_first_search(devices: &DeviceManager, cfg: &Config, ov: &Overrides) -> Self {
        let mut seen = Self::default();
        if ov.hid(cfg) {
            let p = devices.presence(cfg, ov);
            // (Every interface: what the device rules describe isn't known as supported yet.)
            seen.supported = Some(p.supported.into_iter().chain(p.paths).collect());
            (seen.ids, seen.wireless) = (p.ids, p.wireless);
            // A device that isn't ready yet is asked about at the first look and once more,
            // as if this reading had never been.
            devices.forget_presence();
        }
        seen
    }

    /// One look at what is plugged in: what an automatic search is to open, and whether
    /// one is due even without any of that. `runs`: whether a lighting program runs, by
    /// its name. `first`: what is done once the lists are read, before that is decided.
    fn look(
        &mut self,
        devices: &DeviceManager,
        (cfg, ov): (&Config, &Overrides),
        notices: Notices,
        now: Instant,
        runs: &dyn Fn(&str) -> bool,
        first: &dyn Fn(),
    ) -> (BTreeSet<String>, bool) {
        let hid = ov.hid(cfg);
        let mut new = BTreeSet::new();
        if !hid {
            *self = Self::default();
        } else if self.recheck || self.lookout.due(now, notices.changes, notices.on) {
            self.lookout.read(now, notices.changes);
            let p = devices.presence(cfg, ov);
            self.recheck = devices.mark_vanished(&p.paths);
            if let Some(before) = self.supported.as_ref() {
                new = p.supported.difference(before).cloned().collect();
            }
            self.supported = Some(p.supported);
            self.ids = p.ids;
            self.wireless = p.wireless;
        }
        if !new.is_empty() {
            tracing::info!("plugged in: {}", new.iter().cloned().collect::<Vec<_>>().join(", "));
        }
        if hid {
            first();
        }
        // Blocking for up to about a second while it looks.
        let ram = hid && devices.ram_retry_due(now) && devices.retry_ram(cfg, now);
        let openrgb = devices.openrgb_due(&ov.openrgb(cfg), now);
        let due = devices.reconnect_due(now, &self.ids, self.wireless) || ram || openrgb;
        // Devices that couldn't be opened before: like new ones.
        if let Some(there) = self.supported.as_ref() {
            new.extend(devices.unopened_due(now, there, self.wireless, runs));
        }
        (new, due)
    }
}

/// A wall-clock jump this much larger than the time that passed (by the process's
/// own clock, which stands still while the system sleeps) means the system slept.
#[cfg_attr(windows, allow(dead_code))]
pub const SLEPT: Duration = Duration::from_secs(10);

/// What is plugged in before the first search for devices, for [`spawn`]: what comes
/// while that search runs is new to the first look, instead of having been there.
pub fn before_the_first_search(state: &AppState) -> Seen {
    let cfg = lock(&state.config).clone();
    Seen::before_the_first_search(&state.devices, &cfg, &state.overrides)
}

/// Starts the presence check's thread, with what was plugged in before the first search.
pub fn spawn(state: Arc<AppState>, seen: Seen) {
    let started = std::thread::Builder::new()
        .name("devices-watch".into())
        .spawn(move || run(&state, seen));
    if let Err(e) = started {
        tracing::error!("cannot start the presence check: {e}");
    }
}

/// Tells from two readings of two clocks whether the system slept in between: the
/// time awake and the time since the start including sleep. On Linux these are
/// `CLOCK_MONOTONIC` and `CLOCK_BOOTTIME`, whose difference grows only while the
/// system sleeps, so a wall clock set right (a time server after an empty board
/// battery) isn't taken for a wake.
#[derive(Clone, Copy, Debug)]
pub struct SleepWatch {
    awake: Duration,
    total: Duration,
}

impl SleepWatch {
    #[cfg(test)]
    pub fn new(awake: Duration, total: Duration) -> Self {
        Self { awake, total }
    }

    /// The clocks now.
    #[cfg_attr(windows, allow(dead_code))]
    pub fn now() -> Self {
        let (awake, total) = clocks();
        Self { awake, total }
    }

    /// Takes the clocks' readings; true when the time with sleep moved [`SLEPT`]
    /// further than the time awake since the last reading.
    #[cfg_attr(windows, allow(dead_code))]
    pub fn slept(&mut self, awake: Duration, total: Duration) -> bool {
        let passed = awake.saturating_sub(self.awake);
        let with_sleep = total.saturating_sub(self.total);
        *self = Self { awake, total };
        with_sleep > passed + SLEPT
    }

    /// [`SleepWatch::slept`] with the clocks now.
    #[cfg_attr(windows, allow(dead_code))]
    pub fn slept_now(&mut self) -> bool {
        let (awake, total) = clocks();
        self.slept(awake, total)
    }
}

/// The time awake and the time with sleep, since the system started.
#[cfg(target_os = "linux")]
fn clocks() -> (Duration, Duration) {
    let read = |clock: libc::clockid_t| {
        let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
        // SAFETY: a valid clock id and a pointer to a timespec of our own.
        if unsafe { libc::clock_gettime(clock, &mut t) } != 0 {
            return Duration::ZERO;
        }
        Duration::new(u64::try_from(t.tv_sec).unwrap_or(0), u32::try_from(t.tv_nsec).unwrap_or(0))
    };
    (read(libc::CLOCK_MONOTONIC), read(libc::CLOCK_BOOTTIME))
}

/// Elsewhere the process's own clock and the wall clock since the first reading:
/// a wall clock set back counts as no sleep.
#[cfg(not(target_os = "linux"))]
#[cfg_attr(windows, allow(dead_code))]
fn clocks() -> (Duration, Duration) {
    use std::time::SystemTime;
    static START: std::sync::OnceLock<(Instant, SystemTime)> = std::sync::OnceLock::new();
    let (mono, wall) = *START.get_or_init(|| (Instant::now(), SystemTime::now()));
    (mono.elapsed(), SystemTime::now().duration_since(wall).unwrap_or_default())
}

/// `last`: what the device lists said at the last reading.
fn run(state: &Arc<AppState>, mut last: Seen) {
    #[cfg_attr(windows, allow(unused_mut, unused_variables))]
    let mut clocks = SleepWatch::now();
    let mut guard = crate::supervise::Guard::new("the presence check");
    while sleep_unless_shutdown(state, EVERY) {
        if let Err(pause) = guard.run(|| look(state, &mut last, &mut clocks))
            && !sleep_unless_shutdown(state, pause)
        {
            return;
        }
    }
}

/// One look at the device lists: rescans for what was plugged in, and reopens
/// what is due.
#[cfg_attr(windows, allow(unused_variables))]
fn look(state: &Arc<AppState>, last: &mut Seen, clocks: &mut SleepWatch) {
    #[cfg(not(windows))]
    if clocks.slept_now() {
        crate::session_events::resumed(state);
    }
    // Going to sleep: the devices were just let go of for it, and all of them are started
    // afresh when the PC wakes.
    if crate::session_events::asleep(state) {
        return;
    }
    // A screen's firmware is written: what was plugged in is found afterwards.
    if state.lcds.firmware.search_waits() {
        return;
    }
    let cfg = lock(&state.config).clone();
    let (changes, on) = changes();
    let notices = Notices { changes, on };
    let runs = |app: &str| crate::vendors::running_apps(&state.game_ctx.processes.running()).contains(app);
    let now = Instant::now();
    // Before what is due is opened: a hung hub is reset first.
    let reset = || crate::usb_reset::look(state);
    let (new, due) = last.look(&state.devices, (&cfg, &state.overrides), notices, now, &runs, &reset);
    // Armoury Crate may hold the motherboard's panel: asked only while that has trouble.
    if state.lcds.panel_in_trouble() && state.game_ctx.processes.ready() {
        state.lcds.armoury(runs(crate::vendors::ARMOURY_APP), now);
    }
    if new.is_empty() && !due && !state.lcds.reopen_due(now) {
        return;
    }
    // A scan may take a while (a device's start-up queries); the next look
    // comes after it.
    state.rescan_auto(new);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{DeviceSettings, HandTo};
    use crate::devices::testing::{FAST, FakeUsb};
    use crate::devices::{ScanKind, Timing};

    const COOLER: &str = "test:cooler";
    const MOUSE: &str = "test:mouse";

    /// The presence check over devices that are only made up: looks every 2.5 s on a clock
    /// of its own, and searches as [`look`] has the service do.
    struct Watch {
        usb: FakeUsb,
        devices: DeviceManager,
        cfg: Config,
        seen: Seen,
        t0: Instant,
        looks: u32,
        /// The lighting programs that run.
        programs: Vec<&'static str>,
    }

    impl Watch {
        /// A mouse that opens, and a cooler of `driver` that doesn't, before any search.
        fn new(driver: &'static str) -> Self {
            let usb = FakeUsb::new(&[("hid-mouse", MOUSE, "roccat"), ("hid-cooler", COOLER, driver)]);
            usb.change("hid-cooler", |d| d.why = Some("timed out"));
            Self {
                devices: usb.manager(Timing { not_answering: Duration::from_secs(30), ..FAST }),
                usb,
                cfg: Config { hid: true, ..Config::default() },
                seen: Seen::default(),
                t0: Instant::now(),
                looks: 0,
                programs: Vec::new(),
            }
        }

        fn search(&self, kind: &ScanKind) {
            self.devices.scan(&self.cfg, &Overrides::default(), &[], kind);
        }

        /// Looks for another `secs`; the times it searched at, in tenths of a second.
        fn on(&mut self, secs: u32) -> Vec<u32> {
            let mut searched = Vec::new();
            for _ in 0..secs * 2 / 5 {
                self.looks += 1;
                let runs = |app: &str| self.programs.contains(&app);
                let now = self.t0 + EVERY * self.looks;
                let ov = Overrides::default();
                let (new, due) = self.seen.look(&self.devices, (&self.cfg, &ov), Notices::default(), now, &runs, &|| ());
                if !new.is_empty() || due {
                    self.search(&ScanKind::Auto { new });
                    searched.push(self.looks * 25);
                }
            }
            searched
        }

        fn open(&self) -> Vec<String> {
            let running = self.devices.snapshot().into_iter().filter(|d| d.status.state != crate::devices::WorkerState::Stopped);
            let mut ids: Vec<String> = running.map(|d| d.info.id).collect();
            ids.sort();
            ids
        }
    }

    impl Drop for Watch {
        fn drop(&mut self) {
            self.devices.stop_all();
        }
    }

    #[test]
    fn a_device_that_could_not_be_opened_is_opened_by_a_later_look() {
        let mut w = Watch::new("nzxt");
        w.search(&ScanKind::User);
        assert_eq!(w.open(), [MOUSE]);
        assert_eq!(w.on(100), [125, 425], "10 s after the search, then 30 s later");
        w.usb.change("hid-cooler", |d| d.why = None);
        assert_eq!(w.on(100), [1325], "and 90 s later");
        assert_eq!(w.open(), [COOLER, MOUSE]);
        assert!(w.on(4000).is_empty());
        assert_eq!(*w.usb.tried.lock().unwrap(), ["hid-mouse", "hid-cooler", "hid-cooler", "hid-cooler", "hid-cooler"]);
        assert_eq!(w.usb.made(MOUSE).len(), 1, "what runs is left alone");
    }

    /// The search a look brought doesn't find the device in its own list.
    #[test]
    fn a_device_missing_for_a_moment_is_opened_by_the_next_look() {
        let mut w = Watch::new("nzxt");
        w.search(&ScanKind::User);
        w.usb.change("hid-cooler", |d| (d.why, d.missed) = (None, true));
        assert_eq!((w.on(20), w.open()), (vec![125], vec![MOUSE.to_string()]));
        w.usb.change("hid-cooler", |d| d.missed = false);
        assert_eq!((w.on(30), w.open()), (vec![425], vec![COOLER.to_string(), MOUSE.to_string()]));
    }

    #[test]
    fn a_device_turned_off_or_with_another_program_is_not_opened_by_a_look() {
        let mut w = Watch::new("nzxt");
        w.cfg.devices.insert(COOLER.into(), DeviceSettings { enabled: false, ..Default::default() });
        w.search(&ScanKind::User);
        assert!(w.on(4000).is_empty(), "turned off");

        let mut w = Watch::new("nzxt");
        let hand_to = Some(HandTo { app: "NZXT CAM".into(), ..Default::default() });
        w.cfg.devices.insert(COOLER.into(), DeviceSettings { hand_to, ..Default::default() });
        w.programs = vec!["NZXT CAM"];
        w.search(&ScanKind::User);
        assert!(w.on(100).is_empty(), "NZXT CAM has it");
        w.programs.clear();
        assert_eq!(w.on(10), [1025], "it ended");

        // Corsair's hubs: opening one takes it from whatever program runs it.
        let mut w = Watch::new("corsair_icue_link");
        w.search(&ScanKind::User);
        assert_eq!(w.on(20_000), [125, 425, 1325]);
    }

    /// Candela crashed and was started again; only its fan control knows of the pump.
    #[test]
    fn a_device_whose_fans_candela_sets_is_opened_within_two_minutes() {
        let mut w = Watch::new("nzxt");
        let fixed = crate::fans::FanConfig { mode: crate::fans::FanMode::Fixed, ..Default::default() };
        w.cfg.fans.insert(COOLER.into(), [("pump".to_string(), fixed)].into());
        w.search(&ScanKind::User);
        assert_eq!(w.on(500), [125, 425, 1325, 2525, 3725, 4925]);
    }

    /// It ran, got in trouble, and its driver hangs while the user looks for devices: the
    /// search can't open it, and takes it off the list.
    #[test]
    fn a_device_that_is_still_let_go_of_at_a_users_search_is_opened_later() {
        let mut w = Watch::new("nzxt");
        w.usb.change("hid-cooler", |d| d.why = None);
        w.search(&ScanKind::User);
        let log = w.usb.made(COOLER).remove(0);
        {
            let mut l = log.lock().unwrap();
            l.fail = Some(|| candela_core::DeviceError::Io("pipe".into()));
            l.slow_start = Some(Duration::from_millis(900));
        }
        let status = |w: &Watch| w.devices.snapshot().into_iter().find(|d| d.info.id == COOLER).map(|d| d.status.state);
        let t = Instant::now();
        while status(&w) != Some(crate::devices::WorkerState::Error) {
            assert!(t.elapsed() < Duration::from_secs(5), "in trouble");
            for i in 0..w.devices.len() {
                w.devices.post_frame(i, vec![candela_core::Rgb::WHITE; 4]);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        // (It is being started again by now.)
        std::thread::sleep(FAST.restart_max);
        w.search(&ScanKind::User);
        assert_eq!(w.open(), [MOUSE], "its old worker still has it");
        assert_eq!((w.on(20), w.open()), (vec![125], vec![MOUSE.to_string()]), "and still at the first try");
        std::thread::sleep(Duration::from_millis(1000));
        assert_eq!(w.on(30), [425]);
        assert_eq!((w.open(), w.usb.made(COOLER).len()), (vec![COOLER.to_string(), MOUSE.to_string()], 2));
    }

    /// "Reconnect" on a device whose old worker takes long to let go of it: the user's
    /// search that follows can't open it yet, keeps it listed as reconnecting, and a look
    /// opens it once that worker has ended.
    #[test]
    fn a_device_reconnected_while_it_is_let_go_of_is_opened_once_that_has_ended() {
        let mut w = Watch::new("nzxt");
        w.usb.change("hid-cooler", |d| d.why = None);
        w.search(&ScanKind::User);
        assert_eq!(w.open(), [COOLER, MOUSE]);
        w.usb.made(COOLER)[0].lock().unwrap().slow_stop = Some(Duration::from_millis(1200));
        w.devices.close_to_reconnect(COOLER, true).unwrap();
        w.search(&ScanKind::User);
        assert_eq!(health(&w, COOLER), Some(crate::devices::Health::Reconnecting));
        std::thread::sleep(Duration::from_millis(1500));
        assert_eq!(w.on(5), [25]);
        assert_eq!((w.open(), w.usb.made(COOLER).len()), (vec![COOLER.to_string(), MOUSE.to_string()], 2));
    }

    /// The same for a device turned off and on again while its old worker lets go of it.
    #[test]
    fn a_device_turned_on_again_while_it_is_let_go_of_is_opened_once_that_has_ended() {
        let mut w = Watch::new("nzxt");
        w.usb.change("hid-cooler", |d| d.why = None);
        w.search(&ScanKind::User);
        w.usb.made(COOLER)[0].lock().unwrap().slow_stop = Some(Duration::from_millis(1200));
        w.cfg.devices.insert(COOLER.into(), DeviceSettings { enabled: false, ..Default::default() });
        w.search(&ScanKind::User);
        w.cfg.devices.insert(COOLER.into(), DeviceSettings::default());
        w.search(&ScanKind::User);
        assert_eq!(health(&w, COOLER), Some(crate::devices::Health::Reconnecting));
        std::thread::sleep(Duration::from_millis(1500));
        assert_eq!(w.on(5), [25]);
        assert_eq!((w.open(), w.usb.made(COOLER).len()), (vec![COOLER.to_string(), MOUSE.to_string()], 2));
    }

    fn health(w: &Watch, id: &str) -> Option<crate::devices::Health> {
        w.devices.snapshot().into_iter().find(|d| d.info.id == id).map(|d| d.status.health)
    }

    /// The PC starts: a device isn't ready to say what it is, neither before the first
    /// search nor at the first look, and nothing says so when it is.
    #[test]
    fn a_device_that_is_not_ready_at_the_first_look_is_asked_once_more() {
        let mut w = Watch::new("nzxt");
        w.usb.change("hid-cooler", |d| (d.why, d.missed, d.waking) = (None, true, true));
        w.seen = Seen::before_the_first_search(&w.devices, &w.cfg, &Overrides::default());
        w.search(&ScanKind::User);
        assert!(w.on(3).is_empty());
        w.usb.change("hid-cooler", |d| (d.missed, d.waking) = (false, false));
        assert_eq!((w.on(3), w.open()), (vec![50], vec![COOLER.to_string(), MOUSE.to_string()]));
    }

    /// Plugged in while the first search ran: new to the first look, which is no second
    /// reading of what was there before.
    #[test]
    fn what_comes_during_the_first_search_is_opened_by_the_first_look() {
        let mut w = Watch::new("nzxt");
        w.seen.supported = Some(["hid-mouse".to_string()].into());
        w.usb.change("hid-cooler", |d| (d.why, d.missed) = (None, true));
        w.search(&ScanKind::User);
        w.usb.change("hid-cooler", |d| d.missed = false);
        assert_eq!((w.on(10), w.open()), (vec![25], vec![COOLER.to_string(), MOUSE.to_string()]));
    }

    /// Going to sleep the devices were let go of: nothing is opened until it wakes.
    #[test]
    fn nothing_is_looked_for_while_the_pc_goes_to_sleep() {
        let dir = std::env::temp_dir().join(format!("candela-hotplug-sleep-{}", std::process::id()));
        let usb = FakeUsb::new(&[("hid-mouse", MOUSE, "roccat")]);
        let mut state = AppState::new(Config { hid: true, ..Config::default() }, dir.join("config.json"), Overrides::default());
        Arc::get_mut(&mut state).expect("nobody else has it").devices = usb.manager(FAST);
        let mut seen = before_the_first_search(&state);
        assert!(seen.supported.as_ref().is_some_and(|s| s.contains("hid-mouse")));
        let readings = || usb.readings.load(Ordering::SeqCst);
        let mut clocks = SleepWatch::now();
        crate::session_events::suspending(&state);
        look(&state, &mut seen, &mut clocks);
        assert_eq!(readings(), 1, "only the one before the first search");
        crate::session_events::resumed(&state);
        look(&state, &mut seen, &mut clocks);
        assert_eq!(readings(), 2);
        assert!(usb.tried.lock().unwrap().is_empty(), "nothing new, so nothing is opened");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn time_with_sleep_beyond_the_time_awake_is_a_sleep() {
        let secs = Duration::from_secs;
        let (a0, t0) = (secs(100), secs(100));
        let mut watch = SleepWatch::new(a0, t0);
        // Both clocks moved alike: awake.
        assert!(!watch.slept(a0 + secs(3), t0 + secs(3)));
        // The time awake stood still for a while the time with sleep went on: asleep.
        assert!(watch.slept(a0 + secs(6), t0 + secs(3 + 3 + 600)));
        // A little apart: not a sleep.
        assert!(!watch.slept(a0 + secs(9), t0 + secs(606 + 8)));
    }

    /// A wall clock set forward (a time server after an empty board battery) moves
    /// neither clock the watch reads: no wake, so the devices aren't started anew.
    #[cfg(target_os = "linux")]
    #[test]
    fn the_watch_doesnt_read_the_wall_clock() {
        let mut watch = SleepWatch::now();
        let (awake, total) = clocks();
        assert!(total >= awake, "the time with sleep is never behind");
        assert!(!watch.slept_now());
    }

    #[test]
    fn without_notifications_the_lists_are_read_at_every_look() {
        let t0 = Instant::now();
        let mut lookout = Lookout::default();
        assert!(lookout.due(t0, 0, false), "the first look");
        lookout.read(t0, 0);
        assert!(lookout.due(t0 + EVERY, 0, false));
    }

    #[test]
    fn with_notifications_the_lists_are_read_when_one_came_or_rarely() {
        let t0 = Instant::now();
        let mut lookout = Lookout::default();
        assert!(lookout.due(t0, 0, true), "the first look reads them");
        lookout.read(t0, 0);
        assert!(!lookout.due(t0 + EVERY, 0, true), "nothing came: not read");
        assert!(lookout.due(t0 + EVERY, 1, true), "one came: read");
        lookout.read(t0 + EVERY, 1);
        assert!(!lookout.due(t0 + EVERY * 2, 1, true));
        assert!(lookout.due(t0 + EVERY + FALLBACK, 1, true), "the fallback");
    }

    #[test]
    fn a_notification_during_a_reading_brings_another() {
        let t0 = Instant::now();
        let mut lookout = Lookout::default();
        // The count is taken before the lists are read; one more came meanwhile.
        lookout.read(t0, 3);
        assert!(lookout.due(t0 + EVERY, 4, true));
    }
}
