//! The Cloud Core Wireless and Cloud Stinger Core Wireless dongles (section
//! 7.4): the battery, whether the headset is on, and the Stinger's microphone
//! mute. Nothing is written: the two requests only ask.
//!
//! A request goes out as feature report FF, and the dongle has its answer some
//! milliseconds later; until then it hands back its previous one, so the answer
//! is polled until a fresh one comes (section 5). Neither model reports a
//! percentage: it is worked out from the voltage with the Stinger's curve
//! (section 10), which for the Core Wireless is a stand-in.
//!
//! On Linux the `hid-hyperx-stinger` kernel module may have the Stinger's dongle
//! (section 12). Two programs asking it would get each other's answers, so then
//! Candela sends nothing and takes the battery the kernel reports.

use super::protocol::{self, Charge, StingerEvent};
use super::{
    BATTERY_EVERY, Clock, Meta, NOTE_EXPERIMENTAL, Timing, device_info, flag, pause, reading,
};
use crate::hid_util::{HidIo, classify};
use candela_core::device::Battery;
use candela_core::sensor::{SensorKind, SensorReading};
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceResult, OutputMode, Resend, Rgb,
    SleepLighting, ZoneInfo,
};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Polls for one answer, at most: a second at 5 ms (section 8). Where a poll itself
/// takes long (Windows), the second ends them sooner.
const POLLS: usize = 200;
/// After the Stinger reports power-on, the first battery read waits this long.
const AFTER_POWER_ON: Duration = Duration::from_secs(1);
/// A read that got no answer is tried again after this long.
const RETRY: Duration = Duration::from_secs(2);
/// Misses in a row after which the headset counts as off.
const MISSES_OFF: u8 = 2;
/// The Stinger reports "muted" shortly before it reports power-off: a change to
/// muted counts only once it has stood this long (section 7.4).
const MUTE_SETTLE: Duration = Duration::from_millis(700);
/// The keepalive: the service calls it at half of this, to read the Stinger's
/// reports and the battery when it is due.
const TICK: Duration = Duration::from_millis(500);
/// The most reports read at once.
const MAX_DRAIN: usize = 32;

/// The kernel's battery of the Stinger: the sysfs folder of power supplies,
/// where `hid-hyperx-stinger` makes one named `hyperx_battery_…`.
#[derive(Clone, Debug)]
pub(crate) struct KernelBattery(pub(crate) PathBuf);

/// Whether Linux's `hid-hyperx-stinger` has the dongle behind `info`. Never
/// elsewhere.
pub(crate) fn kernel_battery(info: &hidapi::DeviceInfo) -> Option<KernelBattery> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let path = info.path().to_string_lossy().into_owned();
    let node = Path::new(&path).file_name()?.to_string_lossy().into_owned();
    let driver = std::fs::read_link(format!("/sys/class/hidraw/{node}/device/driver")).ok()?;
    (driver.file_name()? == "hyperx-stinger")
        .then(|| KernelBattery(PathBuf::from("/sys/class/power_supply")))
}

/// The battery as the kernel reports it under `root`; `None` while it reports
/// none.
pub(crate) fn read_kernel_battery(root: &Path) -> Option<Battery> {
    let dir = std::fs::read_dir(root)
        .ok()?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .find(|p| {
            p.file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with("hyperx_battery_"))
        })?;
    let text = |name: &str| {
        std::fs::read_to_string(dir.join(name))
            .ok()
            .map(|s| s.trim().to_string())
    };
    let percent: u8 = text("capacity")?.parse().ok()?;
    let status = text("status").unwrap_or_default();
    Some(Battery {
        percent: percent.min(100),
        charging: status == "Charging",
    })
}

/// What the battery answer said.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Reading {
    charge: Charge,
    millivolts: u16,
}

/// A Cloud Core Wireless or Cloud Stinger Core Wireless dongle.
pub struct Dongle<I: HidIo> {
    /// The handle; `None` while the kernel has the dongle.
    pub(crate) io: Option<I>,
    kernel: Option<KernelBattery>,
    stinger: bool,
    info: DeviceInfo,
    timing: Timing,
    clock: Clock,
    started: bool,
    /// Whether the headset is on; `None` until known.
    on: Option<bool>,
    misses: u8,
    reading: Option<Reading>,
    kernel_reading: Option<Battery>,
    muted: Option<bool>,
    /// A change to muted that waits for [`MUTE_SETTLE`].
    muting_since: Option<Instant>,
    next_read: Instant,
}

impl<I: HidIo> Dongle<I> {
    fn new(
        io: Option<I>,
        kernel: Option<KernelBattery>,
        stinger: bool,
        meta: Meta,
        timing: Timing,
        clock: Clock,
    ) -> Self {
        let name = if stinger {
            "Cloud Stinger Core Wireless"
        } else {
            "Cloud Core Wireless"
        };
        let now = clock.now();
        Self {
            io,
            kernel,
            stinger,
            info: device_info(meta, name),
            timing,
            clock,
            started: false,
            on: None,
            misses: 0,
            reading: None,
            kernel_reading: None,
            muted: None,
            muting_since: None,
            next_read: now,
        }
    }

    /// Opens the dongle behind `io` and reads it (section 7.4, "Open").
    pub(crate) fn connect(
        io: I,
        stinger: bool,
        meta: Meta,
        timing: Timing,
        clock: Clock,
    ) -> DeviceResult<Self> {
        let mut d = Self::new(Some(io), None, stinger, meta, timing, clock);
        d.read_due()?;
        Ok(d)
    }

    /// The only write: `p` must pass the allow-list.
    fn send(&mut self, p: &[u8]) -> DeviceResult<()> {
        protocol::dongle_allowed(p, self.stinger)
            .map_err(|why| DeviceError::Protocol(format!("Candela refused to send it: {why}")))?;
        let io = self
            .io
            .as_mut()
            .ok_or_else(|| DeviceError::Unsupported("the kernel has this dongle".into()))?;
        io.send_feature_report(p).map_err(classify)
    }

    /// A Stinger dongle that Linux's kernel module has: nothing is sent.
    pub(crate) fn with_kernel(kernel: KernelBattery, meta: Meta, clock: Clock) -> Self {
        let reading = read_kernel_battery(&kernel.0);
        let mut d = Self::new(None, Some(kernel), true, meta, Timing::REAL, clock);
        d.kernel_reading = reading;
        d.next_read = d.clock.now() + BATTERY_EVERY;
        d
    }

    /// Sends one request and polls for its fresh answer.
    fn ask(&mut self, head: &[u8]) -> DeviceResult<Option<Vec<u8>>> {
        let p = protocol::dongle_request(head);
        self.send(&p)?;
        let Some(io) = self.io.as_mut() else {
            return Ok(None);
        };
        let started = Instant::now();
        let limit = self.timing.poll_every * POLLS as u32;
        for _ in 0..POLLS {
            if !limit.is_zero() && started.elapsed() >= limit {
                break;
            }
            pause(self.timing.poll_every);
            let mut buf = vec![0u8; protocol::LEN_64];
            buf[0] = protocol::DONGLE_REPORT;
            match io.get_feature_report(&mut buf).map_err(classify) {
                Ok(n) => {
                    buf.truncate(n);
                    if protocol::dongle_fresh(&buf, &p) {
                        return Ok(Some(buf));
                    }
                }
                Err(DeviceError::Timeout) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(None)
    }

    /// The headset is off: its battery and mute are unknown.
    fn off(&mut self) {
        if self.on == Some(true) {
            tracing::info!("{}: the headset is off", self.info.name);
        }
        self.on = Some(false);
        self.misses = 0;
        self.reading = None;
        self.muted = None;
        self.muting_since = None;
    }

    fn on(&mut self) {
        if self.on != Some(true) {
            tracing::info!("{}: the headset is on", self.info.name);
        }
        self.on = Some(true);
    }

    /// Reads the battery; a fresh answer also says the headset is on.
    fn read_battery(&mut self) -> DeviceResult<()> {
        let now = self.clock.now();
        match self.ask(&protocol::DONGLE_BATTERY)? {
            Some(a) => {
                self.on();
                self.misses = 0;
                let (charge, millivolts) = protocol::dongle_battery(&a);
                // A state the description doesn't know: the last reading stays.
                if let Some(charge) = charge {
                    self.reading = Some(Reading { charge, millivolts });
                }
                self.next_read = now + BATTERY_EVERY;
            }
            None => {
                self.misses += 1;
                if self.misses >= MISSES_OFF || self.on != Some(true) {
                    self.off();
                    self.next_read = now + BATTERY_EVERY;
                } else {
                    self.next_read = now + RETRY;
                }
            }
        }
        Ok(())
    }

    /// What is due now: on the Stinger, whether the headset is on while that
    /// isn't known to be so; then the battery while it is on. The Core Wireless
    /// has no such request: its battery read is how it is found on.
    fn read_due(&mut self) -> DeviceResult<()> {
        if let Some(k) = &self.kernel {
            self.kernel_reading = read_kernel_battery(&k.0);
            self.next_read = self.clock.now() + BATTERY_EVERY;
            return Ok(());
        }
        if self.stinger && self.on != Some(true) {
            let on = self
                .ask(&protocol::DONGLE_HEADSET_ON)?
                .and_then(|a| protocol::dongle_headset_on(&a));
            if on != Some(true) {
                self.off();
                self.next_read = self.clock.now() + BATTERY_EVERY;
                return Ok(());
            }
            self.on();
        }
        self.read_battery()
    }

    /// The Stinger's own reports: power on and off, and the microphone's mute.
    fn listen(&mut self) -> DeviceResult<()> {
        let Some(io) = self.io.as_mut().filter(|_| self.stinger) else {
            return Ok(());
        };
        let mut events = Vec::new();
        let mut buf = [0u8; protocol::LEN_64];
        for _ in 0..MAX_DRAIN {
            match io.read_timeout(&mut buf, 0).map_err(classify) {
                Ok(n) if n > 0 => events.extend(protocol::stinger_event(&buf[..n])),
                Ok(_) | Err(DeviceError::Timeout) => break,
                Err(e) => return Err(e),
            }
        }
        let now = self.clock.now();
        for e in events {
            match e {
                StingerEvent::Power(true) => {
                    self.on();
                    self.misses = 0;
                    self.next_read = now + AFTER_POWER_ON;
                }
                // Also drops a "muted" that came just before it.
                StingerEvent::Power(false) => self.off(),
                StingerEvent::Muted(true) => {
                    if self.muted != Some(true) && self.muting_since.is_none() {
                        self.muting_since = Some(now);
                    }
                }
                StingerEvent::Muted(false) => {
                    self.muting_since = None;
                    self.muted = Some(false);
                }
            }
        }
        if self.muting_since.is_some_and(|at| now >= at + MUTE_SETTLE) {
            self.muting_since = None;
            self.muted = Some(true);
        }
        Ok(())
    }

    fn percent(&self) -> Option<u8> {
        let r = self.reading?;
        Some(match r.charge {
            Charge::Full => 100,
            Charge::Charging => protocol::percent_from_millivolts(r.millivolts, true),
            Charge::Discharging => protocol::percent_from_millivolts(r.millivolts, false),
        })
    }
}

impl<I: HidIo> Device for Dongle<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &[]
    }

    fn capabilities(&self) -> Capabilities {
        let caps = Capabilities {
            output: OutputMode::EffectsOnly,
            keepalive_ms: None,
            notes: Vec::new(),
        }
        .with_keepalive(TICK)
        .with_note(NOTE_EXPERIMENTAL)
        .with_note(
            "No lighting and no settings: Candela shows the battery and whether the headset is on.",
        );
        let caps = if self.kernel.is_some() {
            caps.with_note(
                "Linux's hid-hyperx-stinger module has this dongle: Candela sends it nothing and \
                 shows the battery the module reports.",
            )
        } else {
            caps
        };
        if self.stinger {
            caps
        } else {
            caps.with_note(
                "The battery percentage is approximate: it is worked out from the voltage with the \
                 Cloud Stinger Core Wireless' curve, as this headset's own isn't known.",
            )
        }
    }

    fn start(&mut self) -> DeviceResult<()> {
        self.started = true;
        Ok(())
    }

    fn write_frame(&mut self, _colors: &[Rgb]) -> DeviceResult<()> {
        Ok(())
    }

    fn keepalive(&mut self) -> DeviceResult<()> {
        if !self.started {
            return Ok(());
        }
        self.listen()?;
        if self.clock.now() >= self.next_read {
            self.read_due()?;
        }
        Ok(())
    }

    fn resend(&self) -> Resend {
        Resend::NEVER
    }

    fn refresh(&mut self) -> DeviceResult<()> {
        self.listen()?;
        self.read_due()
    }

    fn battery(&self) -> Option<Battery> {
        if self.kernel.is_some() {
            return self.kernel_reading;
        }
        if self.on != Some(true) {
            return None;
        }
        Some(Battery {
            percent: self.percent()?,
            charging: self.reading?.charge == Charge::Charging,
        })
    }

    fn sensor_readings(&mut self) -> Vec<SensorReading> {
        let info = &self.info;
        let mut v = Vec::new();
        if let Some(on) = self.on {
            v.push(flag(info, "headset_connected", "Headset connected", on));
        }
        if self.on == Some(true) {
            if let Some(r) = self.reading {
                let volts = f64::from(r.millivolts) / 1000.0;
                let kind = SensorKind::Voltage;
                v.push(reading(info, "battery_voltage", kind, "Battery voltage", volts));
            }
            if let Some(m) = self.muted.filter(|_| self.stinger) {
                v.push(flag(info, "mic_muted", "Microphone muted", m));
            }
        }
        v
    }

    fn sleep_lighting(&self) -> SleepLighting {
        SleepLighting::none("Candela drives no lighting on this headset.")
    }

    fn stop(&mut self) -> DeviceResult<()> {
        self.started = false;
        Ok(())
    }
}
