//! Holding a device's lighting still while a game runs (`game_hold.rs` decides
//! when): its worker keeps the device and gets no frames, so the device keeps its
//! last colours and nothing is sent to it. Devices without a keep-alive (SMBus
//! drivers, OpenRGB) then see no traffic at all: a worker that would start its
//! device again after an error waits for the hold to end, and an SMBus device
//! whose bus was lost isn't opened afresh until then (it counts as one to hold).
//! Letting go wakes the render loop, so the device takes its colours at once.
//!
//! A hold that begins at a dark moment of an effect would leave the device dark for
//! the whole game: then it gets frames for up to [`WAIT`] more, and the hold begins
//! with a bright one ([`bright_enough`]). The same goes for a device that shows no
//! frame yet since it started: opened afresh, started again or woken from sleep, it
//! shows what its start left (often nothing). One that starts while it is held gets
//! frames the same way, once for each start, and is held again. Lighting that is
//! meant to be dark is held dark when the wait is over.

use super::{DeviceManager, DeviceSource, Managed, lock_status};
use candela_core::{DeviceInfo, DeviceKind, Rgb};
use std::collections::BTreeSet;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

/// How long a hold waits at most for a brighter frame than an almost black one.
const WAIT: Duration = Duration::from_secs(4);
/// A frame whose brightest channel is below this is almost black.
const DARK: u8 = 24;
/// A frame this bright is held at once.
const BRIGHT: u8 = 96;

/// The brightest channel of a frame.
pub(super) fn level(frame: &[Rgb]) -> u8 {
    frame.iter().map(|c| c.r.max(c.g).max(c.b)).max().unwrap_or(0)
}

/// Whether a hold that waits for light may begin with the frame of brightness
/// `now`, after one of `before`: it is bright, or as bright as this effect gets
/// (it becomes darker again).
pub(super) fn bright_enough(before: Option<u8>, now: Option<u8>) -> bool {
    now.is_some_and(|n| n >= BRIGHT || (n >= DARK && before.is_some_and(|b| b > n)))
}

/// A hold that waits for the device to show a bright frame.
#[derive(Clone, Copy, Debug)]
pub(super) struct Wait {
    /// It begins then at the latest.
    pub until: Instant,
    /// The device's starts when the wait began: another start has a wait of its own.
    starts: u64,
}

impl Managed {
    /// How often the device was started.
    fn starts(&self) -> u64 {
        lock_status(&self.status).starts
    }

    /// Holds its lighting still, or lets it go.
    pub(super) fn hold(&mut self, on: bool) {
        self.waits = None;
        if on {
            self.held_starts = self.starts();
        } else {
            // The next frame has nothing to do with the last one.
            self.level = None;
        }
        self.held = on;
        self.mailbox.held.store(on, Ordering::SeqCst);
        if self.thread.is_some() {
            tracing::info!(
                "{}: {}",
                self.said(),
                if on { "lighting held still while a game runs" } else { "lighting moves again" }
            );
        }
    }

    /// Whether a hold may not begin yet: the device runs and hasn't taken frames for
    /// `shown` since it started, or shows an almost black one, and the wait for a
    /// brighter one isn't over.
    fn waits_for_light(&mut self, shown: Duration) -> bool {
        // One that is paused, or whose worker ended, gets no frames.
        if !self.running() || self.paused {
            return false;
        }
        if self.waits.is_none() && self.mailbox.shown_for(shown) && self.level.is_some_and(|l| l >= DARK) {
            return false;
        }
        let (now, starts) = (Instant::now(), self.starts());
        let wait = match self.waits {
            Some(w) if w.starts == starts => w,
            _ => Wait { until: now + WAIT, starts },
        };
        self.waits = Some(wait);
        now < wait.until
    }
}

impl DeviceManager {
    /// The devices that run (enabled, worker up) whose lighting goes over the
    /// SMBus, by id (see [`on_smbus`]), and those whose bus was lost and is to be
    /// opened afresh: opening it sends the device its start.
    pub fn smbus_lighting(&self) -> BTreeSet<String> {
        self.lock()
            .iter()
            .filter(|d| {
                on_smbus(d.source, &d.info)
                    && (d.running() || (d.origin == super::Origin::Smbus && d.health().reopens()))
            })
            .map(|d| d.info.id.clone())
            .collect()
    }

    /// Holds exactly the lighting of the devices with these ids still and lets
    /// all others go. The set is kept and applied again after every rescan. Asked
    /// for every second, which also ends the wait for a brighter frame.
    pub fn set_held(&self, ids: &BTreeSet<String>) {
        let mut devices = self.lock();
        *self.held.lock().unwrap_or_else(|e| e.into_inner()) = ids.clone();
        self.apply_held(&mut devices);
    }

    /// Whether every listed device of `ids` is held now: none still gets frames
    /// before its hold begins.
    pub fn all_held(&self, ids: &[String]) -> bool {
        self.lock().iter().all(|d| d.held || !ids.contains(&d.info.id))
    }

    /// Marks the devices of the held set (pass the locked list).
    pub(super) fn apply_held(&self, devices: &mut [Managed]) {
        let ids = self.held.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let mut let_go = false;
        for d in devices {
            if !ids.contains(&d.info.id) {
                d.waits = None;
                if d.held {
                    d.hold(false);
                    let_go = true;
                }
                continue;
            }
            if d.held {
                if d.held_starts == d.starts() {
                    continue;
                }
                // Started since (woken from sleep, resumed): it shows nothing yet.
                d.hold(false);
                let_go = true;
            }
            if !d.waits_for_light(self.timing.shown) {
                d.hold(true);
            }
        }
        if let_go {
            self.wake.wake();
        }
    }

    /// The lighting is dimmed now: the screen is off or the PC locked (see
    /// [`DeviceManager::set_dim`]).
    pub fn dimmed(&self) -> bool {
        f32::from_bits(self.dim.load(Ordering::Relaxed)) < 1.0
    }
}

/// Whether a device's lighting goes over the SMBus or I²C: that of Candela's own
/// SMBus drivers (graphics cards, RAM) and OpenRGB's devices there, whose
/// location OpenRGB starts with `I2C` (memory is always there). Demo graphics
/// cards and memory stand in for them.
pub(crate) fn on_smbus(source: DeviceSource, info: &DeviceInfo) -> bool {
    match source {
        DeviceSource::Smbus => true,
        DeviceSource::Openrgb => {
            let loc = info.location.trim_start().to_ascii_lowercase();
            loc.starts_with("i2c") || loc.starts_with("smbus") || info.kind == DeviceKind::Memory
        }
        DeviceSource::Virtual => matches!(info.kind, DeviceKind::Gpu | DeviceKind::Memory),
        // The motherboard's fan headers have no lighting to hold.
        DeviceSource::Hid | DeviceSource::Network | DeviceSource::SuperIo => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Config, Overrides};

    fn info(kind: DeviceKind, location: &str) -> DeviceInfo {
        DeviceInfo {
            id: "x".into(),
            name: "X".into(),
            vendor: String::new(),
            kind,
            driver: "openrgb".into(),
            location: location.into(),
            serial: None,
            firmware: None,
            product: None,
        }
    }

    #[test]
    fn smbus_lighting_is_known_by_its_source_or_place() {
        assert!(on_smbus(DeviceSource::Smbus, &info(DeviceKind::Gpu, "piix4 0x2a")));
        assert!(on_smbus(DeviceSource::Openrgb, &info(DeviceKind::Gpu, "I2C: PIIX4, address 0x2A")));
        assert!(on_smbus(DeviceSource::Openrgb, &info(DeviceKind::Motherboard, " SMBus: 0x40")));
        assert!(on_smbus(DeviceSource::Openrgb, &info(DeviceKind::Memory, "")));
        assert!(!on_smbus(DeviceSource::Openrgb, &info(DeviceKind::Gpu, "HID: \\\\?\\hid#vid_0b05")));
        assert!(!on_smbus(DeviceSource::Hid, &info(DeviceKind::Gpu, "")));
        assert!(!on_smbus(DeviceSource::SuperIo, &info(DeviceKind::Motherboard, "Super I/O at 0x2E")));
        assert!(on_smbus(DeviceSource::Virtual, &info(DeviceKind::Memory, "")));
        assert!(!on_smbus(DeviceSource::Virtual, &info(DeviceKind::Keyboard, "")));
    }

    /// Frames the worker of demo device `id` wrote.
    fn written(m: &DeviceManager, id: &str) -> u64 {
        m.snapshot().into_iter().find(|d| d.info.id == id).unwrap().status.frames
    }

    /// Posts frames of new colours to `id` for a while; true when one was written.
    fn feed(m: &DeviceManager, id: &str, wait: Duration) -> bool {
        let snap = m.snapshot();
        let (index, d) = snap.iter().enumerate().find(|(_, d)| d.info.id == id).unwrap();
        let leds: usize = d.zones.iter().map(|z| z.led_count).sum();
        let before = written(m, id);
        let deadline = Instant::now() + wait;
        let mut k = 0u8;
        while Instant::now() < deadline {
            k = k.wrapping_add(1);
            // Bright, so a hold doesn't wait for light.
            m.post_frame(index, vec![Rgb::new(k, 200, 3); leds]);
            std::thread::sleep(Duration::from_millis(20));
            if written(m, id) > before {
                return true;
            }
        }
        false
    }

    #[test]
    fn a_dark_moment_waits_for_the_effect_s_light() {
        let frame = [Rgb::BLACK, Rgb::new(3, 40, 7)];
        assert_eq!((level(&frame), level(&[])), (40, 0));
        assert!(bright_enough(Some(0), Some(200)), "a flash");
        assert!(!bright_enough(Some(30), Some(40)), "getting brighter: wait for more");
        assert!(bright_enough(Some(60), Some(58)), "as bright as it gets");
        assert!(!bright_enough(Some(23), Some(10)) && !bright_enough(Some(50), Some(3)), "dark again");
    }

    #[test]
    fn a_hold_never_begins_with_a_dark_frame_while_a_brighter_one_comes() {
        let m = DeviceManager::with_timing(crate::devices::testing::FAST);
        let cfg = Config { demo: true, ..Default::default() };
        m.rescan(&cfg, &Overrides { no_hid: true, ..Default::default() }, &[]);
        let post = |level: u8| m.post_color("virtual:gpu", Rgb::new(level, 0, 0));
        let held = || m.snapshot().iter().any(|d| d.info.id == "virtual:gpu" && d.held);
        let gpu = BTreeSet::from(["virtual:gpu".to_string()]);
        m.light_up(&gpu);
        // Dark: it waits, then holds the bright frame, and none after it.
        post(2);
        m.set_held(&gpu);
        assert!(!held(), "waits");
        post(30);
        m.set_held(&gpu);
        assert!(!held(), "still getting brighter");
        post(180);
        assert!(held());
        post(0);
        let level_of = || m.lock().iter().find(|d| d.info.id == "virtual:gpu").unwrap().level;
        assert_eq!(level_of(), Some(180), "a held device gets no more frames");
        m.set_held(&BTreeSet::new());
        // Let go while it waits: nothing is left of the wait.
        post(0);
        m.set_held(&gpu);
        m.set_held(&BTreeSet::new());
        post(180);
        assert!(!held());
        // Dark all the time: held as it is once the wait is over.
        post(0);
        m.set_held(&gpu);
        assert!(!held());
        m.end_waits();
        m.set_held(&gpu);
        assert!(held());
        m.stop_all();
    }

    fn is_held(m: &DeviceManager, id: &str) -> bool {
        m.snapshot().iter().any(|d| d.info.id == id && d.held)
    }

    /// Posts bright frames, looking as `game_hold.rs` does, until `id` is held.
    fn feed_until_held(m: &DeviceManager, id: &str) {
        let ids = BTreeSet::from([id.to_string()]);
        let deadline = Instant::now() + Duration::from_secs(30);
        while !is_held(m, id) {
            assert!(Instant::now() < deadline, "{id} isn't held");
            m.post_color(id, Rgb::WHITE);
            m.set_held(&ids);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// A device found again while a game holds the lighting shows it before it
    /// holds: not what its start left, nor the black a fade begins with.
    #[test]
    fn a_device_opened_during_a_hold_shows_the_lighting_first() {
        let m = DeviceManager::with_timing(crate::devices::testing::FAST);
        let mut cfg = Config { demo: true, ..Default::default() };
        let ov = Overrides { no_hid: true, ..Default::default() };
        let gpu = BTreeSet::from(["virtual:gpu".to_string()]);
        m.rescan(&cfg, &ov, &[]);
        m.light_up(&gpu);
        m.set_held(&gpu);
        assert!(is_held(&m, "virtual:gpu"));
        let reopen = |cfg: &mut Config| {
            for on in [false, true] {
                cfg.devices.entry("virtual:gpu".into()).or_default().enabled = on;
                m.rescan(cfg, &ov, &[]);
            }
            // Its thread starts it a moment later, and a start begins the wait anew.
            let deadline = Instant::now() + Duration::from_secs(30);
            while m.lock().iter().any(|d| d.info.id == "virtual:gpu" && lock_status(&d.status).state != crate::devices::WorkerState::Running) {
                assert!(Instant::now() < deadline, "it doesn't start");
                std::thread::sleep(Duration::from_millis(2));
            }
        };
        reopen(&mut cfg);
        assert!(!is_held(&m, "virtual:gpu"), "it shows no frame yet");
        assert!(!m.all_held(&["virtual:gpu".into()]));
        // Black frames of a fade: still not, however long it has taken frames.
        for level in [0, 0, 5, 30, 60] {
            m.post_color("virtual:gpu", Rgb::new(level, 0, 0));
            std::thread::sleep(Duration::from_millis(20));
            m.set_held(&gpu);
            assert!(!is_held(&m, "virtual:gpu"), "at {level}");
        }
        m.post_color("virtual:gpu", Rgb::WHITE);
        assert!(is_held(&m, "virtual:gpu") && m.all_held(&["virtual:gpu".into()]));
        // (The count of frames is brought up to date once a second.)
        std::thread::sleep(Duration::from_millis(1300));
        assert!(!feed(&m, "virtual:gpu", Duration::from_millis(1200)), "held: nothing more is written");

        // Lighting that is off: held dark once the wait is over, and not let go again.
        reopen(&mut cfg);
        // (Its worker counts its start a moment after the rescan, and a wait begun
        // before that begins afresh: the wait ended below has to be the one that counts.)
        let runs = |m: &DeviceManager| {
            let running = crate::devices::WorkerState::Running;
            m.snapshot().iter().any(|d| d.info.id == "virtual:gpu" && d.status.state == running)
        };
        let deadline = Instant::now() + Duration::from_secs(30);
        while !runs(&m) {
            assert!(Instant::now() < deadline, "its worker didn't start");
            std::thread::sleep(Duration::from_millis(5));
        }
        m.post_color("virtual:gpu", Rgb::BLACK);
        m.set_held(&gpu);
        assert!(!is_held(&m, "virtual:gpu"));
        m.end_waits();
        for _ in 0..3 {
            m.set_held(&gpu);
            assert!(is_held(&m, "virtual:gpu"));
        }
        m.stop_all();
    }

    /// Woken from sleep in the middle of a game, a held device was started afresh:
    /// it takes frames once more, then holds.
    #[test]
    fn a_held_device_that_starts_again_shows_the_lighting_and_holds_again() {
        let m = DeviceManager::with_timing(crate::devices::testing::FAST);
        let (dev, log) = crate::devices::testing::Flaky::new("ram");
        m.adopt(Box::new(dev), &Default::default());
        let ram = BTreeSet::from(["ram".to_string()]);
        m.light_up(&ram);
        m.set_held(&ram);
        assert!(is_held(&m, "ram"));
        m.suspend_all(Duration::from_secs(1));
        m.wake_all();
        let deadline = Instant::now() + Duration::from_secs(30);
        while log.lock().unwrap().starts < 2 || is_held(&m, "ram") {
            assert!(Instant::now() < deadline, "it isn't let go for its new start");
            m.set_held(&ram);
            std::thread::sleep(Duration::from_millis(5));
        }
        let before = log.lock().unwrap().frames;
        feed_until_held(&m, "ram");
        std::thread::sleep(Duration::from_millis(100));
        let frames = log.lock().unwrap().frames;
        assert!(frames > before, "it took the lighting");
        for _ in 0..5 {
            m.set_held(&ram);
            m.post_color("ram", Rgb::new(1, 200, 1));
            std::thread::sleep(Duration::from_millis(10));
            assert!(is_held(&m, "ram"), "once for each start");
        }
        assert_eq!(log.lock().unwrap().frames, frames, "held: nothing is written");
        m.stop_all();
    }

    /// A game starts while a device's worker is about to start it again after
    /// errors: it is started and shows the lighting, then holds.
    #[test]
    fn a_device_being_restarted_when_the_hold_begins_isnt_left_off() {
        let m = DeviceManager::with_timing(crate::devices::testing::FAST);
        let (dev, log) = crate::devices::testing::Flaky::new("ram");
        m.adopt(Box::new(dev), &Default::default());
        let ram = BTreeSet::from(["ram".to_string()]);
        m.light_up(&ram);
        log.lock().unwrap().fail = Some(|| candela_core::DeviceError::Io("no acknowledge".into()));
        let deadline = Instant::now() + Duration::from_secs(30);
        while log.lock().unwrap().stops == 0 {
            assert!(Instant::now() < deadline, "its session doesn't end");
            m.post_color("ram", Rgb::WHITE);
            std::thread::sleep(Duration::from_millis(2));
        }
        log.lock().unwrap().fail = None;
        let before = log.lock().unwrap().frames;
        feed_until_held(&m, "ram");
        let log = log.lock().unwrap();
        assert!(log.starts >= 2 && log.frames > before, "{} starts", log.starts);
        drop(log);
        m.stop_all();
    }

    #[test]
    fn a_held_device_gets_no_frames_until_it_is_let_go() {
        let m = DeviceManager::with_timing(crate::devices::testing::FAST);
        let cfg = Config {
            demo: true,
            ..Default::default()
        };
        let ov = Overrides {
            no_hid: true,
            ..Default::default()
        };
        m.rescan(&cfg, &ov, &[]);
        let smbus = m.smbus_lighting();
        assert!(smbus.contains("virtual:gpu") && smbus.contains("virtual:ram1"), "{smbus:?}");
        assert!(!smbus.contains("virtual:keyboard"), "{smbus:?}");
        assert!(feed(&m, "virtual:gpu", Duration::from_secs(3)), "it takes frames");
        m.light_up(&BTreeSet::from(["virtual:gpu".to_string()]));

        m.set_held(&BTreeSet::from(["virtual:gpu".to_string()]));
        assert!(m.snapshot().iter().any(|d| d.info.id == "virtual:gpu" && d.held));
        assert!(!feed(&m, "virtual:gpu", Duration::from_millis(300)), "held: nothing written");
        assert!(feed(&m, "virtual:ram1", Duration::from_secs(3)), "the others aren't held");

        // Kept through a rescan, and let go of on request.
        m.rescan(&cfg, &ov, &[]);
        assert!(m.snapshot().iter().any(|d| d.info.id == "virtual:gpu" && d.held));
        m.set_held(&BTreeSet::new());
        assert!(!m.snapshot().iter().any(|d| d.held));
        assert!(feed(&m, "virtual:gpu", Duration::from_secs(3)), "it moves again");
        m.stop_all();
    }
}
