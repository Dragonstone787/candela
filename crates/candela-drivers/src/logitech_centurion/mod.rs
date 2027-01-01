//! Logitech G and ASTRO headsets that speak Logitech's newer "Centurion"
//! protocol through a LIGHTSPEED receiver, a wireless transmitter or a USB
//! cable: the PRO X 2 LIGHTSPEED, G522, G325 and PRO X3 LIGHTSPEED and the ASTRO
//! A20 X.
//!
//! Written from `docs/protocols/logitech-centurion.md` alone (Candela's clean-room
//! process: the description's reader read HeadsetControl, Solaar and USB captures
//! of Logitech's app; this driver's author read none of them). Section numbers in
//! comments are the description's.
//!
//! # Protocol
//!
//! One collection (usage page 0xFFA0, usage 0x0001) with 64-byte reports: 0x51 on
//! the PRO X 2 (variant A), 0x50 and the address 0x23 on the later models
//! (variant B). A message longer than 60 bytes goes out in pieces ([`frame`]).
//! The receiver reaches its headset through its bridge feature: a request to the
//! headset is a request to the bridge carrying the inner message, and the
//! headset's answers and events come back as events of the bridge ([`port`]).
//! Features are found by root lookups, never by fixed indexes.
//!
//! Before anything is sent, the product id must be one of [`MODELS`] and the
//! interface's report descriptor must show the Centurion collection with the
//! model's report and nothing of HID++ ([`crate::logitech_interface`]); the HID++
//! driver leaves such an interface alone in turn. Device rules don't open other
//! ids with this driver (section 2, rule 1).
//!
//! # What Candela does
//!
//! - Battery and charging, and whether the headset is on: it can be off while the
//!   receiver stays plugged in. Then nothing goes to it (not even a poll, section
//!   7) until the receiver's connection event says it is back.
//! - The settings the headset keeps (`on_device`, [`settings`]): sidetone, auto
//!   sleep, the mute light, voice prompts and battery protection, written only
//!   when the user changes them.
//! - The PRO X 2's equaliser ([`equaliser`]): a plain option, written to the
//!   headset's working slot, which it forgets when it is switched off, so it is
//!   sent again whenever it comes back.
//! - The G522's eight LEDs, live in host mode ([`lighting`]), handed back when
//!   Candela stops.
//! - The microphone's mute state as a sensor (G522, G325).
//!
//! Left out: the G522 and G325 equaliser (it is stored on the headset; the lead's
//! decision for this version), microphone gain and noise reduction (no confirmed
//! write), the A20 X's auto sleep and the G325's auto sleep version 2 (untested),
//! the ids section 2 says not to open, and everything section 11 forbids: the
//! gate ([`gate`]) lets out only the requests of section 6 this driver uses.
//!
//! # Every device is experimental
//!
//! None was tried on real hardware.

mod equaliser;
mod frame;
mod gate;
mod lighting;
mod port;
mod protocol;
mod settings;
#[cfg(test)]
mod tests;

use crate::hid_util::{self, HidIo};
use crate::logitech_interface;
use crate::{Opened, SupportedDevice};
use candela_core::device::Battery;
use candela_core::sensor::{SensorKind, SensorReading};
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceOption, DeviceResult,
    OutputMode, Rgb, ZoneInfo,
};
use equaliser::{Equaliser, Found};
use frame::Variant;
use gate::Gate;
use hidapi::HidApi;
use lighting::Lighting;
use port::{Clock, Event, Fail, Port};
use protocol::{ABSENT, feature};
use settings::Settings;
use std::time::{Duration, Instant};

/// Driver name used in [`SupportedDevice::driver`].
pub const DRIVER: &str = "logitech_centurion";

pub(crate) const VENDOR_ID: u16 = 0x046D;
/// The Centurion collection (section 2).
const USAGE_PAGE: u16 = 0xFFA0;
const USAGE: u16 = 0x0001;

/// How often the service calls in while no frames go out: events are read, and
/// settings the user changed are written (the half-second wait included).
const TICK: Duration = Duration::from_secs(1);
/// The battery is read again this often while the headset is on (section 10);
/// its events keep it current in between.
const BATTERY_EVERY: Duration = Duration::from_secs(300);

/// What `set_option` says while the headset is off or out of range: the change is
/// kept and sent when it is back.
const AWAY: &str = "The headset is off or out of range: Candela sends this when it is back";
/// What it says while Candela is paused: the change is kept for the next start.
const PAUSED: &str =
    "Candela doesn't drive this headset now (paused): it sends this when it drives it again";

/// How a model reaches its headset (section 2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Link {
    /// Through the bridge of a receiver or transmitter.
    Bridged,
    /// Directly: the A20 X on its USB cable.
    Direct,
}

/// One product id this driver opens (section 2).
#[derive(Debug)]
struct Model {
    pid: u16,
    name: &'static str,
    variant: Variant,
    interface: i32,
    link: Link,
    /// The headset's features this driver looks up, in the order of section 7
    /// ("Headset comes back", step 1), and nothing else: settings a model isn't
    /// known to have aren't looked for.
    features: &'static [u16],
    /// Untested beyond its feature table: said in its notes.
    untested: Option<&'static str>,
}

use feature::{BATTERY, EQUALISER, INFO, LIGHTING, MUTE, PROMPTS, PROTECTION, SIDETONE, SLEEP};

/// The models of section 2. The G522/G325 equaliser (0x020D) is never looked up:
/// left out in this version (the lead's decision). The A20 X's auto sleep is
/// listed but untested (question 8), and the PRO X3 has no sidetone feature.
const MODELS: &[Model] = &[
    Model {
        pid: 0x0AF7,
        name: "PRO X 2 LIGHTSPEED",
        variant: Variant::A,
        interface: 3,
        link: Link::Bridged,
        features: &[BATTERY, INFO, SIDETONE, SLEEP, EQUALISER],
        untested: None,
    },
    Model {
        pid: 0x0B18,
        name: "G522 LIGHTSPEED",
        variant: Variant::B,
        interface: 3,
        link: Link::Bridged,
        features: &[
            BATTERY, INFO, SIDETONE, SLEEP, MUTE, PROMPTS, PROTECTION, LIGHTING,
        ],
        untested: None,
    },
    Model {
        pid: 0x0B21,
        name: "G325 LIGHTSPEED",
        variant: Variant::B,
        interface: 3,
        link: Link::Bridged,
        features: &[BATTERY, INFO, SIDETONE, SLEEP, MUTE, PROMPTS, PROTECTION],
        // Question 14 of the description.
        untested: Some(
            "its settings are offered as on the G522, by feature version, but only its \
             battery was ever read on a G325",
        ),
    },
    Model {
        pid: 0x0B45,
        name: "PRO X3 LIGHTSPEED",
        variant: Variant::B,
        interface: 3,
        link: Link::Bridged,
        features: &[BATTERY, INFO, SLEEP],
        untested: Some(
            "only its battery and auto sleep are known; whether it then really sleeps wasn't \
             checked",
        ),
    },
    Model {
        pid: 0x0B35,
        name: "ASTRO A20 X",
        variant: Variant::B,
        interface: 5,
        link: Link::Bridged,
        features: &[BATTERY, INFO],
        untested: None,
    },
    Model {
        pid: 0x0B2E,
        name: "ASTRO A20 X (USB cable)",
        variant: Variant::B,
        interface: 3,
        link: Link::Direct,
        features: &[BATTERY, INFO],
        untested: None,
    },
];

/// Ids of the family that are never opened (section 2), and why. No device rule may
/// take them either ([`crate::rules::NEVER_OPEN`]).
pub(crate) const NEVER: &[(u16, &str)] = &[
    (0x0B19, "the G522 on its own cable: how it answers there isn't known"),
    (0x0B34, "probably an A20 X, which nobody has confirmed"),
    (0x0B39, "the G321, which nobody confirmed"),
    (0x0AFB, "a Logitech device nobody has named yet"),
    (0x0AFC, "the Yeti GX microphone (section 16)"),
    (0x0B1C, "the ASTRO A50 of the 5th generation, which speaks another protocol"),
];

const fn entry(pid: u16, name: &'static str, interface: i32) -> SupportedDevice {
    SupportedDevice {
        driver: DRIVER,
        vendor: "Logitech",
        name,
        vid: VENDOR_ID,
        pid: Some(pid),
        interface: Some(interface),
        usage_page: Some(USAGE_PAGE),
        usage: Some(USAGE),
        collection: None,
        experimental: true,
    }
}

/// Devices handled by this driver, all experimental: [`MODELS`] as detection
/// matches them.
pub const SUPPORTED: &[SupportedDevice] = &[
    entry(0x0AF7, "PRO X 2 LIGHTSPEED", 3),
    entry(0x0B18, "G522 LIGHTSPEED", 3),
    entry(0x0B21, "G325 LIGHTSPEED", 3),
    entry(0x0B45, "PRO X3 LIGHTSPEED", 3),
    entry(0x0B35, "ASTRO A20 X", 5),
    entry(0x0B2E, "ASTRO A20 X (USB cable)", 3),
];

/// The battery's three bytes: level, the level Logitech's app shows, state
/// (section 4.4). Charging is state 1 or 2.
fn battery(data: &[u8]) -> Option<Battery> {
    match *data {
        [level, _, state, ..] if level <= 100 => Some(Battery {
            percent: level,
            charging: matches!(state, 1 | 2),
        }),
        _ => None,
    }
}

/// Firmware from device information function 1: bytes 2 and 3 as major.minor,
/// the minor in decimal with at least two digits (8.137, 0.02).
fn firmware(data: &[u8]) -> Option<String> {
    let (major, minor) = (data.get(2)?, data.get(3)?);
    Some(format!("{major}.{minor:02}"))
}

/// A Centurion headset with its receiver, transmitter or cable.
struct Centurion<I: HidIo> {
    port: Port<I>,
    model: &'static Model,
    info: DeviceInfo,
    zones: Vec<ZoneInfo>,
    started: bool,
    /// The headset is on and connected; always on the cable.
    here: bool,
    /// The headset's features found when it last came back: id, index, version.
    features: Vec<(u16, u8, u8)>,
    battery: Option<Battery>,
    next_battery: Option<Instant>,
    muted: Option<bool>,
    settings: Settings,
    equaliser: Option<Equaliser>,
    lighting: Option<Lighting>,
    open_notes: Vec<String>,
}

impl<I: HidIo> Centurion<I> {
    /// The open of section 7: the bridge's lookup, its status, and the headset if
    /// it is on. Nothing else goes out when the first request gets no answer.
    fn open(io: I, model: &'static Model, info: DeviceInfo, clock: Clock) -> Result<Self, String> {
        let bridged = model.link == Link::Bridged;
        let gate = Gate::new(model.variant, bridged, model.features);
        let mut port = Port::new(io, model.variant, gate, clock);
        port.drain();
        let bridge = port.direct(0, 0, &feature::BRIDGE.to_be_bytes());
        match (bridged, bridge) {
            (true, Ok(d)) if d.first().is_some_and(|i| *i != 0) => {}
            (false, Err(Fail::Error(ABSENT))) => {}
            (false, Ok(d)) if d.first() == Some(&0) => {}
            (_, Err(Fail::Timeout)) => {
                return Err("no answer to its first request: nothing more is sent".into());
            }
            (_, Err(Fail::Io(e))) => return Err(e.to_string()),
            (true, _) => return Err("its receiver reports no bridge to a headset".into()),
            (false, _) => {
                return Err(
                    "the cable reports a bridge, which the description doesn't show on it: \
                     nothing more is sent"
                        .into(),
                );
            }
        }
        let lighting = model.features.contains(&LIGHTING);
        let mut d = Self {
            port,
            model,
            info,
            zones: if lighting {
                lighting::zones()
            } else {
                Vec::new()
            },
            started: false,
            here: !bridged,
            features: Vec::new(),
            battery: None,
            next_battery: None,
            muted: None,
            settings: Settings::default(),
            equaliser: model.features.contains(&EQUALISER).then(Equaliser::new),
            lighting: lighting.then(Lighting::new),
            open_notes: Vec::new(),
        };
        let r = if bridged {
            match d.port.status() {
                Ok(0) => Ok(()),
                Ok(_) => d.came_back(),
                Err(e) => Err(e),
            }
        } else {
            d.came_back()
        };
        match r {
            Ok(()) | Err(Fail::Away) => {}
            Err(Fail::Io(e)) => return Err(e.to_string()),
            Err(Fail::Timeout) => return Err("its receiver stopped answering".into()),
            Err(e) => tracing::warn!("{}: reading the headset: {e}", d.info.name),
        }
        if !d.here {
            d.went_away();
            d.open_notes.push(format!(
                "{}: the headset is off or out of range; its battery and settings show when it \
                 is switched on.",
                d.info.name
            ));
        }
        Ok(d)
    }

    /// The headset's feature `id`, if it reported one: index and version.
    fn find(&self, id: u16) -> Option<(u8, u8)> {
        self.features.iter().find(|f| f.0 == id).map(|f| (f.1, f.2))
    }

    /// "Headset comes back" (section 7): its features looked up again, its
    /// information, battery and settings read, the equaliser the user chose sent
    /// and the lighting taken again while Candela drives it.
    fn came_back(&mut self) -> Result<(), Fail> {
        if !self.here {
            tracing::info!("{}: the headset is back", self.info.name);
        }
        self.here = true;
        self.port.gate.forget_headset();
        self.features.clear();
        if let Some(e) = self.equaliser.as_mut() {
            e.away();
        }
        if let Some(l) = self.lighting.as_mut() {
            l.away();
        }
        for &id in self.model.features {
            match self.port.headset(0, 0, &id.to_be_bytes()) {
                Ok(d) => {
                    if let [index, _, version, ..] = d[..]
                        && index != 0
                    {
                        self.features.push((id, index, version));
                    }
                }
                // Error 0x05: not there.
                Err(Fail::Error(_) | Fail::Odd(_)) => {}
                Err(e) => return Err(e),
            }
        }
        self.read_info()?;
        self.read_battery()?;
        let features = self.features.clone();
        let found = |id: u16| features.iter().find(|f| f.0 == id).map(|f| (f.1, f.2));
        self.settings
            .read_all(&mut self.port, found, &self.info.name)?;
        self.read_mute()?;
        self.check_equaliser()?;
        let lighting = match self.find(LIGHTING) {
            Some((index, 1)) => Some(index),
            _ => None,
        };
        if let Some(l) = self.lighting.as_mut() {
            l.index = lighting;
        }
        if self.started {
            self.send_equaliser()?;
            self.take_lighting()?;
        }
        Ok(())
    }

    /// "Headset goes away" (section 7): its battery, settings and mute state are
    /// unknown, and nothing goes to it until the connection event.
    fn went_away(&mut self) {
        if self.here {
            tracing::info!("{}: the headset is off or out of range", self.info.name);
        }
        self.here = false;
        self.battery = None;
        self.next_battery = None;
        self.muted = None;
        self.settings.away();
        if let Some(e) = self.equaliser.as_mut() {
            e.away();
        }
        if let Some(l) = self.lighting.as_mut() {
            l.away();
        }
        self.port.gate.forget_headset();
    }

    /// The model byte (logged, section 2 rule 6) and the firmware, on the two
    /// versions section 4.5 describes (others: question 17).
    fn read_info(&mut self) -> Result<(), Fail> {
        let Some((index, 5 | 6)) = self.find(INFO) else {
            return Ok(());
        };
        match self.port.headset(index, 0, &[]) {
            Ok(d) => tracing::info!(
                "{}: headset model byte {:02X?}, product {:02X?}",
                self.info.name,
                d.first(),
                d.get(2..4)
            ),
            Err(Fail::Error(_)) => {}
            Err(e) => return Err(e),
        }
        match self.port.headset(index, 1, &[]) {
            Ok(d) => self.info.firmware = firmware(&d),
            Err(Fail::Error(_)) => {}
            Err(e) => return Err(e),
        }
        Ok(())
    }

    fn read_battery(&mut self) -> Result<(), Fail> {
        let Some((index, 2 | 3)) = self.find(BATTERY) else {
            return Ok(());
        };
        self.next_battery = Some(self.port.clock.now() + BATTERY_EVERY);
        match self.port.headset(index, 0, &[]) {
            Ok(d) => {
                // Its events read meanwhile are older than this answer.
                self.port.drop_events(index, 0);
                self.battery = battery(&d);
            }
            Err(Fail::Error(code)) => {
                tracing::debug!("{}: battery: error {code:#04x}", self.info.name);
            }
            Err(e) => return Err(e),
        }
        Ok(())
    }

    /// The microphone's mute state, for the sensor.
    fn read_mute(&mut self) -> Result<(), Fail> {
        let Some((index, 2)) = self.find(MUTE) else {
            return Ok(());
        };
        match self.port.headset(index, 0, &[]) {
            Ok(d) => self.muted = d.first().filter(|m| **m <= 1).map(|m| *m == 1),
            Err(Fail::Error(_)) => {}
            Err(e) => return Err(e),
        }
        Ok(())
    }

    /// Whether the headset has the equaliser this driver writes (version 1 with
    /// the limits of section 4.11), and the curve it plays now.
    fn check_equaliser(&mut self) -> Result<(), Fail> {
        let Some(eq) = self.equaliser.as_mut() else {
            return Ok(());
        };
        eq.found = Found::No;
        let Some((index, 1)) = self
            .features
            .iter()
            .find(|f| f.0 == EQUALISER)
            .map(|f| (f.1, f.2))
        else {
            return Ok(());
        };
        match self.port.headset(index, 0, &[]) {
            Ok(d) if d.get(2..5) == Some(&equaliser::INFO[..]) => eq.found = Found::Yes { index },
            Ok(d) => {
                tracing::info!(
                    "{}: its equaliser reports {d:02X?}, not the five bands of -12 to +12 dB \
                     Candela writes: left out",
                    self.info.name
                );
                return Ok(());
            }
            Err(Fail::Error(_)) => return Ok(()),
            Err(e) => return Err(e),
        }
        match self.port.headset(index, 1, &[equaliser::WORKING_SLOT]) {
            Ok(d) => eq.read = equaliser::read_gains(&d),
            Err(Fail::Error(_)) => {}
            Err(e) => return Err(e),
        }
        Ok(())
    }

    /// Sends the equaliser the user chose, if it isn't on the headset yet: only
    /// while Candela drives it, at most every 200 ms.
    fn send_equaliser(&mut self) -> Result<(), Fail> {
        let Some(eq) = self.equaliser.as_mut() else {
            return Ok(());
        };
        let (Found::Yes { index }, Some(gains), true, true) =
            (eq.found, eq.due(), self.here, self.started)
        else {
            return Ok(());
        };
        let now = self.port.clock.now();
        if eq
            .last_write
            .is_some_and(|t| now < t + equaliser::WRITE_GAP)
        {
            return Ok(());
        }
        eq.last_write = Some(now);
        match self.port.headset(index, 2, &equaliser::slot_write(gains)) {
            Ok(_) => eq.sent = Some(gains),
            Err(Fail::Error(code)) => {
                tracing::warn!(
                    "{}: the headset refused its equaliser with error {code:#04x}",
                    self.info.name
                );
                // Not again until the user changes it or the headset comes back.
                eq.sent = Some(gains);
            }
            Err(e) => return Err(e),
        }
        Ok(())
    }

    /// Takes the G522's lighting and shows the last frame.
    fn take_lighting(&mut self) -> Result<(), Fail> {
        let Some(l) = self.lighting.as_mut() else {
            return Ok(());
        };
        l.take(&mut self.port, &self.info.name)?;
        l.send(&mut self.port)
    }

    /// What a failed exchange means for the device: an away headset is marked so,
    /// an unplugged or silent receiver fails the device, anything else is logged.
    fn settle(&mut self, r: Result<(), Fail>) -> DeviceResult<()> {
        match r {
            Ok(()) => Ok(()),
            Err(Fail::Away) => {
                self.went_away();
                Ok(())
            }
            Err(Fail::Io(e)) => Err(e),
            Err(Fail::Timeout) => Err(DeviceError::Timeout),
            Err(e) => {
                tracing::warn!("{}: {e}", self.info.name);
                Ok(())
            }
        }
    }

    /// Handles what the device said on its own (section 7, "Changes made on the
    /// headset").
    fn handle_events(&mut self) -> DeviceResult<()> {
        while let Some(e) = self.port.next_event() {
            let r = match e {
                Event::Connection(true) => self.came_back(),
                Event::Connection(false) => {
                    self.went_away();
                    Ok(())
                }
                Event::Feature {
                    index,
                    function,
                    data,
                } if self.here => self.feature_event(index, function, &data),
                Event::Feature { .. } => Ok(()),
            };
            self.settle(r)?;
        }
        Ok(())
    }

    fn feature_event(&mut self, index: u8, function: u8, data: &[u8]) -> Result<(), Fail> {
        let Some(&(id, _, version)) = self.features.iter().find(|f| f.1 == index) else {
            return Ok(());
        };
        match (id, version, function) {
            (BATTERY, 2 | 3, 0) => self.battery = battery(data),
            (MUTE, 2, 0) => self.muted = data.first().filter(|m| **m <= 1).map(|m| *m == 1),
            _ => {
                if self.settings.event(index, function, data) {
                    self.settings.reread_sidetone(&mut self.port)?;
                }
            }
        }
        Ok(())
    }

    /// Reads what came in, then writes what waits: the settings the user changed,
    /// the equaliser, and the battery now and then.
    fn tick(&mut self) -> DeviceResult<()> {
        self.port.poll().map_err(DeviceError::from)?;
        self.handle_events()?;
        if !self.here || !self.started {
            return Ok(());
        }
        let now = self.port.clock.now();
        let r = self.settings.flush(&mut self.port, now, &self.info.name);
        self.settle(r)?;
        let r = self.send_equaliser();
        self.settle(r)?;
        if self.here && self.next_battery.is_some_and(|t| now >= t) {
            let r = self.read_battery();
            self.settle(r)?;
        }
        Ok(())
    }

    /// Notes for the device's page.
    fn notes(&self) -> Vec<String> {
        let name = &self.info.name;
        let mut notes = Vec::new();
        if !self.here {
            notes.push(format!(
                "{name} is off or out of range: its battery and settings come back when it is \
                 switched on."
            ));
        }
        if let Some(why) = self.model.untested {
            notes.push(format!("{name}: {why}."));
        }
        if let Some(n) = self.equaliser.as_ref().and_then(|e| e.note(name)) {
            notes.push(n);
        }
        if self.lighting.as_ref().is_some_and(|l| l.index.is_none()) && self.here {
            notes.push(format!(
                "{name}: its lighting doesn't answer as the description shows, so Candela leaves \
                 it to the headset."
            ));
        }
        notes
    }
}

impl<I: HidIo> Device for Centurion<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn capabilities(&self) -> Capabilities {
        let mut caps = if self.lighting.is_some() {
            Capabilities::live(lighting::FPS).with_note(
                "Colours go to the headset's working memory only (host mode): nothing is saved \
                 on it, and its own effect comes back when Candela stops or the headset is \
                 switched off.",
            )
        } else {
            Capabilities {
                output: OutputMode::EffectsOnly,
                keepalive_ms: None,
                notes: Vec::new(),
            }
            .with_note(
                "Candela reads its battery and changes its settings. It has no lighting Candela \
                 drives.",
            )
        };
        caps = caps.with_keepalive(TICK);
        for note in self.notes() {
            caps = caps.with_note(note);
        }
        caps
    }

    fn start(&mut self) -> DeviceResult<()> {
        self.started = true;
        // What came while paused, then where the headset is now: events can be
        // lost while nobody reads them.
        self.port.poll().map_err(DeviceError::from)?;
        self.handle_events()?;
        if self.model.link == Link::Bridged {
            let r = match self.port.status() {
                Ok(0) => Err(Fail::Away),
                Ok(_) if !self.here => self.came_back(),
                Ok(_) => Ok(()),
                Err(e) => Err(e),
            };
            self.settle(r)?;
        }
        if self.here {
            let r = self.send_equaliser().and_then(|()| self.take_lighting());
            self.settle(r)?;
        }
        Ok(())
    }

    /// Keeps the frame, also while the headset is away (it is shown when the
    /// headset is back), and shows it while Candela has the lighting.
    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        self.tick()?;
        let Some(l) = self.lighting.as_mut() else {
            return Ok(());
        };
        l.keep(colors);
        if !self.here {
            return Ok(());
        }
        let r = l.send(&mut self.port);
        self.settle(r)
    }

    fn keepalive(&mut self) -> DeviceResult<()> {
        self.tick()
    }

    fn forget_shown(&mut self) {
        if let Some(l) = self.lighting.as_mut() {
            l.forget_shown();
        }
    }

    /// Reads the battery and the settings again ("when the user opens the
    /// settings", section 10). Nothing is asked while the headset is away.
    fn refresh(&mut self) -> DeviceResult<()> {
        self.port.poll().map_err(DeviceError::from)?;
        self.handle_events()?;
        if !self.here {
            return Ok(());
        }
        let features = self.features.clone();
        let found = |id: u16| features.iter().find(|f| f.0 == id).map(|f| (f.1, f.2));
        let r = self
            .read_battery()
            .and_then(|()| {
                self.settings
                    .read_all(&mut self.port, found, &self.info.name)
            })
            .and_then(|()| self.read_mute());
        self.settle(r)
    }

    fn options(&self) -> Vec<DeviceOption> {
        let mut v = self.settings.options(self.here);
        if let Some(e) = &self.equaliser {
            v.extend(e.options());
        }
        v
    }

    /// A setting the headset keeps is written half a second after the user's last
    /// change, while Candela drives the headset; the equaliser goes out at once
    /// (or at the next start). While the headset is away, or Candela is paused,
    /// the change waits for it and the user is told so.
    ///
    /// The description says to refuse a change while the headset is off and never
    /// queue it (section 7); the lead's rule for every brand keeps it for the
    /// reconnect instead, and this follows the lead.
    fn set_option(&mut self, key: &str, value: &serde_json::Value) -> DeviceResult<()> {
        let no = || DeviceError::Unsupported(format!("no option {key}"));
        if let Some(e) = self.equaliser.as_mut()
            && e.owns(key)
        {
            if e.found == Found::No {
                return Err(no());
            }
            e.set(key, value)?;
            if !self.here {
                return Err(DeviceError::Unsupported(AWAY.into()));
            }
            let r = self.send_equaliser();
            return self.settle(r);
        }
        if !self.settings.owns(key) {
            return Err(no());
        }
        let now = self.port.clock.now();
        self.settings.want(key, value, now)?;
        if !self.here {
            Err(DeviceError::Unsupported(AWAY.into()))
        } else if !self.started {
            Err(DeviceError::Unsupported(PAUSED.into()))
        } else {
            Ok(())
        }
    }

    fn battery(&self) -> Option<Battery> {
        self.battery.filter(|_| self.here)
    }

    /// The microphone's mute state (section 10), while the headset is here.
    fn sensor_readings(&mut self) -> Vec<SensorReading> {
        let Some(muted) = self.muted.filter(|_| self.here) else {
            return Vec::new();
        };
        vec![SensorReading::new(
            format!("{}/mic_muted", self.info.id),
            self.info.name.clone(),
            SensorKind::Other,
            "Microphone muted",
            if muted { 1.0 } else { 0.0 },
        )]
    }

    /// Gives the G522's lighting back: its own effect comes back.
    fn stop(&mut self) -> DeviceResult<()> {
        self.started = false;
        if !self.here {
            return Ok(());
        }
        let Some(l) = self.lighting.as_mut() else {
            return Ok(());
        };
        match l.give_back(&mut self.port) {
            Ok(()) | Err(Fail::Away) => Ok(()),
            // Unplugged: nothing to give back.
            Err(Fail::Io(DeviceError::Disconnected)) => Ok(()),
            Err(Fail::Io(e)) => Err(e),
            Err(e) => {
                tracing::debug!("{}: giving the lighting back: {e}", self.info.name);
                Ok(())
            }
        }
    }
}

impl<I: HidIo> Drop for Centurion<I> {
    fn drop(&mut self) {
        if self.started {
            let _ = self.stop();
        }
    }
}

/// The model of a matched interface: only the ids of [`MODELS`], each on its own
/// entry. A device rule that opens another id "like" one of them gets nothing
/// (section 2, rule 1).
fn model_of(vid: u16, pid: u16, entry: &SupportedDevice) -> Result<&'static Model, String> {
    MODELS
        .iter()
        .find(|m| vid == VENDOR_ID && m.pid == pid && entry.pid == Some(pid))
        .filter(|m| !NEVER.iter().any(|&(p, _)| p == m.pid))
        .ok_or_else(|| {
            format!(
                "{vid:04x}:{pid:04x} isn't one of the Centurion headsets Candela knows; only those \
                 are opened"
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

/// Opens one matched interface, after the checks of section 2: a listed id on
/// its interface, and a report descriptor with the Centurion collection and
/// nothing of HID++. Nothing is sent before.
pub fn open(api: &HidApi, info: &hidapi::DeviceInfo, entry: &'static SupportedDevice) -> Opened {
    let model = match model_of(info.vendor_id(), info.product_id(), entry) {
        Ok(m) => m,
        Err(e) => return (Err(e), Vec::new()),
    };
    if info.interface_number() != model.interface {
        return (
            Err(format!(
                "interface {}, not {}: nothing is sent to it",
                info.interface_number(),
                model.interface
            )),
            Vec::new(),
        );
    }
    let handle = match hid_util::open_device(api, info) {
        Ok(h) => h,
        Err(e) => return (Err(e), Vec::new()),
    };
    if let Err(e) = logitech_interface::examine(api, info, &handle)
        .and_then(|i| logitech_interface::centurion_headset(&i, model.variant.report_id()))
    {
        return (Err(e), Vec::new());
    }
    let device_info = DeviceInfo {
        id: hid_util::device_id(DRIVER, info),
        name: model.name.to_string(),
        vendor: "Logitech".into(),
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
    match Centurion::open(handle, model, device_info, Clock::default()) {
        Ok(d) => {
            let notes = d.open_notes.clone();
            (Ok(Box::new(d)), notes)
        }
        Err(e) => (Err(e), Vec::new()),
    }
}
