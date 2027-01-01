//! Corsair iCUE LINK System Hub (`1b1c:0c3f`): every device on its two chains, as
//! the hub reports them.
//!
//! Facts, sources and what is a guess are in the research note
//! `docs/research/corsair-icue-link.md`; the packets are in [`protocol`].
//!
//! # What the hub reports
//!
//! The device list names every device on the chains by channel (1–12 on the first
//! LINK port, 13–24 on the second), with its type, model and id. It doesn't say how
//! many LEDs each has: that comes from the device's type ([`table`]), the device
//! itself (the newer, self-describing type `1A`, asked once when the hub is
//! opened), or for a LINK adapter from the hub's LED layout here (the strips behind
//! it). Only the models the public drivers list count as known; any other model's
//! LEDs are unknown ([`table`]). The colour stream is one buffer for the whole hub,
//! device after device in channel order, so a device whose LEDs nobody knows would
//! shift every colour after it: from the first such device on, the chain gets no
//! colours, and a rescan note says which layout (component) of the user's would light
//! it.
//!
//! Each lit device is a zone drawn from its component (Candela's own, or one
//! of the user's), so a layout that is wrong on real hardware can be fixed without a
//! new version. Several layouts can fit one device (a QX120 and a QX140 report the
//! same id): the hub's LED layout offers the choice.
//!
//! # Taking the hub
//!
//! Nothing can be read in the hub's own (hardware) mode, so opening it switches to
//! software mode to read the device list, and Candela keeps it from then on: its
//! lighting, and every fan and pump it knows. Software mode replaces the hub's stored fan
//! settings at once, so the first speeds go out as soon as the list is read, before
//! anything else is asked (within about a second of the switch, as the public drivers
//! do; the description's item 18); if they can't, the hub is handed back until the
//! start. Starting opens the colour stream, sends one black frame (a chain of QX and
//! RX fans may stay dark otherwise, OpenLinkHub) and every speed; each frame then goes
//! out in pieces of 508 bytes when it changed.
//! Speeds and temperatures are read once a second, which also keeps the hub in
//! software mode (it falls back after some 10 s without traffic). When it fell back
//! anyway (status `03`, or no answer), it is taken again, at most every 2 s; the calls
//! in between say why the last try failed, and after [`GIVE_UP_AFTER`] tries in a row
//! it ends in [`DeviceError::NotAnswering`] (as the Commander Core driver).
//! Stopping (and dropping the device) hands it back: the hub then runs the lighting
//! and fan settings iCUE stored in it. It counts as handed back only once the switch
//! was answered: stopping tries a busy lock or an unanswered switch up to
//! [`HAND_BACK_TRIES`] times, and dropping a hub not yet handed back tries once more.
//!
//! # Fans and pumps
//!
//! Software mode replaces the hub's stored fan settings, so every fan and pump Candela
//! knows gets a speed in every speed write, as iCUE does: the user's, for channels
//! under Candela's fan control, else a safe default that follows the hottest coolant
//! reading ([`default_duty`]). Fans never go below 20 %, pumps never below 50 % (in
//! percent mode only, the only one pumps take). A model no public driver lists keeps
//! a fan's or a pump's speed when its type is a fan's or a pump's ([`table`]); every
//! other device that may have a fan and gets no speed is named in a note. Speeds go
//! out in whole percent, never below a floor rounded up ([`percent`]). The gate
//! ([`protocol::Gate`]) lets no speed write out without every one of them, each
//! within its range.
//!
//! # Power supplies, the COMMANDER DUO and the CRYSTAL
//!
//! From the written description `docs/protocols/corsair-icue-link.md` alone, and its
//! third check against the public drivers.
//!
//! An HXi SHIFT power supply (type `0B`, models 0 to 2) is in every speed write, as in
//! both public drivers that set speeds: its fan follows its own temperature
//! ([`psu_duty`]), never below 50 %, and runs full while that reading is missing. It
//! isn't a fan channel: its speed isn't the user's to set. Nothing goes to its address.
//!
//! A COMMANDER DUO behind the hub (type `1B`, model 0) takes two channels, one per
//! ARGB port, lit with the LEDs the hub measured there (endpoint `20`, read once at
//! open). Setting a count is forbidden. Where the next channel is another device's, a
//! port measures more than 50 LEDs or the measurement can't be read, the DUO counts as
//! a device whose LEDs nobody knows. In LINK mode the hub runs the fans on its
//! headers: each DUO record the device list names is a fan channel in every speed
//! write, also when its LEDs can't be counted; a second port without a record of its
//! own gets nothing.
//!
//! The HX1000i SHIFT CRYSTAL (type `1D`) has no public driver: nothing goes to its
//! address, its pin currents aren't read, its LEDs count as unknown, and it gets no
//! speed (a note says so).
//!
//! The hub can't be read in its own mode, and software mode replaces its stored
//! settings at once, so speeds have to go out as soon as it is taken, before the
//! user's curves can be known. Until fan control first speaks to the hub (its
//! duties, or hand-backs to the default), and for at most [`SETTLE`], pumps run at
//! [`PUMP_START`] (full) rather than their default: the channels whose too low a
//! speed does harm get the safe end while nothing better is known. Fans keep their
//! coolant-following default meanwhile (full above 45 °C).
//!
//! # Brightness
//!
//! Above 238 LEDs on a port the colours are dimmed by the lower of iCUE's map and
//! Open Link Hub's (the busier port decides), as the hub's power budget asks.
//!
//! # The emergency service
//!
//! The hub falls back to its own mode only after some 10 s without traffic (one
//! report; it may be 30 s), and not at all while other programs keep
//! reading it (HWiNFO, FanControl and SignalRGB share it through the Corsair lock).
//! So the emergency service's rescue is the hand-back alone ([`LinkHub::rescue_fans`]),
//! done once the hub answers it with `00` or `03` (a hub that already fell back answers
//! `03`), and its channels are only ever handed back: full speed can't be left behind
//! either.
//!
//! # What is never sent
//!
//! Only what the gate ([`protocol::Gate`]) lets through goes out, checked on every
//! report: nothing that writes the hub's stored LED tables, lighting or fan profiles,
//! a fan's own effects, or the firmware, and nothing to the power supply's address.
//! On Windows every exchange holds the lock FanControl, OpenRGB, SignalRGB and HWiNFO
//! share for Corsair hubs.

pub mod protocol;
mod table;

#[cfg(test)]
mod tests;

use crate::SupportedDevice;
use crate::hid_util::{self, HidIo};
use candela_core::products::catalog::ICUE_LINK_HUB;
use candela_core::products::component::{self, ComponentDef, ComponentSet, ComponentSource};
use candela_core::products::icue_link::{self as layouts, ChainDevice, types};
use candela_core::products::{Drawing, Model, ProductModel};
use candela_core::{
    Attached, AttachedChannel, AttachedDevice, AttachedFan, AttachedProbe, Capabilities, Detection, Device,
    DeviceError, DeviceInfo, DeviceKind, DeviceOption, DeviceResult, FanChannel, FanFound, FanReading, FanSet,
    OPTION_GROUP_LAYOUT, Rgb, SensorKind, SensorReading, ZoneInfo,
};
use crate::corsair_guard::Guard;
use hidapi::HidApi;
use protocol::{Description, Firmware, Gate, HUB, Record, Walk, data_type, ep};
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use table::{Control, Known, Leds, Role};

/// Driver name used in [`SupportedDevice::driver`].
pub const DRIVER: &str = "corsair_icue_link";
/// The hub, in notes.
const NAME: &str = "iCUE LINK System Hub";

/// Devices handled by this driver: every revision of the hub reports `0c3f`. Its
/// interface 0 (usage page `FF42`, usage `01`) carries the protocol.
pub const SUPPORTED: &[SupportedDevice] = &[SupportedDevice {
    driver: DRIVER,
    vendor: "Corsair",
    name: NAME,
    vid: 0x1B1C,
    pid: Some(0x0C3F),
    interface: Some(0),
    usage_page: Some(0xFF42),
    usage: Some(0x01),
    collection: None,
    experimental: true,
}];

/// How long to wait for an answer (FanControl waits up to 500 ms).
const REPLY_TIMEOUT_MS: i32 = 500;
/// How long to wait for the answer to a piece of a colour frame.
const COLOUR_REPLY_TIMEOUT_MS: i32 = 100;
/// Stale answers skipped while looking for the right one.
const MAX_STALE: usize = 4;
/// Reads of one endpoint at most (the longest answer, 24 devices, takes two).
const MAX_READS: usize = 4;
/// Stale reports drained before each exchange.
const DRAIN_LIMIT: usize = 64;
/// How long to wait for the lock other Corsair programs share.
const LOCK_WAIT_MS: u32 = 1000;
/// Speeds and temperatures are read this often, which keeps the hub in software mode.
const POLL: Duration = Duration::from_secs(1);
/// After this long without an answer, the hub's mode is no longer taken for granted.
const FRESH: Duration = Duration::from_secs(4);
/// Readings older than this are not shown.
const STALE_READINGS: Duration = Duration::from_secs(5);
/// The earliest a hub that fell back is taken again.
const RETAKE_PAUSE: Duration = Duration::from_secs(2);
/// Takes in a row that may fail before the hub is reported as not answering:
/// about when the service would have closed it for its errors anyway, but this way
/// it is opened again for as long as it takes.
const GIVE_UP_AFTER: u32 = 4;
/// Frames per second at most: iCUE streams every 30-40 ms.
const MAX_FPS: f32 = 30.0;
/// Fans never run below this (iCUE's own fixed-speed minimum).
const FAN_MIN_DUTY: f32 = 20.0;
/// Pumps never run below this: FanControl's minimum; below it Corsair pumps may
/// report a pump failure (OpenLinkHub raises H-series pumps under 50 % to 70 %).
const PUMP_FLOOR: f32 = 50.0;
/// A pump's speed until fan control first speaks to the hub (at most [`SETTLE`]):
/// full, as FanControl starts pumps; never the default of a curve that isn't known
/// yet.
const PUMP_START: f32 = 100.0;
/// How long after opening or starting the pumps run at [`PUMP_START`] at most while
/// fan control hasn't spoken (it ticks every second; a hub with no channel under
/// fan control hears nothing at all).
const SETTLE: Duration = Duration::from_secs(10);
/// A power supply's fan never runs below this (FanControl's 50 %; Open Link Hub's
/// curve may go down to 0 %).
const PSU_FLOOR: f32 = 50.0;
/// Its fan runs at [`PSU_FLOOR`] up to this temperature (°C), which is cool for a power
/// supply, and full from [`PSU_WARM`], well before one that is hot.
const PSU_COOL: f64 = 40.0;
const PSU_WARM: f64 = 55.0;
/// Tries at a hand-back when stopping: a busy lock or an unanswered switch is tried
/// again, [`Timing::retry`] apart.
const HAND_BACK_TRIES: u32 = 3;
/// Temperatures outside this range are not believed (two programs talking at once
/// gave 100-300 °C).
const TEMP_RANGE: std::ops::RangeInclusive<f64> = 1.0..=100.0;

/// Option keys, followed by a device's id.
const OPT_LAYOUT: &str = "layout_";
const OPT_ADAPTER: &str = "adapter_leds_";

const LAYOUT_HELP: &str = "Which layout this device is lit and drawn with: the hub reports a QX120 and a QX140 (and the other fans' sizes) alike, and layouts of your own may fit too.";
const ADAPTER_HELP: &str = "How many LEDs hang on this LINK adapter: 40 for each LS350 Aurora strip, 49 for each LS430. The hub doesn't say, and every device after it on the chain needs the right number to get the right colours.";
const FANS_NOTE: &str = "While Candela lights the hub, the hub can't run the fan and pump settings iCUE stored in it: Candela sets every fan and pump it knows. Those you haven't put under Candela's fan control follow the coolant temperature when the chain has a pump or an AIO (fans 50 % up to 35 °C, 100 % from 45 °C; pumps 70 %, 100 % from 50 °C), and otherwise run at 50 %. iCUE's own settings come back when Candela lets go of the hub.";
const NOT_ANSWERING: &str = "The iCUE LINK System Hub stopped answering, or another program controls it. Close iCUE if it runs; else unplug its USB cable or switch the PC fully off to reset it. Until then its fans and pumps run on the settings stored in it, if it still works.";
const ICUE_NOTE: &str = "iCUE (and its Corsair service) must not run at the same time.";
const PSU_NOTE: &str = "The HXi SHIFT power supply's fan follows its own temperature while Candela holds the hub: 50 % up to 40 °C, 100 % from 55 °C, and 100 % without a reading.";

/// Waits that real hardware needs and tests don't.
#[derive(Clone, Copy, Debug)]
struct Timing {
    /// After switching to software mode (every source waits 500 ms).
    settle: Duration,
    /// After the first, black frame (OpenLinkHub).
    first_frame: Duration,
    /// Between tries at a device list that came back too early, and at a hand-back
    /// that didn't go through.
    retry: Duration,
}

impl Timing {
    const REAL: Timing = Timing {
        settle: Duration::from_millis(500),
        first_frame: Duration::from_millis(40),
        retry: Duration::from_millis(300),
    };
}

/// What went wrong talking to the hub.
#[derive(Debug)]
enum HubError {
    /// The hub answered status `03`: it isn't in software mode (it fell back, or
    /// another program switched it).
    WrongMode,
    /// Another program kept the shared lock, or the hub is between two tries.
    Busy,
    /// An answer that made no sense.
    Garbled(String),
    Io(DeviceError),
}

type HubResult<T> = Result<T, HubError>;

impl From<DeviceError> for HubError {
    fn from(e: DeviceError) -> Self {
        HubError::Io(e)
    }
}

impl From<HubError> for DeviceError {
    fn from(e: HubError) -> Self {
        match e {
            HubError::WrongMode => DeviceError::Protocol(
                "the hub left software mode (another program took it, or it heard nothing for too long); \
                 Candela takes it again"
                    .into(),
            ),
            HubError::Busy => DeviceError::Io("another program kept the lock Corsair programs share".into()),
            HubError::Garbled(s) => DeviceError::Protocol(s),
            HubError::Io(e) => e,
        }
    }
}

impl std::fmt::Display for HubError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            HubError::WrongMode => write!(f, "the hub isn't in software mode"),
            HubError::Busy => write!(f, "another program kept the lock Corsair programs share"),
            HubError::Garbled(s) => write!(f, "{s}"),
            HubError::Io(e) => write!(f, "{e}"),
        }
    }
}

/// Exchanges with the hub: one command, one answer, each whole exchange under the
/// shared lock and after draining what is left of older ones.
struct Link<I> {
    io: I,
    guard: Guard,
    /// What may go out to this hub's chains.
    gate: Gate,
}

impl<I: HidIo> Link<I> {
    /// Runs `f` holding the shared lock, after draining stale answers.
    fn transaction<T>(&mut self, f: impl FnOnce(&mut Self) -> HubResult<T>) -> HubResult<T> {
        let _held = self.guard.lock(LOCK_WAIT_MS).ok_or(HubError::Busy)?;
        self.drain()?;
        f(self)
    }

    fn drain(&mut self) -> HubResult<()> {
        let mut buf = [0u8; 1024];
        for _ in 0..DRAIN_LIMIT {
            match self.io.read_timeout(&mut buf, 0) {
                Ok(_) => {}
                Err(DeviceError::Timeout) => break,
                Err(e) => return Err(e.into()),
            }
        }
        Ok(())
    }

    /// Writes one command; one the gate doesn't let through is refused here, whatever
    /// asked for it.
    fn send(&mut self, target: u8, command: &[u8]) -> HubResult<()> {
        let report = protocol::report(target, command);
        if !self.gate.pass(&report) {
            return Err(HubError::Garbled(format!(
                "refused to send {:02x?}: not a command Candela uses",
                &command[..command.len().min(4)]
            )));
        }
        self.io.write(&report)?;
        Ok(())
    }

    /// The next answer, waiting at most `timeout_ms`.
    fn next(&mut self, timeout_ms: i32) -> HubResult<Vec<u8>> {
        let mut buf = vec![0u8; 1024];
        let n = self.io.read_timeout(&mut buf, timeout_ms)?;
        buf.truncate(n);
        Ok(buf)
    }

    /// A command and its answer: the next one, or with `echo` the next that echoes
    /// the command (older answers are stale).
    fn exchange(&mut self, target: u8, command: &[u8], echo: bool) -> HubResult<Vec<u8>> {
        self.send(target, command)?;
        for _ in 0..MAX_STALE {
            let r = self.next(REPLY_TIMEOUT_MS)?;
            if !echo || protocol::reply(&r).is_some_and(|x| x.echo == command[0]) {
                return Ok(r);
            }
        }
        Err(HubError::Garbled(format!("no answer to command {:02x}", command[0])))
    }

    /// Opens or closes a handle. Its answer's echo isn't known for sure, so only
    /// its status counts: `03` is "not in software mode".
    fn handle(&mut self, target: u8, command: &[u8]) -> HubResult<()> {
        let r = self.exchange(target, command, false)?;
        match protocol::reply(&r) {
            Some(x) if x.status == protocol::WRONG_MODE => Err(HubError::WrongMode),
            _ => Ok(()),
        }
    }

    /// Switches to software or hardware mode. The answer's status may say "wrong
    /// mode" while switching, so it isn't checked.
    fn mode(&mut self, command: &[u8; 4]) -> HubResult<()> {
        self.exchange(HUB, command, false).map(drop)
    }

    /// Switches mode, and gives the status of the answer to the switch.
    fn mode_answered(&mut self, command: &[u8; 4]) -> HubResult<u8> {
        let r = self.exchange(HUB, command, true)?;
        protocol::reply(&r).map(|x| x.status).ok_or_else(|| HubError::Garbled("no answer".into()))
    }

    fn firmware(&mut self) -> HubResult<Option<Firmware>> {
        let r = self.exchange(HUB, &protocol::FIRMWARE, true)?;
        Ok(protocol::parse_firmware(&r))
    }

    /// Reads endpoint `endpoint` on handle 1: close, open, read (and read on while
    /// `parse` asks for more), close.
    fn read_endpoint<T>(
        &mut self,
        target: u8,
        endpoint: u8,
        data_type: [u8; 2],
        mut parse: impl FnMut(&[u8]) -> Result<Walk<T>, String>,
    ) -> HubResult<T> {
        self.handle(target, &protocol::close(endpoint))?;
        self.handle(target, &protocol::open(endpoint))?;
        let result = self.read_open(target, data_type, &mut parse);
        let closed = self.handle(target, &protocol::close(endpoint));
        let value = result?;
        closed?;
        Ok(value)
    }

    fn read_open<T>(
        &mut self,
        target: u8,
        data_type: [u8; 2],
        parse: &mut impl FnMut(&[u8]) -> Result<Walk<T>, String>,
    ) -> HubResult<T> {
        let first = self.read(target, Some(data_type))?;
        let mut data = first.get(6..).unwrap_or_default().to_vec();
        for _ in 0..MAX_READS {
            match parse(&data).map_err(HubError::Garbled)? {
                Walk::Done(v) => return Ok(v),
                // The rest comes after `00 00 08 00` in the next answer.
                Walk::More => {
                    let next = self.read(target, None)?;
                    data.extend_from_slice(next.get(4..).unwrap_or_default());
                }
            }
        }
        Err(HubError::Garbled("an answer that never ends".into()))
    }

    /// Sends `08 01` and returns the read's answer: status OK and, when asked,
    /// starting with `data_type` (a read of another endpoint is stale).
    fn read(&mut self, target: u8, data_type: Option<[u8; 2]>) -> HubResult<Vec<u8>> {
        self.send(target, &protocol::READ)?;
        for _ in 0..MAX_STALE {
            let r = self.next(REPLY_TIMEOUT_MS)?;
            let Some(x) = protocol::reply(&r) else { continue };
            if x.echo != protocol::READ[0] {
                continue;
            }
            match x.status {
                protocol::OK => {}
                protocol::WRONG_MODE => return Err(HubError::WrongMode),
                s => return Err(HubError::Garbled(format!("a read answered with status {s:02x}"))),
            }
            if data_type.is_some_and(|t| x.rest.get(..2) != Some(&t[..])) {
                continue;
            }
            return Ok(r);
        }
        Err(HubError::Garbled("no answer of the kind asked for".into()))
    }

    /// What the hub measured on each channel (endpoint `20`). The description gives no
    /// data type for it, so only the types of the hub's other lists are refused (a
    /// question of the description's section 14).
    fn read_measured(&mut self) -> HubResult<Vec<u16>> {
        let e = ep::MEASURED;
        self.handle(HUB, &protocol::close(e))?;
        self.handle(HUB, &protocol::open(e))?;
        let result = self.read(HUB, None).and_then(|r| {
            let kind = r.get(4..6).unwrap_or_default();
            if [data_type::DEVICES, data_type::SPEEDS, data_type::TEMPERATURES].iter().any(|t| t[..] == *kind) {
                return Err(HubError::Garbled("another list instead of the measured LEDs".into()));
            }
            tracing::debug!("{NAME}: measured LEDs: {:02x?}", &r[..r.len().min(6 + 1 + 4 * 25)]);
            match protocol::parse_measured(r.get(6..).unwrap_or_default()) {
                Ok(Walk::Done(leds)) => Ok(leds),
                Ok(Walk::More) => Err(HubError::Garbled("the measured LEDs were cut short".into())),
                Err(e) => Err(HubError::Garbled(e)),
            }
        });
        let closed = self.handle(HUB, &protocol::close(e));
        let leds = result?;
        closed?;
        Ok(leds)
    }

    /// Sets every fan's and pump's speed in one write.
    fn write_speeds(&mut self, sets: &[(u8, u8)]) -> HubResult<()> {
        let e = ep::SET_SPEEDS;
        self.handle(HUB, &protocol::close(e))?;
        self.handle(HUB, &protocol::open(e))?;
        let written = self.exchange(HUB, &protocol::speeds(sets), false).and_then(|r| {
            match protocol::reply(&r).map(|x| x.status) {
                Some(protocol::OK) => Ok(()),
                Some(protocol::WRONG_MODE) => Err(HubError::WrongMode),
                s => Err(HubError::Garbled(format!("the speeds were refused (status {s:02x?})"))),
            }
        });
        let closed = self.handle(HUB, &protocol::close(e));
        written?;
        closed
    }

    /// Opens the colour stream (handle 0), closing handle 1 first as every source does.
    fn open_colours(&mut self) -> HubResult<()> {
        self.handle(HUB, &protocol::close(ep::COLOURS))?;
        self.handle(HUB, &protocol::OPEN_COLOURS)
    }

    /// One frame: every piece, each answered. The answers carry no meaningful
    /// status on current firmware (FanControl), so only a missing one is noticed,
    /// and forgiven.
    fn write_colours(&mut self, rgb: &[u8]) -> HubResult<()> {
        for command in protocol::colour_commands(rgb) {
            self.send(HUB, &command)?;
            match self.next(COLOUR_REPLY_TIMEOUT_MS) {
                Ok(_) | Err(HubError::Io(DeviceError::Timeout)) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }
}

/// The channel records with each COMMANDER DUO as its two ports, and what those ports
/// are called and hold. `measured` is `None` when it couldn't be read. A DUO that
/// doesn't fit the description keeps its one record without a count. A second port
/// the device list doesn't name isn't [`Record::listed`].
fn split_duos(records: Vec<Record>, measured: Option<&[u16]>) -> (Vec<Record>, BTreeMap<u8, Description>) {
    let duo = |r: &Record| (r.kind, r.model) == (types::COMMANDER_DUO, 0);
    let mut out: Vec<Record> = Vec::with_capacity(records.len());
    let mut ports = BTreeMap::new();
    let mut records = records.into_iter().peekable();
    while let Some(r) = records.next() {
        if !duo(&r) {
            out.push(r);
            continue;
        }
        let second = r.channel + 1;
        // Its second channel has no record of its own, or one that is a DUO's too.
        let listed = records.next_if(|n| n.channel == second && duo(n));
        let taken = listed.is_none() && records.peek().is_some_and(|n| n.channel == second);
        // A channel the hub didn't measure holds nothing (section 7).
        let leds = |ch: u8| measured.map(|m| m.get(usize::from(ch)).copied().unwrap_or(0));
        let counts = leds(r.channel).zip(leds(second)).filter(|&(a, b)| !taken && a.max(b) <= protocol::DUO_PORT_LEDS);
        let port2 = Record {
            channel: second,
            id: if r.id.is_empty() { String::new() } else { format!("{}p2", r.id) },
            listed: listed.is_some(),
            ..r.clone()
        };
        out.push(r.clone());
        if let Some((a, b)) = counts {
            for (n, ch, leds) in [(1, r.channel, a), (2, second, b)] {
                ports.insert(ch, Description { name: format!("COMMANDER DUO port {n}"), leds });
            }
        }
        if counts.is_some() || listed.is_some() {
            out.push(port2);
        }
    }
    (out, ports)
}

/// One device on the chains and what Candela makes of it.
#[derive(Clone, Debug)]
struct Entry {
    record: Record,
    known: Option<&'static Known>,
    /// Shown in zone, channel and sensor names.
    name: String,
    /// The LINK port its chain starts at (1 or 2).
    port: u8,
    /// The layouts that fit it with the right LED count, best first.
    choices: Vec<Arc<ComponentDef>>,
    /// The layout it is lit and drawn with (none: no LEDs, or none known).
    layout: Option<Arc<ComponentDef>>,
    /// LEDs it takes in the colour stream; `None` when nobody knows.
    leds: Option<u16>,
}

impl Entry {
    /// A COMMANDER DUO's second port without a record of its own gets no speed: no
    /// public driver sends one to a channel the list doesn't name.
    fn control(&self) -> Control {
        if !self.record.listed {
            return Control::None;
        }
        self.known.map_or(Control::None, |k| k.control)
    }

    fn role(&self) -> Role {
        self.known.map_or(Role::Unknown, |k| k.role)
    }
}

/// A device's own id, as option keys, fan channels and sensors know it: its id in
/// lower case, or its channel when it has none.
fn device_key(r: &Record) -> String {
    if r.id.is_empty() {
        format!("ch{}", r.channel)
    } else {
        r.id.to_ascii_lowercase()
    }
}

/// What the hub's devices make: which are lit, in what order, and how they're drawn.
#[derive(Clone, Debug)]
struct Plan {
    devices: Vec<Entry>,
    /// LEDs lit on each port.
    port_leds: [usize; 2],
    model: Model,
    notes: Vec<String>,
}

impl Plan {
    /// LEDs in the colour stream.
    fn stream_leds(&self) -> usize {
        self.model.zones.iter().map(|z| z.led_count).sum()
    }

    /// The share of full brightness the busier port allows.
    fn cap(&self) -> f32 {
        protocol::brightness_cap(self.port_leds[0].max(self.port_leds[1]))
    }
}

/// What the user chose for the hub's devices, by device key.
#[derive(Clone, Debug, Default)]
struct Choices {
    layouts: BTreeMap<String, String>,
    adapter_leds: BTreeMap<String, u16>,
}

/// The name a layout goes by in the layout choice; layouts with the same name are
/// told apart by their ids.
fn choice_name(c: &ComponentDef, all: &[Arc<ComponentDef>]) -> String {
    if all.iter().filter(|o| o.name == c.name).count() > 1 {
        format!("{} ({})", c.name, c.id)
    } else {
        c.name.clone()
    }
}

/// Works out the plan for `records` (see the module docs).
fn make_plan(
    records: &[Record],
    per_port: u8,
    described: &BTreeMap<u8, Description>,
    set: &ComponentSet,
    choices: &Choices,
) -> Plan {
    let mut devices = Vec::with_capacity(records.len());
    let mut notes = Vec::new();
    for r in records {
        let known = table::lookup(r.kind, r.model);
        let base = table::name(r.kind, r.model);
        let key = device_key(r);
        let description = described.get(&r.channel);
        // What the table, the device or the user say before any layout.
        let count = match known.map(|k| k.leds) {
            Some(Leds::Fixed(n)) => Some(n),
            Some(Leds::Adapter) => Some(choices.adapter_leds.get(&key).copied().unwrap_or(0)),
            Some(Leds::Described | Leds::Measured) => description.map(|d| d.leds),
            Some(Leds::Unknown) | None => None,
        };
        let fitting = set.all_for_corsair_link(r.kind, r.model);
        let (fit, wrong): (Vec<_>, Vec<_>) = match count {
            Some(n) => fitting.into_iter().partition(|c| c.led_count() == usize::from(n)),
            // Nobody knows its LEDs: only a layout of the user's can say (Candela's own
            // are for the models it knows, the CRYSTAL's among them).
            None => (
                fitting
                    .into_iter()
                    .filter(|c| set.get(&c.id).is_some_and(|x| x.source == ComponentSource::User))
                    .collect(),
                Vec::new(),
            ),
        };
        if count.is_some_and(|n| n > 0) {
            for c in &wrong {
                notes.push(format!(
                    "{NAME}: the layout {} has {} LEDs, but the {base} at position {} has {}, so it isn't used",
                    c.name,
                    c.led_count(),
                    r.channel,
                    count.unwrap_or(0)
                ));
            }
        }
        let picked = choices
            .layouts
            .get(&key)
            .and_then(|want| fit.iter().find(|c| choice_name(c, &fit) == *want))
            .or(fit.first())
            .cloned();
        let layout = match count {
            Some(0) => None,
            // Every type Candela knows has its own layout; a device described by
            // itself or an adapter's strips get one made for them.
            Some(n) => picked.or_else(|| {
                Some(Arc::new(match known.map(|k| k.leds) {
                    Some(Leds::Adapter) => layouts::adapter(n),
                    Some(Leds::Measured) => layouts::duo_port(n),
                    _ => layouts::self_described(r.model, description.map_or(&base, |d| &d.name), n),
                }))
            }),
            // Only a layout knows: it decides the count.
            None => picked,
        };
        let leds = count.or_else(|| layout.as_ref().and_then(|c| u16::try_from(c.led_count()).ok()));
        let name = match (known, &layout, description) {
            (Some(k), Some(l), _) if k.sized => l.name.clone(),
            (_, _, Some(d)) if !d.name.is_empty() => d.name.clone(),
            (None, Some(l), _) => l.name.clone(),
            _ => base.clone(),
        };
        let entry = Entry {
            record: r.clone(),
            known,
            name,
            port: if r.channel <= per_port { 1 } else { 2 },
            choices: fit,
            layout,
            leds,
        };
        if let Some(note) = speed_note(&entry, &base) {
            notes.push(note);
        }
        devices.push(entry);
    }
    // Firmware before 2.4.438 lists no more than this many on a port.
    if per_port < 12 && [1, 2].iter().any(|&p| devices.iter().filter(|e| e.port == p).count() >= usize::from(per_port)) {
        notes.push(format!(
            "{NAME}: its firmware takes at most {per_port} devices on a LINK port, so any after them get no colours \
             and no speeds. Newer firmware takes 12: update it in iCUE."
        ));
    }
    for pair in devices.windows(2) {
        let port = |e: &Entry| e.known.is_some_and(|k| k.leds == Leds::Measured) && e.leds == Some(0);
        if port(&pair[0]) && port(&pair[1]) && pair[0].name.ends_with("port 1") {
            notes.push(format!(
                "{NAME}: it counted no LEDs on the COMMANDER DUO at position {}. It counts them when it powers up: after plugging in a strip, switch the PC's power off once.",
                pair[0].record.channel
            ));
        }
    }
    // The stream: lit devices in channel order, up to the first nobody can count.
    let (mut lit, mut dark_from, mut port_leds) = (Vec::new(), None, [0usize; 2]);
    for (i, e) in devices.iter().enumerate() {
        match e.leds {
            None => {
                dark_from = Some(i);
                break;
            }
            Some(0) => {}
            Some(n) => {
                lit.push(i);
                port_leds[usize::from(e.port - 1)] += usize::from(n);
            }
        }
    }
    if let Some(i) = dark_from {
        let e = &devices[i];
        let after = devices.len() - i - 1;
        let rest = match after {
            0 => String::new(),
            1 => " and the device after it on the chain".to_string(),
            n => format!(" and the {n} devices after it on the chain"),
        };
        let why = match e.known.map(|k| (k.leds, k.model)) {
            // Its channel is the power supply's address: it isn't asked ([`LinkHub::read_more`]).
            Some((Leds::Described, _)) if e.record.channel == protocol::PSU => {
                "Candela sends nothing to that position (the power supply's address), so it can't ask how many LEDs it has"
            }
            Some((Leds::Described, _)) => "it didn't say how many LEDs it has",
            Some((Leds::Measured, _)) => "the hub's count of the LEDs on its ports can't be used",
            Some((_, None)) => "Candela doesn't know this model",
            _ => "Candela doesn't know how many LEDs it has",
        };
        notes.push(format!(
            "{NAME}: the {} at position {} gets no colours{rest}: {why}. A layout for corsair_icue_link:{}:{} (Modules → Corsair iCUE LINK → Custom hardware) lights it.",
            e.name, e.record.channel, e.record.kind, e.record.model
        ));
    }
    let chain = layouts::chain(
        lit.iter()
            .filter_map(|&i| {
                let e = &devices[i];
                let def = Arc::clone(e.layout.as_ref()?);
                Some(ChainDevice::new(e.name.clone(), usize::from(e.record.channel), Some(e.port), def))
            })
            .collect(),
    );
    Plan {
        devices,
        port_leds,
        model: chain.model(),
        notes,
    }
}

/// What a device's speed comes to when Candela doesn't set it as it sets those it knows,
/// for the notes (section 14, item 15, with the lead's decision): a model nobody lists
/// keeps its type's fan or pump speed, and a device that may have a fan and gets no
/// speed says so. Lighting, water blocks and screens have no fan, and a COMMANDER DUO's
/// second port without a record of its own is no device: they get no note.
fn speed_note(e: &Entry, base: &str) -> Option<String> {
    let at = e.record.channel;
    let unlisted = e.known.is_some_and(|k| k.model.is_none());
    let fan_like = matches!(e.role(), Role::Fan | Role::Pump | Role::Psu | Role::Controller | Role::Unknown);
    match e.control() {
        Control::Pump if unlisted => Some(format!(
            "{NAME}: the {base} at position {at} is a model Candela doesn't know; it still gets a pump's speeds, never below 50 %."
        )),
        Control::Fan if unlisted => Some(format!(
            "{NAME}: the {base} at position {at} is a model Candela doesn't know; it still gets a fan's speeds, never below 20 %."
        )),
        Control::None if e.record.listed && fan_like => Some(match e.known {
            None => format!("{NAME}: the {base} at position {at} is a device type Candela doesn't know: Candela can't set its speed."),
            Some(_) if unlisted => {
                format!("{NAME}: the {base} at position {at} is a model Candela doesn't know: Candela can't set its speed.")
            }
            Some(_) => format!("{NAME}: Candela can't set the speed of the {base} at position {at}."),
        }),
        _ => None,
    }
}

/// What a fan or pump the user hasn't put under Candela's control runs at while
/// Candela holds the hub, from the hottest coolant reading on the chain: fans 50 %
/// up to 35 °C and 100 % from 45 °C (50 % without a reading), pumps 70 % up to
/// 45 °C and 100 % from 50 °C. OpenLinkHub starts every device at 70 %, FanControl
/// fans at 50 % and pumps at 100 %; neither follows the coolant until told to.
fn default_duty(control: Control, coolant: Option<f64>) -> f32 {
    let duty = match control {
        Control::Pump => coolant.map_or(70.0, |t| ramp(t, (45.0, 70.0), (50.0, 100.0))),
        // (A power supply has its own, [`psu_duty`].)
        Control::Fan | Control::None | Control::Psu => coolant.map_or(50.0, |t| ramp(t, (35.0, 50.0), (45.0, 100.0))),
    };
    duty as f32
}

/// `d0` up to `t0`, `d1` from `t1`, a straight line between.
fn ramp(t: f64, (t0, d0): (f64, f64), (t1, d1): (f64, f64)) -> f64 {
    if t <= t0 {
        d0
    } else if t >= t1 {
        d1
    } else {
        d0 + (d1 - d0) * (t - t0) / (t1 - t0)
    }
}

/// An HXi SHIFT power supply's fan, from its own temperature: [`PSU_FLOOR`] up to
/// [`PSU_COOL`], full from [`PSU_WARM`], full without a reading. Never below half speed
/// and never 0, whatever the user's curves (section 14, item 14 of the description).
fn psu_duty(temperature: Option<f64>) -> f32 {
    temperature.map_or(100.0, |t| ramp(t, (PSU_COOL, f64::from(PSU_FLOOR)), (PSU_WARM, 100.0))) as f32
}

/// A speed in whole percent, as the speed write carries it: rounded, never below
/// `floor` rounded up and never above 100; anything not a number is full speed. The
/// gate's floors come from here too ([`LinkHub::rebuild`]): one rule decides both, so a
/// floor that isn't a whole number can't make the gate refuse every write.
fn percent(duty: f32, floor: f32) -> u8 {
    let floor = if floor.is_finite() { floor.clamp(0.0, 100.0).ceil() } else { 100.0 };
    let duty = if duty.is_finite() { duty.round() } else { 100.0 };
    duty.clamp(floor, 100.0) as u8
}

/// How Candela sets a device's speed.
enum Speed {
    /// A fan or pump: the user's, through fan control, else its default.
    Channel(FanChannel),
    /// A power supply's fan, on its own temperature ([`psu_duty`]).
    Psu,
}

impl Speed {
    /// The lowest speed it may get.
    fn floor(&self) -> f32 {
        match self {
            Speed::Channel(ch) => ch.lowest_duty(),
            Speed::Psu => PSU_FLOOR,
        }
    }
}

/// An iCUE LINK System Hub under Candela's control.
struct LinkHub<I: HidIo> {
    link: Link<I>,
    info: DeviceInfo,
    timing: Timing,
    firmware: Option<Firmware>,
    records: Vec<Record>,
    described: BTreeMap<u8, Description>,
    set: Arc<ComponentSet>,
    choices: Choices,
    plan: Plan,
    /// Candela put the hub in software mode, and since then no hand-back was answered
    /// and the hub didn't say it had left it: stopping or dropping hands it back.
    software: bool,
    /// The last good answer.
    heard: Option<Instant>,
    colours_open: bool,
    /// After a failed take, when to try again.
    retake_at: Option<Instant>,
    /// Why the last take failed, for the calls until the next one; `None` while
    /// another program only kept the shared lock.
    take_error: Option<DeviceError>,
    /// Takes in a row that failed (a busy lock isn't one).
    failed_takes: u32,
    /// The colour stream as last sent.
    shown: Option<Vec<u8>>,
    /// Duties of the channels under Candela's fan control, by channel id.
    duties: BTreeMap<String, f32>,
    /// Until when pumps run at [`PUMP_START`]; `None` once fan control spoke.
    settle_until: Option<Instant>,
    /// The speeds as last written: (channel, percent).
    sent: Option<Vec<(u8, u8)>>,
    /// Speeds and temperatures by channel (0 is the hub), and when they were read.
    rpm: Vec<Option<i16>>,
    temps: Vec<Option<i16>>,
    read_at: Option<Instant>,
    polled: Option<Instant>,
}

impl<I: HidIo> LinkHub<I> {
    /// Opens the hub: its firmware version, software mode, the device list, the first
    /// speeds, then what self-describing devices say and what the hub measured on a
    /// COMMANDER DUO's ports. On failure the hub is handed back.
    fn connect(io: I, mut info: DeviceInfo, guard: Guard, timing: Timing, set: Arc<ComponentSet>) -> Result<Self, String> {
        let mut link = Link { io, guard, gate: Gate::default() };
        let firmware = link.transaction(Link::firmware).map_err(|e| e.to_string())?;
        let records = match Self::read_list(&mut link, timing) {
            Ok(found) => found,
            Err(e) => {
                let _ = link.transaction(|l| l.mode(&protocol::HARDWARE_MODE));
                return Err(format!("couldn't read the devices on its chains: {e}"));
            }
        };
        info.firmware = firmware.map(|f| f.to_string());
        let mut hub = Self {
            link,
            info,
            timing,
            firmware,
            records,
            described: BTreeMap::new(),
            set,
            choices: Choices::default(),
            plan: make_plan(&[], 12, &BTreeMap::new(), &ComponentSet::default(), &Choices::default()),
            software: true,
            heard: Some(Instant::now()),
            colours_open: false,
            retake_at: None,
            take_error: None,
            failed_takes: 0,
            shown: None,
            duties: BTreeMap::new(),
            settle_until: Some(Instant::now() + SETTLE),
            sent: None,
            rpm: Vec::new(),
            temps: Vec::new(),
            read_at: None,
            polled: None,
        };
        hub.rebuild();
        // Software mode has replaced the hub's stored fan settings: the first speeds go
        // out now, not at the start (section 14, item 18 of the description). Which
        // devices get a speed is known from the list alone.
        let first = hub.send_speeds(true);
        let (records, described) = Self::read_more(&mut hub.link, std::mem::take(&mut hub.records));
        (hub.records, hub.described) = (records, described);
        hub.rebuild();
        // Once more; else the hub runs its own settings until the start takes it again.
        // A hand-back that doesn't go through leaves it Candela's: the start takes it,
        // and dropping it hands it back.
        if first.is_err()
            && let Err(e) = hub.send_speeds(true)
        {
            tracing::warn!("{NAME}: the first speeds didn't go out ({e}); it is handed back until it starts");
            if let Err(e) = hub.hand_back() {
                tracing::warn!("{NAME}: the hand-back didn't go through either ({e})");
            }
        }
        let pump = hub.plan.devices.iter().any(|e| e.role() == Role::Pump);
        hub.info.kind = if pump { DeviceKind::Cooler } else { DeviceKind::Fan };
        Ok(hub)
    }

    /// Software mode, then the device list (tried three times: just after the switch
    /// it may come back "wrong mode" or stale).
    fn read_list(link: &mut Link<I>, timing: Timing) -> HubResult<Vec<Record>> {
        link.transaction(|l| l.mode(&protocol::SOFTWARE_MODE))?;
        std::thread::sleep(timing.settle);
        let mut tries = 0;
        loop {
            match link.transaction(|l| l.read_endpoint(HUB, ep::DEVICES, data_type::DEVICES, protocol::parse_devices)) {
                Ok(r) => return Ok(r),
                Err(HubError::WrongMode | HubError::Garbled(_)) if tries < 2 => {
                    tries += 1;
                    std::thread::sleep(timing.retry);
                }
                Err(e) => return Err(e),
            }
        }
    }

    /// Each self-describing device's description (of the models the table lights from
    /// it), and with a COMMANDER DUO on the chains what the hub measured on its ports.
    /// What can't be read leaves those devices without an LED count.
    fn read_more(link: &mut Link<I>, records: Vec<Record>) -> (Vec<Record>, BTreeMap<u8, Description>) {
        let leds = |r: &Record| table::lookup(r.kind, r.model).map(|k| k.leds);
        let mut described = BTreeMap::new();
        // Nothing goes to the power supply's address, a device's channel there included.
        for r in records.iter().filter(|r| leds(r) == Some(Leds::Described) && r.channel != protocol::PSU) {
            let read = link.transaction(|l| {
                l.read_endpoint(r.channel, ep::DESCRIPTION, data_type::DESCRIPTION, protocol::parse_description)
            });
            match read {
                Ok(d) => {
                    described.insert(r.channel, d);
                }
                Err(e) => tracing::warn!("{NAME}: the device at position {} didn't describe itself: {e}", r.channel),
            }
        }
        if !records.iter().any(|r| leds(r) == Some(Leds::Measured)) {
            return (records, described);
        }
        let measured = link
            .transaction(Link::read_measured)
            .inspect_err(|e| tracing::warn!("{NAME}: couldn't read the LEDs on the COMMANDER DUO's ports: {e}"))
            .ok();
        let (records, ports) = split_duos(records, measured.as_deref());
        described.extend(ports);
        (records, described)
    }

    fn rebuild(&mut self) {
        let per_port = self.firmware.map_or(12, Firmware::channels_per_port);
        self.plan = make_plan(&self.records, per_port, &self.described, &self.set, &self.choices);
        // The lowest percent any speed of each can come to ([`percent`]).
        let floors = self.speeds().map(|(e, s)| (e.record.channel, percent(0.0, s.floor()))).collect();
        self.link.gate = Gate::new(floors, self.plan.stream_leds());
    }

    /// Software mode is ours and the hub answered lately.
    fn fresh(&self) -> bool {
        self.software && self.heard.is_some_and(|t| t.elapsed() < FRESH)
    }

    /// Takes the hub unless it is ours already: software mode (unless it is known to
    /// be in it), the colour stream opened, a black first frame, every speed.
    fn take(&mut self) -> HubResult<()> {
        if self.colours_open && self.fresh() {
            return Ok(());
        }
        if self.retake_at.is_some_and(|t| Instant::now() < t) {
            return Err(self.take_error.clone().map_or(HubError::Busy, HubError::Io));
        }
        self.retake_at = Some(Instant::now() + RETAKE_PAUSE);
        self.take_error = None;
        match self.take_now() {
            Ok(()) => {
                self.retake_at = None;
                self.failed_takes = 0;
                Ok(())
            }
            Err(HubError::Busy) => Err(HubError::Busy),
            Err(e) => {
                self.failed_takes += 1;
                let mut e = self.lost(e);
                if self.failed_takes >= GIVE_UP_AFTER && !matches!(e, DeviceError::Disconnected) {
                    tracing::debug!("{}: {} takes in a row failed: {e}", self.info.name, self.failed_takes);
                    e = DeviceError::NotAnswering(NOT_ANSWERING.into());
                }
                self.take_error = Some(e.clone());
                Err(HubError::Io(e))
            }
        }
    }

    /// [`Self::take`], at once.
    fn take_now(&mut self) -> HubResult<()> {
        if !self.fresh() {
            self.link.transaction(|l| l.mode(&protocol::SOFTWARE_MODE))?;
            self.software = true;
            std::thread::sleep(self.timing.settle);
            self.colours_open = false;
            self.shown = None;
            self.sent = None;
        }
        self.link.transaction(Link::open_colours)?;
        self.colours_open = true;
        self.heard = Some(Instant::now());
        let leds = self.plan.stream_leds();
        if leds > 0 {
            let black = vec![0u8; 3 * leds];
            self.link.transaction(|l| l.write_colours(&black))?;
            self.shown = Some(black);
            std::thread::sleep(self.timing.first_frame);
        }
        self.send_speeds(true)
    }

    /// Turns an error into the device's, and after one that says the hub isn't ours
    /// any more (wrong mode) or may not be (no answer), forgets what it showed so that
    /// the next frame takes it again and sends everything. A hub that doesn't answer
    /// may still be in software mode: it stays one to hand back.
    fn lost(&mut self, e: HubError) -> DeviceError {
        if matches!(e, HubError::WrongMode | HubError::Io(DeviceError::Timeout)) {
            if matches!(e, HubError::WrongMode) {
                self.software = false;
            }
            self.heard = None;
            self.colours_open = false;
            self.shown = None;
            self.sent = None;
        }
        e.into()
    }

    /// Reads speeds and temperatures when a second has passed (which also keeps the
    /// hub in software mode), then sends speeds that changed with them.
    fn poll_due(&mut self) -> DeviceResult<()> {
        if self.polled.is_some_and(|t| t.elapsed() < POLL) {
            return Ok(());
        }
        self.polled = Some(Instant::now());
        match self.poll() {
            Ok(()) | Err(HubError::Busy) => Ok(()),
            Err(e) => Err(self.lost(e)),
        }
    }

    fn poll(&mut self) -> HubResult<()> {
        let (rpm, temps) = self.link.transaction(|l| {
            let rpm = l.read_endpoint(HUB, ep::SPEEDS, data_type::SPEEDS, protocol::parse_values)?;
            let temps = l.read_endpoint(HUB, ep::TEMPERATURES, data_type::TEMPERATURES, protocol::parse_values)?;
            Ok((rpm, temps))
        })?;
        self.rpm = rpm;
        self.temps = temps;
        let now = Instant::now();
        self.read_at = Some(now);
        self.heard = Some(now);
        self.send_speeds(false)
    }

    /// The readings, while they are fresh.
    fn readings(&self) -> (&[Option<i16>], &[Option<i16>]) {
        if self.read_at.is_some_and(|t| t.elapsed() < STALE_READINGS) {
            (&self.rpm, &self.temps)
        } else {
            (&[], &[])
        }
    }

    /// A device's temperature in °C, when it reports a believable one.
    fn temperature(&self, channel: u8) -> Option<f64> {
        let (_, temps) = self.readings();
        let t = f64::from(temps.get(usize::from(channel)).copied().flatten()?) / 10.0;
        TEMP_RANGE.contains(&t).then_some(t)
    }

    /// The hottest coolant on the chain.
    fn coolant(&self) -> Option<f64> {
        self.plan
            .devices
            .iter()
            .filter(|e| e.role() == Role::Pump)
            .filter_map(|e| self.temperature(e.record.channel))
            .reduce(f64::max)
    }

    /// Every device whose speed Candela sets, and how, in channel order.
    fn speeds(&self) -> impl Iterator<Item = (&Entry, Speed)> {
        self.plan.devices.iter().filter_map(|e| {
            let id = device_key(&e.record);
            let name = format!("{} · {}", e.record.channel, e.name);
            let channel = match e.control() {
                Control::None => return None,
                Control::Psu => return Some((e, Speed::Psu)),
                Control::Fan => FanChannel::fan(id, name, 1).with_min_duty(FAN_MIN_DUTY),
                Control::Pump => FanChannel::pump(id, name, PUMP_FLOOR),
            };
            // The hub doesn't fall back by itself while other programs read it, and a
            // speed lasts only while somebody keeps talking: the emergency service's
            // rescue is the hand-back ([`Self::rescue_fans`],
            // `the_emergency_service_hands_the_hub_back_with_one_set`), and stopping hands
            // it back too, whatever speed was set last. So there is no speed to choose
            // for a stop, and the emergency service's log says "handed back".
            Some((e, Speed::Channel(channel.always_handed_back().rescued_by_one_set())))
        })
    }

    /// The fans and pumps whose speed Candela sets, with their channels.
    fn controlled(&self) -> impl Iterator<Item = (&Entry, FanChannel)> {
        self.speeds().filter_map(|(e, s)| match s {
            Speed::Channel(ch) => Some((e, ch)),
            Speed::Psu => None,
        })
    }

    /// Every speed: the user's, else the default; a power supply's on its temperature.
    fn speed_vector(&self) -> Vec<(u8, u8)> {
        let coolant = self.coolant();
        self.speeds()
            .map(|(e, s)| {
                let duty = match &s {
                    Speed::Channel(ch) => ch.clamp(
                        self.duties
                            .get(&ch.id)
                            .copied()
                            .unwrap_or_else(|| self.unknown_duty(e.control(), coolant)),
                    ),
                    Speed::Psu => psu_duty(self.temperature(e.record.channel)),
                };
                (e.record.channel, percent(duty, s.floor()))
            })
            .collect()
    }

    /// The speed of a channel without a duty from fan control: its default, pumps
    /// at [`PUMP_START`] while fan control hasn't spoken yet.
    fn unknown_duty(&self, control: Control, coolant: Option<f64>) -> f32 {
        let default = default_duty(control, coolant);
        if control == Control::Pump && self.settle_until.is_some_and(|t| Instant::now() < t) {
            default.max(PUMP_START)
        } else {
            default
        }
    }

    /// Writes the speeds when they changed (or always, with `force`).
    fn send_speeds(&mut self, force: bool) -> HubResult<()> {
        let sets = self.speed_vector();
        if sets.is_empty() || (!force && self.sent.as_ref() == Some(&sets)) {
            return Ok(());
        }
        let had = self.sent.take();
        let written = self.link.transaction(|l| l.write_speeds(&sets));
        self.sent = match &written {
            Ok(()) => Some(sets),
            // Nothing was sent.
            Err(HubError::Busy) => had,
            // It may have arrived: nobody knows which speeds the hub has.
            Err(_) => None,
        };
        written
    }

    /// The colour stream for a frame (in zone order, which is stream order), dimmed
    /// as the busier port needs.
    fn stream(&self, colors: &[Rgb]) -> Vec<u8> {
        let cap = self.plan.cap();
        colors
            .iter()
            .map(|c| if cap < 1.0 { c.scaled(cap) } else { *c })
            .flat_map(|c| [c.r, c.g, c.b])
            .collect()
    }

    /// Hands the hub back: it runs its own settings again. It counts as handed back
    /// once the switch was answered (a hub that fell back already answers `03`, so the
    /// status isn't checked); a busy lock or no answer leaves it Candela's, to be
    /// handed back at the next try.
    fn hand_back(&mut self) -> HubResult<()> {
        // Whatever comes of it, nothing of the session is taken for granted any more.
        self.colours_open = false;
        self.shown = None;
        self.sent = None;
        self.heard = None;
        self.link.transaction(|l| l.mode(&protocol::HARDWARE_MODE))?;
        self.software = false;
        Ok(())
    }

    /// [`Self::hand_back`], trying a busy lock or an unanswered switch again: up to
    /// [`HAND_BACK_TRIES`] tries in all, [`Timing::retry`] apart.
    fn hand_back_retried(&mut self) -> HubResult<()> {
        let mut tries = 1;
        loop {
            match self.hand_back() {
                Err(HubError::Busy | HubError::Io(DeviceError::Timeout)) if tries < HAND_BACK_TRIES => {
                    tries += 1;
                    std::thread::sleep(self.timing.retry);
                }
                done => return done,
            }
        }
    }
}

impl<I: HidIo> Device for LinkHub<I> {
    fn facts(&self) -> candela_core::Facts {
        // A pump on the chain reads the coolant.
        let coolant = self.plan.devices.iter().any(|e| matches!(e.role(), Role::Pump));
        candela_core::Facts { coolant, ..Default::default() }
    }

    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.plan.model.zones
    }

    fn drawing(&self) -> Option<Drawing> {
        Some(self.plan.model.drawing.clone())
    }

    fn capabilities(&self) -> Capabilities {
        // Reads every second keep the hub in software mode; the worker's keepalive
        // comes every half of this.
        let mut caps = Capabilities::live(MAX_FPS).with_keepalive(Duration::from_secs(2));
        if self.controlled().next().is_some() {
            caps = caps.with_note(FANS_NOTE);
        }
        if self.speeds().any(|(_, s)| matches!(s, Speed::Psu)) {
            caps = caps.with_note(PSU_NOTE);
        }
        let cap = self.plan.cap();
        if cap < 1.0 {
            caps = caps.with_note(format!(
                "{} LEDs on one LINK port: the colours are dimmed to {} % for the hub's power budget.",
                self.plan.port_leds[0].max(self.plan.port_leds[1]),
                (cap * 100.0).round()
            ));
        }
        for e in &self.plan.devices {
            let unset = e.known.is_some_and(|k| k.leds == Leds::Adapter) && e.leds == Some(0);
            if unset {
                caps = caps.with_note(format!(
                    "Set how many LEDs hang on the LINK adapter at position {} (LED layout): until then, devices after it on the chain may get the wrong colours.",
                    e.record.channel
                ));
            }
        }
        for note in &self.plan.notes {
            caps = caps.with_note(note.clone());
        }
        caps.with_note(ICUE_NOTE)
    }

    fn start(&mut self) -> DeviceResult<()> {
        self.retake_at = None;
        if self.settle_until.is_some() {
            self.settle_until = Some(Instant::now() + SETTLE);
        }
        match self.take() {
            Ok(()) => {}
            // Another program holds the shared lock: the first frame takes the hub.
            Err(HubError::Busy) => return Ok(()),
            Err(e) => return Err(self.lost(e)),
        }
        self.polled = None;
        self.poll_due()
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        let total = self.total_leds();
        if colors.len() != total {
            return Err(DeviceError::Protocol(format!("expected {total} colours, got {}", colors.len())));
        }
        match self.take() {
            Ok(()) => {}
            Err(HubError::Busy) => return Ok(()),
            Err(e) => return Err(self.lost(e)),
        }
        let rgb = self.stream(colors);
        if !rgb.is_empty() && self.shown.as_deref() != Some(&rgb[..]) {
            match self.link.transaction(|l| l.write_colours(&rgb)) {
                Ok(()) => self.shown = Some(rgb),
                Err(HubError::Busy) => return Ok(()),
                Err(e) => return Err(self.lost(e)),
            }
        }
        self.poll_due()
    }

    /// The next frame's colours go out even if they are what the hub was sent last.
    fn forget_shown(&mut self) {
        self.shown = None;
    }

    fn keepalive(&mut self) -> DeviceResult<()> {
        match self.take() {
            Ok(()) => self.poll_due(),
            Err(HubError::Busy) => Ok(()),
            Err(e) => Err(self.lost(e)),
        }
    }

    fn options(&self) -> Vec<DeviceOption> {
        let mut out = Vec::new();
        for e in &self.plan.devices {
            let key = device_key(&e.record);
            let what = e.known.map_or(e.name.as_str(), |k| k.name);
            if e.choices.len() > 1 {
                let names: Vec<String> = e.choices.iter().map(|c| choice_name(c, &e.choices)).collect();
                let current = e
                    .layout
                    .as_ref()
                    .map_or_else(|| names[0].clone(), |l| choice_name(l, &e.choices));
                let refs: Vec<&str> = names.iter().map(String::as_str).collect();
                out.push(
                    DeviceOption::choice(
                        format!("{OPT_LAYOUT}{key}"),
                        format!("{what} at position {}", e.record.channel),
                        LAYOUT_HELP,
                        &refs,
                        &current,
                        &names[0],
                    )
                    .in_group(OPTION_GROUP_LAYOUT),
                );
            }
            if e.known.is_some_and(|k| k.leds == Leds::Adapter) {
                let n = self.choices.adapter_leds.get(&key).copied().unwrap_or(0);
                out.push(
                    DeviceOption::number(
                        format!("{OPT_ADAPTER}{key}"),
                        format!("LEDs behind the LINK adapter at position {}", e.record.channel),
                        ADAPTER_HELP,
                        (0.0, f64::from(layouts::ADAPTER_MAX_LEDS), 1.0),
                        "LEDs",
                        f64::from(n),
                        0.0,
                    )
                    .in_group(OPTION_GROUP_LAYOUT),
                );
            }
        }
        out
    }

    fn set_option(&mut self, key: &str, value: &Value) -> DeviceResult<()> {
        let option = self
            .options()
            .into_iter()
            .find(|o| o.key == key)
            .ok_or_else(|| DeviceError::Unsupported(format!("no option {key}")))?;
        let value = option.check(value)?;
        if let Some(device) = key.strip_prefix(OPT_LAYOUT) {
            let name = value.as_str().unwrap_or_default().to_string();
            self.choices.layouts.insert(device.to_string(), name);
        } else if let Some(device) = key.strip_prefix(OPT_ADAPTER) {
            let n = value.as_f64().unwrap_or(0.0).round() as u16;
            self.choices.adapter_leds.insert(device.to_string(), n);
        }
        self.rebuild();
        self.shown = None;
        Ok(())
    }

    fn fan_channels(&self) -> Vec<FanChannel> {
        self.controlled().map(|(_, ch)| ch).collect()
    }

    fn set_fan(&mut self, channel: &str, set: FanSet) -> DeviceResult<()> {
        let ch = self
            .fan_channels()
            .into_iter()
            .find(|c| c.id == channel)
            .ok_or_else(|| DeviceError::Unsupported(format!("no fan channel {channel}")))?;
        // Fan control has spoken: the user's settings are known from now on.
        self.settle_until = None;
        match set {
            FanSet::Duty(d) => {
                let duty = ch.clamp(d);
                self.duties.insert(ch.id, duty);
            }
            // No device on the hub can be handed back alone: back to the default.
            FanSet::Hardware | FanSet::Release => {
                self.duties.remove(&ch.id);
            }
        }
        if !(self.colours_open && self.fresh()) {
            // A hub that isn't taken runs its own settings, or falls back to them.
            if !self.software && !matches!(set, FanSet::Duty(_)) {
                return Ok(());
            }
            // The next frame takes it; until then, why the last take failed.
            return self.take_error.clone().map_or(Ok(()), Err);
        }
        match self.send_speeds(false) {
            Ok(()) | Err(HubError::Busy) => Ok(()),
            Err(e) => Err(self.lost(e)),
        }
    }

    fn fan_readings(&mut self) -> Vec<FanReading> {
        // A failed read shows as missing readings; frames report the error.
        let _ = self.poll_due();
        let sent: BTreeMap<u8, u8> = self.sent.iter().flatten().copied().collect();
        let (rpm, _) = self.readings();
        self.controlled()
            .map(|(e, ch)| {
                let c = e.record.channel;
                let speed = rpm.get(usize::from(c)).copied().flatten().and_then(|v| u32::try_from(v).ok());
                FanReading::new(ch.id, speed, sent.get(&c).map(|&p| f32::from(p)))
            })
            .collect()
    }

    /// The emergency service's rescue: the hand-back to hardware mode alone, and one
    /// read of its answer (section 14, item 12 of the description; what Open Link Hub
    /// and OpenRGB send when they let go, Open Link Hub with its colour stream still
    /// open). The hub doesn't fall back by itself while other programs keep reading it,
    /// and full speed can't be left behind (it lasts only while somebody keeps
    /// talking), so every channel asked for gets the hand-back, at full speed or not.
    /// A channel is done once the hub answered the hand-back, echoing it, with `00`, or
    /// with `03` (not in software mode, or only just switched: a hub that fell back by
    /// itself before the rescue's turn); else it goes out again at the next call.
    /// Nothing else is sent, and nothing when the hub is dropped after it.
    fn rescue_fans(&mut self, sets: &[(String, FanSet)]) -> Vec<(String, DeviceResult<()>)> {
        let channels: Vec<String> = self.controlled().map(|(_, ch)| ch.id).collect();
        let known = |id: &String| channels.contains(id);
        let back = if sets.iter().any(|(id, _)| known(id)) {
            self.colours_open = false;
            self.shown = None;
            self.sent = None;
            self.heard = None;
            match self.link.transaction(|l| l.mode_answered(&protocol::HARDWARE_MODE)) {
                Ok(protocol::OK | protocol::WRONG_MODE) => {
                    self.software = false;
                    Ok(())
                }
                Ok(s) => Err(DeviceError::Protocol(format!(
                    "the hub answered the hand-back with status {s:02x}, neither 00 nor 03"
                ))),
                Err(e) => Err(e.into()),
            }
        } else {
            Ok(())
        };
        sets.iter()
            .map(|(id, _)| {
                let r = if known(id) {
                    back.clone()
                } else {
                    Err(DeviceError::Unsupported(format!("no fan channel {id}")))
                };
                (id.clone(), r)
            })
            .collect()
    }

    fn detection(&self) -> Detection {
        Detection::READS
    }

    /// The device list the hub gave when Candela opened it (endpoint `36`, a read;
    /// attached-device-detection.md 4.3): reading it again would mean opening an
    /// endpoint inside the running session. The kind of each device says what it
    /// is, its LEDs, and whether it is a fan or pump (9.5).
    fn detect_attached(&mut self) -> DeviceResult<Attached> {
        let mut found = Attached::default();
        for port in 1..=2u8 {
            let mut devices: Vec<AttachedDevice> = Vec::new();
            for e in self.plan.devices.iter().filter(|e| e.port == port) {
                let leds = e.leds.map(usize::from);
                match devices.last_mut() {
                    Some(last) if last.name == e.name && last.leds == leds => last.count += 1,
                    _ => devices.push(AttachedDevice::new(e.name.clone(), leds)),
                }
            }
            found.channels.push(AttachedChannel::of(format!("LINK port {port}"), devices));
        }
        for e in &self.plan.devices {
            let name = format!("{} · {}", e.record.channel, e.name);
            // Only what has a fan channel (a COMMANDER DUO's records run the fans on its
            // headers; a power supply's fan isn't the user's to set).
            match e.control() {
                Control::Pump => found.fans.push(AttachedFan::new(name.clone(), FanFound::Pump)),
                Control::Fan => found.fans.push(AttachedFan::new(name.clone(), FanFound::Fan)),
                Control::None | Control::Psu => {}
            }
            if self.temperature(e.record.channel).is_some() {
                found.probes.push(AttachedProbe { name, connected: true });
            }
        }
        if self.plan.devices.iter().any(|e| e.known.is_some_and(|k| k.leds == Leds::Adapter)) {
            found.notes.push(
                "What hangs on a LINK adapter isn't detected: set its LEDs under LED layout.".into(),
            );
        }
        found.notes.push(format!(
            "The hub listed these when Candela opened it. {}",
            crate::hid_util::FANS_CHANGED
        ));
        Ok(found)
    }

    fn sensor_readings(&mut self) -> Vec<SensorReading> {
        self.plan
            .devices
            .iter()
            .filter_map(|e| {
                let t = self.temperature(e.record.channel)?;
                let what = match e.role() {
                    Role::Pump => "coolant",
                    Role::Block => "block",
                    Role::Fan => "air",
                    _ => "temperature",
                };
                Some(SensorReading::new(
                    format!("{}/{}/temp", self.info.id, device_key(&e.record)),
                    NAME,
                    SensorKind::Temperature,
                    format!("{} {what} ({})", e.name, e.record.channel),
                    t,
                ))
            })
            .collect()
    }

    fn sleep_lighting(&self) -> candela_core::SleepLighting {
        // Without the host it soon goes back to the lighting stored in it, which only
        // iCUE writes (see "What is never sent").
        candela_core::SleepLighting::none(candela_core::sleep::NOTE_FALLS_BACK)
    }

    /// Hands the hub back, a busy lock or an unanswered switch tried again
    /// ([`LinkHub::hand_back_retried`]); the error when it never went through, and then
    /// dropping the device tries once more.
    fn stop(&mut self) -> DeviceResult<()> {
        self.hand_back_retried().map_err(Into::into)
    }
}

impl<I: HidIo> Drop for LinkHub<I> {
    /// A hub taken (opened, never started, not stopped, or whose hand-back didn't go
    /// through) is handed back: one try.
    fn drop(&mut self) {
        if self.software {
            let _ = self.hand_back();
        }
    }
}

/// Opens one matched interface: the hub with its devices, and notes about the ones
/// that can't be lit.
pub fn open(
    api: &HidApi,
    info: &hidapi::DeviceInfo,
    entry: &'static SupportedDevice,
) -> (Result<Box<dyn Device>, String>, Vec<String>) {
    let io = match hid_util::open_device(api, info) {
        Ok(io) => io,
        Err(e) => return (Err(e), Vec::new()),
    };
    let serial = info
        .serial_number()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let device_info = DeviceInfo {
        id: hid_util::device_id(DRIVER, info),
        name: entry.name.to_string(),
        vendor: entry.vendor.to_string(),
        kind: DeviceKind::Fan,
        driver: DRIVER.to_string(),
        location: info.path().to_string_lossy().into_owned(),
        serial,
        firmware: None,
        product: Some(ICUE_LINK_HUB.to_string()),
    };
    match LinkHub::connect(io, device_info, Guard::new(), Timing::REAL, component::registry()) {
        Ok(hub) => {
            let notes = hub.plan.notes.clone();
            (Ok(Box::new(hub)), notes)
        }
        Err(e) => (Err(e), Vec::new()),
    }
}

/// A fit's devices, named for the lists of components: `corsair_icue_link:1` is
/// "iCUE LINK QX RGB", `corsair_icue_link:7:2` "iCUE LINK H150i pump head".
pub fn fit_name(kind: u8, model: Option<u8>) -> String {
    let name = match model {
        Some(m) => table::lookup(kind, m).map(|k| k.name.to_string()),
        None => table::KNOWN
            .iter()
            .find(|k| k.kind == kind && k.model.is_none())
            .or_else(|| table::KNOWN.iter().find(|k| k.kind == kind))
            .map(|k| k.name.to_string()),
    };
    match (name, model) {
        (Some(n), _) => with_brand(&n),
        (None, Some(m)) => format!("iCUE LINK device type {kind}, model {m}"),
        (None, None) => format!("iCUE LINK device type {kind}"),
    }
}

/// "iCUE LINK QX RGB", "iCUE LINK adapter": a device's name as Corsair's lists put it.
fn with_brand(name: &str) -> String {
    match name.strip_prefix("LINK ") {
        Some(rest) => format!("iCUE LINK {rest}"),
        None => format!("iCUE LINK {name}"),
    }
}

/// The devices Candela drives on a LINK hub's chains, for the hardware lists: each
/// name with what Candela does with it ("Lighting", "Fan speed", "Pump speed").
/// Devices it does nothing with (most power supplies, a screen's own record, those whose
/// LEDs nobody counted and that have no fan) are left out.
pub fn chain_devices() -> Vec<(String, Vec<&'static str>)> {
    table::KNOWN
        .iter()
        // A type's catch-all entry when its models have their own.
        .filter(|k| k.model.is_some() || !table::KNOWN.iter().any(|o| o.kind == k.kind && o.model.is_some()))
        .map(|k| {
            let lit = matches!(k.leds, Leds::Fixed(n) if n > 0) || matches!(k.leds, Leds::Adapter | Leds::Described | Leds::Measured);
            // (A power supply's fan isn't the user's to set.)
            let speed = match k.control {
                Control::None | Control::Psu => None,
                Control::Fan => Some("Fan speed"),
                Control::Pump => Some("Pump speed"),
            };
            let features: Vec<&'static str> = [lit.then_some("Lighting"), speed].into_iter().flatten().collect();
            (with_brand(k.name), features)
        })
        .filter(|(_, features)| !features.is_empty())
        // Models of one type with one name (XC7, XD5, XD6) are one device.
        .fold(Vec::new(), |mut out: Vec<(String, Vec<&'static str>)>, d| {
            if !out.iter().any(|(n, _)| *n == d.0) {
                out.push(d);
            }
            out
        })
}
