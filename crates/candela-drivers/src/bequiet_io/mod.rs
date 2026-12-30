//! be quiet!'s devices of the IO Center family, only read: the IO Controller with what
//! hangs on it (Light Loop IO LCD, Dark Rock Pro 6 IO LCD, Light Wings Pro IO) and the
//! Dark Power Pro 14 IO power supply.
//!
//! **Experimental.** Nobody has run it on a device yet. Built from the written
//! description in
//! [`docs/protocols/bequiet-io-center.md`](../../../../docs/protocols/bequiet-io-center.md)
//! and Candela's own code alone; section numbers in comments are that description's.
//!
//! The protocol in short ([`wire`]): 64-byte HID packets without a report id, with a
//! check value, a request number that the answer repeats, and a session that ends
//! without its keepalive. Accessories behind the controller are its nodes: they speak
//! the same protocol, wrapped into messages of the hub, in sessions of their own.
//! Each sensor says itself how its number is to be read. What a device lacks it
//! refuses there, so its list of features isn't read.
//!
//! The quirks:
//!
//! - **Nothing is set** (question 23). The one public driver for a cooler was tried on
//!   one Light Loop, and nobody has measured what an accessory does once the program
//!   that set it is gone. So [`wire::allowed`], right before the only write, refuses
//!   every command of the controls (feature 31) and of the LED channels (feature 32).
//! - **Behind the controller only the white Light Loop IO LCD 360 (`8003`) is read**,
//!   the model that driver was tried on. The others are named from their device
//!   information; then their session is closed and nothing more goes to them.
//! - **Not opened** ([`not_driven`]): the IO Controller Pro, two of the power supply's
//!   ids, and the Dark Perk mice and their receiver. No public driver knows them.
//! - **A packet to the power supply is complete and well formed**, or it doesn't go
//!   out: one that isn't can hang its monitoring until the mains power is cut (section
//!   11).
//! - **One program's session is active.** Candela never asks for that. When another
//!   program does, the session is closed at once. A session that is only second is
//!   closed after each round of readings: were it to move up when the other ends, it
//!   would hold that program's last speeds (section 7).
//! - The ids of the screens, keyboards and firmware loaders aren't in the table.

mod parts;
#[cfg(test)]
mod stand_in;
#[cfg(test)]
mod tests;
mod wire;

use crate::hid_lamparray::descriptor::Kind;
use crate::hid_util::{self, HidIo};
use crate::laptop_usb::report_len;
use crate::read_only::{ReadOnly, Source, answer, describe, report_descriptor, sensor};
use crate::{Opened, SupportedDevice};
use candela_core::{Device, DeviceError, DeviceInfo, DeviceKind, DeviceResult};
use candela_core::{SensorKind, SensorReading};
use hidapi::HidApi;
use parts::Known;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};
use wire::{Command, Format, Packet};

/// Driver name used in [`SupportedDevice::driver`].
pub const DRIVER: &str = "bequiet_io";
const VENDOR: &str = "be quiet!";
const VID: u16 = 0x373F;

/// How long an answer may take, and one from a node (section 8): never so long that
/// the session ends meanwhile ([`Io::wake`]).
const ANSWER: Duration = Duration::from_secs(1);
const NODE_ANSWER: Duration = Duration::from_secs(5);
/// Requests in a row a node may leave unanswered before it gets a new session.
const NODE_MISSED: u8 = 2;
/// A keepalive once the last is this old: with a round a second, one every 2 seconds
/// (section 8.1).
const KEEP: Duration = Duration::from_millis(1500);
/// A round of readings that takes longer than this sends no more keepalives: one has to
/// finish every few seconds (section 8.1).
const ROUND: Duration = Duration::from_secs(4);
/// A busy device is asked again after this, this many times (section 5).
const BUSY: Duration = Duration::from_millis(100);
const BUSY_TRIES: u32 = 3;
/// How long after another program asked for the device Candela opens it again.
const STEP_BACK: Duration = Duration::from_secs(5);
/// A node that doesn't answer is left alone this long, and one that Candela can't use
/// as it describes itself; a firmware whose version couldn't be read is asked again.
const NODE_AGAIN: Duration = Duration::from_secs(20);
const ODD_AGAIN: Duration = Duration::from_secs(60);
/// The hub is asked for its list this often, whatever it says by itself: a list that
/// lacked an accessory, or a word that got lost, mustn't last. This look only adds:
/// what is gone falls silent, and what the list lacks may be there all the same.
const LIST_EVERY: Duration = Duration::from_secs(20);
/// Nodes looked after, at most, how long one round meets new ones, and how many more
/// rounds that may take when the device is opened.
const NODES: usize = 16;
const MEETING: Duration = Duration::from_secs(2);
const MEETINGS: u32 = 4;

/// The note of the IO Controller: nothing is set (question 23).
const NOTE_READ: &str = "Candela only reads it.";

/// Statuses with a meaning for the sessions (section 5), and one the device never
/// gives: no answer.
const NO_SESSION: u8 = 1;
const SILENT: u8 = 0xFF;

/// Whether a status says that something isn't there (section 5). Any other, and
/// silence, only means that nobody knows yet.
fn lacks(status: u8) -> bool {
    matches!(status, 2 | 3 | 5 | 11 | 13)
}

/// Time as the driver sees it; tests set their own.
#[derive(Clone, Default)]
struct Clock(Option<Arc<Mutex<Instant>>>);

impl Clock {
    fn now(&self) -> Instant {
        match &self.0 {
            Some(t) => *t.lock().unwrap_or_else(|e| e.into_inner()),
            None => Instant::now(),
        }
    }
}

/// What a USB device of the table is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Model {
    Controller,
    PowerSupply,
}

const fn entry(pid: u16, name: &'static str) -> SupportedDevice {
    SupportedDevice {
        driver: DRIVER,
        vendor: VENDOR,
        name,
        vid: VID,
        pid: Some(pid),
        interface: None,
        usage_page: Some(0xFF00),
        // Not known; `open` looks for the collection with the right reports.
        usage: None,
        collection: None,
        experimental: true,
    }
}

/// Only these ids: the family's others are screens, keyboards and firmware loaders. Some
/// are named when they are found, and not opened ([`not_driven`]).
pub const SUPPORTED: &[SupportedDevice] = &[
    entry(0x0010, "IO Controller"),
    entry(0x0012, "IO Controller Pro"),
    entry(0x0023, "Dark Power Pro 14 IO"),
    entry(0x0024, "Dark Power Pro 14 IO"),
    entry(0x0025, "Dark Power Pro 14 IO"),
    entry(0x0026, "Dark Power Pro 14 IO"),
    entry(0x0003, "Dark Perk Ergo"),
    entry(0x0005, "Dark Perk Sym"),
    entry(0x0007, "Dark Perk receiver"),
];

fn model(pid: u16) -> Option<Model> {
    Some(match pid {
        0x0010 => Model::Controller,
        0x0023 | 0x0024 => Model::PowerSupply,
        _ => return None,
    })
}

/// Why an id of the table isn't opened: the IO Controller Pro, the power supply's
/// `0025` and `0026`, the Dark Perk mice and their receiver (question 23).
fn not_driven(pid: u16) -> Option<&'static str> {
    matches!(pid, 0x0012 | 0x0025 | 0x0026 | 0x0003 | 0x0005 | 0x0007)
        .then_some("no public driver knows this id")
}

/// What Candela does with an id of the table, for the lists of supported devices
/// ([`crate::listed`]): nothing with those it doesn't open ([`not_driven`]).
pub(crate) fn driven(pid: u16) -> crate::listing::Driven {
    match not_driven(pid) {
        Some(_) => crate::listing::Driven::Not,
        None => crate::listing::Driven::All,
    }
}

const CONTROLLER: &[Known] = &[(1, "motherboard_duty", "Motherboard duty", SensorKind::Load)];
const POWER_SUPPLY: &[Known] = &[
    (2, "fan", "Fan", SensorKind::Fan),
    (3, "temperature", "Temperature", SensorKind::Temperature),
    (5, "input_power", "Input power", SensorKind::Power),
    (6, "input_voltage", "Input voltage", SensorKind::Voltage),
    (7, "3v3_current", "3.3 V rail current", SensorKind::Current),
    (8, "3v3_voltage", "3.3 V rail voltage", SensorKind::Voltage),
    (9, "5v_current", "5 V rail current", SensorKind::Current),
    (10, "5v_voltage", "5 V rail voltage", SensorKind::Voltage),
    (
        11,
        "12v1_current",
        "12 V rail 1 current",
        SensorKind::Current,
    ),
    (
        12,
        "12v1_voltage",
        "12 V rail 1 voltage",
        SensorKind::Voltage,
    ),
    (
        13,
        "12v2_current",
        "12 V rail 2 current",
        SensorKind::Current,
    ),
    (
        14,
        "12v2_voltage",
        "12 V rail 2 voltage",
        SensorKind::Voltage,
    ),
    (
        15,
        "12v3_current",
        "12 V rail 3 current",
        SensorKind::Current,
    ),
    (
        16,
        "12v3_voltage",
        "12 V rail 3 voltage",
        SensorKind::Voltage,
    ),
    (
        17,
        "12v4_current",
        "12 V rail 4 current",
        SensorKind::Current,
    ),
    (
        18,
        "12v4_voltage",
        "12 V rail 4 voltage",
        SensorKind::Voltage,
    ),
    (
        19,
        "12v5_current",
        "12 V rail 5 current",
        SensorKind::Current,
    ),
    (
        20,
        "12v5_voltage",
        "12 V rail 5 voltage",
        SensorKind::Voltage,
    ),
    (
        21,
        "12v6_current",
        "12 V rail 6 current",
        SensorKind::Current,
    ),
    (
        22,
        "12v6_voltage",
        "12 V rail 6 voltage",
        SensorKind::Voltage,
    ),
];

/// Whether the device's kind of a sensor is the one it is shown as.
fn same_kind(kind: u8, shown: SensorKind) -> bool {
    matches!(
        (kind, shown),
        (1, SensorKind::Fan)
            | (2, SensorKind::Temperature)
            | (4, SensorKind::Power)
            | (6, SensorKind::Load)
            | (7, SensorKind::Voltage)
            | (8, SensorKind::Current)
    )
}

/// A firmware version's three numbers, their digits read as hex.
type Version = (u8, u16, u8);

/// Section 10: the lowest part comes first, so 0.0.39 is `39 00 00 00`.
fn version(v: [u8; 4]) -> Version {
    (v[3], u16::from_le_bytes([v[1], v[2]]), v[0])
}

/// A session: the device's or a node's.
#[derive(Clone, Copy, Debug)]
struct Session {
    id: u8,
    /// Whether it is the active one; only the device's says so.
    active: bool,
    /// The seconds after which it ends without a keepalive.
    lasts: u8,
    kept: Instant,
}

impl Session {
    fn half(&self) -> Duration {
        Duration::from_millis(500 * u64::from(self.lasts.max(1)))
    }
}

/// Whom a request goes to: the device or one of its nodes.
type To = Option<u8>;

/// One sensor of a device or node, with the format it gave itself.
#[derive(Clone, Copy, Debug)]
struct Shown {
    known: Known,
    format: Format,
    value: Option<f64>,
}

struct Node {
    number: u8,
    /// Its request numbers, apart from the device's.
    count: u8,
    session: Option<Session>,
    /// Requests in a row without an answer.
    missed: u8,
    /// The model it reported.
    model: u16,
    /// `None`: nothing Candela knows (a node of another protocol, an accessory that
    /// isn't in the table).
    name: Option<&'static str>,
    shown: Vec<Shown>,
    /// It is named and not read: nothing more goes to it ([`parts::sensors`]).
    only_named: bool,
    /// When one that didn't answer, or can't be used as it is, is met again.
    again: Option<Instant>,
    /// It answered, but Candela can't use it as it describes itself.
    odd: bool,
}

impl Node {
    fn new(number: u8) -> Self {
        Self {
            number,
            count: 0,
            session: None,
            missed: 0,
            model: 0,
            name: None,
            shown: Vec::new(),
            only_named: false,
            again: None,
            odd: false,
        }
    }
}

/// The next request number: 1 to 255, as 0 marks a notification.
fn next(count: &mut u8) -> u8 {
    *count = count.checked_add(1).unwrap_or(1);
    *count
}

/// What a request came to besides a lost connection.
type Said = Result<Vec<u8>, u8>;

struct Io<I> {
    io: I,
    clock: Clock,
    model: Model,
    info: DeviceInfo,
    count: u8,
    session: Option<Session>,
    shown: Vec<Shown>,
    nodes: Vec<Node>,
    /// When the round of readings that runs now began.
    begun: Instant,
    /// How long an answer from a node may take.
    patience: Duration,
    /// The hub's nodes have to be listed again, or not all of them were met yet.
    relist: bool,
    /// When they last were listed.
    listed: Instant,
    /// One came or went: all of them have to be met afresh.
    afresh: bool,
    /// Too many accessories hang on it.
    crowded: bool,
    /// Another program asked for the device.
    asked: bool,
    /// Something changed about the sessions: is this one still the active one?
    unsure: bool,
    /// Another program has the device.
    taken: bool,
    /// The hub started afresh.
    restarted: bool,
    /// Until when Candela leaves the device alone.
    away: Option<Instant>,
}

impl<I: HidIo> Io<I> {
    fn open(io: I, clock: Clock, model: Model, info: DeviceInfo) -> DeviceResult<Self> {
        let now = clock.now();
        let mut d = Self {
            io,
            begun: now,
            clock,
            model,
            info,
            count: 0,
            session: None,
            shown: Vec::new(),
            nodes: Vec::new(),
            patience: NODE_ANSWER,
            relist: true,
            listed: now,
            afresh: false,
            crowded: false,
            asked: false,
            unsure: false,
            taken: false,
            restarted: false,
            away: None,
        };
        if let Err(e) = d.meet_all() {
            let _ = d.close();
            return Err(e);
        }
        Ok(d)
    }

    /// Meets the accessories when the device is opened, so that its first readings have
    /// them all.
    fn meet_all(&mut self) -> DeviceResult<()> {
        self.wake()?;
        self.read()?;
        for _ in 0..MEETINGS {
            if self.hub() && self.relist {
                self.read()?;
            }
        }
        Ok(())
    }

    fn hub(&self) -> bool {
        self.model == Model::Controller
    }

    /// Another program has the device, and Candela leaves it alone for a moment.
    fn is_away(&self) -> bool {
        self.away.is_some_and(|t| self.clock.now() < t)
    }

    /// What the device says by itself.
    fn heard(&mut self, p: &Packet) {
        match p.command {
            wire::ASKED => self.asked = true,
            wire::CHANGED | wire::OTHER => self.unsure = true,
            wire::HUB_RESTARTED => self.restarted = true,
            // Which one came or went isn't described (question 14), so none counts.
            [0x05, 0x02 | 0x03] => self.afresh = true,
            // The hub's or a node's state.
            [0x05, 0x01 | 0x04] => self.relist = true,
            _ => {}
        }
    }

    /// Reads what waits: notifications count, late answers are dropped.
    fn listen(&mut self) -> DeviceResult<()> {
        for _ in 0..64 {
            match answer(&mut self.io, Duration::ZERO, |r| Some(Packet::parse(r))) {
                Ok(Some(p)) if p.number == 0 => self.heard(&p),
                Ok(_) => {}
                Err(DeviceError::Timeout) => break,
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    /// One request to the device or a node, and its answer or its error status;
    /// again where section 5 says so.
    fn ask(&mut self, to: To, command: Command, data: &[u8]) -> DeviceResult<Said> {
        let mut busy = 0;
        loop {
            match self.ask_once(to, command, data)? {
                // Busy.
                Err(7) if busy < BUSY_TRIES => {
                    busy += 1;
                    std::thread::sleep(BUSY);
                }
                // It ran out of time inside the device.
                Err(6) if busy == 0 => busy = BUSY_TRIES,
                said => return Ok(said),
            }
        }
    }

    fn node(&mut self, number: u8) -> Option<&mut Node> {
        self.nodes.iter_mut().find(|n| n.number == number)
    }

    fn ask_once(&mut self, to: To, command: Command, data: &[u8]) -> DeviceResult<Said> {
        self.listen()?;
        // Nothing but opening one goes out without a session, and nothing at all to a
        // node without the device's.
        let id = |s: Option<Session>| match command {
            wire::OPEN => Some(0),
            _ => s.map(|s| s.id),
        };
        let (report, inside) = match to {
            None => {
                let Some(session) = id(self.session) else {
                    return Ok(Err(NO_SESSION));
                };
                let number = next(&mut self.count);
                (wire::packet(session, number, command, data), None)
            }
            Some(node) => {
                let outer = self.session.map(|s| s.id);
                let listed = self.nodes.iter_mut().find(|n| n.number == node);
                let inner = listed.and_then(|n| Some((id(n.session)?, next(&mut n.count))));
                let (Some(outer), Some((session, n))) = (outer, inner) else {
                    return Ok(Err(NO_SESSION));
                };
                let d = wire::inner(node, session, n, command, data);
                let number = next(&mut self.count);
                let report = wire::packet(outer, number, wire::TO_NODE, &d);
                (report, Some((node, n)))
            }
        };
        wire::allowed(&report, self.hub()).map_err(DeviceError::Protocol)?;
        self.io.write(&report)?;

        let (number, outer_command) = (report[5], [report[6], report[7]]);
        let mut heard = Vec::new();
        let wait = if inside.is_some() {
            self.patience
        } else {
            ANSWER
        };
        let said = answer(&mut self.io, wait, |r| {
            let p = Packet::parse(r)?;
            if let Some((node, n)) = inside
                && let Some((from, m)) = p.of_node()
            {
                return ((from, m.number, m.command) == (node, n, command))
                    .then_some((true, m.status, m.data));
            }
            if p.number == 0 {
                heard.push(p);
                return None;
            }
            // The hub's own answer only counts when it says that nothing will come.
            ((p.number, p.command) == (number, outer_command)
                && (inside.is_none() || p.status != 0))
                .then_some((false, p.status, p.data))
        });
        heard.iter().for_each(|p| self.heard(p));
        let (by_node, status, data) = match said {
            // One silent node doesn't end the others.
            Err(DeviceError::Timeout) if inside.is_some() => (true, SILENT, Vec::new()),
            other => other?,
        };
        // A session that isn't valid is opened again in the next round, and so is that of
        // a node that keeps silent.
        match to.and_then(|n| self.node(n)).filter(|_| by_node) {
            Some(n) => {
                n.missed = if status == SILENT { n.missed + 1 } else { 0 };
                if status == NO_SESSION || n.missed >= NODE_MISSED {
                    n.session = None;
                }
            }
            None if status == NO_SESSION => self.session = None,
            None => {}
        }
        self.taken |= matches!(status, 8 | 9);
        Ok(if status == 0 { Ok(data) } else { Err(status) })
    }

    /// Opens a session with the device or a node.
    fn open_session(&mut self, to: To) -> DeviceResult<Option<Session>> {
        let data = wire::session_data(connection(), 1);
        let Ok(d) = self.ask(to, wire::OPEN, &data)? else {
            return Ok(None);
        };
        // Its connection number, the session, whether it is active, its timeout.
        if d.len() < 7 || d[..4] != data[..4] || d[4] == 0 {
            return Ok(None);
        }
        Ok(Some(Session {
            id: d[4],
            active: d[5] == 1,
            lasts: d[6],
            kept: self.clock.now(),
        }))
    }

    fn session_of(&mut self, to: To) -> &mut Option<Session> {
        match to.map(|n| self.nodes.iter().position(|x| x.number == n)) {
            Some(Some(at)) => &mut self.nodes[at].session,
            _ => &mut self.session,
        }
    }

    /// The keepalive, once it is due. It only ever goes out from a round of readings,
    /// and not from one that hangs: the session has to end then.
    fn keep(&mut self, to: To) -> DeviceResult<()> {
        if to.is_none() && std::mem::take(&mut self.restarted) {
            // This session may have outlived that: a new one would wait behind it.
            return self.close();
        }
        let Some(s) = *self.session_of(to) else {
            return Ok(());
        };
        // A node's session only ends with the device's on known firmware (section 7).
        let every = if to.is_none() {
            s.half().min(KEEP)
        } else {
            s.half()
        };
        let now = self.clock.now();
        let idle = now.saturating_duration_since(s.kept);
        let runs = now.saturating_duration_since(self.begun) < ROUND;
        if to.is_none() && s.lasts > 0 && idle >= s.half() * 2 {
            // It is over.
            self.session = None;
        } else if runs
            && idle >= every
            && self.ask(to, wire::KEEP, &[])?.is_ok()
            && let Some(s) = self.session_of(to)
        {
            s.kept = now;
        }
        Ok(())
    }

    /// After a word that sessions changed: whether this is still the active one.
    fn look_who(&mut self) -> DeviceResult<()> {
        if !std::mem::take(&mut self.unsure) {
            return Ok(());
        }
        let said = self.ask(None, wire::ACTIVE, &[]);
        if let Ok(Ok(d)) = &said
            && let (Some(&id), Some(s)) = (d.first(), self.session.as_mut())
        {
            s.active = id == s.id;
            self.taken = !s.active;
        } else {
            // It is asked again next time.
            self.unsure = true;
        }
        said.map(|_| ())
    }

    /// Reads which firmware runs, for the device's information alone.
    fn identify(&mut self) -> DeviceResult<()> {
        // Model, revision, count of processors, then four bytes for each.
        let said = self.ask(None, wire::DEVICE, &[])?.unwrap_or_default();
        let count = said.get(3).copied().unwrap_or_default();
        let first = said.get(4..8).filter(|_| count > 0);
        self.info.firmware = first.map(|v| {
            let (a, b, c) = version([v[0], v[1], v[2], v[3]]);
            format!("{a:x}.{b:x}.{c:x}")
        });
        Ok(())
    }

    /// The sensors of `table` that the device or node has as described. `None`: a node
    /// can't say now.
    fn sensors_of(&mut self, to: To, table: &[Known]) -> DeviceResult<Option<Vec<Shown>>> {
        let mut out = Vec::new();
        for &known in table {
            let d = match self.ask(to, wire::DESCRIBE, &[known.0])? {
                Ok(d) => d,
                Err(status) if to.is_none() || lacks(status) => continue,
                Err(_) => return Ok(None),
            };
            match Format::parse(&d) {
                Some(format) if same_kind(format.kind, known.3) => out.push(Shown {
                    known,
                    format,
                    value: None,
                }),
                _ => tracing::debug!(
                    "{}: sensor {} is another: {d:02X?}",
                    self.info.name,
                    known.1
                ),
            }
        }
        Ok(Some(out))
    }

    fn value_of(&mut self, to: To, s: &Shown) -> DeviceResult<Option<f64>> {
        Ok(match self.ask(to, wire::READ, &[s.known.0])? {
            Ok(d) => s.format.value(&d).filter(|&v| sane(s.known.3, v)),
            Err(_) => None,
        })
    }

    fn values_of(&mut self, to: To, mut shown: Vec<Shown>) -> DeviceResult<Vec<Shown>> {
        for s in &mut shown {
            s.value = self.value_of(to, s)?;
        }
        Ok(shown)
    }

    /// Brings the list of nodes up to date; new ones get a session.
    fn list(&mut self) -> DeviceResult<()> {
        let Ok(d) = self.ask(None, wire::HUB, &[])? else {
            return Ok(());
        };
        let [state, count, listed @ ..] = d.as_slice() else {
            return Ok(());
        };
        let news = std::mem::take(&mut self.relist);
        self.listed = self.clock.now();
        self.crowded = *state == 1;
        let listed: Vec<u8> = listed
            .iter()
            .copied()
            .take(usize::from(*count).min(NODES))
            .collect();
        self.nodes.retain(|n| !news || listed.contains(&n.number));
        let met = self.meet_new(&listed);
        // The others come with the next round, after an error too. What the hub said
        // meanwhile still counts.
        self.relist |= !matches!(met, Ok(true));
        met.map(|_| ())
    }

    /// Meets the nodes that aren't known yet. False: there was no time for all, as the
    /// keepalive goes first.
    fn meet_new(&mut self, listed: &[u8]) -> DeviceResult<bool> {
        let until = self.clock.now() + MEETING;
        for &number in listed {
            if self.nodes.iter().any(|n| n.number == number) {
                continue;
            }
            if self.clock.now() >= until {
                return Ok(false);
            }
            self.keep(None)?;
            let at = self.nodes.partition_point(|n| n.number < number);
            self.nodes.insert(at, Node::new(number));
            if let Err(e) = self.meet(number) {
                // From the start in the next round.
                self.nodes.retain(|n| n.number != number);
                return Err(e);
            }
        }
        Ok(true)
    }

    /// The model a node says it is.
    fn model_of(&mut self, number: u8) -> DeviceResult<Option<u16>> {
        Ok(
            match self.ask(Some(number), wire::DEVICE, &[])?.as_deref() {
                Ok(&[low, high, ..]) => Some(u16::from_le_bytes([low, high])),
                _ => None,
            },
        )
    }

    /// Opens a node that speaks this protocol and finds out what it is. Only the one
    /// model that is read keeps its session; the others are named and left alone.
    fn meet(&mut self, number: u8) -> DeviceResult<()> {
        // Its state, its protocol: only 1 is this one.
        match self.ask(None, wire::NODE, &[number])? {
            Ok(d) if d.get(1) == Some(&1) => {}
            Ok(_) => return self.odd(number),
            Err(_) => return self.rest(number),
        }
        let to = Some(number);
        let session = self.open_session(to)?;
        if let Some(node) = self.node(number) {
            node.session = session;
        }
        let Some(model) = self.model_of(number)? else {
            return self.rest(number);
        };
        let Some(name) = parts::name(model) else {
            tracing::info!(
                "{}: accessory {number} is a model {model:04X} Candela doesn't know; left alone",
                self.info.name
            );
            let _ = self.ask(to, wire::CLOSE, &[])?;
            *self.session_of(to) = None;
            return self.odd(number);
        };
        let Some(table) = parts::sensors(model) else {
            tracing::info!(
                "{}: accessory {number} is a {name} of model {model:04X}; no public driver knows it, so Candela only names it",
                self.info.name
            );
            let _ = self.ask(to, wire::CLOSE, &[])?;
            if let Some(node) = self.node(number) {
                (node.session, node.model, node.name) = (None, model, Some(name));
                node.only_named = true;
            }
            return Ok(());
        };
        let Some(shown) = self.sensors_of(to, table)? else {
            return self.rest(number);
        };
        match self.node(number) {
            Some(node) if node.session.is_some() => {
                (node.model, node.name, node.shown) = (model, Some(name), shown);
            }
            _ => return self.rest(number),
        }
        Ok(())
    }

    /// Leaves a node that doesn't answer alone for a while.
    fn rest(&mut self, number: u8) -> DeviceResult<()> {
        let again = self.clock.now() + NODE_AGAIN;
        if let Some(node) = self.node(number) {
            (node.session, node.again) = (None, Some(again));
        }
        Ok(())
    }

    /// Candela can't use a node as it describes itself. That can pass (question 20), so
    /// it is met again later.
    fn odd(&mut self, number: u8) -> DeviceResult<()> {
        let again = self.clock.now() + ODD_AGAIN;
        if let Some(node) = self.node(number) {
            (node.odd, node.again) = (true, Some(again));
        }
        Ok(())
    }

    /// Closes the nodes' sessions, then the device's, which would end them too.
    fn close(&mut self) -> DeviceResult<()> {
        let nodes = self.close_nodes();
        let own = self.ask(None, wire::CLOSE, &[]);
        if let Some(s) = self.session.take()
            && !matches!(own, Ok(Ok(_)))
        {
            // It may go on until its time is up. A new one would only wait behind it,
            // and move up instead of the fall-back (section 7).
            let over = self.clock.now() + Duration::from_secs(s.lasts.into());
            self.away = self.away.max(Some(over));
        }
        own.and(nodes)
    }

    fn close_nodes(&mut self) -> DeviceResult<()> {
        let open = self.nodes.iter().filter(|n| n.session.is_some());
        let open: Vec<u8> = open.map(|n| n.number).collect();
        for n in open {
            if self.ask(Some(n), wire::CLOSE, &[])? == Err(SILENT) {
                break;
            }
        }
        self.nodes.iter_mut().for_each(|n| n.session = None);
        Ok(())
    }

    /// Out of another program's way: the session is closed and a new one tried a
    /// little later. One that stayed open behind the other's would move up when that
    /// ends, and hold its last speeds (section 7).
    fn step_aside(&mut self) -> DeviceResult<()> {
        (self.asked, self.taken) = (false, true);
        self.away = Some(self.clock.now() + STEP_BACK);
        self.close()
    }

    /// The keepalive, then the nodes brought up to date.
    fn tidy(&mut self) -> DeviceResult<()> {
        self.keep(None)?;
        if !self.hub() || self.session.is_none() {
            return Ok(());
        }
        if std::mem::take(&mut self.afresh) {
            // They are met again even when closing their sessions fails.
            let closed = self.close_nodes();
            self.nodes.clear();
            self.relist = true;
            closed?;
        }
        // One whose session ended is met afresh, one that is left alone when that time
        // is over. One that nobody knows is also asked again when the hub has news. One
        // that is only named isn't met again until it comes again.
        let (now, news) = (self.clock.now(), self.relist);
        let due = |n: &&Node| match n.again {
            Some(t) => now >= t || news && n.odd && n.name.is_none(),
            None => n.session.is_none() && !n.only_named,
        };
        let due: Vec<u8> = self.nodes.iter().filter(due).map(|n| n.number).collect();
        for &n in &due {
            let _ = self.ask(Some(n), wire::CLOSE, &[])?;
        }
        self.nodes.retain(|n| !due.contains(&n.number));
        self.relist |= !due.is_empty();
        if self.relist || now.saturating_duration_since(self.listed) >= LIST_EVERY {
            self.list()?;
        }
        Ok(())
    }

    /// One round of readings.
    fn values(&mut self) -> DeviceResult<()> {
        let shown = self.shown.clone();
        self.shown = self.values_of(None, shown)?;
        let numbers: Vec<u8> = self.read_nodes().map(|n| n.number).collect();
        for n in numbers {
            self.keep(None)?;
            self.keep(Some(n))?;
            let shown = self.node(n).map(|n| n.shown.clone()).unwrap_or_default();
            let shown = self.values_of(Some(n), shown)?;
            if let Some(node) = self.node(n) {
                node.shown = shown;
            }
        }
        Ok(())
    }

    /// The nodes that are read.
    fn read_nodes(&self) -> impl Iterator<Item = &Node> {
        self.nodes.iter().filter(|n| n.name.is_some() && !n.only_named)
    }
}

/// A number for a new session, as section 6.1 has them.
fn connection() -> u32 {
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default();
    10_000 + now.subsec_micros() % 90_000
}

/// Whether a value can be one.
fn sane(kind: SensorKind, v: f64) -> bool {
    let top = match kind {
        SensorKind::Fan => 20_000.0,
        SensorKind::Temperature => 150.0,
        SensorKind::Load => 100.0,
        SensorKind::Voltage => 300.0,
        SensorKind::Current => 300.0,
        _ => 3000.0,
    };
    (0.0..=top).contains(&v)
}

/// The names of accessories of the kinds `names`, counted where several are of one.
fn counted(names: &[&'static str]) -> Vec<String> {
    let name = |(i, name): (usize, &&'static str)| {
        let same = |of: &[&str]| of.iter().filter(|n| *n == name).count();
        if same(names) > 1 {
            format!("{name} {}", same(&names[..=i]))
        } else {
            name.to_string()
        }
    };
    names.iter().enumerate().map(name).collect()
}

impl<I: HidIo> Source for Io<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn notes(&self) -> Vec<String> {
        let mut notes = vec!["Untested.".to_string()];
        if self.hub() {
            notes.push(NOTE_READ.into());
        }
        let named = self.nodes.iter().filter(|n| n.only_named);
        let mut named: Vec<_> = named.filter_map(|n| Some((n.model, n.name?))).collect();
        named.sort();
        named.dedup();
        for (model, name) in named {
            notes.push(format!(
                "The {name} (model {model:04X}) isn't read: no public driver knows this model."
            ));
        }
        notes
    }

    /// Behind a controller every value takes two packets each way.
    fn every(&self) -> Duration {
        Duration::from_millis(if self.hub() { 1900 } else { 900 })
    }

    fn stale(&self) -> Duration {
        Duration::from_secs(6)
    }

    fn wake(&mut self) -> DeviceResult<()> {
        // What was said before counts for the session before.
        self.listen()?;
        self.nodes.clear();
        (self.relist, self.afresh) = (true, false);
        (self.asked, self.unsure, self.restarted) = (false, false, false);
        self.away = None;
        self.session = None;
        self.session = self.open_session(None)?;
        let Some(s) = self.session else {
            return Err(DeviceError::Timeout);
        };
        self.taken = !s.active;
        self.patience = NODE_ANSWER.min(s.half());
        self.identify()?;
        let own = match self.model {
            Model::Controller => CONTROLLER,
            Model::PowerSupply => POWER_SUPPLY,
        };
        self.shown = self.sensors_of(None, own)?.unwrap_or_default();
        Ok(())
    }

    fn read(&mut self) -> DeviceResult<()> {
        self.begun = self.clock.now();
        self.listen()?;
        if self.asked {
            // The other program gets the device at once.
            return self.step_aside();
        }
        if self.is_away() {
            return Ok(());
        }
        self.keep(None)?;
        if self.session.is_none() {
            self.wake()?;
        }
        let waited = self.taken;
        self.look_who()?;
        if waited && !self.taken {
            // The other program's session ended and this one moved up: the coolers keep
            // that one's last speeds until this one ends as well (section 7).
            return self.close();
        }
        self.tidy()?;
        self.values()?;
        if self.taken {
            self.step_aside()?;
        }
        Ok(())
    }

    fn sensors(&self) -> Vec<SensorReading> {
        let mut out = Vec::new();
        for s in &self.shown {
            let (_, key, label, kind) = s.known;
            out.extend(s.value.map(|v| sensor(&self.info, key, kind, label, v)));
        }
        let named: Vec<_> = self.read_nodes().collect();
        let names: Vec<_> = named.iter().filter_map(|n| n.name).collect();
        for (n, name) in named.iter().zip(counted(&names)) {
            for s in &n.shown {
                let (_, key, label, kind) = s.known;
                out.extend(s.value.map(|v| {
                    let key = format!("node{}_{key}", n.number);
                    sensor(&self.info, &key, kind, format!("{name} {label}"), v)
                }));
            }
        }
        out
    }

    fn warning(&self) -> Option<String> {
        if self.taken {
            return Some(
                "Another program (IO Center) has this device: Candela only reads it.".into(),
            );
        }
        self.crowded
            .then(|| "Too many accessories on this controller.".into())
    }

    fn stop(&mut self) -> DeviceResult<()> {
        self.close()
    }
}

/// Opens the vendor page's collection that takes the family's 64-byte packets.
pub fn open(api: &HidApi, found: &hidapi::DeviceInfo, entry: &'static SupportedDevice) -> Opened {
    (open_device(api, found, entry), Vec::new())
}

fn open_device(
    api: &HidApi,
    found: &hidapi::DeviceInfo,
    entry: &'static SupportedDevice,
) -> Result<Box<dyn Device>, String> {
    if let Some(why) = not_driven(found.product_id()) {
        let name = entry.name;
        return Err(format!("{VENDOR} {name}: Candela doesn't drive it and sends it nothing: {why}"));
    }
    let model = model(found.product_id())
        .filter(|_| found.vendor_id() == VID && entry.pid == Some(found.product_id()))
        .ok_or_else(|| format!("{DRIVER}: opens each id only as itself"))?;
    // Another collection of the device may be on the same page (section 2.2).
    let key = hid_util::physical_key(found);
    let mut why = String::from("it isn't listed any more");
    for i in api
        .device_list()
        .filter(|i| entry.matches(i) && hid_util::physical_key(i) == key)
    {
        let io = match hid_util::open_device(api, i) {
            Ok(io) => io,
            Err(e) => {
                why = e;
                continue;
            }
        };
        if let Err(e) = report_descriptor(&io).and_then(|d| check_descriptor(&d)) {
            why = e;
            continue;
        }
        let kind = match model {
            Model::PowerSupply => DeviceKind::PowerSupply,
            Model::Controller => DeviceKind::Controller,
        };
        let id = hid_util::device_id(DRIVER, found);
        let info = describe(found, id, (VENDOR, entry.name), kind, DRIVER);
        let d = Io::open(io, Clock::default(), model, info)
            .map_err(|e| format!("{VENDOR} {}: {e}", entry.name))?;
        return Ok(Box::new(ReadOnly::new(d)));
    }
    Err(why)
}

/// 64-byte reports both ways, without report ids (section 3).
fn check_descriptor(desc: &[u8]) -> Result<(), String> {
    let lens = [Kind::Output, Kind::Input].map(|k| report_len(desc, k, 0));
    if lens != [Some(wire::REPORT); 2] {
        return Err(format!(
            "its reports ({lens:?}) aren't this family's; Candela sends nothing to it"
        ));
    }
    Ok(())
}
