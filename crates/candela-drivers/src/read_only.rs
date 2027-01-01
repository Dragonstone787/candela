//! What the drivers of devices that are only read share: a round of readings about
//! once a second while the device runs, readings that go stale, and a device that
//! stops answering is given back to the service, which opens it afresh.
//!
//! Such a device has no LEDs and shows its values as sensors. A few coolers read this
//! way also have fans Candela can run: their [`Source`] says so.

use crate::hid_util::{HidHandle, HidIo};
use candela_core::device::Battery;
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceResult, FanChannel,
    FanReading, FanSet, OutputMode, Resend, Rgb, SensorKind, SensorReading, SleepLighting,
    Weight, ZoneInfo,
};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// What the service knows of a maker's own program, for a device that must be left to
/// it while it runs ([`on_makers_program`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MakersApp {
    /// Not known yet: the service hasn't read which programs run (right after it
    /// starts), so one may.
    NotKnown,
    /// None of the maker's programs runs.
    NoneRuns,
    /// This one runs.
    Runs(&'static str),
}

/// What tells the [`MakersApp`] of a device by a maker (`DeviceInfo::vendor`).
pub type MakersApps = dyn Fn(&str) -> MakersApp + Send + Sync;

/// What the service tells of the makers' programs; see [`on_makers_program`].
static MAKERS_APPS: OnceLock<Box<MakersApps>> = OnceLock::new();

/// Has `running` tell whether a maker's program runs, for a device that must be left
/// to it meanwhile (two programs that read it would take each other's answers). The
/// service knows the running programs; until it says, nothing is known and such a
/// device is left alone. Only the first `running` counts.
pub fn on_makers_program(running: Box<MakersApps>) {
    let _ = MAKERS_APPS.set(running);
}

/// The maker's program for a device by `vendor`, as the service tells it.
pub(crate) fn makers_program(vendor: &str) -> MakersApp {
    MAKERS_APPS.get().map_or(MakersApp::NotKnown, |running| running(vendor))
}

/// The worker calls [`Device::keepalive`] every half of this: once a second.
const KEEPALIVE: Duration = Duration::from_secs(2);
/// Rounds in a row without an answer before the device is opened afresh.
const GIVE_UP: u32 = 3;
/// Reports left over from before that are dropped before a request, at most.
const DRAIN_MAX: usize = 32;

/// One kind of device that is read.
pub(crate) trait Source: Send {
    fn info(&self) -> &DeviceInfo;
    fn notes(&self) -> Vec<String>;
    /// How long after a round the next is due.
    fn every(&self) -> Duration {
        Duration::from_millis(900)
    }
    /// How long a round's readings are shown.
    fn stale(&self) -> Duration {
        Duration::from_secs(3)
    }
    /// The device was stopped (a pause, a sleep): what has to come before the next
    /// round.
    fn wake(&mut self) -> DeviceResult<()> {
        Ok(())
    }
    /// One round of readings. [`DeviceError::Timeout`]: no answer.
    fn read(&mut self) -> DeviceResult<()>;
    /// What the last round read.
    fn sensors(&self) -> Vec<SensorReading>;
    /// See [`Device::facts`].
    fn facts(&self) -> candela_core::Facts {
        candela_core::Facts::default()
    }
    fn battery(&self) -> Option<Battery> {
        None
    }
    fn warning(&self) -> Option<String> {
        None
    }
    /// See [`Device::warning_weight`].
    fn warning_weight(&self) -> Weight {
        Weight::Hint
    }
    /// The device is let go of.
    fn stop(&mut self) -> DeviceResult<()> {
        Ok(())
    }
    /// See [`Device::tell_temperatures`].
    fn tell_temperatures(&mut self, cpu: Option<f32>, gpu: Option<f32>) {
        let _ = (cpu, gpu);
    }
    /// The fans and the pump Candela can run; most have none.
    fn fan_channels(&self) -> Vec<FanChannel> {
        Vec::new()
    }
    /// See [`Device::set_fan`].
    fn set_fan(&mut self, channel: &str, set: FanSet) -> DeviceResult<()> {
        let _ = set;
        Err(DeviceError::Unsupported(format!(
            "no fan channel {channel}"
        )))
    }
    /// Sends what [`Source::set_fan`] noted, then tells what the last round read.
    /// Speeds and duties older than [`Source::stale`] aren't shown.
    fn fan_readings(&mut self) -> Vec<FanReading> {
        Vec::new()
    }
}

/// A [`Source`] as a device.
pub(crate) struct ReadOnly<S> {
    pub(crate) source: S,
    polled: Option<Instant>,
    read_at: Option<Instant>,
    missed: u32,
    stopped: bool,
}

impl<S: Source> ReadOnly<S> {
    pub(crate) fn new(source: S) -> Self {
        Self {
            source,
            polled: None,
            read_at: None,
            missed: 0,
            stopped: false,
        }
    }

    fn fresh(&self) -> bool {
        let stale = self.source.stale();
        self.read_at.is_some_and(|t| t.elapsed() < stale)
    }

    fn poll(&mut self) -> DeviceResult<()> {
        let every = self.source.every();
        if self.polled.is_some_and(|t| t.elapsed() < every) {
            return Ok(());
        }
        self.polled = Some(Instant::now());
        match self.source.read() {
            Ok(()) => {
                self.missed = 0;
                self.read_at = Some(Instant::now());
                Ok(())
            }
            Err(DeviceError::Timeout) => {
                self.missed += 1;
                let name = &self.source.info().name;
                if self.missed < GIVE_UP {
                    tracing::debug!("{name}: no answer");
                    return Ok(());
                }
                tracing::warn!("{name}: no answer {GIVE_UP} times in a row; it is opened afresh");
                Err(DeviceError::Disconnected)
            }
            Err(e) => Err(e),
        }
    }
}

impl<S: Source> Device for ReadOnly<S> {
    fn info(&self) -> &DeviceInfo {
        self.source.info()
    }

    fn zones(&self) -> &[ZoneInfo] {
        &[]
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            output: OutputMode::EffectsOnly,
            keepalive_ms: None,
            notes: self.source.notes(),
        }
        .with_keepalive(KEEPALIVE)
    }

    fn start(&mut self) -> DeviceResult<()> {
        if std::mem::take(&mut self.stopped) {
            self.source.wake()?;
        }
        self.missed = 0;
        self.polled = None;
        self.poll()
    }

    /// The service may hand a device without LEDs empty frames in place of
    /// keepalives.
    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        if !colors.is_empty() {
            return Err(DeviceError::Unsupported("this device has no LEDs".into()));
        }
        self.poll()
    }

    fn keepalive(&mut self) -> DeviceResult<()> {
        self.poll()
    }

    fn resend(&self) -> Resend {
        Resend::NEVER
    }

    fn tell_temperatures(&mut self, cpu: Option<f32>, gpu: Option<f32>) {
        self.source.tell_temperatures(cpu, gpu);
    }

    fn fan_channels(&self) -> Vec<FanChannel> {
        self.source.fan_channels()
    }

    fn set_fan(&mut self, channel: &str, set: FanSet) -> DeviceResult<()> {
        self.source.set_fan(channel, set)
    }

    fn fan_readings(&mut self) -> Vec<FanReading> {
        let mut readings = self.source.fan_readings();
        if !self.fresh() {
            for r in &mut readings {
                (r.rpm, r.duty) = (None, None);
            }
        }
        readings
    }

    fn sensor_readings(&mut self) -> Vec<SensorReading> {
        if self.fresh() {
            self.source.sensors()
        } else {
            Vec::new()
        }
    }

    fn battery(&self) -> Option<Battery> {
        self.source.battery()
    }

    fn facts(&self) -> candela_core::Facts {
        self.source.facts()
    }

    fn warning(&self) -> Option<String> {
        self.source.warning()
    }

    fn warning_weight(&self) -> Weight {
        self.source.warning_weight()
    }

    fn sleep_lighting(&self) -> SleepLighting {
        SleepLighting::none("Candela drives no lighting on this device.")
    }

    fn stop(&mut self) -> DeviceResult<()> {
        self.stopped = true;
        self.read_at = None;
        self.source.stop()
    }
}

/// A reading of `info`'s device; `key` names it for good within the device.
pub(crate) fn sensor(
    info: &DeviceInfo,
    key: &str,
    kind: SensorKind,
    label: impl Into<String>,
    value: f64,
) -> SensorReading {
    SensorReading::new(
        format!("{}/{key}", info.id),
        info.name.clone(),
        kind,
        label,
        value,
    )
}

/// The information of a device found over HID.
pub(crate) fn describe(
    found: &hidapi::DeviceInfo,
    id: String,
    (vendor, name): (&str, &str),
    kind: DeviceKind,
    driver: &str,
) -> DeviceInfo {
    DeviceInfo {
        id,
        name: format!("{vendor} {name}"),
        vendor: vendor.into(),
        kind,
        driver: driver.into(),
        location: found.path().to_string_lossy().into_owned(),
        serial: found
            .serial_number()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from),
        firmware: None,
        product: None,
    }
}

/// The report descriptor of an open interface.
pub(crate) fn report_descriptor(io: &HidHandle) -> Result<Vec<u8>, String> {
    let mut desc = vec![0u8; 4096];
    let n = io
        .get_report_descriptor(&mut desc)
        .map_err(|e| format!("reading its report descriptor failed: {e}"))?;
    desc.truncate(n);
    Ok(desc)
}

/// Drops the reports that wait, so an answer that came late isn't taken for the
/// next request's.
pub(crate) fn drain(io: &mut dyn HidIo) -> DeviceResult<()> {
    let mut buf = [0u8; 1025];
    for _ in 0..DRAIN_MAX {
        match io.read_timeout(&mut buf, 0) {
            Ok(_) => {}
            Err(DeviceError::Timeout) => break,
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// The next report `wanted` takes something from, within `wait` in all; the others
/// are skipped.
pub(crate) fn answer<T>(
    io: &mut dyn HidIo,
    wait: Duration,
    mut wanted: impl FnMut(&[u8]) -> Option<T>,
) -> DeviceResult<T> {
    let deadline = Instant::now() + wait;
    let mut buf = [0u8; 1025];
    // The time is checked too: a device that sends without end can't hold this up.
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        let n = io.read_timeout(&mut buf, left.as_millis() as i32)?;
        if let Some(t) = wanted(&buf[..n]) {
            return Ok(t);
        }
        if left.is_zero() {
            return Err(DeviceError::Timeout);
        }
    }
}

#[cfg(test)]
pub(crate) mod testing {
    use super::*;
    use crate::hid_util::MockIo;

    /// A [`MockIo`] that answers each write by a rule, as a device does: replies
    /// queued before a request would be dropped as left over.
    pub(crate) struct Answering<F> {
        pub(crate) mock: MockIo,
        pub(crate) rule: F,
    }

    impl<F: FnMut(&[u8]) -> Vec<Vec<u8>> + Send> HidIo for Answering<F> {
        fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
            for r in (self.rule)(data) {
                self.mock.push_reply(r);
            }
            self.mock.write(data)
        }
        fn read_timeout(&mut self, buf: &mut [u8], timeout_ms: i32) -> DeviceResult<usize> {
            self.mock.read_timeout(buf, timeout_ms)
        }
        fn send_feature_report(&mut self, data: &[u8]) -> DeviceResult<()> {
            self.mock.send_feature_report(data)
        }
        fn get_feature_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
            self.mock.get_feature_report(buf)
        }
    }

    /// The bytes of a hex text, filled with zeros to `len`.
    pub(crate) fn packet(hex: &str, len: usize) -> Vec<u8> {
        crate::laptop_usb::tests::packet(hex, len)
    }

    /// A packet without report ids as written: 00 in front.
    pub(crate) fn written(hex: &str, len: usize) -> Vec<u8> {
        let mut out = vec![0];
        out.extend(packet(hex, len));
        out
    }

    pub(crate) fn test_info(driver: &str) -> DeviceInfo {
        DeviceInfo {
            id: format!("{driver}:test"),
            name: "Test".into(),
            vendor: "Test".into(),
            kind: DeviceKind::Controller,
            driver: driver.into(),
            location: "test".into(),
            serial: None,
            firmware: None,
            product: None,
        }
    }

    /// A reading by its key.
    pub(crate) fn value(sensors: &[SensorReading], key: &str) -> Option<f64> {
        sensors
            .iter()
            .find(|s| s.id.ends_with(&format!("/{key}")))
            .map(|s| s.value)
    }

    struct Fake {
        info: DeviceInfo,
        answers: bool,
        woken: u32,
    }

    impl Source for Fake {
        fn info(&self) -> &DeviceInfo {
            &self.info
        }
        fn notes(&self) -> Vec<String> {
            Vec::new()
        }
        fn every(&self) -> Duration {
            Duration::ZERO
        }
        fn wake(&mut self) -> DeviceResult<()> {
            self.woken += 1;
            Ok(())
        }
        fn read(&mut self) -> DeviceResult<()> {
            self.answers.then_some(()).ok_or(DeviceError::Timeout)
        }
        fn sensors(&self) -> Vec<SensorReading> {
            vec![sensor(&self.info, "t", SensorKind::Temperature, "T", 20.0)]
        }
    }

    #[test]
    fn a_silent_device_is_opened_afresh_and_a_stopped_one_shows_nothing() {
        let mut d = ReadOnly::new(Fake {
            info: test_info("x"),
            answers: true,
            woken: 0,
        });
        d.start().unwrap();
        assert_eq!(value(&d.sensor_readings(), "t"), Some(20.0));
        d.source.answers = false;
        d.keepalive().unwrap();
        d.keepalive().unwrap();
        assert!(matches!(d.keepalive(), Err(DeviceError::Disconnected)));
        d.stop().unwrap();
        assert!(d.sensor_readings().is_empty());
        d.source.answers = true;
        d.start().unwrap();
        assert_eq!(d.source.woken, 1);
        assert!(d.write_frame(&[Rgb::BLACK]).is_err() && d.write_frame(&[]).is_ok());
    }
}
