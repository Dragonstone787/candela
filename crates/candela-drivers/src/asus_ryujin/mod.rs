//! ASUS' ROG Ryujin II and III coolers: the liquid's temperature, the pump, the fan
//! in the pump head and the II's fan box; on the III Candela can also run the pump
//! and that fan.
//!
//! **Experimental.** Nobody has run it on a device yet. Built from the written
//! descriptions
//! [`docs/protocols/asus-ryujin.md`](../../../../docs/protocols/asus-ryujin.md)
//! (section numbers in comments are this one's) and, for the readings,
//! [`docs/protocols/asus-ryujin-lcd.md`](../../../../docs/protocols/asus-ryujin-lcd.md),
//! and Candela's own code alone.
//!
//! The protocol in short: HID reports with id `EC`, 65 bytes; a question's answer
//! carries its command without the highest bit ([`wire`]). Status and duties are
//! asked for every two seconds.
//!
//! **What it claims:** the control collection only, HID interface 1 with usage page
//! `FF72` and usage `00A1`, opened shared. The screen's driver sends its pictures to
//! interface 0, which this one never opens, and may have the control collection open
//! at the same time: answers that aren't this driver's are skipped.
//!
//! The quirks:
//!
//! - **The Ryujin II is only read.** Nobody knows whether it stores a duty
//!   (question 1). It answers nothing while its screen shows pictures from the PC;
//!   that isn't an error: its readings go away, and Candela asks now and then.
//! - **The III's pump belongs to the motherboard's header** until a message with a 1
//!   in it takes it over, and gets it back with a 0. The cooler doesn't pass on a
//!   duty equal to the one it reports, and a pump taken over with one runs at full
//!   speed: Candela sends a duty one point away first (section 4.5).
//! - The driver of the pump changes at most once a second, and Candela looks whether
//!   it did. A change of the fan alone sends the driver back as reported.
//! - The answer to a set message looks like duties of 0 %. Which question is open tells
//!   them apart: while Candela asks for the duties, zeros are real ones.
//! - The III's fan stands still below about 30 %: Candela gives it 30 % at least.
//! - Duties stay until the power goes, also after a crash. The pump never gets less
//!   than 30 %, and 100 % when the liquid reaches 60 °C or can't be read. When Candela
//!   lets go, whatever exit speed is set, the header gets the pump back, and the fan
//!   the duty it had before. A pump the header doesn't take after two tries gets 100 %.
//! - The emergency service gives the III's pump back to the header with one set. It
//!   leaves the pump head's fan as it is: the fan is only ever handed back, to its duty
//!   from before Candela, which only the service that took it knew, and question 15
//!   gives a fresh process nothing else for it (its helper only sends the fan's duty
//!   back as read, 30 % at least, with the pump's).
//! - On Linux a cooler the kernel's driver has is left to it. While Armoury Crate
//!   runs the service sends no speeds here.

mod wire;

#[cfg(test)]
mod tests;

use crate::hid_lamparray::descriptor::Kind;
use crate::hid_util::{self, HidIo};
use crate::laptop_usb::report_len;
use crate::listing::{Driven, READ_ONLY};
use crate::read_only::{ReadOnly, Source, answer, describe, drain, report_descriptor, sensor};
use crate::{Opened, SupportedDevice, device_nodes};
use candela_core::{
    Device, DeviceError, DeviceInfo, DeviceKind, DeviceResult, FanChannel, FanReading, FanSet,
    SensorKind, SensorReading,
};
use hidapi::HidApi;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};
use wire::{Ask, Duties, Generation, Message, PUMP_FLOOR, Status};

/// Driver name used in [`SupportedDevice::driver`].
pub const DRIVER: &str = "asus_ryujin";
const VENDOR: &str = "ASUS";
const VID: u16 = 0x0B05;

const fn entry(pid: u16, name: &'static str) -> SupportedDevice {
    SupportedDevice {
        driver: DRIVER,
        vendor: VENDOR,
        name,
        vid: VID,
        pid: Some(pid),
        interface: Some(1),
        usage_page: Some(0xFF72),
        usage: Some(0x00A1),
        collection: None,
        experimental: true,
    }
}

pub const SUPPORTED: &[SupportedDevice] = &[
    entry(0x1988, "ROG Ryujin II 360"),
    entry(0x1AA2, "ROG Ryujin III 360"),
    entry(0x1ADA, "ROG Ryujin III 360 White"),
    entry(0x1ADE, "ROG Ryujin III EVA"),
    entry(0x1BCB, "ROG Ryujin III Extreme"),
];

fn generation(pid: u16) -> Option<Generation> {
    match pid {
        0x1988 => Some(Generation::Two),
        0x1AA2 | 0x1ADA | 0x1ADE | 0x1BCB => Some(Generation::Three),
        _ => None,
    }
}

/// What Candela does with a model, for the lists of supported devices
/// ([`crate::listed`]): the Ryujin II is only read.
pub(crate) fn driven(pid: u16) -> Driven {
    match generation(pid) {
        Some(Generation::Two) => READ_ONLY,
        Some(Generation::Three) | None => Driven::All,
    }
}

/// The lowest duty Candela gives the fan in the pump head: Candela's usual one on the
/// II, and on the III the lowest at which it turns (section 8).
fn fan_lowest(generation: Generation) -> u8 {
    match generation {
        Generation::Two => 20,
        Generation::Three => 30,
    }
}
/// The liquid's temperature that takes the pump to full speed, and the one below
/// which it comes back.
const HOT: f64 = 60.0;
const COOL: f64 = 57.0;
/// Failures in a row to set the speeds before [`Timing::rest`].
const TRIES: u32 = 3;

const PUMP: &str = "pump";
const FAN: &str = "fan";

#[derive(Clone, Copy)]
struct Timing {
    answer: Duration,
    /// Between two rounds with a Ryujin II that doesn't answer.
    silent: Duration,
    /// Between two changes of who drives the pump (section 4.5).
    driver: Duration,
    /// How often and how long Candela looks whether it changed.
    look: Duration,
    looks: Duration,
    /// So long after a set message the cooler may still report the duties before it.
    lag: Duration,
    /// After [`TRIES`] failures.
    rest: Duration,
}

impl Timing {
    const REAL: Self = Self {
        answer: Duration::from_millis(1500),
        silent: Duration::from_secs(20),
        driver: Duration::from_secs(1),
        look: Duration::from_millis(100),
        looks: Duration::from_secs(2),
        lag: Duration::from_millis(1200),
        rest: Duration::from_secs(30),
    };
}

/// Whether the duty the cooler reports is the one it was given: a point or two may
/// get lost on the way.
fn near(given: u8, reported: u8) -> bool {
    given.abs_diff(reported) <= 2
}

/// The Ryujin II's fan box: the speeds of its fans and their duty in percent.
type FanBox = ([u16; 4], f64);

/// The duty a cooler's fan had before Candela's first, until it has it back. Kept for as
/// long as the service runs: a cooler opened afresh in between reports Candela's.
type Before = Arc<Mutex<Option<u8>>>;
static BEFORE: Mutex<BTreeMap<String, Before>> = Mutex::new(BTreeMap::new());

fn fan_before(id: &str) -> Before {
    let mut all = BEFORE.lock().unwrap_or_else(PoisonError::into_inner);
    all.entry(id.to_string()).or_default().clone()
}

struct Cooler<I> {
    io: I,
    info: DeviceInfo,
    timing: Timing,
    generation: Generation,
    status: Option<Status>,
    /// As the cooler reported them, or as Candela set them since.
    duties: Option<Duties>,
    fan_box: Option<FanBox>,
    /// The box's fans were seen turning.
    has_box: bool,
    /// A Ryujin II that said nothing: not asked again until then.
    silent_until: Option<Instant>,
    /// Fan control said something since the last flush. While it is silent (it
    /// leaves the cooler to Armoury Crate) nothing goes out, and what it wanted
    /// before is forgotten.
    asked: bool,
    want_pump: Option<u8>,
    want_fan: Option<u8>,
    /// The liquid is too hot, until it is below [`COOL`].
    hot: bool,
    /// Candela sent the pump a duty and hasn't given it back.
    has_pump: bool,
    /// What the pump is known to run since Candela took it, and the fan with it.
    given: Option<Duties>,
    /// The fan's duty as last sent while the header drives the pump.
    fan_given: Option<u8>,
    fan_before: Before,
    /// When Candela last changed who drives the pump.
    driver_changed: Option<Instant>,
    /// When a set message last went out.
    set_at: Option<Instant>,
    missed: u32,
    failed_at: Option<Instant>,
    /// Why the last set message failed: told to the service with its next command.
    failed: Option<DeviceError>,
}

impl<I: HidIo> Cooler<I> {
    fn open(
        io: I,
        info: DeviceInfo,
        generation: Generation,
        timing: Timing,
        fan_before: Before,
    ) -> DeviceResult<Self> {
        let mut c = Self {
            io,
            info,
            timing,
            generation,
            status: None,
            duties: None,
            fan_box: None,
            has_box: false,
            silent_until: None,
            asked: false,
            want_pump: None,
            want_fan: None,
            hot: false,
            has_pump: false,
            given: None,
            fan_given: None,
            fan_before,
            driver_changed: None,
            set_at: None,
            missed: 0,
            failed_at: None,
            failed: None,
        };
        match c.ask(Ask::Firmware, wire::firmware) {
            Ok(v) => c.info.firmware = Some(v),
            // Only for the text; a silent III fails with the next question.
            Err(DeviceError::Timeout) => {}
            Err(e) => return Err(e),
        }
        c.read()?;
        Ok(c)
    }

    /// The only write.
    fn send(&mut self, m: Message) -> DeviceResult<()> {
        wire::allowed(&m, self.generation).map_err(DeviceError::Protocol)?;
        drain(&mut self.io)?;
        self.io.write(&m).map(|_| ())
    }

    /// A question and what `parse` takes from an answer to it.
    fn ask<T>(&mut self, ask: Ask, parse: impl Fn(&[u8]) -> Option<T>) -> DeviceResult<T> {
        self.send(ask.message())?;
        let head = ask.head();
        answer(&mut self.io, self.timing.answer, |r| {
            r.starts_with(&head).then(|| parse(r)).flatten()
        })
    }

    fn duties_now(&mut self) -> DeviceResult<Duties> {
        self.ask(Ask::Duties, wire::duties)
    }

    /// The duties as last known, else asked for.
    fn known_duties(&mut self) -> DeviceResult<Duties> {
        if let Some(d) = self.duties {
            return Ok(d);
        }
        let d = self.duties_now()?;
        self.duties = Some(d);
        Ok(d)
    }

    /// Sends both duties and waits until the cooler says it got them.
    fn set(&mut self, d: Duties) -> DeviceResult<()> {
        self.set_at = Some(Instant::now());
        self.has_pump |= d.usb;
        self.send(d.message())?;
        answer(&mut self.io, self.timing.answer, |r| {
            r.starts_with(&wire::SET).then_some(())
        })?;
        self.duties = Some(d);
        Ok(())
    }

    /// Looks until the cooler reports what `shown` waits for.
    fn wait(&mut self, shown: impl Fn(Duties) -> bool) -> DeviceResult<()> {
        let deadline = Instant::now() + self.timing.looks;
        loop {
            std::thread::sleep(self.timing.look);
            match self.duties_now() {
                Ok(d) if shown(d) => {
                    self.duties = Some(d);
                    return Ok(());
                }
                Ok(_) | Err(DeviceError::Timeout) => {}
                Err(e) => return Err(e),
            }
            if Instant::now() >= deadline {
                return Err(DeviceError::Io(
                    "the cooler didn't change who drives its pump".into(),
                ));
            }
        }
    }

    /// The pump's duty now: what fan control wants, or full speed when the liquid is
    /// hot or can't be read (section 8).
    fn pump_wanted(&self) -> Option<u8> {
        let full = self.hot || self.status.is_none();
        self.want_pump.map(|d| if full { 100 } else { d })
    }

    /// Sends what fan control wants, if it isn't so already.
    fn flush(&mut self) -> DeviceResult<()> {
        if self.want_pump.is_none() && self.want_fan.is_none() {
            return Ok(());
        }
        // Full speed is tried all the same.
        let tired = self.missed >= TRIES && self.pump_wanted() != Some(100);
        if tired
            && self
                .failed_at
                .is_some_and(|t| t.elapsed() < self.timing.rest)
        {
            return Ok(());
        }
        let result = self.bring_about();
        match &result {
            Ok(()) => (self.missed, self.failed_at) = (0, None),
            Err(e) => {
                tracing::warn!("{}: its speeds weren't set: {e}", self.info.name);
                self.missed += 1;
                self.failed_at = Some(Instant::now());
                // What it does now is asked before the next try.
                (self.given, self.fan_given, self.duties) = (None, None, None);
            }
        }
        result
    }

    fn bring_about(&mut self) -> DeviceResult<()> {
        let now = self.known_duties()?;
        let fan = self.want_fan.unwrap_or(now.fan);
        if fan != now.fan {
            self.before().get_or_insert(now.fan);
        }
        let Some(pump) = self.pump_wanted() else {
            // The fan alone: the pump keeps its driver and its duty.
            if fan != now.fan && !(self.fan_given == Some(fan) && near(fan, now.fan)) {
                self.set(self.kept(now, fan))?;
            }
            self.fan_given = Some(fan);
            return Ok(());
        };
        let want = Duties {
            usb: true,
            pump,
            fan,
        };
        let given = self.given.filter(|_| now.usb);
        if given == Some(want) && near(pump, now.pump) && near(fan, now.fan) {
            return Ok(());
        }
        let takes = !now.usb;
        if takes && self.too_soon().is_some() {
            return Ok(());
        }
        // A duty equal to the reported one isn't passed on: one point away first.
        if pump == now.pump && given.is_none() {
            let beside = if pump == 100 { 99 } else { pump + 1 };
            self.take(
                Duties {
                    pump: beside,
                    ..want
                },
                takes,
            )?;
            self.wait(|d| d.usb && d.pump != pump)?;
            self.set(want)?;
        } else {
            self.take(want, takes)?;
            if takes {
                self.wait(|d| d.usb)?;
            }
        }
        self.given = Some(want);
        Ok(())
    }

    /// Sends `d`; with `takes` that takes the pump from the header.
    fn take(&mut self, d: Duties, takes: bool) -> DeviceResult<()> {
        if takes {
            self.driver_changed = Some(Instant::now());
        }
        self.set(d)
    }

    /// `now` with another fan duty. A pump some program left below the floor is
    /// raised to it.
    fn kept(&self, now: Duties, fan: u8) -> Duties {
        let floor = if now.usb { PUMP_FLOOR } else { 0 };
        Duties {
            pump: now.pump.max(floor),
            fan,
            ..now
        }
    }

    /// How long the pump can't change its driver yet.
    fn too_soon(&self) -> Option<Duration> {
        let since = self.driver_changed?.elapsed();
        self.timing
            .driver
            .checked_sub(since)
            .filter(|d| !d.is_zero())
    }

    fn before(&self) -> std::sync::MutexGuard<'_, Option<u8>> {
        self.fan_before.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Gives the header the pump back, and the fan `fan`. A pump the header doesn't take
    /// runs at full speed until it does: nobody changes its duty any more.
    fn give_pump_back(&mut self, fan: u8) -> DeviceResult<()> {
        let mut result = Ok(());
        for _ in 0..2 {
            if let Some(wait) = self.too_soon() {
                std::thread::sleep(wait);
            }
            let pump = self.duties.map_or(100, |d| d.pump);
            self.driver_changed = Some(Instant::now());
            result = self
                .set(Duties {
                    usb: false,
                    pump,
                    fan,
                })
                .and_then(|()| self.wait(|d| !d.usb));
            self.given = None;
            if result.is_ok() {
                self.has_pump = false;
                return result;
            }
        }
        let _ = self.set(Duties {
            usb: true,
            pump: 100,
            fan,
        });
        result
    }

    /// Undoes what Candela set, for the pump, the fan or both.
    fn let_go(&mut self, pump: bool, fan: bool) -> DeviceResult<()> {
        if pump {
            self.want_pump = None;
        }
        if fan {
            self.want_fan = None;
        }
        let before = self.before().filter(|_| fan);
        if (pump && self.has_pump) || before.is_some() {
            let now = self.known_duties()?;
            let duty = before.unwrap_or(now.fan);
            if pump && self.has_pump {
                self.give_pump_back(duty)?;
            } else {
                self.set(self.kept(now, duty))?;
            }
        }
        if fan {
            *self.before() = None;
            self.fan_given = None;
        }
        if self.want_pump.is_none() && self.want_fan.is_none() {
            (self.missed, self.failed_at, self.failed) = (0, None, None);
        }
        Ok(())
    }

    fn round(&mut self) -> DeviceResult<()> {
        // A cooler without a true temperature has none: the pump then runs fast.
        self.status = None;
        let generation = self.generation;
        self.status = self.ask(Ask::Status, |r| Some(wire::status(generation, r)))?;
        match self.status {
            Some(s) if s.liquid >= HOT => self.hot = true,
            Some(s) if s.liquid < COOL => self.hot = false,
            _ => {}
        }
        // Not right after a set message: the cooler may still report what was before.
        if self.set_at.is_none_or(|t| t.elapsed() >= self.timing.lag) {
            self.duties = match self.duties_now() {
                Ok(d) => Some(d),
                // No answer that fits: not known.
                Err(DeviceError::Timeout) => None,
                Err(e) => return Err(e),
            };
        }
        if generation == Generation::Two {
            let speeds = self.ask(Ask::BoxSpeeds, wire::box_speeds)?;
            self.has_box |= speeds.iter().any(|&n| n > 0);
            if self.has_box {
                let duty = self.ask(Ask::BoxDuty, |r| r.get(4).copied())?;
                self.fan_box = Some((speeds, f64::from(duty) / 2.55));
            }
        }
        Ok(())
    }
}

impl<I: HidIo> Source for Cooler<I> {
    fn facts(&self) -> candela_core::Facts {
        // Every one of them reads its coolant's temperature.
        candela_core::Facts { coolant: true, ..Default::default() }
    }

    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn notes(&self) -> Vec<String> {
        match self.generation {
            Generation::Two => vec![
                "Untested. Candela only reads this cooler: nobody knows whether it stores a speed."
                    .into(),
                "It gives no readings while its screen shows pictures from the PC.".into(),
            ],
            Generation::Three => vec![
                "Untested. The pump never gets less than 30 %, and 100 % from 60 °C liquid. When \
                 Candela lets go, the motherboard's header drives the pump again."
                    .into(),
                "While Armoury Crate runs, Candela leaves the speeds to it.".into(),
            ],
        }
    }

    /// Every two seconds, as the service asks once a second.
    fn every(&self) -> Duration {
        Duration::from_millis(1500)
    }

    fn stale(&self) -> Duration {
        Duration::from_secs(5)
    }

    /// The power may have been off: the header drives the pump again then.
    fn wake(&mut self) -> DeviceResult<()> {
        (self.want_pump, self.want_fan) = (None, None);
        (self.duties, self.set_at, self.silent_until) = (None, None, None);
        (self.given, self.fan_given, self.missed) = (None, None, 0);
        Ok(())
    }

    fn read(&mut self) -> DeviceResult<()> {
        if self.silent_until.is_some_and(|t| Instant::now() < t) {
            return Ok(());
        }
        self.silent_until = None;
        match self.round() {
            Err(DeviceError::Timeout) if self.generation == Generation::Two => {
                tracing::debug!("{}: no answer; its screen may be in use", self.info.name);
                (self.status, self.duties, self.fan_box) = (None, None, None);
                self.silent_until = Some(Instant::now() + self.timing.silent);
                Ok(())
            }
            other => other,
        }
    }

    fn sensors(&self) -> Vec<SensorReading> {
        use SensorKind::{Fan, Load, Temperature};
        let of = |key: &str, kind, label: &str, v| sensor(&self.info, key, kind, label, v);
        let mut out = Vec::new();
        if let Some(s) = self.status {
            out.push(of("liquid", Temperature, "Liquid temperature", s.liquid));
            // The III's are its fan channels.
            if self.generation == Generation::Two {
                out.push(of(PUMP, Fan, "Pump", f64::from(s.pump)));
                out.push(of(FAN, Fan, "Pump head fan", f64::from(s.fan)));
            }
        }
        if let Some(d) = self.duties.filter(|_| self.generation == Generation::Two) {
            out.push(of("pump_duty", Load, "Pump duty", f64::from(d.pump)));
            out.push(of("fan_duty", Load, "Pump head fan duty", f64::from(d.fan)));
        }
        if let Some((speeds, duty)) = self.fan_box {
            for (n, rpm) in (1..).zip(speeds) {
                let (key, label) = (format!("box{n}"), format!("Fan box {n}"));
                out.push(of(&key, Fan, &label, f64::from(rpm)));
            }
            out.push(of("box_duty", Load, "Fan box duty", duty));
        }
        out
    }

    fn warning(&self) -> Option<String> {
        (self.missed >= TRIES).then(|| "The cooler doesn't take the speeds.".to_string())
    }

    fn stop(&mut self) -> DeviceResult<()> {
        self.let_go(true, true)
    }

    fn fan_channels(&self) -> Vec<FanChannel> {
        match self.generation {
            Generation::Two => Vec::new(),
            Generation::Three => vec![
                // Given back with one set, even by a fresh process
                // (`the_emergency_service_gives_the_pump_back_with_one_set`).
                FanChannel::pump(PUMP, "Pump", f32::from(PUMP_FLOOR)).always_handed_back().rescued_by_one_set(),
                FanChannel::fan(FAN, "Pump head fan", 1)
                    .with_min_duty(f32::from(fan_lowest(self.generation)))
                    .always_handed_back(),
            ],
        }
    }

    /// Notes a duty, which goes out with the next readings; letting go happens here.
    fn set_fan(&mut self, channel: &str, set: FanSet) -> DeviceResult<()> {
        let pump = channel == PUMP;
        if self.generation == Generation::Two || !(pump || channel == FAN) {
            return Err(DeviceError::Unsupported(format!(
                "no fan channel {channel}"
            )));
        }
        self.asked = true;
        let FanSet::Duty(d) = set else {
            // Fan control had the pump, perhaps before this cooler was opened afresh:
            // then only the cooler knows whether USB still drives it.
            if pump && !self.has_pump {
                self.has_pump = self.known_duties()?.usb;
            }
            return self.let_go(pump, !pump);
        };
        let floor = if pump {
            PUMP_FLOOR
        } else {
            fan_lowest(self.generation)
        };
        let duty = if d.is_nan() {
            100
        } else {
            d.round().clamp(f32::from(floor), 100.0) as u8
        };
        if pump {
            self.want_pump = Some(duty);
        } else {
            self.want_fan = Some(duty);
        }
        self.failed.take().map_or(Ok(()), Err)
    }

    fn fan_readings(&mut self) -> Vec<FanReading> {
        if self.generation == Generation::Two {
            return Vec::new();
        }
        if !std::mem::take(&mut self.asked) {
            (self.want_pump, self.want_fan) = (None, None);
        } else if let Err(e) = self.flush() {
            self.failed = Some(e);
        }
        let rpm = |of: fn(Status) -> u16| self.status.map(|s| u32::from(of(s)));
        // Who drives the pump decides whose duty it runs at: the header's isn't known.
        let pump = self.duties.filter(|d| d.usb).map(|d| f32::from(d.pump));
        vec![
            FanReading::new(PUMP, rpm(|s| s.pump), pump),
            FanReading::new(FAN, rpm(|s| s.fan), self.duties.map(|d| f32::from(d.fan))),
        ]
    }
}

/// Opens the control collection of a cooler whose reports fit.
pub fn open(api: &HidApi, found: &hidapi::DeviceInfo, entry: &'static SupportedDevice) -> Opened {
    (open_device(api, found, entry), Vec::new())
}

fn open_device(
    api: &HidApi,
    found: &hidapi::DeviceInfo,
    entry: &'static SupportedDevice,
) -> Result<Box<dyn Device>, String> {
    let pid = found.product_id();
    let generation = generation(pid)
        .filter(|_| found.vendor_id() == VID && entry.pid == Some(pid))
        .ok_or_else(|| format!("{DRIVER}: opens each id only as itself"))?;
    if let Some(why) = device_nodes::kernel_has_it(&found.path().to_string_lossy()) {
        return Err(why);
    }
    let io = hid_util::open_device(api, found)?;
    check_descriptor(&report_descriptor(&io)?)?;
    let id = hid_util::device_id(DRIVER, found);
    let info = describe(found, id, (VENDOR, entry.name), DeviceKind::Cooler, DRIVER);
    let fan_before = fan_before(&info.id);
    let cooler = Cooler::open(io, info, generation, Timing::REAL, fan_before)
        .map_err(|e| format!("{VENDOR} {}: {e}", entry.name))?;
    Ok(Box::new(ReadOnly::new(cooler)))
}

/// Report `EC` of 65 bytes out, and one of at most as many in (section 3).
fn check_descriptor(desc: &[u8]) -> Result<(), String> {
    let [out, answers] = [Kind::Output, Kind::Input].map(|k| report_len(desc, k, wire::ID));
    if out == Some(wire::LEN) && answers.is_some_and(|n| n <= wire::LEN) {
        return Ok(());
    }
    Err(format!(
        "its reports ({out:?}, {answers:?}) aren't a Ryujin's; Candela sends nothing to it"
    ))
}
