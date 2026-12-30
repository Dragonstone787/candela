//! Corsair's HXi and RMi power supplies with their own USB link (`1b1c:1c03` to
//! `1c0d`, `1c1e`, `1c1f`, `1c23`, `1c27`): read only. Built from the written
//! description in
//! [`docs/protocols/corsair-coolers-psu.md`](../../../../docs/protocols/corsair-coolers-psu.md)
//! alone (sections 2.1, 3 to 8, 10 to 13).
//!
//! What it reads: the input voltage and current, both temperatures, the fan's speed
//! and duty, the total output power, the uptime since power-on and each rail's
//! voltage, current and power, once a second, as sensors
//! ([`Device::sensor_readings`]); the product name, the fan mode and the OCP mode once,
//! when it opens. It lights nothing and sets no fan: a power supply is a device with
//! readings only.
//!
//! The protocol in short ([`protocol`]): every request is one 64-byte report (65 with
//! the absent report id), answered by one 64-byte report that echoes the request's
//! first two bytes and carries the value from byte 2: PMBus LINEAR11 numbers, a
//! four-byte count of seconds, one byte, or text. The rail registers describe the
//! rail picked by the rail selection, the only write Candela makes.
//!
//! The quirks:
//!
//! - Only three kinds of message ever go out: the wake-up message, the rail
//!   selection and reads ([`protocol::check`], checked right before the only write).
//!   No power-supply setting (fan mode, fan duty, OCP mode, limits) is ever written.
//! - An answer belongs to a request when its bytes 0 and 1 echo the request's; other
//!   answers (another program's, older ones) are skipped, and what waits is dropped
//!   before a request. An answer with 00 in byte 1 means the model doesn't know the
//!   register: after three rounds in a row Candela stops asking for it (an RM1000i's
//!   input current; one such answer may have been another program's). One with FE in byte 1 asks for the wake-up message,
//!   after which the request goes out once more (also after a resume, when some
//!   power supplies have switched their controller off).
//! - An answer may take 250 ms; a request is sent once more when none comes. A round
//!   stops at the second request in a row that gets no answer, and a register that
//!   goes unanswered in three rounds in a row is no longer asked for.
//! - The second temperature reads 0 on the HX1500i: a temperature of 0 is shown as
//!   absent on every model.
//! - On Windows each request and its answer hold the lock Corsair programs share,
//!   the rail selection and its three reads together; iCUE doesn't take it, so with
//!   iCUE running some readings may be skipped.
//! - On Linux, when the kernel's driver has the power supply ([`kernel`]), Candela
//!   leaves it alone: the kernel's hwmon readings are shown instead.
//! - These power supplies have no serial number: twins are told apart by their USB
//!   port.

#[cfg(any(target_os = "linux", test))]
mod kernel;
pub(crate) mod protocol;
#[cfg(test)]
mod tests;

use crate::corsair_guard::Guard;
use crate::hid_util::{self, HidIo};
use crate::{Opened, SupportedDevice};
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceResult, OutputMode, Resend,
    Rgb, SensorKind, SensorReading, SleepLighting, ZoneInfo,
};
use hidapi::HidApi;
use protocol::{MESSAGE, REPORT, Rail, Reply, reg};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// Driver name used in [`SupportedDevice::driver`].
pub const DRIVER: &str = "corsair_psu";

const VENDOR: &str = "Corsair";
/// Corsair's USB vendor id.
const CORSAIR: u16 = 0x1B1C;
/// The only HID collection of these power supplies (section 2.1).
const USAGE_PAGE: u16 = 0xFF00;
const USAGE: u16 = 0x0001;

/// The power supplies of section 2.1, one row per product id.
const MODELS: &[(u16, &str)] = &[
    (0x1C03, "HX550i"),
    (0x1C04, "HX650i"),
    (0x1C05, "HX750i"),
    (0x1C06, "HX850i"),
    (0x1C07, "HX1000i"),
    (0x1C08, "HX1200i"),
    (0x1C09, "RM550i"),
    (0x1C0A, "RM650i"),
    (0x1C0B, "RM750i"),
    (0x1C0C, "RM850i"),
    // It doesn't answer the input-current read (section 2.1): after three rounds of
    // 00 or of silence it isn't asked again (open question 29).
    (0x1C0D, "RM1000i"),
    // Also sold as Series 2023.
    (0x1C1E, "HX1000i (2022)"),
    // 2022, Series 2023 and Series 2025. Its second temperature reads 0.
    (0x1C1F, "HX1500i"),
    (0x1C23, "HX1200i ATX 3.1"),
    (0x1C27, "HX1200i (Series 2025)"),
];

/// The devices this driver opens: interface 0, the vendor collection FF00:01, of
/// every id of section 2.1. Every entry is experimental: no power supply of this
/// family has been tried with Candela yet.
pub const SUPPORTED: &[SupportedDevice] = &entries::<{ MODELS.len() }>();

const fn entry(pid: u16, name: &'static str) -> SupportedDevice {
    SupportedDevice {
        driver: DRIVER,
        vendor: VENDOR,
        name,
        vid: CORSAIR,
        pid: Some(pid),
        interface: Some(0),
        usage_page: Some(USAGE_PAGE),
        usage: Some(USAGE),
        collection: None,
        experimental: true,
    }
}

const fn entries<const N: usize>() -> [SupportedDevice; N] {
    let mut out = [entry(MODELS[0].0, MODELS[0].1); N];
    let mut i = 0;
    while i < N {
        out[i] = entry(MODELS[i].0, MODELS[i].1);
        i += 1;
    }
    out
}

/// The model name of product id `pid`, if it is one of section 2.1.
fn model_name(pid: u16) -> Option<&'static str> {
    MODELS
        .iter()
        .find(|&&(p, _)| p == pid)
        .map(|&(_, name)| name)
}

/// The model to open a found interface as, after every check of section 2.1: the
/// device's own ids are a row of the table (a device rule can hand any id to a
/// driver, and this one opens no other), the entry is this driver's own for those
/// ids, and the interface is the vendor collection.
fn admit(
    vid: u16,
    pid: u16,
    usage: (u16, u16),
    entry: &SupportedDevice,
) -> Result<&'static str, String> {
    let ids = format!("{vid:04x}:{pid:04x}");
    let Some(name) = model_name(pid).filter(|_| vid == CORSAIR) else {
        return Err(format!(
            "{DRIVER}: {ids} isn't one of the power supplies it knows"
        ));
    };
    if entry.driver != DRIVER || entry.vid != CORSAIR || entry.pid != Some(pid) {
        return Err(format!(
            "{DRIVER}: {ids} was matched as another device; this driver opens each id only as itself"
        ));
    }
    if usage != (USAGE_PAGE, USAGE) {
        return Err(format!(
            "{DRIVER}: {ids}: only the vendor collection FF00:01 is opened, not {:04X}:{:02X}",
            usage.0, usage.1
        ));
    }
    Ok(name)
}

/// How long an answer may take (section 8).
const ANSWER_MS: u64 = 250;
/// Answers to other requests skipped while waiting for one.
const MAX_SKIPPED: usize = 16;
/// Stale answers emptied out before each request, at most.
const DRAIN_MAX: usize = 32;
/// How long to wait for the lock other Corsair programs share.
const LOCK_WAIT_MS: u32 = 500;
/// A round of readings every second (section 7.1); a little less, so that the
/// worker's once-a-second keepalive never finds it not quite due.
const POLL: Duration = Duration::from_millis(900);
/// The worker calls [`Device::keepalive`] every half of this: once a second.
const KEEPALIVE: Duration = Duration::from_secs(2);
/// Readings older than this are not shown.
const STALE: Duration = Duration::from_secs(3);
/// Rounds in a row a register may go unanswered, or be answered as unknown, before it
/// is no longer asked for.
const GIVE_UP: u8 = 3;

const NOTE_READ_ONLY: &str = "Candela only reads this power supply (its voltages, currents, power, temperatures \
    and fan) and never changes its settings. The readings are on the Sensors page.";
const NOTE_ICUE: &str = "iCUE doesn't wait for other programs while it talks to the power supply, so with iCUE \
    running some readings may be skipped.";
const NOTE_INPUT_VOLTAGE: &str = "Its input voltage may be the mains range it runs on (115 or 230 V) rather than a \
    measurement.";

/// What went wrong talking to the power supply.
#[derive(Debug)]
enum PsuError {
    /// Another program kept the shared lock.
    Busy,
    /// No answer, also after the request went out once more.
    Timeout,
    /// It still wants the wake-up message after getting it.
    Asleep,
    /// The allow-list refused a request (a bug: nothing else asks for one).
    Refused(String),
    Io(DeviceError),
}

impl From<DeviceError> for PsuError {
    fn from(e: DeviceError) -> Self {
        match e {
            DeviceError::Timeout => PsuError::Timeout,
            e => PsuError::Io(e),
        }
    }
}

impl From<PsuError> for DeviceError {
    fn from(e: PsuError) -> Self {
        match e {
            PsuError::Busy => {
                DeviceError::Io("another program kept the lock Corsair programs share".into())
            }
            PsuError::Timeout => DeviceError::Timeout,
            PsuError::Asleep => DeviceError::Protocol(
                "the power supply still asks for the wake-up message after getting it".into(),
            ),
            PsuError::Refused(why) => DeviceError::Protocol(why),
            PsuError::Io(e) => e,
        }
    }
}

impl std::fmt::Display for PsuError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PsuError::Busy => write!(f, "another program kept the lock Corsair programs share"),
            PsuError::Timeout => write!(f, "no answer"),
            PsuError::Asleep => write!(f, "it still asks for the wake-up message after getting it"),
            PsuError::Refused(why) => write!(f, "{why}"),
            PsuError::Io(e) => write!(f, "{e}"),
        }
    }
}

/// An answer: the value it carries, or that the model doesn't know the register.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Answer {
    Value([u8; MESSAGE]),
    Unknown,
}

/// What came back for one request.
enum Outcome {
    Answer(Answer),
    WakeFirst,
}

/// Requests and their answers.
struct Link<I> {
    io: I,
    guard: Guard,
}

impl<I: HidIo> Link<I> {
    /// Runs `f` holding the lock other Corsair programs share, once the answers left
    /// over from before are gone: one that came late, or that answers another
    /// program, looks just like the answer to a new request for the same register.
    fn locked<T>(
        &mut self,
        f: impl FnOnce(&mut Self) -> Result<T, PsuError>,
    ) -> Result<T, PsuError> {
        let _held = self.guard.lock(LOCK_WAIT_MS).ok_or(PsuError::Busy)?;
        self.drain();
        f(self)
    }

    /// Empties answers left over from before.
    fn drain(&mut self) {
        let mut buf = [0u8; MESSAGE];
        for _ in 0..DRAIN_MAX {
            if self.io.read_timeout(&mut buf, 0).is_err() {
                break;
            }
        }
    }

    /// Writes `report`, when the allow-list lets it through: the only write.
    fn send(&mut self, report: &[u8; REPORT]) -> Result<(), PsuError> {
        protocol::check(report).map_err(PsuError::Refused)?;
        self.io.write(report)?;
        Ok(())
    }

    /// The answer to `request`, skipping answers to other requests, waiting at most
    /// [`ANSWER_MS`] in all.
    fn answer(&mut self, request: &[u8; REPORT]) -> Result<Outcome, PsuError> {
        let deadline = Instant::now() + Duration::from_millis(ANSWER_MS);
        let mut buf = [0u8; MESSAGE];
        for _ in 0..MAX_SKIPPED {
            let left = deadline.saturating_duration_since(Instant::now());
            let n = self.io.read_timeout(&mut buf, left.as_millis() as i32)?;
            match protocol::reply(request, &buf[..n]) {
                Reply::Answer => {
                    let mut value = [0u8; MESSAGE];
                    value[..n].copy_from_slice(&buf[..n]);
                    return Ok(Outcome::Answer(Answer::Value(value)));
                }
                Reply::Unknown => return Ok(Outcome::Answer(Answer::Unknown)),
                Reply::WakeFirst => return Ok(Outcome::WakeFirst),
                Reply::Other => {
                    if left.is_zero() {
                        break;
                    }
                }
            }
        }
        Err(PsuError::Timeout)
    }

    /// One request and its answer; the request goes out once more when no answer
    /// comes (section 8).
    fn exchange(&mut self, request: &[u8; REPORT]) -> Result<Outcome, PsuError> {
        let mut tries = 0;
        loop {
            self.send(request)?;
            match self.answer(request) {
                Err(PsuError::Timeout) if tries == 0 => tries += 1,
                other => return other,
            }
        }
    }

    /// The wake-up message; its answer carries the product name.
    fn wake(&mut self) -> Result<Option<String>, PsuError> {
        match self.exchange(&protocol::wake())? {
            Outcome::Answer(Answer::Value(v)) => Ok(protocol::text(&v)),
            Outcome::Answer(Answer::Unknown) | Outcome::WakeFirst => Err(PsuError::Asleep),
        }
    }

    /// `request`'s answer; when the power supply asks for the wake-up message first,
    /// the wake-up message and then the request once more (section 5.1).
    fn ask(&mut self, request: &[u8; REPORT]) -> Result<Answer, PsuError> {
        match self.exchange(request)? {
            Outcome::Answer(a) => Ok(a),
            Outcome::WakeFirst => {
                self.wake()?;
                match self.exchange(request)? {
                    Outcome::Answer(a) => Ok(a),
                    Outcome::WakeFirst => Err(PsuError::Asleep),
                }
            }
        }
    }
}

/// How a register's answer reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Format {
    /// LINEAR11.
    Linear,
    /// One byte, percent.
    Percent,
    /// Four bytes of seconds, shown in hours.
    Hours,
}

/// One reading of the round (section 7.1).
#[derive(Clone, Copy, Debug)]
struct Item {
    register: u8,
    /// Its rail, for the rail registers.
    rail: Option<Rail>,
    key: &'static str,
    label: &'static str,
    kind: SensorKind,
    format: Format,
}

const fn item(
    register: u8,
    key: &'static str,
    label: &'static str,
    kind: SensorKind,
    format: Format,
) -> Item {
    Item {
        register,
        rail: None,
        key,
        label,
        kind,
        format,
    }
}

/// The readings before the rails, in section 7.1's order.
const ROUND: [Item; 8] = [
    item(
        reg::INPUT_VOLTAGE,
        "input_voltage",
        "Input voltage",
        SensorKind::Voltage,
        Format::Linear,
    ),
    item(
        reg::INPUT_CURRENT,
        "input_current",
        "Input current",
        SensorKind::Current,
        Format::Linear,
    ),
    item(
        reg::TEMPERATURE_1,
        "temperature1",
        "Temperature (voltage regulators)",
        SensorKind::Temperature,
        Format::Linear,
    ),
    item(
        reg::TEMPERATURE_2,
        "temperature2",
        "Temperature (case)",
        SensorKind::Temperature,
        Format::Linear,
    ),
    item(
        reg::FAN_SPEED,
        "fan",
        "Fan",
        SensorKind::Fan,
        Format::Linear,
    ),
    item(
        reg::FAN_DUTY,
        "fan_duty",
        "Fan duty",
        SensorKind::Load,
        Format::Percent,
    ),
    item(
        reg::OUTPUT_POWER,
        "output_power",
        "Output power",
        SensorKind::Power,
        Format::Linear,
    ),
    item(
        reg::UPTIME,
        "uptime",
        "Uptime",
        SensorKind::Other,
        Format::Hours,
    ),
];

/// A rail's three readings, after its selection.
fn rail_items(rail: Rail) -> [Item; 3] {
    let at = |register, key, label, kind| Item {
        register,
        rail: Some(rail),
        key,
        label,
        kind,
        format: Format::Linear,
    };
    [
        at(reg::RAIL_VOLTAGE, "voltage", "voltage", SensorKind::Voltage),
        at(reg::RAIL_CURRENT, "current", "current", SensorKind::Current),
        at(reg::RAIL_POWER, "power", "power", SensorKind::Power),
    ]
}

impl Item {
    /// Which register of which rail: how its misses are counted.
    fn slot(&self) -> (u8, u8) {
        (self.rail.map_or(0xFF, Rail::number), self.register)
    }

    /// Its value from an answer, when it is believable (Candela's own limits). A
    /// temperature of 0 is no reading (the HX1500i's second temperature).
    fn value(&self, answer: &[u8; MESSAGE]) -> Option<f64> {
        let v = match self.format {
            Format::Linear => protocol::linear_value(answer),
            Format::Percent => f64::from(answer[2]),
            Format::Hours => f64::from(protocol::seconds(answer)) / 3600.0,
        };
        let fits = match self.kind {
            SensorKind::Temperature => v > 0.0 && v <= 150.0,
            SensorKind::Voltage => (0.0..=300.0).contains(&v),
            SensorKind::Current => (0.0..=200.0).contains(&v),
            SensorKind::Power => (0.0..=3000.0).contains(&v),
            SensorKind::Fan => (0.0..=10_000.0).contains(&v),
            SensorKind::Load => (0.0..=100.0).contains(&v),
            _ => v.is_finite() && v >= 0.0,
        };
        fits.then_some(v)
    }

    fn reading(&self, device: &DeviceInfo, value: f64) -> SensorReading {
        let (key, label) = match self.rail {
            Some(rail) => (
                format!("{}_{}", rail.key(), self.key),
                format!("{} rail {}", rail.label(), self.label),
            ),
            None => (self.key.to_string(), self.label.to_string()),
        };
        let reading = SensorReading::new(
            format!("{}/{key}", device.id),
            device.name.clone(),
            self.kind,
            label,
            value,
        );
        if self.format == Format::Hours {
            reading.with_unit("h")
        } else {
            reading
        }
    }
}

/// Where the power supply was found.
struct Meta {
    id: String,
    location: String,
}

/// An HXi or RMi power supply, read once a second.
struct Psu<I: HidIo> {
    link: Link<I>,
    info: DeviceInfo,
    notes: Vec<String>,
    /// The last round's readings, and when it ended.
    readings: Vec<SensorReading>,
    read_at: Option<Instant>,
    polled: Option<Instant>,
    /// Registers (by rail and register) no longer asked for: the model doesn't know
    /// them, or they went unanswered too often.
    dropped: Vec<(u8, u8)>,
    /// Rounds in a row each register went unanswered or unknown.
    misses: HashMap<(u8, u8), u8>,
    /// It was stopped (paused, or the PC slept): the next start wakes it first.
    stopped: bool,
}

/// What the power supply said when it was opened, as notes.
fn open_notes(fan_mode: Option<u8>, ocp: Option<u8>) -> Vec<String> {
    let mut notes = vec![NOTE_READ_ONLY.to_string()];
    match fan_mode {
        Some(0x00) => notes.push("Its fan follows the power supply's own curve.".to_string()),
        Some(0x01) => notes.push(
            "Its fan runs at a fixed duty another program set; Candela leaves it as it is."
                .to_string(),
        ),
        _ => {}
    }
    match ocp {
        Some(0x02) => {
            notes.push("Over-current protection: each rail on its own (multi-rail).".to_string())
        }
        Some(_) => notes.push("Over-current protection: one rail (single-rail).".to_string()),
        None => {}
    }
    notes.push(NOTE_INPUT_VOLTAGE.to_string());
    notes.push(NOTE_ICUE.to_string());
    notes
}

/// Opens the power supply (section 7.1): stale answers emptied, the wake-up message,
/// then its names, fan mode and OCP mode, each read once.
fn connect<I: HidIo>(io: I, model: &str, meta: Meta, guard: Guard) -> Result<Psu<I>, String> {
    let mut link = Link { io, guard };
    let woke = link
        .locked(|l| l.wake())
        .map_err(|e| format!("{DRIVER}: no answer to the wake-up message: {e}"))?;
    let mut once = |register: u8| match link.locked(|l| l.ask(&protocol::read(register))) {
        Ok(Answer::Value(v)) => Some(v),
        _ => None,
    };
    let vendor = once(reg::VENDOR).and_then(|v| protocol::text(&v));
    let product = once(reg::PRODUCT).and_then(|v| protocol::text(&v));
    let fan_mode = once(reg::FAN_MODE).map(|v| v[2]);
    let ocp = once(reg::OCP_MODE).map(|v| v[2]);
    tracing::debug!(
        "{DRIVER}: {model} says it is {:?} {:?} ({:?} at the wake-up)",
        vendor,
        product,
        woke
    );
    let name = product.or(woke).unwrap_or_else(|| model.to_string());
    let name = name
        .strip_prefix("CORSAIR ")
        .or_else(|| name.strip_prefix("Corsair "))
        .unwrap_or(&name)
        .to_string();
    let info = DeviceInfo {
        id: meta.id,
        name: format!("{VENDOR} {name}"),
        vendor: VENDOR.to_string(),
        kind: DeviceKind::PowerSupply,
        driver: DRIVER.to_string(),
        location: meta.location,
        serial: None,
        firmware: None,
        product: None,
    };
    Ok(Psu {
        link,
        info,
        notes: open_notes(fan_mode, ocp),
        readings: Vec::new(),
        read_at: None,
        polled: None,
        dropped: Vec::new(),
        misses: HashMap::new(),
        stopped: false,
    })
}

impl<I: HidIo> Psu<I> {
    /// A round of readings when one is due.
    fn poll_due(&mut self) -> DeviceResult<()> {
        if self.polled.is_some_and(|t| t.elapsed() < POLL) {
            return Ok(());
        }
        self.polled = Some(Instant::now());
        match self.round() {
            // Another program kept the lock: the next round reads again.
            Ok(()) | Err(PsuError::Busy) => Ok(()),
            Err(e) => Err(e.into()),
        }
    }

    /// One round (section 7.1): the readings, then each rail's. It stops at the
    /// second request in a row without an answer, keeping the last round's readings
    /// (they go stale).
    fn round(&mut self) -> Result<(), PsuError> {
        let mut out = Vec::new();
        let mut silent = 0;
        for it in ROUND {
            if self.dropped.contains(&it.slot()) {
                continue;
            }
            let answer = self.link.locked(|l| l.ask(&protocol::read(it.register)));
            self.take(&it, answer, &mut out, &mut silent)?;
        }
        for rail in Rail::ALL {
            let items: Vec<Item> = rail_items(rail)
                .into_iter()
                .filter(|it| !self.dropped.contains(&it.slot()))
                .collect();
            if items.is_empty() {
                continue;
            }
            // The selection and its reads belong together: one lock for all four.
            let answers = self.link.locked(|l| {
                l.ask(&protocol::select(rail))?;
                let mut answers = Vec::new();
                let mut quiet = 0;
                for it in &items {
                    let answer = l.ask(&protocol::read(it.register));
                    quiet = if matches!(answer, Err(PsuError::Timeout)) {
                        quiet + 1
                    } else {
                        0
                    };
                    answers.push(answer);
                    if quiet >= 2 {
                        break;
                    }
                }
                Ok(answers)
            });
            match answers {
                Ok(answers) => {
                    // The selection was answered.
                    silent = 0;
                    for (it, answer) in items.iter().zip(answers) {
                        self.take(it, answer, &mut out, &mut silent)?;
                    }
                }
                Err(PsuError::Timeout) if silent == 0 => silent = 1,
                Err(e) => return Err(e),
            }
        }
        self.readings = out;
        self.read_at = Some(Instant::now());
        Ok(())
    }

    /// Notes one item's answer: its reading, or why there is none.
    fn take(
        &mut self,
        it: &Item,
        answer: Result<Answer, PsuError>,
        out: &mut Vec<SensorReading>,
        silent: &mut u32,
    ) -> Result<(), PsuError> {
        match answer {
            Ok(Answer::Value(v)) => {
                *silent = 0;
                self.misses.remove(&it.slot());
                if let Some(value) = it.value(&v) {
                    out.push(it.reading(&self.info, value));
                }
                Ok(())
            }
            Ok(Answer::Unknown) => {
                // The model doesn't know it (section 7.1: stop asking), unless this
                // answered another program's request.
                *silent = 0;
                self.missed(it);
                Ok(())
            }
            Err(PsuError::Timeout) => {
                *silent += 1;
                if *silent >= 2 {
                    return Err(PsuError::Timeout);
                }
                self.missed(it);
                Ok(())
            }
            Err(e) => Err(e),
        }
    }

    /// Counts a round without a value for `it`, which is dropped after [`GIVE_UP`].
    fn missed(&mut self, it: &Item) {
        let misses = self.misses.entry(it.slot()).or_insert(0);
        *misses += 1;
        if *misses >= GIVE_UP {
            tracing::info!(
                "{}: register {:02X} goes unanswered; Candela no longer asks for it",
                self.info.name,
                it.register
            );
            self.dropped.push(it.slot());
        }
    }
}

impl<I: HidIo> Device for Psu<I> {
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
        .with_keepalive(KEEPALIVE);
        self.notes
            .iter()
            .fold(caps, |caps, note| caps.with_note(note.clone()))
    }

    fn start(&mut self) -> DeviceResult<()> {
        if std::mem::take(&mut self.stopped) {
            // After a stop (a pause, a sleep) it may have switched its controller off.
            match self.link.locked(|l| l.wake()) {
                Ok(_) | Err(PsuError::Busy) => {}
                Err(e) => return Err(e.into()),
            }
        }
        self.polled = None;
        self.poll_due()
    }

    /// The service may hand a device without LEDs empty frames in place of
    /// keepalives: they bring the reading round too.
    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        if !colors.is_empty() {
            return Err(DeviceError::Protocol("a power supply has no LEDs".into()));
        }
        self.poll_due()
    }

    /// The reading round, once a second.
    fn keepalive(&mut self) -> DeviceResult<()> {
        self.poll_due()
    }

    fn resend(&self) -> Resend {
        Resend::NEVER
    }

    fn sensor_readings(&mut self) -> Vec<SensorReading> {
        if self.read_at.is_some_and(|t| t.elapsed() < STALE) {
            self.readings.clone()
        } else {
            Vec::new()
        }
    }

    fn sleep_lighting(&self) -> SleepLighting {
        SleepLighting::none("Candela drives no lighting on this device.")
    }

    /// Nothing to hand back: Candela changed nothing (section 7.1).
    fn stop(&mut self) -> DeviceResult<()> {
        self.stopped = true;
        Ok(())
    }
}

/// Opens a power supply that detection matched.
pub fn open(api: &HidApi, info: &hidapi::DeviceInfo, entry: &'static SupportedDevice) -> Opened {
    let model = match admit(
        info.vendor_id(),
        info.product_id(),
        (info.usage_page(), info.usage()),
        entry,
    ) {
        Ok(m) => m,
        Err(e) => return (Err(e), Vec::new()),
    };
    let location = info.path().to_string_lossy().into_owned();
    #[cfg(target_os = "linux")]
    if let Some(why) = kernel::owner(&kernel::Real, &location) {
        return (Err(why), Vec::new());
    }
    let io = match hid_util::open_device(api, info) {
        Ok(io) => io,
        Err(e) => return (Err(e), Vec::new()),
    };
    let meta = Meta {
        // No serial number: the USB port tells twins apart (section 2).
        id: hid_util::port_id(DRIVER, info),
        location,
    };
    match connect(io, model, meta, Guard::new()) {
        Ok(psu) => (Ok(Box::new(psu) as Box<dyn Device>), Vec::new()),
        Err(e) => (Err(e), Vec::new()),
    }
}
