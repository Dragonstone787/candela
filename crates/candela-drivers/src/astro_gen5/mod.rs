//! The ASTRO A50 wireless headset, 5th generation, and the ASTRO A50 X, through
//! their base station: the settings the base station keeps and hands to the
//! headset, the battery and dock state, and whether the headset is on.
//!
//! Written from `docs/protocols/astro-a50-gen5.md` alone (Candela's clean-room
//! process: the description's reader read the other projects; this driver's
//! author read none of them). Section numbers in comments are the
//! description's. The 4th-generation A50 speaks another protocol: [`crate::astro`].
//!
//! # Protocol
//!
//! One vendor collection on interface 8 (usage page 0xFF32, usage 0x0074) with
//! 64-byte reports 0x02 both ways: `02 0C ll 00 ii fs` and the parameters
//! ([`protocol`]). Every feature is found by the root's lookup (index 0) before
//! anything else goes to it; no fixed index is ever used (question 1). One
//! request is in flight at a time; queued input is read before each, and an
//! answer is matched by its index and function byte. The base also sends events
//! (software id 0) at any time: they are read before every request and at every
//! keepalive, and keep the shown values current.
//!
//! Before anything is sent, the product id must be one of [`MODELS`] on
//! interface 8, and the report descriptor must show the vendor collection with
//! report 0x02 of 63 data bytes in and out and no feature report (section 2).
//!
//! # What Candela does
//!
//! - **Settings the base station keeps** (`on_device`, in the headset menu):
//!   sidetone, the microphone noise gate, the base light, and where the lookup
//!   finds them the headset tones and the sleep timer. Read when it opens,
//!   written only when the user changes one, at most one write every 200 ms
//!   (section 7). Nothing is written at open, at reconnect or by the service.
//! - **Status**: the battery and its dock flag ([`Device::battery`]), and as
//!   sensors whether the headset is on and docked, the game/voice mix, the
//!   headset volume and, on the A50 X, the microphone's mute.
//! - **Read only**: the firmware version, and which equaliser curve each of the
//!   two equalisers plays, in the notes.
//!
//! Left out, by the description or as the safest choice while its open
//! questions wait for the lead: the equaliser write (question 3), the headset
//! volume and mix writes (section 6), sending sidetone again when the headset
//! comes back (question 9), the fixed 5th-generation indexes when the root
//! doesn't answer (question 1), and everything section 11 forbids. Every report
//! passes [`protocol::Gate::check`] right before it is written: the requests of
//! section 6 this driver uses, in range, to the index the lookup returned for
//! their feature, and nothing else.
//!
//! # Quirks
//!
//! - The base station keeps answering while the headset is off or docked,
//!   with its own copies: the battery then is the last value it had (section
//!   4.4.1), shown with a note.
//! - A battery read on the 5th generation may be answered by a frame shaped like
//!   an event; for every read of function 0 an event of the same index counts as
//!   the answer (section 5).
//! - If the base powered up with the headset docked, the headset leaves the dock
//!   without sidetone; setting the same step again cures it, so a write of the
//!   value already shown is sent, not skipped (section 4.4.3).
//!
//! # Every device is experimental
//!
//! None was tried on real hardware.

mod protocol;
#[cfg(test)]
mod tests;

use crate::SupportedDevice;
use crate::descriptors::Opened;
use crate::hid_lamparray::descriptor::{self, Field};
use crate::hid_util::{self, HidIo, classify};
use candela_core::device::Battery;
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceOption, DeviceResult,
    OPTION_GROUP_AUDIO, OutputMode, Resend, Rgb, SensorKind, SensorReading, SleepLighting,
    ZoneInfo,
};
use hidapi::HidApi;
use protocol::{Frame, Gains, Gate, LEN, ROOT, feature};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Driver name used in [`SupportedDevice::driver`].
pub const DRIVER: &str = "astro_gen5";

const VENDOR: &str = "Logitech";
const VID: u16 = 0x046D;
/// The vendor collection's interface (section 2).
const INTERFACE: i32 = 8;

/// One base station this driver opens (section 2).
#[derive(Debug)]
struct Model {
    pid: u16,
    name: &'static str,
    /// The A50 X: its microphone state is read through the stream-port mixer
    /// (section 10); on the 5th generation that event isn't decoded.
    a50x: bool,
}

const MODELS: &[Model] = &[
    Model {
        pid: 0x0B1C,
        name: "ASTRO A50 (5th generation)",
        a50x: false,
    },
    Model {
        pid: 0x0B0B,
        name: "ASTRO A50 X",
        a50x: true,
    },
];

const fn entry(pid: u16, name: &'static str) -> SupportedDevice {
    SupportedDevice {
        driver: DRIVER,
        vendor: VENDOR,
        name,
        vid: VID,
        pid: Some(pid),
        interface: Some(INTERFACE),
        usage_page: Some(protocol::USAGE_PAGE),
        usage: Some(protocol::USAGE),
        collection: None,
        experimental: true,
    }
}

/// Devices handled by this driver, all experimental.
pub const SUPPORTED: &[SupportedDevice] = &[
    entry(0x0B1C, "ASTRO A50 base station (5th generation)"),
    entry(0x0B0B, "ASTRO A50 X base station"),
];

/// How long an answer may take: one second, then one retry (section 8).
const REPLY_WAIT: Duration = Duration::from_millis(1000);
/// Reports read for one answer, skipping events and other programs' traffic.
const READS: usize = 16;
/// Reports waiting from before a request read first, at most.
const DRAIN: usize = 64;
/// The keepalive interval: the service calls [`Device::keepalive`] at half of it,
/// which reads the events (the battery's come about every 6 s, section 8).
const TICK: Duration = Duration::from_secs(2);
/// The battery is also read this often (section 7, "While open").
const BATTERY_EVERY: Duration = Duration::from_secs(60);
/// Writes at least this far apart (section 7, "The user changes a setting").
const WRITE_GAP: Duration = Duration::from_millis(200);

const NOTE_KEPT: &str = "The base station keeps these settings itself and hands them to the \
    headset: Candela reads them, and writes one only when you change it. Nothing is written \
    when Candela starts or when the headset comes back.";
const NOTE_APP: &str = "Logitech G HUB talks to the base station the same way, and writes both \
    equalisers when it starts: close it while Candela changes these settings. The last \
    program to write a setting wins.";
const NOTE_OFF: &str = "The headset is switched off: the battery shown is the last the base \
    station had.";

/// The time, real or (in tests) moved on by hand.
#[derive(Clone, Debug, Default)]
struct Clock(Option<Arc<Mutex<Instant>>>);

impl Clock {
    #[cfg(test)]
    fn manual() -> Self {
        Self(Some(Arc::new(Mutex::new(Instant::now()))))
    }

    #[cfg(test)]
    fn advance(&self, d: Duration) {
        if let Some(t) = &self.0 {
            *t.lock().unwrap_or_else(|e| e.into_inner()) += d;
        }
    }

    fn now(&self) -> Instant {
        match &self.0 {
            Some(t) => *t.lock().unwrap_or_else(|e| e.into_inner()),
            None => Instant::now(),
        }
    }
}

fn millis(d: Duration) -> i32 {
    i32::try_from(d.as_millis()).unwrap_or(i32::MAX)
}

/// Why a request got no answer.
#[derive(Debug)]
enum Fail {
    /// The allow-list refused it; nothing was sent.
    Refused(String),
    /// The handle failed (unplugged, say).
    Io(DeviceError),
    /// No answer, also when asked again (section 5, "No reply").
    Silent,
    /// The base's error code (section 5).
    Error(u8),
}

impl fmt::Display for Fail {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Fail::Refused(why) => write!(f, "{why}"),
            Fail::Io(e) => write!(f, "{e}"),
            Fail::Silent => write!(f, "no answer"),
            Fail::Error(code) => {
                write!(f, "error {code:#04x} ({})", protocol::error_text(*code))
            }
        }
    }
}

/// An event: its index, event number and data.
type Event = (u8, u8, Vec<u8>);

/// The open collection: the only write, and the answers.
struct Port<I: HidIo> {
    io: I,
    gate: Gate,
    wait: Duration,
    /// Events read on the way, not handled yet.
    events: VecDeque<Event>,
}

impl<I: HidIo> Port<I> {
    fn new(io: I, gate: Gate) -> Self {
        Self {
            io,
            gate,
            wait: REPLY_WAIT,
            events: VecDeque::new(),
        }
    }

    /// The only write: `report`, if the allow-list lets it out.
    fn send(&mut self, report: &[u8; LEN]) -> Result<(), Fail> {
        self.gate.check(report).map_err(Fail::Refused)?;
        match self.io.write(report).map_err(classify) {
            Ok(_) => Ok(()),
            Err(DeviceError::Timeout) => Err(Fail::Silent),
            Err(e) => Err(Fail::Io(e)),
        }
    }

    /// The next report read within `wait`, or `None`.
    fn take(&mut self, wait: Duration) -> Result<Option<Vec<u8>>, Fail> {
        let mut buf = [0u8; 2 * LEN];
        match self
            .io
            .read_timeout(&mut buf, millis(wait))
            .map_err(classify)
        {
            Ok(0) | Err(DeviceError::Timeout) => Ok(None),
            Ok(n) => Ok(Some(buf[..n.min(buf.len())].to_vec())),
            Err(e) => Err(Fail::Io(e)),
        }
    }

    /// Reads what is queued, without waiting: events are kept, anything else
    /// (a late answer, another program's traffic) dropped (section 5).
    fn drain(&mut self) -> Result<(), Fail> {
        for _ in 0..DRAIN {
            let Some(r) = self.take(Duration::ZERO)? else {
                return Ok(());
            };
            if let Frame::Event { index, event, data } = protocol::frame(&r) {
                self.events.push_back((index, event, data));
            }
        }
        Ok(())
    }

    /// Sends `report` once and waits for its answer.
    fn once(&mut self, report: &[u8; LEN]) -> Result<Vec<u8>, Fail> {
        self.send(report)?;
        let (index, f) = (report[4], report[5]);
        let until = Instant::now() + self.wait;
        for _ in 0..READS {
            let left = until.saturating_duration_since(Instant::now());
            let Some(r) = self.take(left)? else {
                return Err(Fail::Silent);
            };
            match protocol::frame(&r) {
                Frame::Answer { index: i, fs, data } if i == index && fs == f => {
                    self.gate.observe(report, &data);
                    return Ok(data);
                }
                Frame::Error { index: i, fs, code } if i == index && fs == f => {
                    return Err(Fail::Error(code));
                }
                // A read of function 0 also takes an event of its index: the 5th
                // generation answers its battery read so (section 5).
                Frame::Event {
                    index: i,
                    event: 0,
                    data,
                } if i == index && f >> 4 == 0 && index != ROOT => {
                    self.gate.observe(report, &data);
                    return Ok(data);
                }
                Frame::Event { index, event, data } => {
                    self.events.push_back((index, event, data));
                }
                _ => {}
            }
        }
        Err(Fail::Silent)
    }

    /// A request: queued input read first, then the request, asked again once
    /// when nothing comes (section 5).
    fn ask(&mut self, index: u8, function: u8, params: &[u8]) -> Result<Vec<u8>, Fail> {
        let report = protocol::request(index, function, params);
        self.drain()?;
        match self.once(&report) {
            Err(Fail::Silent) => {
                self.drain()?;
                self.once(&report)
            }
            r => r,
        }
    }
}

/// A setting the base station keeps (section 1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Setting {
    Sidetone,
    NoiseGate,
    Light,
    Tones,
    Sleep,
}

const SETTINGS: [Setting; 5] = [
    Setting::Sidetone,
    Setting::NoiseGate,
    Setting::Light,
    Setting::Tones,
    Setting::Sleep,
];

const TONE_NAMES: [&str; 3] = ["None", "All", "Minimal"];

impl Setting {
    fn at(self) -> usize {
        self as usize
    }

    fn key(self) -> &'static str {
        match self {
            Setting::Sidetone => "sidetone",
            Setting::NoiseGate => "noise_gate",
            Setting::Light => "base_light",
            Setting::Tones => "headset_tones",
            Setting::Sleep => "sleep_timer",
        }
    }

    fn of(key: &str) -> Option<Setting> {
        SETTINGS.into_iter().find(|s| s.key() == key)
    }

    fn feature(self) -> u16 {
        match self {
            Setting::Sidetone => feature::SIDETONE,
            Setting::NoiseGate => feature::NOISE_GATE,
            Setting::Light => feature::LIGHT,
            Setting::Tones => feature::TONES,
            Setting::Sleep => feature::SLEEP,
        }
    }

    /// The write's function and parameters for `raw` (section 6).
    fn write(self, raw: u8) -> (u8, Vec<u8>) {
        match self {
            Setting::Sidetone => (1, vec![0x01, 0xFF, raw]),
            Setting::NoiseGate => (2, vec![raw]),
            Setting::Light | Setting::Tones => (1, vec![raw]),
            // Always both bytes: one alone leaves the timer at "never".
            Setting::Sleep => (1, vec![protocol::SLEEP_LEAD, raw]),
        }
    }
}

/// The noise gate's name for id `id` (section 4.4.8). Ids 1 and 2 have two
/// names in the sources (question 4): neutral ones until the lead decides.
fn gate_name(id: u8) -> String {
    match id {
        0 => "Off".into(),
        4 => "Tournament".into(),
        n => format!("Gate {n}"),
    }
}

/// "Never", "15 minutes".
fn minutes(m: u8) -> String {
    match m {
        0 => "Never".into(),
        m => format!("{m} minutes"),
    }
}

/// One equaliser as read (section 4.4.9): never written.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Equaliser {
    /// The slot that plays.
    active: Option<u8>,
    /// Slot 3's gains.
    slot: Option<Gains>,
    /// The three built-in curves' gains.
    curves: [Option<Gains>; 3],
}

/// The built-in curves' names, microphone (instance 0) and headphones.
const CURVE_NAMES: [[&str; 3]; 2] = [
    ["Flat", "Competition", "Broadcast"],
    ["Flat", "Gaming", "Media"],
];

impl Equaliser {
    /// The curve slot 3 plays: a built-in one by its gains, else a custom one.
    fn name(&self, instance: usize) -> Option<String> {
        let slot = self.slot?;
        if self.active.is_some_and(|a| a != protocol::EQ_SLOT) {
            return None;
        }
        let names = CURVE_NAMES.get(instance)?;
        Some(
            self.curves
                .iter()
                .position(|c| *c == Some(slot))
                .map_or_else(|| "a custom curve".into(), |i| names[i].to_string()),
        )
    }
}

/// An opened ASTRO A50 (5th generation) or A50 X base station.
pub struct AstroGen5<I: HidIo> {
    port: Port<I>,
    model: &'static Model,
    info: DeviceInfo,
    /// Features found by lookup: feature, index, version.
    features: Vec<(u16, u8, u8)>,
    /// Percent and dock flags.
    battery: Option<(u8, u8)>,
    /// From the dock feature's events; unknown until the first, unless the dock
    /// flag says docked (section 10).
    headset_on: Option<bool>,
    mix: Option<u8>,
    volume: Option<u8>,
    mic_open: Option<bool>,
    /// What the base station said each setting is, by [`Setting::at`].
    values: [Option<u8>; 5],
    /// The noise gate ids the base listed.
    gate_ids: Vec<u8>,
    equalisers: Option<[Equaliser; 2]>,
    /// Changes the user made inside [`WRITE_GAP`] of the last write, by
    /// [`Setting::at`]: the last value of each.
    pending: [Option<u8>; 5],
    last_write: Option<Instant>,
    next_battery: Option<Instant>,
    /// Read again at the next keepalive: the battery (after a dock event), or
    /// what section 7 reads when the headset comes back.
    reread_battery: bool,
    reread_back: bool,
    /// The base didn't answer twice: nothing more is sent in this batch.
    silent: bool,
    clock: Clock,
}

impl<I: HidIo> AstroGen5<I> {
    /// The open of section 7: lookups, then the state. Nothing is written.
    fn connect(
        port: Port<I>,
        model: &'static Model,
        info: DeviceInfo,
        clock: Clock,
    ) -> Result<Self, String> {
        let mut d = Self {
            port,
            model,
            info,
            features: Vec::new(),
            battery: None,
            headset_on: None,
            mix: None,
            volume: None,
            mic_open: None,
            values: [None; 5],
            gate_ids: Vec::new(),
            equalisers: None,
            pending: [None; 5],
            last_write: None,
            next_battery: None,
            reread_battery: false,
            reread_back: false,
            silent: false,
            clock,
        };
        d.look_up()?;
        let r = d.read_all();
        match r {
            Ok(()) | Err(Fail::Silent) => {}
            Err(Fail::Io(e)) => return Err(e.to_string()),
            Err(e) => tracing::warn!("{}: reading its state: {e}", d.info.name),
        }
        if let Some((_, flags)) = d.battery
            && protocol::docked(flags)
        {
            d.headset_on = Some(false);
        }
        Ok(d)
    }

    /// Finds every feature this driver uses with the root's function 0 (section
    /// 7, step 3). Two lookups in a row without an answer: nothing more is sent
    /// (step 4), and fixed indexes aren't tried (question 1).
    fn look_up(&mut self) -> Result<(), String> {
        let ids: Vec<u16> = self.port.gate.lookups().collect();
        let mut quiet = 0;
        for id in ids {
            match self.port.ask(ROOT, 0, &id.to_be_bytes()) {
                Ok(data) => {
                    quiet = 0;
                    match protocol::lookup(&data) {
                        Some((index, version)) => {
                            tracing::info!(
                                "{}: feature {id:#06x} at index {index:#04x}, version {version}",
                                self.info.name
                            );
                            self.features.push((id, index, version));
                        }
                        None => tracing::info!(
                            "{}: lookup of {id:#06x} answered {data:02X?}: left out",
                            self.info.name
                        ),
                    }
                }
                // Error 0x05: the base lacks it.
                Err(Fail::Error(code)) => {
                    quiet = 0;
                    if code != protocol::ABSENT {
                        tracing::info!(
                            "{}: lookup of {id:#06x}: error {code:#04x}",
                            self.info.name
                        );
                    }
                }
                Err(Fail::Silent) => {
                    quiet += 1;
                    if quiet >= 2 {
                        return Err(
                            "the base station doesn't answer its feature lookups: nothing more \
                             is sent; if it stays so, take all power off the base station and \
                             plug it in again"
                                .into(),
                        );
                    }
                }
                Err(Fail::Io(e)) => return Err(e.to_string()),
                Err(Fail::Refused(why)) => return Err(why),
            }
        }
        self.handle_events();
        if self.features.is_empty() {
            return Err(
                "the base station has none of the features Candela uses: nothing more is sent"
                    .into(),
            );
        }
        Ok(())
    }

    /// The index of feature `id`, if the lookup found it.
    fn index(&self, id: u16) -> Option<u8> {
        self.features.iter().find(|f| f.0 == id).map(|f| f.1)
    }

    /// A request to feature `id`; events read meanwhile are handled first, the
    /// answer is newer. In a batch that heard nothing, nothing more is sent.
    fn ask(&mut self, id: u16, function: u8, params: &[u8]) -> Result<Vec<u8>, Fail> {
        if self.silent {
            return Err(Fail::Silent);
        }
        let Some(index) = self.index(id) else {
            return Err(Fail::Refused(format!("feature {id:#06x} wasn't found")));
        };
        let r = self.port.ask(index, function, params);
        self.handle_events();
        if matches!(r, Err(Fail::Silent)) {
            tracing::warn!("{}: the base station doesn't answer", self.info.name);
            self.silent = true;
        }
        r
    }

    /// A read of feature `id`, if it was found: the answer as `parse` reads it;
    /// `None` when it was refused or can't be read.
    fn read<T>(
        &mut self,
        id: u16,
        function: u8,
        params: &[u8],
        parse: impl FnOnce(&[u8]) -> Option<T>,
    ) -> Result<Option<T>, Fail> {
        if self.index(id).is_none() {
            return Ok(None);
        }
        match self.ask(id, function, params) {
            Ok(data) => {
                let v = parse(&data);
                if v.is_none() {
                    tracing::debug!(
                        "{}: {id:#06x} function {function}: unreadable answer {data:02X?}",
                        self.info.name
                    );
                }
                Ok(v)
            }
            Err(e @ (Fail::Error(_) | Fail::Refused(_))) => {
                tracing::info!("{}: {id:#06x} function {function}: {e}", self.info.name);
                Ok(None)
            }
            Err(e) => Err(e),
        }
    }

    /// Everything section 7 reads at open (step 5).
    fn read_all(&mut self) -> Result<(), Fail> {
        if let Some(v) = self.read(feature::INFO, 1, &[0x00], protocol::firmware)? {
            self.info.firmware = Some(v);
        }
        self.read_battery()?;
        self.read_settings()?;
        self.read_status()?;
        self.read_equalisers()?;
        self.read_mic()
    }

    fn read_battery(&mut self) -> Result<(), Fail> {
        self.next_battery = Some(self.clock.now() + BATTERY_EVERY);
        if let Some(b) = self.read(feature::BATTERY, 0, &[], protocol::battery)? {
            self.battery = Some(b);
        }
        Ok(())
    }

    /// The mix and the headset volume (and, once, their ranges, logged).
    fn read_status(&mut self) -> Result<(), Fail> {
        self.mix = self.read(feature::MIX, 0, &[], protocol::mix)?.or(self.mix);
        self.volume = self
            .read(feature::VOLUME, 0, &[], protocol::volume)?
            .or(self.volume);
        Ok(())
    }

    /// The settings: sidetone (and its step count, logged if it isn't seven),
    /// the noise gate and its list, the light, the tones, the sleep timer.
    fn read_settings(&mut self) -> Result<(), Fail> {
        let name = self.info.name.clone();
        if let Some(v) = self.read(feature::SIDETONE, 0, &[], protocol::sidetone)? {
            self.values[Setting::Sidetone.at()] = Some(v);
        }
        if let Some(n) = self.read(feature::SIDETONE, 2, &[], protocol::sidetone_steps)?
            && n != protocol::SIDETONE_TOP + 1
        {
            tracing::info!("{name}: sidetone reports {n} steps; Candela offers 0 to 6");
        }
        if let Some(ids) = self.read(feature::NOISE_GATE, 3, &[], protocol::gate_list)? {
            self.gate_ids = ids;
        }
        if let Some(v) = self.read(feature::NOISE_GATE, 1, &[], |d| protocol::byte(d, u8::MAX))? {
            self.values[Setting::NoiseGate.at()] = Some(v);
        }
        if let Some(v) = self.read(feature::LIGHT, 0, &[], |d| {
            protocol::byte(d, protocol::LIGHT_TOP)
        })? {
            self.values[Setting::Light.at()] = Some(v);
        }
        if let Some(v) = self.read(feature::TONES, 0, &[], |d| {
            protocol::byte(d, protocol::TONES_TOP)
        })? {
            self.values[Setting::Tones.at()] = Some(v);
        }
        if let Some(v) = self.read(feature::SLEEP, 0, &[], protocol::sleep)? {
            self.values[Setting::Sleep.at()] = Some(v);
        }
        Ok(())
    }

    /// Which curve each equaliser plays (section 4.4.9, "Which curve is
    /// active"): read 0, then per instance read 3, read 1 of slot 3 and read 5 of
    /// the built-in curves. Only the layout the description shows is read.
    fn read_equalisers(&mut self) -> Result<(), Fail> {
        let Some(fits) = self.read(feature::EQUALISER, 0, &[], |d| {
            Some(protocol::eq_description(d))
        })?
        else {
            return Ok(());
        };
        if !fits {
            tracing::info!(
                "{}: its equalisers aren't the two of ten bands the description shows: left out",
                self.info.name
            );
            return Ok(());
        }
        let mut eq = [Equaliser::default(); 2];
        for (instance, e) in (0u8..).zip(eq.iter_mut()) {
            e.active = self.read(feature::EQUALISER, 3, &[instance], |d| d.first().copied())?;
            e.slot = self.read(
                feature::EQUALISER,
                1,
                &[instance, protocol::EQ_SLOT],
                protocol::eq_slot,
            )?;
            for (curve, c) in (0u8..).zip(e.curves.iter_mut()) {
                *c = self.read(feature::EQUALISER, 5, &[instance, curve], protocol::gains)?;
            }
        }
        self.equalisers = Some(eq);
        Ok(())
    }

    /// The microphone state, on the A50 X (section 10).
    fn read_mic(&mut self) -> Result<(), Fail> {
        if self.model.a50x {
            self.mic_open = self
                .read(feature::MIXER, 2, &[], protocol::mic_open)?
                .or(self.mic_open);
        }
        Ok(())
    }

    /// Handles the events read so far (section 7, "While open").
    fn handle_events(&mut self) {
        while let Some((index, event, data)) = self.port.events.pop_front() {
            let Some(&(id, ..)) = self.features.iter().find(|f| f.1 == index) else {
                continue;
            };
            if event != 0 {
                continue;
            }
            self.event(id, &data);
        }
    }

    fn event(&mut self, id: u16, data: &[u8]) {
        let set = |slot: &mut Option<u8>, v: Option<u8>| {
            if v.is_some() {
                *slot = v;
            }
        };
        match id {
            feature::BATTERY => {
                if let Some(b) = protocol::battery(data) {
                    self.battery = Some(b);
                }
            }
            feature::VOLUME => set(&mut self.volume, protocol::volume(data)),
            feature::MIX => set(&mut self.mix, protocol::mix(data)),
            feature::SIDETONE => set(
                &mut self.values[Setting::Sidetone.at()],
                protocol::sidetone(data),
            ),
            feature::NOISE_GATE => set(
                &mut self.values[Setting::NoiseGate.at()],
                protocol::byte(data, u8::MAX),
            ),
            feature::LIGHT => set(
                &mut self.values[Setting::Light.at()],
                protocol::byte(data, protocol::LIGHT_TOP),
            ),
            feature::TONES => set(
                &mut self.values[Setting::Tones.at()],
                protocol::byte(data, protocol::TONES_TOP),
            ),
            feature::SLEEP => set(&mut self.values[Setting::Sleep.at()], protocol::sleep(data)),
            feature::EQUALISER => {
                if let (Some(eq), Some((instance, slot, gains))) =
                    (self.equalisers.as_mut(), protocol::eq_event(data))
                {
                    let e = &mut eq[usize::from(instance)];
                    e.active = Some(slot);
                    if slot == protocol::EQ_SLOT {
                        e.slot = Some(gains);
                    }
                }
            }
            feature::MIXER if self.model.a50x => {
                if let Some(open) = protocol::mic_open(data) {
                    self.mic_open = Some(open);
                }
            }
            feature::DOCK => match protocol::headset_on(data) {
                // Docked or off: the battery's dock bit tells which (section 7).
                Some(false) => {
                    self.headset_on = Some(false);
                    self.reread_battery = true;
                }
                Some(true) => {
                    if self.headset_on != Some(true) {
                        self.reread_back = true;
                    }
                    self.headset_on = Some(true);
                }
                None => {}
            },
            _ => {}
        }
    }

    /// What a failed exchange means for the device: a silent base or a failed
    /// handle fails the call, anything else is logged.
    fn settle(&mut self, r: Result<(), Fail>) -> DeviceResult<()> {
        match r {
            Ok(()) => Ok(()),
            Err(Fail::Silent) => Err(DeviceError::Timeout),
            Err(Fail::Io(e)) => Err(e),
            Err(e) => {
                tracing::warn!("{}: {e}", self.info.name);
                Ok(())
            }
        }
    }

    /// What the keepalive runs: the events, the reads they call for, a change
    /// that waited for the write gap, the battery when due.
    fn tick(&mut self) -> DeviceResult<()> {
        self.silent = false;
        let r = self.port.drain();
        self.handle_events();
        self.settle(r)?;
        if std::mem::take(&mut self.reread_back) {
            // Section 7, "Headset comes back".
            self.reread_battery = false;
            let r = self
                .read_battery()
                .and_then(|()| self.read_settings())
                .and_then(|()| self.read_status());
            self.settle(r)?;
        }
        if std::mem::take(&mut self.reread_battery)
            || self.next_battery.is_none_or(|t| self.clock.now() >= t)
        {
            let r = self.read_battery();
            self.settle(r)?;
        }
        if self.gap_passed()
            && let Some((s, raw)) = SETTINGS.into_iter().find_map(|s| Some((s, self.pending[s.at()]?)))
        {
            self.pending[s.at()] = None;
            if let Err(e) = self.write(s, raw) {
                tracing::warn!("{}: {} not changed: {e}", self.info.name, s.key());
                if matches!(e, DeviceError::Io(_) | DeviceError::Disconnected) {
                    return Err(e);
                }
            }
        }
        Ok(())
    }

    fn gap_passed(&self) -> bool {
        self.last_write
            .is_none_or(|t| self.clock.now() >= t + WRITE_GAP)
    }

    /// Writes `raw` to setting `s` (section 7, "The user changes a setting").
    /// The value already shown is written too: that is how missing sidetone is
    /// brought back (section 4.4.3).
    fn write(&mut self, s: Setting, raw: u8) -> DeviceResult<()> {
        let (function, params) = s.write(raw);
        self.last_write = Some(self.clock.now());
        self.silent = false;
        match self.ask(s.feature(), function, &params) {
            Ok(_) => {
                // The event that follows carries what the base took.
                self.values[s.at()] = Some(raw);
                Ok(())
            }
            Err(Fail::Error(code)) => Err(DeviceError::Protocol(format!(
                "the base station refused it: error {code:#04x} ({})",
                protocol::error_text(code)
            ))),
            Err(Fail::Refused(why)) => Err(DeviceError::Protocol(why)),
            Err(Fail::Silent) => Err(DeviceError::Timeout),
            Err(Fail::Io(e)) => Err(e),
        }
    }

    /// Whether setting `s` is offered: its feature was found, and for the noise
    /// gate its list was read.
    fn offered(&self, s: Setting) -> bool {
        self.index(s.feature()).is_some()
            && (s != Setting::NoiseGate || !self.gate_ids.is_empty())
    }

    /// The labels of the noise gate's ids.
    fn gate_names(&self) -> Vec<String> {
        self.gate_ids.iter().map(|id| gate_name(*id)).collect()
    }

    /// The option of `s`, its value as last read (`null` before).
    ///
    /// The defaults (what the page's reset button asks for) are Candela's own
    /// choice: no source gives factory values (question 15). They are what one A50
    /// X read at G HUB's start (the gate off, the light at 100 %, all tones, 30
    /// minutes), but for the sidetone: that user's was at the top step, 6, and a
    /// reset switches it off instead.
    fn option(&self, s: Setting) -> DeviceOption {
        let raw = self.values[s.at()];
        let option = match s {
            Setting::Sidetone => DeviceOption::number(
                s.key(),
                "Sidetone",
                "How loudly you hear your own voice in the headset, in seven steps; 0 is off. \
                 The base station keeps it and hands it to the headset when they connect. If \
                 the headset has no sidetone after you lift it from the dock (the base station \
                 was switched on while it was docked), set it again.",
                (0.0, f64::from(protocol::SIDETONE_TOP), 1.0),
                "",
                0.0,
                0.0,
            )
            .on_device(raw.map(|v| json!(v))),
            Setting::NoiseGate => {
                let names = self.gate_names();
                let names: Vec<&str> = names.iter().map(String::as_str).collect();
                let shown = raw
                    .filter(|v| self.gate_ids.contains(v))
                    .map(|v| json!(gate_name(v)));
                DeviceOption::choice(
                    s.key(),
                    "Noise gate",
                    "The microphone's noise gate: while it is closed the microphone sends \
                     silence. Off and Tournament are sure; the sources disagree on the names of \
                     the two in between (Home and Night), so they are shown by number.",
                    &names,
                    names.first().copied().unwrap_or("Off"),
                    "Off",
                )
                .on_device(shown)
            }
            Setting::Light => DeviceOption::number(
                s.key(),
                "Base light",
                "The brightness of the base station's light. The base station keeps it.",
                (0.0, f64::from(protocol::LIGHT_TOP), 1.0),
                "%",
                0.0,
                100.0,
            )
            .on_device(raw.map(|v| json!(v))),
            Setting::Tones => DeviceOption::choice(
                s.key(),
                "Headset tones",
                "The headset's prompts and beeps: none, all, or a short set.",
                &TONE_NAMES,
                TONE_NAMES[0],
                "All",
            )
            .on_device(raw.and_then(|v| TONE_NAMES.get(usize::from(v))).map(|n| json!(n))),
            Setting::Sleep => {
                let labels: Vec<String> =
                    protocol::SLEEP_MINUTES.into_iter().map(minutes).collect();
                let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
                let shown = raw
                    .filter(|m| protocol::SLEEP_MINUTES.contains(m))
                    .map(|m| json!(minutes(m)));
                DeviceOption::choice(
                    s.key(),
                    "Sleep timer",
                    "How long the headset waits, unused, before it switches itself off. The base \
                     station keeps it.",
                    &labels,
                    labels[0],
                    &minutes(30),
                )
                .on_device(shown)
            }
        };
        option.in_group(OPTION_GROUP_AUDIO)
    }

    /// The byte a checked value of `s` stands for.
    fn raw(&self, s: Setting, value: &Value) -> Option<u8> {
        match s {
            Setting::Sidetone | Setting::Light => Some(value.as_f64()?.round() as u8),
            Setting::NoiseGate => self
                .gate_ids
                .iter()
                .copied()
                .find(|id| value.as_str() == Some(gate_name(*id).as_str())),
            Setting::Tones => TONE_NAMES
                .iter()
                .position(|n| value.as_str() == Some(n))
                .map(|i| i as u8),
            Setting::Sleep => protocol::SLEEP_MINUTES
                .into_iter()
                .find(|m| value.as_str() == Some(minutes(*m).as_str())),
        }
    }

    /// The equalisers' notes: which curve each plays, read only.
    fn equaliser_notes(&self) -> Vec<String> {
        let Some(eq) = &self.equalisers else {
            return Vec::new();
        };
        [("Microphone", 0), ("Headphone", 1)]
            .into_iter()
            .filter_map(|(what, i)| {
                let name = eq[i].name(i)?;
                Some(format!(
                    "{what} equaliser: {name}. Candela only shows it; G HUB changes it."
                ))
            })
            .collect()
    }

    fn docked(&self) -> Option<bool> {
        self.battery.map(|(_, flags)| protocol::docked(flags))
    }
}

impl<I: HidIo> Device for AstroGen5<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &[]
    }

    fn capabilities(&self) -> Capabilities {
        let mut caps = Capabilities {
            output: OutputMode::EffectsOnly,
            keepalive_ms: None,
            notes: Vec::new(),
        }
        .with_keepalive(TICK)
        .with_note(NOTE_KEPT)
        .with_note(NOTE_APP);
        if self.headset_on == Some(false) && self.docked() == Some(false) {
            caps = caps.with_note(NOTE_OFF);
        }
        for note in self.equaliser_notes() {
            caps = caps.with_note(note);
        }
        caps
    }

    fn start(&mut self) -> DeviceResult<()> {
        Ok(())
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        if !colors.is_empty() {
            return Err(DeviceError::Protocol(format!(
                "frame has {} colours; this device has no lighting",
                colors.len()
            )));
        }
        self.tick()
    }

    fn keepalive(&mut self) -> DeviceResult<()> {
        self.tick()
    }

    fn resend(&self) -> Resend {
        Resend::NEVER
    }

    fn options(&self) -> Vec<DeviceOption> {
        SETTINGS
            .into_iter()
            .filter(|s| self.offered(*s))
            .map(|s| self.option(s))
            .collect()
    }

    /// Written at once, or, within 200 ms of the last write, at one of the next
    /// keepalives (section 7), one setting each. Also while the headset is away: the base keeps
    /// the value (question 8).
    fn set_option(&mut self, key: &str, value: &Value) -> DeviceResult<()> {
        let s = Setting::of(key)
            .filter(|s| self.offered(*s))
            .ok_or_else(|| DeviceError::Unsupported(format!("no option {key}")))?;
        let value = self.option(s).check(value)?;
        let raw = self
            .raw(s, &value)
            .ok_or_else(|| DeviceError::Unsupported(format!("invalid value {value} for {key}")))?;
        if !self.gap_passed() {
            self.pending[s.at()] = Some(raw);
            return Ok(());
        }
        self.pending[s.at()] = None;
        self.write(s, raw)
    }

    /// Reads the state again ("when the user opens the settings").
    fn refresh(&mut self) -> DeviceResult<()> {
        self.silent = false;
        let r = self.port.drain();
        self.handle_events();
        self.settle(r)?;
        let r = self
            .read_battery()
            .and_then(|()| self.read_settings())
            .and_then(|()| self.read_status())
            .and_then(|()| self.read_equalisers())
            .and_then(|()| self.read_mic());
        self.settle(r)
    }

    /// The percent, and the dock flag as charging (section 10, question 6).
    fn battery(&self) -> Option<Battery> {
        self.battery.map(|(percent, flags)| Battery {
            percent,
            charging: protocol::docked(flags),
        })
    }

    /// From what was last read: no I/O here.
    fn sensor_readings(&mut self) -> Vec<SensorReading> {
        let (id, hardware) = (&self.info.id, &self.info.name);
        let reading = |key: &str, label: &str, value: f64| {
            SensorReading::new(
                format!("{id}/{key}"),
                hardware.clone(),
                SensorKind::Other,
                label,
                value,
            )
        };
        let flag = |b: bool| f64::from(u8::from(b));
        let mut out = Vec::new();
        if let Some(on) = self.headset_on {
            out.push(reading("headset_on", "Headset on", flag(on)));
        }
        if let Some(docked) = self.docked() {
            out.push(reading("docked", "Headset docked", flag(docked)));
        }
        if let Some(m) = self.mix {
            // 0 to 12, 6 the middle; which end is all game isn't settled (question 5).
            out.push(reading("mix", "Game/voice mix (6 is the middle)", f64::from(m)));
        }
        if let Some(v) = self.volume {
            out.push(reading("volume", "Headset volume (0 to 21)", f64::from(v)));
        }
        if let Some(open) = self.mic_open {
            out.push(reading("mic_muted", "Microphone muted", flag(!open)));
        }
        out
    }

    fn sleep_lighting(&self) -> SleepLighting {
        SleepLighting::none("Candela drives no lighting on this device.")
    }

    /// Nothing goes out: the base station keeps its settings.
    fn stop(&mut self) -> DeviceResult<()> {
        Ok(())
    }
}

/// The model of a matched interface: only the ids of [`MODELS`], each on its own
/// entry. A device rule that opens another id "like" one of them gets nothing
/// (section 2, rule 1).
fn model_of(vid: u16, pid: u16, entry: &SupportedDevice) -> Result<&'static Model, String> {
    MODELS
        .iter()
        .find(|m| vid == VID && m.pid == pid && entry.pid == Some(pid))
        .ok_or_else(|| {
            format!(
                "{vid:04x}:{pid:04x} isn't one of the ASTRO A50 base stations Candela knows; \
                 only those are opened"
            )
        })
}

/// What [`open`] makes of a device with the real ids `vid`:`pid` that `entry`
/// matched, by its own checks before anything is opened: `None`, refused; else
/// whether settings are offered and written (`crate::rules`' table of drivers
/// with settings).
#[cfg(test)]
pub(crate) fn settings_for(vid: u16, pid: u16, entry: &SupportedDevice) -> Option<bool> {
    model_of(vid, pid, entry).ok().map(|_| true)
}

/// The report descriptor's fields, read from an open handle.
fn fields_of(dev: &hid_util::HidHandle) -> Result<Vec<Field>, String> {
    let mut desc = vec![0u8; 4096];
    let n = dev
        .get_report_descriptor(&mut desc)
        .map_err(|e| format!("reading its report descriptor: {e}"))?;
    descriptor::parse(&desc[..n.min(desc.len())])
        .map_err(|e| format!("its report descriptor: {e}"))
}

/// Opens one matched interface, after the checks of section 2: a listed id on
/// interface 8, and a report descriptor with the vendor collection as rule 1
/// wants it. Nothing is sent before.
pub fn open(api: &HidApi, info: &hidapi::DeviceInfo, entry: &'static SupportedDevice) -> Opened {
    let model = match model_of(info.vendor_id(), info.product_id(), entry) {
        Ok(m) => m,
        Err(e) => return (Err(e), Vec::new()),
    };
    if info.interface_number() != INTERFACE {
        return (
            Err(format!(
                "interface {}, not {INTERFACE}: nothing is sent to it",
                info.interface_number()
            )),
            Vec::new(),
        );
    }
    let io = match hid_util::open_device(api, info) {
        Ok(io) => io,
        Err(e) => return (Err(e), Vec::new()),
    };
    match fields_of(&io) {
        Ok(f) if protocol::collection_fits(&f) => {}
        Ok(_) => {
            return (
                Err(
                    "its interface has no vendor collection with report 0x02 of 64 bytes in and \
                     out (usage page 0xFF32, usage 0x0074): nothing is sent to it"
                        .into(),
                ),
                Vec::new(),
            );
        }
        Err(e) => return (Err(e), Vec::new()),
    }
    let device_info = DeviceInfo {
        id: hid_util::device_id(DRIVER, info),
        name: model.name.to_string(),
        vendor: VENDOR.into(),
        kind: DeviceKind::Headset,
        driver: DRIVER.into(),
        location: info.path().to_string_lossy().into_owned(),
        serial: info
            .serial_number()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from),
        firmware: None,
        product: None,
    };
    let port = Port::new(io, Gate::new(model.a50x));
    match AstroGen5::connect(port, model, device_info, Clock::default()) {
        Ok(d) => (Ok(Box::new(d)), Vec::new()),
        Err(e) => (Err(e), Vec::new()),
    }
}
