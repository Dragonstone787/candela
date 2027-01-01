//! Each device's look for the time the PC sleeps or is off (see `sleep_lighting.rs`),
//! sent by its worker: after the fans' exit settings, within one deadline for all
//! devices, and then nothing until the device wakes. A device that shows a look when
//! the service ends keeps it: it isn't stopped.

use super::{Command, DeviceManager, REPLY_TIMEOUT};
use crate::sleep_lighting::SleepLook;
use candela_core::SleepLighting;
use std::collections::HashMap;
use std::sync::mpsc;
use std::time::{Duration, Instant};

impl DeviceManager {
    /// What device `id` can show while the PC sleeps or is off.
    pub fn sleep_lighting(&self, id: &str) -> Option<SleepLighting> {
        self.lock().iter().find(|d| d.info.id == id).map(|d| d.sleep.clone())
    }

    /// The PC is about to sleep: as [`DeviceManager::suspend_all`], and then the
    /// devices with a look in `looks` (one they offer) show it. One deadline, `wait`,
    /// for all; returns the names of the devices that weren't done by then. Those
    /// are skipped: a look whose turn comes after the deadline isn't shown.
    pub fn sleep_all(&self, wait: Duration, looks: &HashMap<String, SleepLook>) -> Vec<String> {
        self.send_looks(wait, looks, true)
    }

    /// The service ends (signing out, shutting down), after the fans were handed
    /// back: the devices with a look show it and keep it. As
    /// [`DeviceManager::sleep_all`] otherwise.
    pub fn show_sleep_looks(&self, wait: Duration, looks: &HashMap<String, SleepLook>) -> Vec<String> {
        self.send_looks(wait, looks, false)
    }

    fn send_looks(&self, wait: Duration, looks: &HashMap<String, SleepLook>, suspend: bool) -> Vec<String> {
        let by = Instant::now() + wait;
        let pending: Vec<(String, mpsc::Receiver<()>)> = self
            .lock()
            .iter()
            .filter(|d| d.running())
            .filter_map(|d| {
                let look = looks.get(&d.info.id).filter(|l| !l.is_keep() && l.offered(&d.sleep));
                if look.is_none() && !suspend {
                    return None;
                }
                // The worker answers in order: the last command's answer is the one
                // waited for.
                let (tx, rx) = mpsc::channel();
                if suspend {
                    let reply = if look.is_some() { mpsc::channel().0 } else { tx.clone() };
                    d.mailbox.post_command(Command::Suspend { reply });
                }
                if let Some(look) = look {
                    d.mailbox.post_command(Command::Sleep {
                        look: look.clone(),
                        frame_dim: d.frame_dim,
                        by,
                        reply: tx,
                    });
                }
                Some((d.info.name.clone(), rx))
            })
            .collect();
        pending
            .into_iter()
            .filter(|(_, rx)| rx.recv_timeout(by.saturating_duration_since(Instant::now())).is_err())
            .map(|(name, _)| name)
            .collect()
    }

    /// The PC woke by itself and nobody may be there (`session_events::resumed`):
    /// every device wakes but those that only light and show a look for the sleep
    /// (`looks`), which keep it; returns those, by id, for [`DeviceManager::wake`].
    pub fn wake_all_but_looks(&self, looks: &HashMap<String, SleepLook>) -> Vec<String> {
        let mut held = Vec::new();
        for d in self.lock().iter().filter(|d| d.running()) {
            if keeps_its_look(looks.get(&d.info.id), &d.sleep, !d.fan_channels.is_empty()) {
                held.push(d.info.id.clone());
            } else {
                d.mailbox.post_command(Command::Wake);
            }
        }
        held
    }

    /// Wakes the running devices among `ids` (see [`DeviceManager::wake_all_but_looks`]).
    pub fn wake(&self, ids: &[String]) {
        for d in self.lock().iter().filter(|d| d.running() && ids.contains(&d.info.id)) {
            d.mailbox.post_command(Command::Wake);
        }
    }

    /// Has running device `id` write `effect` into its flash, to play while the PC
    /// sleeps: only when the user chooses it.
    pub fn store_sleep_effect(&self, id: &str, effect: &str) -> Result<(), String> {
        let rx = {
            let devices = self.lock();
            let d = devices
                .iter()
                .find(|d| d.info.id == id)
                .ok_or_else(|| format!("no device {id}"))?;
            if !d.running() {
                return Err("the device is off or failed: it keeps this effect itself, so turn it on first".into());
            }
            let (tx, rx) = mpsc::channel();
            d.mailbox.post_command(Command::StoreSleepEffect {
                effect: effect.to_string(),
                reply: tx,
            });
            rx
        };
        rx.recv_timeout(REPLY_TIMEOUT)
            .map_err(|_| "device did not answer".to_string())?
    }
}

/// Whether a device keeps its look for the sleep after the PC woke by itself: it shows
/// one it offers (`look`, of its `choices`), and has no fans or pumps, which must run
/// as fan control says from the wake on.
fn keeps_its_look(look: Option<&SleepLook>, choices: &SleepLighting, fans: bool) -> bool {
    !fans && look.is_some_and(|l| !l.is_keep() && l.offered(choices))
}

#[cfg(test)]
mod tests {
    use super::super::testing::FAST;
    use super::super::{FanRequest, WorkerState};
    use super::*;
    use crate::config::{Config, DeviceSettings, Overrides};
    use crate::state::AppState;
    use candela_core::virtual_device::VirtualDevice;
    use candela_core::{
        Capabilities, Device, DeviceInfo, DeviceResult, FanChannel, FanSet, Rgb, SleepShow, ZoneInfo,
        ZoneLayout,
    };
    use std::sync::{Arc, Mutex};

    type Log = Arc<Mutex<Vec<String>>>;

    /// A device with a pump that writes down what it is told, in order. Handing
    /// its pump back and showing a look take `slow` each.
    struct Sleeper {
        info: DeviceInfo,
        zones: Vec<ZoneInfo>,
        log: Log,
        slow: Duration,
        /// It has a pump (else it only lights).
        fans: bool,
    }

    impl Sleeper {
        fn new(id: &str, name: &str, slow: Duration) -> (Self, Log) {
            let mut info = VirtualDevice::fan(id, name).info().clone();
            info.id = id.to_string();
            let log = Log::default();
            let zones = vec![ZoneInfo::new("Fan", 2, ZoneLayout::Ring)];
            (Self { info, zones, log: Arc::clone(&log), slow, fans: true }, log)
        }

        fn lights_only(mut self) -> Self {
            self.fans = false;
            self
        }

        fn note(&self, what: String) {
            self.log.lock().unwrap().push(what);
        }
    }

    impl Device for Sleeper {
        fn info(&self) -> &DeviceInfo {
            &self.info
        }
        fn zones(&self) -> &[ZoneInfo] {
            &self.zones
        }
        fn capabilities(&self) -> Capabilities {
            Capabilities::live(200.0)
        }
        fn start(&mut self) -> DeviceResult<()> {
            self.note("start".into());
            Ok(())
        }
        fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
            self.note(format!("frame {}", colors[0].to_hex()));
            Ok(())
        }
        fn stop(&mut self) -> DeviceResult<()> {
            self.note("stop".into());
            Ok(())
        }
        fn fan_channels(&self) -> Vec<FanChannel> {
            if self.fans { vec![FanChannel::pump("pump", "Pump", 50.0)] } else { Vec::new() }
        }
        fn set_fan(&mut self, _channel: &str, set: FanSet) -> DeviceResult<()> {
            if set == FanSet::Release {
                std::thread::sleep(self.slow);
            }
            self.note(format!("fan {set:?}"));
            Ok(())
        }
        fn sleep_lighting(&self) -> SleepLighting {
            SleepLighting::off_and_dim()
                .with_effect("rainbow", "Rainbow")
                .with_stored_effect("saved", "Saved effect")
        }
        fn show_sleep(&mut self, show: &SleepShow<'_>) -> DeviceResult<()> {
            std::thread::sleep(self.slow);
            self.note(match show {
                SleepShow::Off => "off".into(),
                SleepShow::Dim { level, last } => format!("dim {level} of {}", last[0].to_hex()),
                SleepShow::Effect(id) => format!("effect {id}"),
            });
            Ok(())
        }
        fn store_sleep_effect(&mut self, id: &str) -> DeviceResult<()> {
            self.note(format!("store {id}"));
            Ok(())
        }
    }

    fn wait_until(what: &str, mut ok: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(30);
        while !ok() {
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// A manager running these sleepers.
    fn running(devices: Vec<Sleeper>) -> DeviceManager {
        let m = DeviceManager::with_timing(FAST);
        for d in devices {
            m.adopt(Box::new(d), &DeviceSettings::default());
        }
        wait_until("running", || m.snapshot().iter().all(|d| d.status.state == WorkerState::Running));
        m
    }

    /// One fan-control tick for every device's pump, with full speed as its exit
    /// setting; then the logs are emptied. (Right before the sleep: after a short
    /// silence the fan dead-man would set full speed.)
    fn fan_tick(m: &DeviceManager, logs: &[&Log]) {
        let requests = m
            .snapshot()
            .into_iter()
            .map(|d| FanRequest {
                device: d.info.id,
                sets: vec![("pump".into(), FanSet::Duty(60.0))],
                exit: vec![("pump".into(), Some(FanSet::Duty(100.0)))],
                owed: false,
            })
            .collect();
        for (_, r) in m.fan_tick(requests, Duration::from_secs(2)) {
            assert!(!r.unwrap().paused);
        }
        for log in logs {
            take(log);
        }
    }

    fn take(log: &Log) -> Vec<String> {
        std::mem::take(&mut *log.lock().unwrap())
    }

    fn looks(of: &[(&str, SleepLook)]) -> HashMap<String, SleepLook> {
        of.iter().map(|(id, l)| (id.to_string(), l.clone())).collect()
    }

    #[test]
    fn going_to_sleep_hands_the_fans_back_first_then_shows_the_look() {
        let (dev, log) = Sleeper::new("test:a", "A", Duration::ZERO);
        let m = running(vec![dev]);
        m.post_frame(0, vec![Rgb::new(200, 100, 0); 2]);
        wait_until("a frame", || log.lock().unwrap().iter().any(|l| l.starts_with("frame")));
        fan_tick(&m, &[&log]);
        let dim = looks(&[("test:a", SleepLook::Dim { level: 50 })]);
        assert!(m.sleep_all(Duration::from_secs(1), &dim).is_empty());
        assert_eq!(
            take(&log),
            ["fan Duty(100.0)", "fan Release", "dim 0.5 of #c86400"],
            "the fans' exit settings, then the last colours dimmed"
        );
        // Asleep: frames are dropped.
        m.post_frame(0, vec![Rgb::WHITE; 2]);
        std::thread::sleep(Duration::from_millis(30));
        assert!(take(&log).is_empty());
        // Waking takes the device afresh, as before; the next sleep shows it again.
        m.wake_all();
        wait_until("started again", || log.lock().unwrap().contains(&"start".to_string()));
        assert_eq!(take(&log), ["stop", "start"]);
        let off = looks(&[("test:a", SleepLook::Off)]);
        assert!(m.sleep_all(Duration::from_secs(1), &off).is_empty());
        assert_eq!(take(&log), ["off"], "its fans were left at their exit settings");
        m.stop_all();
        assert!(take(&log).is_empty(), "the look stays when the service ends");
    }

    #[test]
    fn dimmed_for_the_sleep_is_a_share_of_the_scenes_colours_while_the_screen_is_off() {
        let (dev, log) = Sleeper::new("test:a", "A", Duration::ZERO);
        let m = running(vec![dev]);
        // The screen is off: the lighting at half its brightness. The engine dims
        // it (`Engine::set_dim`), so the frames come in at half of #c86400.
        m.set_dim(0.5);
        m.post_frame(0, vec![Rgb::new(100, 50, 0); 2]);
        wait_until("a frame", || log.lock().unwrap().iter().any(|l| l.starts_with("frame")));
        fan_tick(&m, &[&log]);
        let dim = looks(&[("test:a", SleepLook::Dim { level: 25 })]);
        assert!(m.sleep_all(Duration::from_secs(1), &dim).is_empty());
        assert_eq!(
            take(&log),
            ["fan Duty(100.0)", "fan Release", "dim 0.5 of #643200"],
            "25 % of the scene's colours: half of the half it shows"
        );
        m.stop_all();
    }

    #[test]
    fn at_the_sessions_end_a_look_stays_and_the_others_are_handed_back() {
        let (a, log_a) = Sleeper::new("test:a", "A", Duration::ZERO);
        let (b, log_b) = Sleeper::new("test:b", "B", Duration::ZERO);
        let (c, log_c) = Sleeper::new("test:c", "C", Duration::ZERO);
        let m = running(vec![a, b, c]);
        fan_tick(&m, &[&log_a, &log_b, &log_c]);
        // B: as it is; C: an effect it doesn't offer (an older setting).
        let chosen = looks(&[
            ("test:a", SleepLook::Effect { effect: "rainbow".into() }),
            ("test:c", SleepLook::Effect { effect: "disco".into() }),
        ]);
        m.hand_back_fans(Duration::from_secs(1));
        assert!(m.show_sleep_looks(Duration::from_secs(1), &chosen).is_empty());
        m.stop_all();
        assert_eq!(take(&log_a), ["fan Duty(100.0)", "fan Release", "effect rainbow"]);
        assert_eq!(take(&log_b), ["fan Duty(100.0)", "fan Release", "stop"]);
        assert_eq!(take(&log_c), ["fan Duty(100.0)", "fan Release", "stop"]);
    }

    #[test]
    fn a_device_that_takes_too_long_is_skipped_and_never_holds_the_sleep_up() {
        let (quick, log_quick) = Sleeper::new("test:quick", "Quick", Duration::ZERO);
        let (slow, log_slow) = Sleeper::new("test:slow", "Slow", Duration::from_millis(300));
        let m = running(vec![quick, slow]);
        fan_tick(&m, &[&log_quick, &log_slow]);
        let off = looks(&[("test:quick", SleepLook::Off), ("test:slow", SleepLook::Off)]);
        let t = Instant::now();
        let late = m.sleep_all(Duration::from_millis(100), &off);
        assert!(t.elapsed() < Duration::from_millis(250), "{:?}", t.elapsed());
        assert_eq!(late, ["Slow"]);
        assert_eq!(take(&log_quick), ["fan Duty(100.0)", "fan Release", "off"]);
        // Its pump still gets its exit setting; its look's turn came too late.
        wait_until("its pump", || log_slow.lock().unwrap().len() == 2);
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(take(&log_slow), ["fan Duty(100.0)", "fan Release"]);
        m.stop_all();
        assert_eq!(take(&log_slow), ["stop"], "no look shows: handed back as before");
    }

    #[test]
    fn a_stored_effect_is_written_once_and_only_switched_to_at_each_sleep() {
        let (dev, log) = Sleeper::new("test:flash", "Flash", Duration::ZERO);
        let m = running(vec![dev]);
        take(&log);
        let saved = SleepLook::Effect { effect: "saved".into() };
        let choices = m.sleep_lighting("test:flash").unwrap();
        // The user chooses it: it is written now, once.
        let effect = saved.to_store(&SleepLook::Keep, &choices).unwrap();
        m.store_sleep_effect("test:flash", effect).unwrap();
        assert_eq!(saved.to_store(&saved, &choices), None, "chosen again: nothing to write");
        let chosen = looks(&[("test:flash", saved)]);
        for night in 1..=3 {
            assert!(m.sleep_all(Duration::from_secs(1), &chosen).is_empty());
            m.wake_all();
            wait_until("awake", || log.lock().unwrap().iter().filter(|l| *l == "start").count() == night);
        }
        let log = take(&log);
        assert_eq!(log.iter().filter(|l| *l == "store saved").count(), 1);
        assert_eq!(log.iter().filter(|l| *l == "effect saved").count(), 3);
        // Asleep, nothing is written.
        assert!(m.sleep_all(Duration::from_secs(1), &chosen).is_empty());
        assert!(m.store_sleep_effect("test:flash", "saved").is_err());
        assert!(m.store_sleep_effect("test:nobody", "saved").is_err());
        m.stop_all();
    }

    #[test]
    fn a_wake_by_itself_keeps_the_lights_of_the_sleep_until_somebody_is_there() {
        use crate::session_events::{Woke, resumed_by, set_screen_off, suspending};
        let dir = std::env::temp_dir().join(format!("candela-sleep-held-{}", std::process::id()));
        let mut cfg = Config::default();
        for id in ["test:lights", "test:pump"] {
            cfg.devices.insert(id.into(), DeviceSettings { sleep: SleepLook::Off, ..Default::default() });
        }
        let state = AppState::new(cfg, dir.join("config.json"), Overrides::default());
        let (lights, log_lights) = Sleeper::new("test:lights", "Strip", Duration::ZERO);
        let (pump, log_pump) = Sleeper::new("test:pump", "Cooler", Duration::ZERO);
        let (plain, log_plain) = Sleeper::new("test:plain", "Plain", Duration::ZERO);
        for d in [lights.lights_only(), pump, plain.lights_only()] {
            state.devices.adopt(Box::new(d), &DeviceSettings::default());
        }
        let logs = [&log_lights, &log_pump, &log_plain];
        wait_until("running", || state.devices.snapshot().iter().all(|d| d.status.state == WorkerState::Running));
        let started = |log: &Log| log.lock().unwrap().iter().filter(|l| *l == "start").count();

        // The display went off, the PC to sleep; at night Windows wakes it by itself.
        set_screen_off(&state, true);
        suspending(&state);
        logs.iter().for_each(|l| drop(take(l)));
        resumed_by(&state, Woke::ByItself);
        wait_until("the pump and the plain lights", || started(&log_pump) == 1 && started(&log_plain) == 1);
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(started(&log_lights), 0, "the strip stays off");

        // Somebody turns the display on.
        set_screen_off(&state, false);
        wait_until("the strip", || started(&log_lights) == 1);

        // A person's wake wakes everything at once.
        logs.iter().for_each(|l| drop(take(l)));
        set_screen_off(&state, true);
        suspending(&state);
        resumed_by(&state, Woke::Person);
        wait_until("all", || logs.iter().all(|l| started(l) == 1));
        state.devices.stop_all();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_power_events_send_the_looks_kept_in_the_settings() {
        let dir = std::env::temp_dir().join(format!("candela-sleep-looks-{}", std::process::id()));
        let mut cfg = Config::default();
        let off = DeviceSettings {
            sleep: SleepLook::Off,
            ..Default::default()
        };
        cfg.devices.insert("test:a".into(), off);
        let state = AppState::new(cfg, dir.join("config.json"), Overrides::default());
        let (a, log_a) = Sleeper::new("test:a", "A", Duration::ZERO);
        let (b, log_b) = Sleeper::new("test:b", "B", Duration::ZERO);
        state.devices.adopt(Box::new(a), &DeviceSettings::default());
        state.devices.adopt(Box::new(b), &DeviceSettings::default());
        let running = || state.devices.snapshot().iter().all(|d| d.status.state == WorkerState::Running);
        wait_until("running", running);
        fan_tick(&state.devices, &[&log_a, &log_b]);

        // The PC goes to sleep (PBT_APMSUSPEND), then wakes.
        crate::session_events::suspending(&state);
        assert_eq!(take(&log_a), ["fan Duty(100.0)", "fan Release", "off"]);
        assert_eq!(take(&log_b), ["fan Duty(100.0)", "fan Release"], "left as it is");
        crate::session_events::resumed(&state);
        wait_until("awake", || [&log_a, &log_b].iter().all(|l| l.lock().unwrap().len() == 2));
        assert_eq!(take(&log_a), ["stop", "start"]);
        take(&log_b);

        // Signing out (WM_ENDSESSION with ENDSESSION_LOGOFF): the exit settings.
        fan_tick(&state.devices, &[&log_a, &log_b]);
        crate::session_events::session_ending(&state);
        assert_eq!(take(&log_a), ["fan Duty(100.0)", "fan Release", "off"], "and no stop");
        assert_eq!(take(&log_b), ["fan Duty(100.0)", "fan Release", "stop"]);
        let _ = std::fs::remove_dir_all(dir);
    }
}
