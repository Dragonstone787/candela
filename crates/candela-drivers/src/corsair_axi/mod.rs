//! Corsair's AXi power supplies with a digital link: readings only.
//!
//! **Experimental.** Nobody has run it on a device yet. Built from the written
//! description in [`docs/protocols/corsair-axi.md`](../../../../docs/protocols/corsair-axi.md)
//! and Candela's own code alone; section numbers in comments are that description's.
//!
//! What it reads, once a second, as sensors: the input's voltage, current and power,
//! the output power, the 12 V rail and its channels, the 5 V and 3.3 V rails (and on
//! the AX1500i and AX1600i the -12 V and 5 V standby rails), the temperatures and the
//! fan's speed; the model, the firmware and (dongle family) the bridge's version
//! when it opens. It sets nothing.
//!
//! The protocol in short: a Silicon Labs part sits between USB and the power
//! supply's monitoring chip, and runs SMBus transactions for the host. Every message
//! is coded so that each byte on the wire is one of a fixed set ([`wire`]): a header,
//! two symbols per data byte, the end byte 00. A read is two messages: a transaction
//! that has the bridge read the register into its memory, then a fetch of those bytes.
//! The rails and channels are told apart by two selections, the main page and the
//! 12 V channel index: working registers, the only writes Candela makes.
//!
//! The quirks:
//!
//! - **Nothing is set.** [`bridge::allowed`], asked in the one place where a message
//!   leaves, lets out the set-up message, the reads and the two selections, and the
//!   selections only once the power supply has said it is a model of section 6.3
//!   that fits its product id, with a page and a channel of that model. No fan mode
//!   or duty, no over-current setting, no other register write, no other bridge
//!   command. Each selection is read back.
//! - **Two families** (section 2): the dongle family (`1C00`: AX760i, AX860i and
//!   AX1200i on the Corsair Link dongle, told apart by their model text; `1C02`: the
//!   AX1500i), a CP210x serial bridge, and the AX1600i (`1C11`), a part with Silicon
//!   Labs' USBXpress firmware whose bridge is asked whether each transaction has
//!   finished. `1C0E`, `1C0F`, `1C10` and `1C01` are only names: never opened.
//! - **Three ways in** ([`way_in`], section 3): on Linux the serial port Linux's own
//!   driver makes (`1C00`, `1C02`), or raw USB (`1C02` without that driver, `1C11`);
//!   on Windows Silicon Labs' library from Corsair's driver (iCUE installs it), or
//!   raw USB where the user put WinUSB on the device ([`crate::usbxpress`]).
//! - **The serial port is found again at every open** from the power supply's place
//!   on USB, and checked after the open by its device number before a byte goes
//!   out; the open itself can't be undone, so a port swapped in that moment still
//!   has its modem lines raised by the system's tty layer once before it is closed
//!   unused (accepted).
//! - On the AX1600i a round's rail and channel readings count only when every
//!   selection of the round read back as sent (the lead's decision 1).
//! - A model text that isn't one of the five, or not the one of its product id, is an
//!   unknown model: only its temperatures and fan are read, and nothing is selected.
//! - No answer to the model text is a power supply that is off: asked again every 10 s.
//! - **Other programs** (section 12): two programs on one bridge get each other's
//!   answers. While iCUE, Open Link Hub or another of Corsair's programs runs (as
//!   the service knows them), Candela lets the power supply go, and opens it again
//!   afterwards. Each read and each selection holds the lock Corsair programs share
//!   on Windows ([`crate::corsair_guard`]), and so does the set-up message.

mod bridge;
#[cfg(test)]
mod tests;
mod wire;

use crate::corsair_guard::Guard;
use crate::corsair_psu::protocol::linear11;
use crate::hid_util::sanitize_id;
use crate::listing::Driven;
use crate::read_only::{MakersApp, ReadOnly, Source, makers_program, sensor};
use crate::serial_port::{self, SerialIo, UsbPort};
use crate::usbxpress::library::{self, LibPipe, Loaded, Runner, Want};
use crate::usbxpress::raw::RawPipe;
use crate::usbxpress::{Chip, Kind, Pipe};
use crate::SupportedDevice;
use bridge::{Bridge, Channel, Family, Feeds, Link, Model, Page, Read, Said, Shared};
use candela_core::{Device, DeviceError, DeviceInfo, DeviceKind, DeviceResult, SensorKind, SensorReading};
use nusb::MaybeFuture;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Driver name used in [`SupportedDevice::driver`].
pub const DRIVER: &str = "corsair_axi";
const VENDOR: &str = "Corsair";
pub const VID: u16 = 0x1B1C;
/// The Corsair Link dongle, for the AX760i, AX860i and AX1200i (section 2).
const DONGLE: u16 = 0x1C00;
const AX1500I: u16 = 0x1C02;
const AX1600I: u16 = 0x1C11;
/// Known by name only (section 2): recognised, never opened. No device rule may
/// take them either.
pub const LEFT_OUT: [u16; 4] = [0x1C0E, 0x1C0F, 0x1C10, 0x1C01];
/// The ids Linux's serial driver makes a port for (section 3.3.1): the dongle family.
pub const ON_SERIAL_PORTS: [u16; 2] = [DONGLE, AX1500I];
/// The ids Candela may open over raw USB (sections 3.3.2 and 3.3.3): not the
/// dongle, which is read through its serial port only.
pub const ON_RAW_USB: [u16; 2] = [AX1500I, AX1600I];
/// The kernel's serial driver for the dongle family (section 3.3.1).
const SERIAL_DRIVER: &str = "cp210x";

/// Who else may hold the serial port, for the device search's note.
const HOLDERS: &str = "Open Link Hub or cpsumon";
const NOTE: &str =
    "Untested. Candela only reads the power supply, and leaves it alone while iCUE, its Corsair service or Open Link Hub runs.";
/// Corsair's program, as the list of makers' programs names it, with its service.
const ICUE: &str = "iCUE";
const ICUE_RUNS: &str = "iCUE or its Corsair service is running, so Candela leaves the power supply to them until both are stopped.";
/// The AX1200i's channels (section 6.3, the lead's decision under the owner's rule).
const AX1200I_NOTE: &str = "Nine of its ten 12 V channels are read; their numbering was never checked on an AX1200i.";
/// The device search's notes for the ones left alone.
const NOT_SUPPORTED: &str = "not supported: no public source describes it";
const NEEDS_DRIVER: &str =
    "needs Corsair's driver (iCUE installs it) or WinUSB; the System page says how";
const NO_PORT: &str = "Linux's serial driver for it (cp210x) made no port for it";
const ELSEWHERE: &str = "Candela reads the AXi power supplies on Linux and Windows only";
/// The serial way: the port under the device changed while Candela looked at it.
const MOVED: &str = "its serial port changed while Candela opened it";
const NO_LIBRARY: &str = "Silicon Labs' library isn't loaded";

/// Section 10: a power supply that doesn't say what it is may be off: asked again
/// this often. A link that didn't open is tried again as often.
const AGAIN: Duration = Duration::from_secs(10);
/// How long a message may take to go out (section 8).
const WRITE: Duration = Duration::from_millis(200);

const fn entry(pid: u16, name: &'static str) -> SupportedDevice {
    SupportedDevice {
        driver: DRIVER,
        vendor: VENDOR,
        name,
        vid: VID,
        pid: Some(pid),
        // The one interface (section 3).
        interface: None,
        usage_page: None,
        usage: None,
        collection: None,
        experimental: true,
    }
}

/// Section 2: the dongle family and the AX1600i, then the ids known by name only
/// ([`LEFT_OUT`], listed as not driven).
pub const SUPPORTED: &[SupportedDevice] = &[
    entry(DONGLE, "AX760i, AX860i or AX1200i"),
    entry(AX1500I, "AX1500i"),
    entry(AX1600I, "AX1600i"),
    entry(0x1C0E, "AX850i"),
    entry(0x1C0F, "AX1000i"),
    entry(0x1C10, "AX1300i"),
    entry(0x1C01, "Link USB dongle (1C01)"),
];

/// What Candela does with an id of the table, for the lists of supported devices
/// ([`crate::listed`]): nothing with those known by name only.
pub(crate) fn driven(pid: u16) -> Driven {
    if LEFT_OUT.contains(&pid) { Driven::Not } else { Driven::All }
}

/// The family of a power supply by its product id, if Candela opens it.
fn family_of(pid: u16) -> Option<Family> {
    match pid {
        DONGLE | AX1500I => Some(Family::Dongle),
        AX1600I => Some(Family::Newer),
        _ => None,
    }
}

/// Its Silicon Labs part and endpoints (sections 2 and 3.1).
fn kind_of(family: Family) -> Kind {
    match family {
        Family::Dongle => Kind { chip: Chip::SerialBridge, out: 0x01, inn: 0x81 },
        Family::Newer => Kind { chip: Chip::Firmware, out: 0x02, inn: 0x82 },
    }
}

/// The systems Candela runs on, as far as the way to these power supplies goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum System {
    Linux,
    Windows,
    Other,
}

impl System {
    const THIS: System = if cfg!(target_os = "linux") {
        System::Linux
    } else if cfg!(windows) {
        System::Windows
    } else {
        System::Other
    };
}

/// A power supply on USB as the system lists it, before anything is opened.
#[derive(Clone, Debug)]
struct Seen {
    pid: u16,
    /// Its place on USB (`usb:1b1c:<pid>:<bus>-<ports>`), the device search's path.
    place: String,
    serial: Option<String>,
    /// Linux: the port Linux's serial driver made for it.
    tty: Option<String>,
    /// The driver that has it: on Linux the one bound to its interface, on Windows
    /// the device's service.
    driver: Option<String>,
    /// Windows' instance id of the device.
    instance: String,
}

/// How a power supply is reached (section 3).
#[derive(Clone, Debug, PartialEq, Eq)]
enum Way {
    /// The serial port Linux's own driver made ([`Serial`]), found again from the
    /// device's place at every open ([`Ports`]).
    SerialPort,
    /// Raw USB ([`RawPipe`]).
    RawUsb,
    /// Silicon Labs' library ([`LibPipe`]).
    Library,
    /// None: left alone, and why.
    LeftAlone(String),
}

/// The one place that picks the way in (sections 3.3 to 3.6), by system, product id
/// and what the system says of the device. Nothing is ever detached, bound or
/// written to the system.
fn way_in(system: System, seen: &Seen) -> Way {
    if family_of(seen.pid).is_none() {
        return Way::LeftAlone(NOT_SUPPORTED.into());
    }
    match system {
        System::Linux => match (&seen.tty, &seen.driver) {
            // 3.3.1: the port, which is preferred while the driver is bound.
            (Some(_), Some(driver)) if ON_SERIAL_PORTS.contains(&seen.pid) && driver == SERIAL_DRIVER => Way::SerialPort,
            (_, Some(driver)) => Way::LeftAlone(held(driver)),
            // 3.3.2 and 3.3.3: raw USB for the AX1500i and the AX1600i; the dongle
            // has been in the serial driver's table for long.
            _ if seen.pid == DONGLE => Way::LeftAlone(NO_PORT.into()),
            _ => Way::RawUsb,
        },
        System::Windows => match seen.driver.as_deref() {
            Some(d) if d.eq_ignore_ascii_case(library::SERVICE) => Way::Library,
            Some(d) if d.eq_ignore_ascii_case("winusb") => Way::RawUsb,
            None => Way::LeftAlone(NEEDS_DRIVER.into()),
            Some(d) => Way::LeftAlone(format!("its driver ({d}) is neither Corsair's nor WinUSB; the System page says what to do")),
        },
        System::Other => Way::LeftAlone(ELSEWHERE.into()),
    }
}

fn held(driver: &str) -> String {
    format!("a driver of the system ({driver}) holds it, so Candela leaves it alone")
}

/// Linux's own serial port as the bridge's link: raw, 115200 8N1, for Candela alone
/// ([`serial_port::open`]).
struct Serial(Box<dyn SerialIo>);

impl Link for Serial {
    fn write(&mut self, bytes: &[u8]) -> DeviceResult<()> {
        self.0.write_message(bytes)
    }
    fn read(&mut self, buf: &mut [u8], timeout: Duration) -> DeviceResult<usize> {
        self.0.read(buf, timeout)
    }
    fn flush(&mut self) -> DeviceResult<()> {
        self.0.clear_input()
    }
    fn now(&self) -> Instant {
        self.0.now()
    }
    fn pause(&mut self, d: Duration) {
        self.0.pause(d);
    }
}

/// A way in to Silicon Labs' parts as the bridge's link.
struct PipeLink(Box<dyn Pipe>);

impl Link for PipeLink {
    fn write(&mut self, bytes: &[u8]) -> DeviceResult<()> {
        self.0.write(bytes, WRITE)
    }
    fn read(&mut self, buf: &mut [u8], timeout: Duration) -> DeviceResult<usize> {
        self.0.read(buf, timeout)
    }
    fn flush(&mut self) -> DeviceResult<()> {
        self.0.discard()
    }
}

/// Opens the link (again): [`DeviceError::Io`] with the reason when it didn't open,
/// [`DeviceError::Disconnected`] when the device is gone.
type Connect<L> = Box<dyn FnMut() -> DeviceResult<L> + Send>;
/// Whether one of Corsair's programs runs now.
type Running = Box<dyn Fn() -> MakersApp + Send>;
type Clock = Box<dyn Fn() -> Instant + Send>;

/// What the power supply has said it is, on the link that is open.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Knows {
    /// Nothing yet: asked at once, or again at this time (it may be off).
    Nothing(Option<Instant>),
    /// A model of section 6.3: everything is read.
    Model(Model),
    /// Another model text: what doesn't take a selection, and nothing is selected.
    Other,
}

/// One reading of a round: its register and how it is shown.
#[derive(Clone, Copy)]
struct Item {
    read: Read,
    key: &'static str,
    label: &'static str,
    kind: SensorKind,
    /// The rail's voltage, for a rail's voltage; `None` for the input's.
    rated: Option<f64>,
}

const fn item(read: Read, key: &'static str, label: &'static str, kind: SensorKind) -> Item {
    Item { read, key, label, kind, rated: None }
}

const fn volts(read: Read, key: &'static str, label: &'static str, rated: f64) -> Item {
    Item { read, key, label, kind: SensorKind::Voltage, rated: Some(rated) }
}

/// Section 7, round step 1, on main page 0: the input.
const INPUT: [Item; 3] = [
    item(Read::INPUT_VOLTAGE, "input_voltage", "Input voltage", SensorKind::Voltage),
    item(Read::INPUT_CURRENT, "input_current", "Input current", SensorKind::Current),
    item(Read::INPUT_POWER, "input_power", "Input power", SensorKind::Power),
];

/// Main page 0: the 12 V rail, whose power is the total output power (section 6.2).
const V12: [Item; 2] = [
    volts(Read::VOLTAGE, "12v_voltage", "12 V rail voltage", 12.0),
    item(Read::CURRENT, "12v_current", "12 V rail current", SensorKind::Current),
];
const OUTPUT_POWER: Item = item(Read::POWER, "output_power", "Output power", SensorKind::Power);
const WORKED_OUT: &str = "Output power (worked out)";

/// What every model shows without a selection (and all an unknown model gets). The
/// temperatures are numbered (question 5).
const TEMPERATURE_2: Item = item(Read::TEMPERATURE_2, "temperature2", "Temperature 2", SensorKind::Temperature);
const FAN: Item = item(Read::FAN, "fan", "Fan", SensorKind::Fan);
const TEMPERATURE_1: Item = item(Read::TEMPERATURE_1, "temperature1", "Temperature 1", SensorKind::Temperature);

/// Section 7, step 3: the rails of main pages 1 to 4 (3 and 4 on the AX1500i and
/// AX1600i only).
const RAILS: [(Page, [Item; 3]); 4] = [
    (
        Page::V5,
        [
            volts(Read::VOLTAGE, "5v_voltage", "5 V rail voltage", 5.0),
            item(Read::CURRENT, "5v_current", "5 V rail current", SensorKind::Current),
            item(Read::POWER, "5v_power", "5 V rail power", SensorKind::Power),
        ],
    ),
    (
        Page::V3_3,
        [
            volts(Read::VOLTAGE, "3v3_voltage", "3.3 V rail voltage", 3.3),
            item(Read::CURRENT, "3v3_current", "3.3 V rail current", SensorKind::Current),
            item(Read::POWER, "3v3_power", "3.3 V rail power", SensorKind::Power),
        ],
    ),
    (
        Page::Minus12,
        [
            volts(Read::VOLTAGE, "minus12v_voltage", "-12 V rail voltage", -12.0),
            item(Read::CURRENT, "minus12v_current", "-12 V rail current", SensorKind::Current),
            item(Read::POWER, "minus12v_power", "-12 V rail power", SensorKind::Power),
        ],
    ),
    (
        Page::Standby5,
        [
            volts(Read::VOLTAGE, "5vsb_voltage", "5 V standby voltage", 5.0),
            item(Read::CURRENT, "5vsb_current", "5 V standby current", SensorKind::Current),
            item(Read::POWER, "5vsb_power", "5 V standby power", SensorKind::Power),
        ],
    ),
];

/// What a model reads without any selection: 8E and 90, and 8D on the dongle's
/// three only (section 7 step 1 reads it "if it answers"; Corsair's own software
/// never reads it on the AX1500i or the AX1600i, section 6.2).
fn unselected(pid: u16) -> &'static [Item] {
    const WITH_8D: [Item; 3] = [TEMPERATURE_2, FAN, TEMPERATURE_1];
    if pid == DONGLE { &WITH_8D } else { &WITH_8D[..2] }
}

/// A channel's name.
fn channel_name(c: Channel) -> String {
    match c.feeds {
        Feeds::GpuCpu(n) => format!("GPU/CPU {n}"),
        Feeds::Pin24 => "24-pin".into(),
        Feeds::SataPata => "SATA/PATA".into(),
        Feeds::Unmatched => format!("12 V channel {}", c.number()),
    }
}

/// Whether a reading can be true (Candela's own limits): a rail within a quarter of
/// its voltage (negative for the -12 V rail), the input on mains, nothing negative,
/// a temperature above 0.
fn plausible(kind: SensorKind, rated: Option<f64>, v: f64) -> bool {
    match (kind, rated) {
        (SensorKind::Voltage, Some(r)) => {
            let (a, b) = (0.75 * r, 1.25 * r);
            (a.min(b)..=a.max(b)).contains(&v)
        }
        (SensorKind::Voltage, None) => (80.0..=300.0).contains(&v),
        (SensorKind::Current, _) => (0.0..=200.0).contains(&v),
        (SensorKind::Power, _) => (0.0..=3000.0).contains(&v),
        (SensorKind::Temperature, _) => v > 0.0 && v <= 150.0,
        (SensorKind::Fan, _) => (0.0..=10_000.0).contains(&v),
        _ => false,
    }
}

/// One reading: its key, kind, label and value.
type Reading = (String, SensorKind, String, f64);

/// Reads `items` in their order.
fn each<L: Link>(b: &mut Bridge<L>, items: &[Item], out: &mut Vec<Reading>) -> DeviceResult<()> {
    for it in items {
        take(b.read(it.read)?, it, it.key.into(), it.label.into(), out);
    }
    Ok(())
}

/// Notes `got`'s value as `item`'s reading when it can be true. A reading the power
/// supply didn't answer is left out: absent, not zero. A reading of 0 is 0.
fn take(got: Result<Vec<u8>, bridge::Miss>, it: &Item, key: String, label: String, out: &mut Vec<Reading>) -> Option<f64> {
    let v = got.ok()?;
    let value = linear11(v[0], v[1]);
    plausible(it.kind, it.rated, value).then(|| {
        out.push((key, it.kind, label, value));
        value
    })
}

/// Main page 0's 12 V rail and the output power: register 96, or where it reads 0
/// (one AX1500i firmware) 8B × 8C, marked as worked out (section 6.2).
fn page_zero<L: Link>(b: &mut Bridge<L>, out: &mut Vec<Reading>) -> DeviceResult<()> {
    let mut rail = [None, None];
    for (slot, it) in rail.iter_mut().zip(&V12) {
        *slot = take(b.read(it.read)?, it, it.key.into(), it.label.into(), out);
    }
    let mut power = Vec::new();
    let got = b.read(OUTPUT_POWER.read)?;
    match (take(got, &OUTPUT_POWER, OUTPUT_POWER.key.into(), OUTPUT_POWER.label.into(), &mut power), rail) {
        (Some(p), [Some(v), Some(i)]) if p == 0.0 && plausible(SensorKind::Power, None, v * i) => {
            out.push((OUTPUT_POWER.key.into(), SensorKind::Power, WORKED_OUT.into(), v * i));
        }
        _ => out.extend(power),
    }
    Ok(())
}

/// Reads 12 V channel `c` once it is selected: 8B, E8 and E9 on the dongle family,
/// E8 alone on the AX1600i (section 6.4).
fn channel<L: Link>(b: &mut Bridge<L>, c: Channel, out: &mut Vec<Reading>) -> DeviceResult<()> {
    const VOLTAGE: (Item, &str) = (volts(Read::VOLTAGE, "", "", 12.0), "voltage");
    const CURRENT: (Item, &str) = (item(Read::CHANNEL_CURRENT, "", "", SensorKind::Current), "current");
    const POWER: (Item, &str) = (item(Read::CHANNEL_POWER, "", "", SensorKind::Power), "power");
    let (n, name) = (c.number(), channel_name(c));
    let reads: &[(Item, &str)] = match b.family() {
        Family::Dongle => &[VOLTAGE, CURRENT, POWER],
        Family::Newer => &[CURRENT],
    };
    for (it, what) in reads {
        let got = b.read(it.read)?;
        take(got, it, format!("channel{n}_{what}"), format!("{name} {what}"), out);
    }
    Ok(())
}

/// The lock Corsair programs share on Windows ([`crate::corsair_guard`]).
fn shared_lock() -> Box<dyn Shared> {
    Box::new(Guard::new())
}

struct Supply<L> {
    info: DeviceInfo,
    pid: u16,
    connect: Connect<L>,
    bridge: Option<Bridge<L>>,
    guard: fn() -> Box<dyn Shared>,
    running: Running,
    clock: Clock,
    /// The program that has the power supply now: the link is closed meanwhile.
    left_to: Option<&'static str>,
    /// Why the link didn't open again, and when it is tried again.
    trouble: Option<String>,
    retry_at: Option<Instant>,
    knows: Knows,
    firmware: Option<String>,
    bridge_version: Option<(u8, u8)>,
    values: Vec<Reading>,
    /// The AX1600i's rail and channel readings were left out once: said in the log.
    said_unchecked: bool,
}

impl<L: Link> Supply<L> {
    fn new(info: DeviceInfo, pid: u16, connect: Connect<L>, running: Running) -> Self {
        Self {
            info,
            pid,
            connect,
            bridge: None,
            guard: shared_lock,
            running,
            clock: Box::new(Instant::now),
            left_to: None,
            trouble: None,
            retry_at: None,
            knows: Knows::Nothing(None),
            firmware: None,
            bridge_version: None,
            values: Vec::new(),
            said_unchecked: false,
        }
    }

    /// What opening it for the device search does (section 7): the link opened and
    /// the bridge set up, its version, the model and the firmware, all only while no
    /// other Corsair program may use it. A link that doesn't open or a bridge that
    /// doesn't answer is an error; a power supply that doesn't say its model isn't.
    fn begin(&mut self) -> DeviceResult<()> {
        if (self.running)() != MakersApp::NoneRuns {
            return Ok(());
        }
        self.connect_now()?;
        self.identify()?;
        Ok(())
    }

    /// Opens the link and sets the bridge up; what the power supply said on the link
    /// before counts no more.
    fn connect_now(&mut self) -> DeviceResult<()> {
        let link = (self.connect)()?;
        let mut bridge = Bridge::start(link, self.pid, (self.guard)())?;
        // Section 7, step 3: the dongle family only.
        if bridge.family() == Family::Dongle
            && let Ok(v) = bridge.version()?
        {
            self.bridge_version = Some(v);
        }
        self.bridge = Some(bridge);
        self.knows = Knows::Nothing(None);
        self.show_firmware();
        Ok(())
    }

    /// Opens the link again when that is due. `false`: not now (`trouble` says why).
    fn reconnect(&mut self) -> DeviceResult<bool> {
        let now = (self.clock)();
        if self.retry_at.is_some_and(|t| now < t) {
            return Ok(false);
        }
        match self.connect_now() {
            Ok(()) => {
                (self.trouble, self.retry_at) = (None, None);
                Ok(true)
            }
            Err(DeviceError::Io(why)) => {
                (self.trouble, self.retry_at) = (Some(why), Some(now + AGAIN));
                Ok(false)
            }
            Err(e) => Err(e),
        }
    }

    /// What is asked on the open link: what it is, until it said, then a round.
    fn on_link(&mut self) -> DeviceResult<()> {
        if !self.identify()? {
            self.values.clear();
            return Ok(());
        }
        self.round()
    }

    /// The link failed: closed, nothing shown, opened again after [`AGAIN`].
    fn broken(&mut self, why: String) {
        let now = (self.clock)();
        tracing::debug!("{DRIVER}: {}: {why}; opened again in {} s", self.info.name, AGAIN.as_secs());
        self.bridge = None;
        self.knows = Knows::Nothing(None);
        self.values.clear();
        (self.trouble, self.retry_at) = (Some(why), Some(now + AGAIN));
    }

    /// Closes the link: nothing goes out until it is opened again.
    fn let_go(&mut self) {
        self.bridge = None;
        self.knows = Knows::Nothing(None);
        self.values.clear();
        (self.trouble, self.retry_at) = (None, None);
    }

    /// Section 7, steps 4 and 5, until it answers. `false`: it hasn't said what it is.
    fn identify(&mut self) -> DeviceResult<bool> {
        let Some(bridge) = self.bridge.as_mut() else {
            return Ok(false);
        };
        let now = (self.clock)();
        match self.knows {
            Knows::Nothing(Some(at)) if now < at => return Ok(false),
            Knows::Nothing(_) => {}
            _ => return Ok(true),
        }
        // Section 10: no answer is the same as a failed one: it may be off.
        let said = match bridge.identify(self.pid) {
            Ok(said) => said,
            Err(DeviceError::Timeout) => Err(bridge::Miss::Failed),
            Err(e) => return Err(e),
        };
        let knows = match said {
            Ok(Said::Model(m)) => Knows::Model(m),
            Ok(Said::Other(text)) => {
                // A name is all it gets from its text.
                self.info.name = format!("{VENDOR} {text}");
                Knows::Other
            }
            Err(_) => {
                self.knows = Knows::Nothing(Some(now + AGAIN));
                return Ok(false);
            }
        };
        if let Ok(f) = bridge.firmware()? {
            self.firmware = Some(f);
        }
        if let Knows::Model(m) = knows {
            self.info.name = format!("{VENDOR} {}", m.name());
        }
        self.knows = knows;
        self.show_firmware();
        Ok(true)
    }

    /// The firmware a.b.c, and the bridge's version after it.
    fn show_firmware(&mut self) {
        let bridge = self.bridge_version.map(|(major, minor)| format!("bridge {major}.{minor}"));
        self.info.firmware = match (&self.firmware, bridge) {
            (Some(f), Some(b)) => Some(format!("{f} ({b})")),
            (Some(f), None) => Some(f.clone()),
            (None, b) => b,
        };
    }

    /// One round of section 7 for what it said it is. A request without any answer
    /// ends it ([`DeviceError::Timeout`]): the readings of the last round stay until
    /// they go stale.
    fn round(&mut self) -> DeviceResult<()> {
        let Some(b) = self.bridge.as_mut() else {
            return Ok(());
        };
        let mut out = Vec::new();
        match self.knows {
            Knows::Nothing(_) => {}
            Knows::Other => each(b, unselected(self.pid), &mut out)?,
            Knows::Model(m) if m.family() == Family::Dongle => dongle_round(b, m, self.pid, &mut out)?,
            Knows::Model(m) => {
                if !newer_round(b, m, &mut out)? && !self.said_unchecked {
                    tracing::warn!(
                        "{DRIVER}: {}: a page or channel selection didn't read back as sent, so the round's rail \
                         and channel readings were left out (said once)",
                        self.info.name
                    );
                    self.said_unchecked = true;
                }
            }
        }
        self.values = out;
        Ok(())
    }
}

/// Section 7, the dongle family's round: main page 0 first (6.2), and each selection
/// with its read-back and its reads under one hold of the shared lock (section 8). A
/// page that doesn't read back is left out for the round, and so is a channel
/// (section 5).
fn dongle_round<L: Link>(b: &mut Bridge<L>, m: Model, pid: u16, out: &mut Vec<Reading>) -> DeviceResult<()> {
    // Step 1: main page 0 with the input and the 12 V rail, then what needs no
    // selection.
    let page_0 = b
        .on_page(Page::V12, |b| {
            each(b, &INPUT, out)?;
            page_zero(b, out)
        })?
        .is_ok();
    each(b, unselected(pid), out)?;
    // Step 2: each 12 V channel, page 0 still selected.
    if page_0 {
        for &c in m.channels() {
            let _ = b.on_channel(c, |b| channel(b, c, out))?;
        }
    }
    // Step 3: the other pages of the model.
    for (page, items) in &RAILS {
        if m.pages().contains(page) {
            let _ = b.on_page(*page, |b| each(b, items, out))?;
        }
    }
    // Step 4: main page 0 again, for other programs.
    let _ = b.select_page(Page::V12)?;
    Ok(())
}

/// Section 7, the AX1600i's round (section 6.4 and the lead's decision 1): main page 0
/// first (6.2) with its rail, the input, the temperature and the fan, then channels
/// 1 to 12 and pages 1 to 4 as on the dongle family, each group under one hold of the
/// shared lock. The pages' and channels' readings count only when every selection of
/// the round read back as sent: `false` when they were left out.
fn newer_round<L: Link>(b: &mut Bridge<L>, m: Model, out: &mut Vec<Reading>) -> DeviceResult<bool> {
    let mut selected = Vec::new();
    let mut checked = b.on_page(Page::V12, |b| page_zero(b, &mut selected))?.is_ok();
    each(b, &INPUT, out)?;
    each(b, unselected(AX1600I), out)?;
    if checked {
        for &c in m.channels() {
            checked = b.on_channel(c, |b| channel(b, c, &mut selected))?.is_ok();
            if !checked {
                break;
            }
        }
    }
    for (page, items) in &RAILS {
        if !checked {
            break;
        }
        if m.pages().contains(page) {
            checked = b.on_page(*page, |b| each(b, items, &mut selected))?.is_ok();
        }
    }
    let back = b.select_page(Page::V12)?.is_ok();
    let counted = checked && back;
    if counted {
        out.extend(selected);
    }
    Ok(counted)
}

impl<L: Link> Source for Supply<L> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn notes(&self) -> Vec<String> {
        let mut notes = vec![NOTE.to_string()];
        if self.knows == Knows::Model(Model::Ax1200i) {
            notes.push(AX1200I_NOTE.into());
        }
        notes
    }

    /// Section 8: once a second, not more often.
    fn every(&self) -> Duration {
        Duration::from_secs(1)
    }

    fn read(&mut self) -> DeviceResult<()> {
        let now = (self.running)();
        self.left_to = match now {
            MakersApp::Runs(app) => Some(app),
            MakersApp::NotKnown | MakersApp::NoneRuns => None,
        };
        if now != MakersApp::NoneRuns {
            // Section 12: its messages and Candela's would mix, and it can't open the
            // device while Candela has it. While the service doesn't know yet, the
            // round waits without a word.
            self.let_go();
            return Ok(());
        }
        if self.bridge.is_none() && !self.reconnect()? {
            self.values.clear();
            return Ok(());
        }
        match self.on_link() {
            // The link failed under a call (a library call given up, a port that
            // broke): it is closed, and a reopen is an opening, from the set-up on
            // (section 7), once it is due.
            Err(DeviceError::Io(why)) => {
                self.broken(why);
                Ok(())
            }
            r => r,
        }
    }

    fn sensors(&self) -> Vec<SensorReading> {
        self.values
            .iter()
            .map(|(key, kind, label, v)| sensor(&self.info, key, *kind, label.clone(), *v))
            .collect()
    }

    fn warning(&self) -> Option<String> {
        match self.left_to {
            // The service keeps the power supply after iCUE's window is closed.
            Some(ICUE) => Some(ICUE_RUNS.into()),
            Some(app) => Some(format!("{app} is running, so Candela leaves the power supply to it until it stops.")),
            None => self.trouble.clone(),
        }
    }

    /// Section 7: nothing to give back. The link is closed; the next round opens it
    /// again and sets the bridge up first, which may have lost power in a sleep.
    fn stop(&mut self) -> DeviceResult<()> {
        self.let_go();
        self.left_to = None;
        Ok(())
    }
}

// ── The device search ───────────────────────────────────────────────────────

/// What a look for these power supplies found.
#[derive(Default)]
pub struct Detected {
    /// The power supplies opened, with their place on USB ([`usb_path`]) and ids.
    pub devices: Vec<Found>,
    /// Every power supply Candela drives that is on USB, opened or not, by place.
    pub present: Vec<String>,
    /// Problems and power supplies left alone, for the user.
    pub notes: Vec<String>,
}

pub struct Found {
    pub path: String,
    pub ids: (u16, u16),
    pub device: Box<dyn Device>,
}

/// The place of a USB device (`usb:<vid>:<pid>:<bus>-<ports>`).
fn place_of(info: &nusb::DeviceInfo) -> String {
    let ports: Vec<String> = info.port_chain().iter().map(u8::to_string).collect();
    format!("usb:{:04x}:{:04x}:{}-{}", info.vendor_id(), info.product_id(), info.bus_id(), ports.join("."))
}

/// The place of a power supply Candela opens, or `None` for any other USB device
/// (and on systems other than Linux and Windows for all).
pub fn usb_path(info: &nusb::DeviceInfo) -> Option<String> {
    let opened = info.vendor_id() == VID && family_of(info.product_id()).is_some();
    (opened && System::THIS != System::Other).then(|| place_of(info))
}

/// Linux: interface 0 of a USB device in sysfs.
struct Zero {
    /// Its folder.
    path: PathBuf,
    /// The port Linux's serial driver made for it (`ttyUSB…`).
    tty: Option<String>,
    /// The driver bound to it.
    driver: Option<String>,
}

/// Linux: interface 0 of the USB device at `device` in sysfs, if it has one. Nothing
/// is written.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn interface_zero(device: &Path) -> Option<Zero> {
    let read = |p: PathBuf| std::fs::read_to_string(p).ok().map(|s| s.trim().to_string());
    let name = device.file_name().map(|n| n.to_string_lossy().into_owned())?;
    let mut entries: Vec<PathBuf> = std::fs::read_dir(device)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with(&format!("{name}:"))))
        .collect();
    entries.sort();
    let path = entries.into_iter().find(|p| read(p.join("bInterfaceNumber")).as_deref() == Some("00"))?;
    let mut ttys: Vec<String> = std::fs::read_dir(&path)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with("ttyUSB"))
        .collect();
    ttys.sort();
    let driver = std::fs::read_link(path.join("driver"))
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()));
    Some(Zero { tty: ttys.into_iter().next(), driver, path })
}

/// The sysfs folder of the USB device at a place: [`usb_folder`], or a test's.
type Finder = Box<dyn Fn(&str) -> Option<PathBuf> + Send>;

/// Where the serial way looks for a power supply's port at every open (section
/// 7): the USB device at its place now, and the system's list of serial ports. A
/// port's path from an earlier look is never opened.
struct Ports {
    /// The sysfs folder of the USB device at a place, if the one there now has the
    /// place's ids.
    at: Finder,
    /// `/sys/class/tty`.
    ttys: PathBuf,
    /// `/dev`.
    dev: PathBuf,
}

impl Ports {
    fn system() -> Self {
        Self { at: Box::new(usb_folder), ttys: "/sys/class/tty".into(), dev: "/dev".into() }
    }

    /// The port of the power supply at `place` now: the tty of interface 0 of the USB
    /// device there, while the kernel's serial driver is the one bound to it and the
    /// system's list of serial ports puts that tty below that interface, with the
    /// device number that list gives for it. [`DeviceError::Disconnected`]: no such
    /// device at the place.
    fn port(&self, place: &str) -> DeviceResult<PortNow> {
        let device = (self.at)(place).ok_or(DeviceError::Disconnected)?;
        let zero = interface_zero(&device).ok_or_else(|| DeviceError::Io(NO_PORT.into()))?;
        match zero.driver.as_deref() {
            Some(SERIAL_DRIVER) => {}
            Some(driver) => return Err(DeviceError::Io(held(driver))),
            None => return Err(DeviceError::Io(NO_PORT.into())),
        }
        let name = zero.tty.ok_or_else(|| DeviceError::Io(NO_PORT.into()))?;
        let below = std::fs::canonicalize(self.ttys.join(&name))
            .ok()
            .zip(std::fs::canonicalize(&zero.path).ok())
            .is_some_and(|(tty, interface)| tty.starts_with(interface));
        if !below {
            return Err(DeviceError::Io(MOVED.into()));
        }
        let number = std::fs::read_to_string(self.ttys.join(&name).join("dev"))
            .ok()
            .and_then(|text| {
                let (major, minor) = text.trim().split_once(':')?;
                Some((major.parse().ok()?, minor.parse().ok()?))
            })
            .ok_or_else(|| DeviceError::Io(NO_PORT.into()))?;
        Ok(PortNow { path: self.dev.join(&name).to_string_lossy().into_owned(), number })
    }
}

/// A power supply's serial port as [`Ports::port`] found it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct PortNow {
    /// `/dev/ttyUSB…`.
    path: String,
    /// Its device number (major, minor) by `/sys/class/tty/<name>/dev`.
    number: (u32, u32),
}

/// The sysfs folder of the power supply at `place` now (Linux).
fn usb_folder(place: &str) -> Option<PathBuf> {
    #[cfg(target_os = "linux")]
    {
        listed().into_iter().find(|(s, _)| s.place == place).map(|(_, d)| d.sysfs_path().to_path_buf())
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = place;
        None
    }
}

/// What opens a serial port: [`serial_port::open`], or a test's.
type PortOpener = Box<dyn Fn(&UsbPort) -> Result<Box<dyn SerialIo>, String> + Send>;

/// The serial way's link (section 7, "Open (Linux, dongle family, through the serial
/// port)"): the port found again from the device's place, opened, and looked at once
/// more before a byte goes out: the same port below the same interface, and the
/// opened port's device number the one the system's list gives for it. When it
/// isn't, it is closed unused.
fn serial_connector(seen: &Seen, ports: Ports, open: PortOpener) -> Connect<Box<dyn Link>> {
    let (place, pid, serial) = (seen.place.clone(), seen.pid, seen.serial.clone());
    Box::new(move || {
        let found = ports.port(&place)?;
        let port = UsbPort { path: found.path.clone(), vid: VID, pid, serial: serial.clone(), interface: Some(0) };
        let io = match open(&port) {
            Ok(io) => io,
            Err(why) => {
                return Err(match ports.port(&place) {
                    Err(DeviceError::Disconnected) => DeviceError::Disconnected,
                    _ => DeviceError::Io(why),
                });
            }
        };
        match ports.port(&place) {
            Ok(now) if now == found && io.device_number() == Some(now.number) => {
                Ok(Box::new(Serial(io)) as Box<dyn Link>)
            }
            Err(DeviceError::Disconnected) => Err(DeviceError::Disconnected),
            _ => Err(DeviceError::Io(MOVED.into())),
        }
    })
}

/// Every power supply of section 2 on USB, with what the system says of it, and
/// what to open it by. Nothing is opened.
fn listed() -> Vec<(Seen, nusb::DeviceInfo)> {
    let list = match nusb::list_devices().wait() {
        Ok(list) => list,
        Err(e) => {
            tracing::debug!("{DRIVER}: listing USB devices: {e}");
            return Vec::new();
        }
    };
    list.filter(|d| d.vendor_id() == VID && (family_of(d.product_id()).is_some() || LEFT_OUT.contains(&d.product_id())))
        .map(|d| {
            #[cfg(target_os = "linux")]
            let ((tty, driver), instance) = (
                interface_zero(d.sysfs_path()).map_or((None, None), |z| (z.tty.map(|n| format!("/dev/{n}")), z.driver)),
                String::new(),
            );
            #[cfg(windows)]
            let ((tty, driver), instance) =
                ((None, d.driver().map(str::to_string)), d.instance_id().to_string_lossy().into_owned());
            #[cfg(not(any(target_os = "linux", windows)))]
            let ((tty, driver), instance) = ((None, None), String::new());
            let serial = d.serial_number().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
            (Seen { pid: d.product_id(), place: place_of(&d), serial, tty, driver, instance }, d)
        })
        .collect()
}

fn still_there(place: &str) -> bool {
    listed().iter().any(|(s, _)| s.place == place)
}

/// Its stable id: by the USB serial number, or by its place where it has none or
/// another one with its ids shows the same (section 10: the AX1500i's may be a
/// placeholder).
fn id_of(seen: &Seen, all: &[Seen]) -> String {
    let alike = |s: &&Seen| s.pid == seen.pid && s.serial.is_some() && s.serial == seen.serial;
    let tail = match &seen.serial {
        Some(serial) if all.iter().filter(alike).count() == 1 => serial.clone(),
        _ => seen.place.clone(),
    };
    sanitize_id(&format!("{DRIVER}:{VID:04x}:{:04x}:{tail}", seen.pid))
}

/// How the link to a power supply is opened, by its way in; why not for a way that
/// opens nothing.
fn connector(seen: &Seen, way: &Way, runner: Option<Arc<Runner>>, alone: bool) -> Result<Connect<Box<dyn Link>>, String> {
    let place = seen.place.clone();
    let gone = move |why: String| if still_there(&place) { DeviceError::Io(why) } else { DeviceError::Disconnected };
    let family = family_of(seen.pid).ok_or(NOT_SUPPORTED)?;
    Ok(match (way, runner) {
        (Way::SerialPort, _) => serial_connector(seen, Ports::system(), Box::new(|p| serial_port::open(p, false, HOLDERS))),
        (Way::Library, Some(runner)) => {
            let want = Want {
                vid: VID,
                pid: seen.pid,
                instance: seen.instance.clone(),
                serial: seen.serial.clone(),
                alone,
                chip: kind_of(family).chip,
                room: library::READ_ROOM,
            };
            Box::new(move || match LibPipe::open(&runner, want.clone()) {
                Ok(pipe) => Ok(Box::new(PipeLink(Box::new(pipe))) as Box<dyn Link>),
                Err(why) => Err(gone(why)),
            })
        }
        (Way::RawUsb, _) => {
            let place = seen.place.clone();
            Box::new(move || {
                let Some((_, info)) = listed().into_iter().find(|(s, _)| s.place == place) else {
                    return Err(DeviceError::Disconnected);
                };
                match RawPipe::open(&info, kind_of(family)) {
                    Ok(pipe) => Ok(Box::new(PipeLink(Box::new(pipe))) as Box<dyn Link>),
                    Err(why) => Err(gone(why)),
                }
            })
        }
        (Way::Library, None) => return Err(NO_LIBRARY.into()),
        (Way::LeftAlone(why), _) => return Err(why.clone()),
    })
}

/// Opens a power supply by its way in, sets its bridge up and asks what it is.
fn open_seen(seen: &Seen, way: &Way, runner: Option<Arc<Runner>>, all: &[Seen]) -> Result<Box<dyn Device>, String> {
    let Some(entry) = SUPPORTED.iter().find(|e| e.pid == Some(seen.pid) && family_of(seen.pid).is_some()) else {
        return Err(NOT_SUPPORTED.into());
    };
    let info = DeviceInfo {
        id: id_of(seen, all),
        name: format!("{VENDOR} {}", entry.name),
        vendor: VENDOR.into(),
        kind: DeviceKind::PowerSupply,
        driver: DRIVER.into(),
        location: seen.place.clone(),
        serial: seen.serial.clone(),
        firmware: None,
        product: None,
    };
    let alone = all.iter().filter(|s| s.pid == seen.pid && s.serial == seen.serial).count() == 1;
    let connect = connector(seen, way, runner, alone)?;
    let running: Running = Box::new(|| makers_program(VENDOR));
    let mut supply = Supply::new(info, seen.pid, connect, running);
    supply.begin().map_err(|e| match e {
        DeviceError::Io(why) => why,
        DeviceError::Disconnected => "it is no longer there".into(),
        DeviceError::Timeout => "no answer from the power supply's bridge".into(),
        e => e.to_string(),
    })?;
    Ok(Box::new(ReadOnly::new(supply)))
}

/// What opens one power supply in [`detect_among`]: [`open_seen`], or a test's.
type Opener<'a> = &'a dyn Fn(&Seen, &Way, Option<Arc<Runner>>, &[Seen]) -> Result<Box<dyn Device>, String>;

/// The device search over `seen`: every one known by name only is a note; each other
/// one `wanted` takes is opened by its way in. Silicon Labs' library is looked for
/// only for one that is bound to Corsair's driver.
fn detect_among(
    seen: &[Seen],
    system: System,
    wanted: &dyn Fn(&str, (u16, u16)) -> bool,
    library: &dyn Fn() -> Loaded,
    open: Opener<'_>,
) -> Detected {
    let mut out = Detected::default();
    for s in seen {
        let name = SUPPORTED.iter().find(|e| e.pid == Some(s.pid)).map_or("AXi", |e| e.name);
        if LEFT_OUT.contains(&s.pid) {
            out.notes.push(format!("{VENDOR} {name}: {NOT_SUPPORTED}"));
            continue;
        }
        out.present.push(s.place.clone());
        let ids = (VID, s.pid);
        if !wanted(&s.place, ids) {
            continue;
        }
        let way = way_in(system, s);
        let runner = match &way {
            Way::LeftAlone(why) => {
                out.notes.push(format!("{VENDOR} {name}: {why}"));
                continue;
            }
            Way::Library => match library() {
                Loaded::Ready(runner) => Some(runner),
                other => {
                    let why = other.why().unwrap_or_default();
                    out.notes.push(format!("{VENDOR} {name}: {why}; the System page says what to do"));
                    continue;
                }
            },
            _ => None,
        };
        match open(s, &way, runner, seen) {
            Ok(device) => out.devices.push(Found { path: s.place.clone(), ids, device }),
            Err(why) => out.notes.push(format!("{VENDOR} {name}: {why}")),
        }
    }
    out
}

/// Finds the power supplies on USB and opens those `wanted` takes (by place).
pub fn detect(wanted: &dyn Fn(&str, (u16, u16)) -> bool) -> Detected {
    let seen: Vec<Seen> = listed().into_iter().map(|(s, _)| s).collect();
    detect_among(&seen, System::THIS, wanted, &library::loaded, &open_seen)
}

/// Names of the power supplies Candela drives that are on USB, for the "found but
/// not opened" list (nothing is opened).
pub fn present() -> Vec<String> {
    listed()
        .into_iter()
        .filter(|(s, _)| family_of(s.pid).is_some())
        .filter_map(|(s, _)| SUPPORTED.iter().find(|e| e.pid == Some(s.pid)))
        .map(|e| format!("{VENDOR} {}", e.name))
        .collect()
}

/// Why Silicon Labs' library isn't used, as the last device search found it (for
/// the System page; nothing is looked for here). `None` when it is used or wasn't
/// looked for.
pub fn library_problem() -> Option<String> {
    #[cfg(windows)]
    {
        library::found().and_then(|l| l.why())
    }
    #[cfg(not(windows))]
    {
        None
    }
}
