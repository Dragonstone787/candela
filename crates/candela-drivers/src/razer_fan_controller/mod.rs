//! Razer's PWM PC Fan Controller (`1532:0f3c`): the speed of the fans on its eight
//! ports, and the duty of the four-wire ones. It has no lighting.
//!
//! **Experimental**, untested on real hardware. Built from the clean-room
//! description
//! [`docs/protocols/razer-pwm-fan-controller.md`](../../../../docs/protocols/razer-pwm-fan-controller.md)
//! alone (the section numbers below are that file's) and Candela's own code.
//!
//! # Protocol
//!
//! 90-byte feature reports on interface 0 ([`wire`]). Each message carries a number
//! from 0 to 31, and its answer the same one: the answer is asked for every 10 ms,
//! up to 500 ms, and one with another number or command is somebody else's or an
//! old one; one with a wrong check value is damaged and counts as none. A message
//! that failed goes out once more under a new number; one the controller calls
//! invalid doesn't.
//!
//! On Windows each exchange (the request and the reads of its answer) holds the lock
//! that Libre Hardware Monitor and Fan Control take around theirs with a Razer device
//! ([`LOCK`], section 12), so that neither takes the other's answer for its own.
//! While another program keeps it, nothing goes out.
//!
//! Opening reads the firmware version, the serial number and what is plugged into
//! each port, once: a fan plugged in later shows after the device is opened again
//! (Reconnect). "Detect connected devices" asks what is plugged in once more, the
//! same read as at opening, and says when that changed.
//!
//! # Duties: rarely, and never as a keepalive
//!
//! **Nobody knows whether the controller stores a duty** (question 1), so Candela
//! treats it as if it did ([`Pace`]): a duty goes out only when it differs by at
//! least [`STEP`] points from the last one, and no sooner than [`SETTLE`] after it.
//! Safety doesn't wait that long: a rise of [`LARGE_RISE`] points or more and full
//! speed go out as soon as the port's last write is a second old, and the speed a
//! port is left at when Candela lets go goes out at once. Nothing is repeated
//! while nothing changes. A duty the controller calls invalid is tried again after
//! [`SETTLE`] (full speed sooner, [`Refusal::wait`]); until one gets through, each
//! command is answered with the error.
//!
//! Each duty goes out as section 7 has it: the port's fixed-duty mode, then the
//! duty. The mode a port had before can't be read, so it can't be given back
//! (question 2): a port is left at a speed.
//!
//! # A fan never stands still because of Candela
//!
//! The controller keeps the last duty when the PC sleeps or Candela crashes (a
//! guess of section 7). So Candela never sends less than 33 %, which is also what
//! the firmware makes of anything from 1 to 32; stopping a fan (0 %) isn't offered.
//!
//! # Left alone
//!
//! - The controller's quiet, normal and performance modes (section 11):
//!   [`wire::allowed`], asked right before the only write, knows the messages above
//!   and nothing else.
//! - On Linux a controller the kernel's own driver has ([`crate::device_nodes`]).
//! - While Razer Synapse, Libre Hardware Monitor or Fan Control runs, the service
//!   sends no duties here (section 12): each sets the ports' duties itself.

mod wire;

#[cfg(test)]
mod tests;

use crate::SupportedDevice;
use crate::corsair_guard::Guard;
use crate::descriptors::Opened;
use crate::device_nodes;
use crate::hid_lamparray::descriptor::Kind;
use crate::hid_util::{self, HidIo, classify};
use candela_core::attached::{Attached, AttachedFan, Detection, FanFound};
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceResult, FanChannel,
    FanReading, FanSet, OutputMode, Resend, Rgb, SensorKind, SensorReading, SleepLighting,
    ZoneInfo,
};
use hidapi::HidApi;
use std::time::{Duration, Instant};
use wire::{Answer, Ask, LEN, LOWEST, PORTS, Plugged};

/// Driver name used in [`SupportedDevice::driver`].
pub const DRIVER: &str = "razer_fan_controller";

const VID: u16 = 0x1532;
const PID: u16 = 0x0F3C;
const INTERFACE: i32 = 0;

/// The lock Libre Hardware Monitor and Fan Control hold around each exchange with a
/// Razer device (section 12; not the one of the Razer lighting driver).
const LOCK: &str = "Global\\RazerReadWriteGuardMutex";
/// How long to wait for it: as long as one whole exchange may take (section 5).
const LOCK_WAIT_MS: u32 = 500;

pub const SUPPORTED: &[SupportedDevice] = &[SupportedDevice {
    driver: DRIVER,
    vendor: "Razer",
    name: "PWM PC Fan Controller",
    vid: VID,
    pid: Some(PID),
    interface: Some(INTERFACE),
    usage_page: None,
    usage: None,
    collection: None,
    experimental: true,
}];

/// A smaller change of a duty (percent points) isn't sent.
const STEP: u8 = 5;
/// The shortest time between two duties of a port, unless the fan has to speed up.
const SETTLE: Duration = Duration::from_secs(30);
/// A rise of this many points doesn't wait for [`SETTLE`].
const LARGE_RISE: u8 = 10;
/// Section 8 of the description's limit, which holds for those too: one a second.
/// A little less, as fan control calls about once a second.
const SECOND: Duration = Duration::from_millis(950);
/// Fan control calls every second for a port it runs. After a longer silence
/// something else (Synapse) may have set the port: the next duty goes out.
const FORGET: Duration = Duration::from_secs(3);
/// How often the service asks whether the controller is still there ([`Device::keepalive`];
/// nothing is sent for it): every half of this.
const THERE: Duration = Duration::from_secs(2);
/// After a failed round of speed reads the next waits this long, doubling up to a
/// minute.
const RETRY: Duration = Duration::from_secs(5);
const RETRY_MAX: Duration = Duration::from_secs(60);

const NOTE_SPEEDS: &str = "Untested. Nobody knows whether the controller stores each speed it is \
    given, so Candela sends one only when it changes by 5 % or more, small changes at most every \
    30 seconds, and never less than 33 %. It keeps the last speed when Candela stops.";
const NOTE_SYNAPSE: &str =
    "While Razer Synapse, Libre Hardware Monitor or Fan Control runs, Candela leaves the fans to it.";
const NOTE_THREE_WIRE: &str = "The speed of three-wire fans can only be read.";

fn port_name(port: usize) -> String {
    format!("Port {}", port + 1)
}

fn channel_id(port: usize) -> String {
    format!("port{}", port + 1)
}

/// A duty the controller called invalid.
#[derive(Clone, Copy, Debug)]
struct Refusal {
    duty: u8,
    at: Instant,
    /// Refusals in a row.
    times: u32,
}

impl Refusal {
    /// How long after it `want` may go out: a large rise and full speed after a
    /// second, as ever; full speed that was refused itself then after twice as long
    /// each time, up to [`SETTLE`], as nobody knows what the controller stores.
    fn wait(&self, want: u8) -> Duration {
        if want == 100 && self.duty == 100 {
            SETTLE.min(SECOND.saturating_mul(1 << self.times.saturating_sub(1).min(5)))
        } else if want == 100 || want >= self.duty.saturating_add(LARGE_RISE) {
            SECOND
        } else {
            SETTLE
        }
    }

    fn error() -> DeviceError {
        DeviceError::Unsupported(
            "the controller calls the speed invalid; Candela tries it again".into(),
        )
    }
}

/// When a port's duty goes out.
#[derive(Clone, Copy, Debug, Default)]
struct Pace {
    /// The duty wanted, while Candela runs the port.
    want: Option<u8>,
    /// When it was last wanted.
    asked: Option<Instant>,
    /// The duty the port was last given, and when.
    given: Option<(u8, Instant)>,
    /// The last duty, if the controller called it invalid.
    refused: Option<Refusal>,
    /// When it called the duty invalid that the port is to be left at.
    unleft: Option<Instant>,
}

impl Pace {
    fn wish(&mut self, duty: u8, now: Instant) {
        if self
            .asked
            .is_some_and(|t| now.saturating_duration_since(t) > FORGET)
        {
            self.given = None;
        }
        self.asked = Some(now);
        self.want = Some(duty);
    }

    /// The duty to send now, if any.
    fn due(&self, now: Instant) -> Option<u8> {
        let want = self.want?;
        if let Some(r) = self.refused {
            return (now.saturating_duration_since(r.at) >= r.wait(want)).then_some(want);
        }
        let Some((have, at)) = self.given else {
            return Some(want);
        };
        let since = now.saturating_duration_since(at);
        let up = want > have && (want == 100 || want - have >= LARGE_RISE);
        let wait = if up { SECOND } else { SETTLE };
        let step = up || want.abs_diff(have) >= STEP;
        (step && since >= wait).then_some(want)
    }

    /// The duty to send before Candela lets go of the port, however small or soon
    /// the change, and also if it was refused before.
    fn last(&self) -> Option<u8> {
        self.want.filter(|&w| self.given.map(|g| g.0) != Some(w))
    }
}

/// Waits between the reads of an answer.
#[derive(Clone, Copy)]
struct Timing {
    poll: Duration,
    answer: Duration,
}

impl Timing {
    /// Section 5.
    const REAL: Self = Self {
        poll: Duration::from_millis(10),
        answer: Duration::from_millis(500),
    };
}

struct Link<I> {
    io: I,
    /// The lock other programs hold around their exchanges ([`LOCK`]).
    guard: Guard,
    timing: Timing,
    /// The next message's number.
    number: u8,
}

impl<I: HidIo> Link<I> {
    fn new(io: I, guard: Guard, timing: Timing) -> Self {
        Self {
            io,
            guard,
            timing,
            number: 1,
        }
    }

    /// Sends one message (the only write) and waits for its answer, holding the lock
    /// for all of it.
    fn once(&mut self, ask: Ask) -> DeviceResult<Answer> {
        let request = ask.message(self.number);
        wire::allowed(&request).map_err(DeviceError::Protocol)?;
        let Some(_held) = self.guard.lock(LOCK_WAIT_MS) else {
            return Err(DeviceError::Io(
                "another program kept the shared Razer lock; nothing was sent".into(),
            ));
        };
        self.number = (self.number + 1) % wire::NUMBERS;
        self.io.send_feature_report(&request).map_err(classify)?;
        let deadline = Instant::now() + self.timing.answer;
        loop {
            std::thread::sleep(self.timing.poll);
            let mut buf = [0u8; LEN];
            match self.io.get_feature_report(&mut buf).map_err(classify) {
                Ok(n) => match wire::answer(&request, &buf[..n.min(LEN)]) {
                    Answer::NotYet => {}
                    answer => return Ok(answer),
                },
                Err(DeviceError::Timeout) => {}
                Err(e) => return Err(e),
            }
            if Instant::now() >= deadline {
                return Err(DeviceError::Timeout);
            }
        }
    }

    /// `ask`'s answer; asked once more, under a new number, when it failed
    /// (section 5).
    fn ask(&mut self, ask: Ask) -> DeviceResult<Vec<u8>> {
        for last in [false, true] {
            match self.once(ask) {
                Ok(Answer::Done(data)) => return Ok(data),
                Ok(Answer::Invalid) => {
                    return Err(DeviceError::Unsupported(format!(
                        "the controller calls {ask:?} invalid"
                    )));
                }
                Ok(_) if last => {
                    return Err(DeviceError::Io(format!(
                        "the controller says {ask:?} failed"
                    )));
                }
                Err(DeviceError::Timeout) if last => return Err(DeviceError::Timeout),
                Ok(_) | Err(DeviceError::Timeout) => {}
                Err(e) => return Err(e),
            }
        }
        Err(DeviceError::Timeout)
    }
}

struct FanController<I> {
    link: Link<I>,
    info: DeviceInfo,
    ports: [Plugged; PORTS],
    paces: [Pace; PORTS],
    rpm: [Option<u32>; PORTS],
    failures: u32,
    read_again: Option<Instant>,
    /// A speed read found the controller gone. Its speeds may never change, so nothing
    /// else would tell the service.
    gone: bool,
}

impl<I: HidIo> FanController<I> {
    fn connect(mut link: Link<I>, mut info: DeviceInfo) -> DeviceResult<Self> {
        // The firmware must answer: that shows it speaks this protocol.
        let v = link.ask(Ask::Firmware)?;
        info.firmware = Some(format!("{}.{}.{}.{}", v[0], v[1], v[2], v[3]));
        match link.ask(Ask::Serial) {
            Ok(data) => {
                let text: String = data[..16]
                    .iter()
                    .map(|&b| char::from(b))
                    .take_while(char::is_ascii_graphic)
                    .collect();
                info.serial = info.serial.or((!text.is_empty()).then_some(text));
            }
            Err(e) => tracing::debug!("{}: no serial number: {e}", info.name),
        }
        let ports = wire::connected(&link.ask(Ask::Connected)?).ok_or_else(|| {
            DeviceError::Protocol("an unexpected answer about its connected fans".into())
        })?;
        tracing::info!("{}: ports: {ports:?}", info.name);
        Ok(Self {
            link,
            info,
            ports,
            paces: [Pace::default(); PORTS],
            rpm: [None; PORTS],
            failures: 0,
            read_again: None,
            gone: false,
        })
    }

    fn settable(&self, channel: &str) -> Option<usize> {
        (0..PORTS).find(|&p| self.ports[p] == Plugged::FourWire && channel_id(p) == channel)
    }

    fn give(&mut self, port: usize, duty: u8) -> DeviceResult<()> {
        // Whatever happens now, the port was written to: the pace counts from here.
        let sent = self
            .link
            .ask(Ask::FixedDuty(port as u8))
            .and_then(|_| self.link.ask(Ask::Duty(port as u8, duty)));
        match sent {
            Ok(_) => {
                self.paces[port].given = Some((duty, Instant::now()));
                self.paces[port].refused = None;
                Ok(())
            }
            Err(e) => {
                self.paces[port].given = None;
                if matches!(e, DeviceError::Unsupported(_)) {
                    tracing::warn!("{}: {}: {e}", self.info.name, port_name(port));
                    let before = self.paces[port].refused.filter(|r| r.duty == duty);
                    self.paces[port].refused = Some(Refusal {
                        duty,
                        at: Instant::now(),
                        times: before.map_or(1, |r| r.times.saturating_add(1)),
                    });
                }
                Err(e)
            }
        }
    }

    /// Reads the speed of every connected port. The round ends at the first that
    /// doesn't answer.
    fn read_speeds(&mut self) {
        let now = Instant::now();
        if self.read_again.is_some_and(|t| now < t) {
            return;
        }
        self.rpm = [None; PORTS];
        for port in (0..PORTS).filter(|&p| self.ports[p] != Plugged::Nothing) {
            match self.link.once(Ask::Speed(port as u8)) {
                Ok(Answer::Done(data)) => self.rpm[port] = wire::rpm(&data),
                Ok(_) => {}
                Err(e) => {
                    tracing::debug!("{}: speed read failed: {e}", self.info.name);
                    self.gone |= matches!(e, DeviceError::Disconnected);
                    let wait = RETRY.saturating_mul(1 << self.failures.min(4));
                    self.failures += 1;
                    self.read_again = Some(Instant::now() + wait.min(RETRY_MAX));
                    return;
                }
            }
        }
        self.failures = 0;
        self.read_again = None;
    }
}

impl<I: HidIo> Device for FanController<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &[]
    }

    fn capabilities(&self) -> Capabilities {
        let mut notes = vec![
            NOTE_SPEEDS.to_string(),
            NOTE_SYNAPSE.to_string(),
            format!("What is plugged in is read when Candela opens the controller. {}", hid_util::FANS_CHANGED),
        ];
        if self.ports.contains(&Plugged::ThreeWire) {
            notes.push(NOTE_THREE_WIRE.to_string());
        }
        Capabilities {
            output: OutputMode::EffectsOnly,
            keepalive_ms: Some(THERE.as_millis() as u32),
            notes,
        }
    }

    fn keepalive(&mut self) -> DeviceResult<()> {
        match std::mem::take(&mut self.gone) {
            true => Err(DeviceError::Disconnected),
            false => Ok(()),
        }
    }

    /// It may have lost power (sleep), or been set by another program: each port's
    /// next duty goes out, mode and all.
    fn start(&mut self) -> DeviceResult<()> {
        self.paces = [Pace::default(); PORTS];
        self.failures = 0;
        self.read_again = None;
        self.gone = false;
        Ok(())
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        if colors.is_empty() {
            Ok(())
        } else {
            Err(DeviceError::Protocol(
                "the fan controller has no LEDs".into(),
            ))
        }
    }

    fn resend(&self) -> Resend {
        Resend::NEVER
    }

    fn sleep_lighting(&self) -> SleepLighting {
        SleepLighting::none("Candela drives no lighting on this device.")
    }

    fn detection(&self) -> Detection {
        Detection::READS
    }

    /// What is plugged into each port, asked as at opening; the channels stay those of
    /// the opening until it is opened again.
    fn detect_attached(&mut self) -> DeviceResult<Attached> {
        let now = wire::connected(&self.link.ask(Ask::Connected)?).ok_or_else(|| {
            DeviceError::Protocol("an unexpected answer about its connected fans".into())
        })?;
        let mut found = Attached::default();
        for (port, plugged) in now.iter().enumerate() {
            let kind = match plugged {
                Plugged::Nothing => FanFound::Nothing,
                Plugged::FourWire => FanFound::FourPin,
                Plugged::ThreeWire => FanFound::ThreePin,
            };
            found.fans.push(AttachedFan::new(port_name(port), kind));
        }
        if now != self.ports {
            found.notes.push(format!(
                "This isn't what it reported when Candela opened it. {}",
                hid_util::FANS_CHANGED
            ));
        }
        Ok(found)
    }

    fn fan_channels(&self) -> Vec<FanChannel> {
        (0..PORTS)
            .filter(|&p| self.ports[p] == Plugged::FourWire)
            .map(|p| {
                // Ports are found at the opening, a first duty goes out at once, and a
                // release sends nothing after it: the emergency service rescues a port
                // with one set (`the_emergency_service_rescues_a_port_with_one_set`).
                FanChannel::fan(channel_id(p), port_name(p), 1)
                    .with_min_duty(f32::from(LOWEST))
                    .without_hand_back()
                    .kept_without_power()
                    .rescued_by_one_set()
            })
            .collect()
    }

    fn set_fan(&mut self, channel: &str, set: FanSet) -> DeviceResult<()> {
        let port = self
            .settable(channel)
            .ok_or_else(|| DeviceError::Unsupported(format!("no fan channel {channel}")))?;
        match set {
            FanSet::Duty(d) => {
                let duty = if d.is_nan() {
                    100
                } else {
                    d.round().clamp(f32::from(LOWEST), 100.0) as u8
                };
                let now = Instant::now();
                self.paces[port].wish(duty, now);
                match self.paces[port].due(now) {
                    Some(duty) => self.give(port, duty),
                    None if self.paces[port].refused.is_some() => Err(Refusal::error()),
                    None => Ok(()),
                }
            }
            FanSet::Hardware => Err(DeviceError::Unsupported(
                "the mode a port had before can't be read, so it can't be given back".into(),
            )),
            FanSet::Release => {
                let now = Instant::now();
                let pace = self.paces[port];
                let left = match pace.last() {
                    None => Ok(()),
                    // Refused when it was let go of a moment ago: one a second.
                    Some(_) if pace.unleft.is_some_and(|t| now.saturating_duration_since(t) < SECOND) => {
                        Err(Refusal::error())
                    }
                    // What it is left at, if the pace held it back.
                    Some(duty) => {
                        self.paces[port].unleft = Some(now);
                        self.give(port, duty)
                    }
                };
                match left {
                    // The port still runs at the speed from before: not done, though the
                    // controller calls this one invalid. The service asks again.
                    Err(DeviceError::Unsupported(why)) => Err(DeviceError::Io(why)),
                    left => {
                        self.paces[port] = Pace::default();
                        left
                    }
                }
            }
        }
    }

    fn fan_readings(&mut self) -> Vec<FanReading> {
        // Asked only while Candela runs a port, or for three-wire fans, which are
        // here to be read.
        if self.paces.iter().any(|p| p.want.is_some()) || self.ports.contains(&Plugged::ThreeWire) {
            self.read_speeds();
        } else {
            self.rpm = [None; PORTS];
        }
        (0..PORTS)
            .filter(|&p| self.ports[p] == Plugged::FourWire)
            .map(|p| {
                let duty = self.paces[p].given.map(|g| f32::from(g.0));
                FanReading::new(channel_id(p), self.rpm[p], duty)
            })
            .collect()
    }

    /// The three-wire fans' speeds, as [`Device::fan_readings`] just read them.
    fn sensor_readings(&mut self) -> Vec<SensorReading> {
        (0..PORTS)
            .filter(|&p| self.ports[p] == Plugged::ThreeWire)
            .filter_map(|p| {
                Some(SensorReading::new(
                    format!("{}/{}", self.info.id, channel_id(p)),
                    self.info.name.clone(),
                    SensorKind::Fan,
                    port_name(p),
                    f64::from(self.rpm[p]?),
                ))
            })
            .collect()
    }

    /// Nothing to undo: the service left each port at its exit speed already.
    fn stop(&mut self) -> DeviceResult<()> {
        Ok(())
    }
}

/// Opens the controller and asks it what is plugged in. No port is set.
pub fn open(api: &HidApi, info: &hidapi::DeviceInfo, entry: &'static SupportedDevice) -> Opened {
    // By the real ids, also when a device rule matched another device.
    let (vid, pid) = (info.vendor_id(), info.product_id());
    if (vid, pid, info.interface_number()) != (VID, PID, INTERFACE) {
        let why = format!(
            "{vid:04x}:{pid:04x}: this driver opens Razer's fan controller (1532:0f3c) only"
        );
        return (Err(why), Vec::new());
    }
    let location = info.path().to_string_lossy().into_owned();
    if let Some(why) = device_nodes::kernel_has_it(&location) {
        return (Err(why), Vec::new());
    }
    let node = device_nodes::nodes(api, info, Some(INTERFACE))
        .into_iter()
        .find(|n| device_nodes::report_len(&n.fields, Kind::Feature, 0) == Some(LEN - 1));
    let Some(node) = node else {
        let why = "it has no 90-byte feature report that Candela may open; nothing was sent";
        return (Err(format!("{}: {why}", entry.name)), Vec::new());
    };
    let device_info = DeviceInfo {
        id: hid_util::device_id(DRIVER, info),
        name: "Razer PWM PC Fan Controller".to_string(),
        vendor: SUPPORTED[0].vendor.to_string(),
        kind: DeviceKind::Fan,
        driver: DRIVER.to_string(),
        location,
        serial: info
            .serial_number()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from),
        firmware: None,
        product: None,
    };
    let link = Link::new(node.io, Guard::named(LOCK, "Razer"), Timing::REAL);
    match FanController::connect(link, device_info) {
        Ok(d) => (Ok(Box::new(d)), Vec::new()),
        Err(e) => (Err(format!("{}: {e}", entry.name)), Vec::new()),
    }
}
