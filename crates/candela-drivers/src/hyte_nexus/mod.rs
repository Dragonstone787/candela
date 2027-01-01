//! HYTE's Nexus hubs on their USB serial port: the Nexus Portal NP50 (three Nexus
//! Link ports and a 4-pin fan header) and the THICC Q60 cooler (two ports, the pump,
//! the display's surround and the logo): live colours, fan and pump duties, speeds
//! and temperatures. The THICC Q80 is named when it is found and not opened
//! ([`not_driven`]).
//!
//! **Experimental.** Nobody has run it on a device yet.
//!
//! # Clean room
//!
//! Built from Candela's protocol description, `docs/protocols/hyte-nexus.md`, and
//! Candela's own code only. Section numbers in comments are that description's;
//! "question N" is one of its open questions (section 14).
//!
//! # What it sends
//!
//! Raw messages without framing or checksum, each whole in one write, and each
//! checked against one allow-list right before it goes out ([`wire::allowed`],
//! section 6): the status request, which is also the keepalive; the ports' device
//! lists; the firmware version; the second pump's speed; software mode and the
//! 4-pin or pump duty; the port duties; colour frames; and the coolers' lighting
//! switch. Nothing that is stored on the device, no firmware message and no pump
//! value below 31 can be sent (section 11). The Smart Hub, MiniHub, CNVS, Keeb TKL,
//! Y70 panels and the bootloader share HYTE's vendor id and are never opened.
//! Neither is the THICC Q80: one small project alone knows it, tried on no cooler,
//! and the maker has no notes on it (question 26). Nothing goes to it.
//!
//! # Fans and pump
//!
//! Software control is one switch for the whole hub, and nobody knows what a fan
//! does in it without a duty (question 7). So Candela takes the cooling only once
//! every fan (and the pump) has a mode in Candela; until then the hub runs them
//! itself, and the device's page says what is missing ([`Nexus::uncovered`]). A
//! 4-pin header where no fan was ever seen isn't asked for: it runs at full speed
//! meanwhile. A fan that turns up on a port without a mode hands the cooling back.
//!
//! - A port's duty goes to all 18 slots of its message: the hub ignores the empty
//!   ones, and a fan plugged in just now doesn't stand still. A device of a type this
//!   driver doesn't know may be a fan, so its port needs a mode too.
//! - Fans never get less than 20 %, the pump never less than 50 % (value 35;
//!   31 is the lowest that runs it, section 8.2).
//! - While turbo is off on a cooler, HYTE's app's quieter limits hold (pump value
//!   55, fans 70 %), except for 100 %: full speed is always full speed.
//! - A duty that didn't go out is sent again before the next status request, so a
//!   hub that doesn't get its duties isn't kept in software mode either.
//! - Every duty goes out again every 3 s, and each status that shows another mode
//!   than Candela's starts the takeover again.
//!
//! # Handing back, and what happens in a crash
//!
//! The hub gives up software control 5 s after the last status request, whatever
//! the reason (section 7.7): when Candela stops, hangs, crashes, or the PC sleeps
//! or loses power, fans and pump go back to the mode stored on the hub by
//! themselves. The pump can't stay slow.
//!
//! Handing the fans back while the lighting goes on uses the same way: Candela says
//! nothing for a little over 5 s ([`QUIET`]) and then goes on with the lighting,
//! which shows the hub's own for those seconds. The description's other way,
//! motherboard mode (section 7.5), is not used: it isn't the mode the user stored,
//! nobody knows what it does without a motherboard's fan signal (question 11), and
//! on the coolers it carries a pump value of 0. Should a hub still be in software
//! mode after that silence, everything on it runs at full speed and the device's
//! page says so (question 21).
//!
//! The same silence comes first when a hub is found in software mode: another
//! program, or a Candela that crashed a moment ago, set duties that the status
//! requests would otherwise keep alive.
//!
//! # Lighting
//!
//! HYTE's app's way (section 4.6, way A): one frame for each of four channels, on
//! every device, up to 30 times a second when something changed and more than once a
//! second otherwise. The LEDs are the devices the hub lists on its ports, so nothing
//! has to be set up; a strip plugged in or out reopens the device. Which end of a
//! strip comes first (question 12) and the order on the NP50's logo aren't known.

mod wire;

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use candela_core::sleep::NOTE_FALLS_BACK;
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceResult, FanChannel,
    FanReading, FanSet, Resend, Rgb, SensorKind, SensorReading, SleepLighting, ZoneInfo,
    ZoneLayout,
};

use crate::SupportedDevice;
use crate::serial_port::{self, SerialIo, UsbPort};
use wire::{Model, PortReply, Slot, Status};

pub const DRIVER: &str = "hyte_nexus";
const VENDOR: &str = "HYTE";
const VID: u16 = 0x3402;

const fn entry(model: Model, name: &'static str) -> SupportedDevice {
    SupportedDevice {
        driver: DRIVER,
        vendor: VENDOR,
        name,
        vid: VID,
        pid: Some(model.pid()),
        interface: Some(0),
        usage_page: None,
        usage: None,
        collection: None,
        experimental: true,
    }
}

/// Section 2.1. No other id of HYTE's is this protocol (section 2.3).
pub const SUPPORTED: &[SupportedDevice] = &[
    entry(Model::Np50, "Nexus Portal NP50"),
    entry(Model::Q60, "THICC Q60"),
    entry(Model::Q80, "THICC Q80"),
];

/// While turbo is off on a cooler, HYTE's limits apply to what Candela sends.
pub(crate) const NOTE_TURBO_OFF: &str = "Turbo is off on the cooler: its fans stay at 70 % or less, except at 100 %.";
const STATUS_WAIT: Duration = Duration::from_millis(250);
const PORT_WAIT: Duration = Duration::from_millis(400);
const FIRMWARE_WAIT: Duration = Duration::from_millis(300);
/// A reply comes in one piece: once some of it is there, the rest follows at once.
const REST_WAIT: Duration = Duration::from_millis(40);

/// How often the status is asked for: the hub wants it every 2 s and gives up after
/// 5 (section 8.1). The service calls at least every 0.9 s (see `capabilities`).
const POLL: Duration = Duration::from_millis(1000);
const RETRY: Duration = Duration::from_millis(400);
/// Status requests in a row without an answer before the device is opened afresh.
const MISSES: u32 = 5;
/// Writes in a row that failed before the device is opened afresh (section 8.1).
const WRITE_FAILURES: u32 = 5;
/// Section 7.3: the duties go out again this often.
const DUTIES_AGAIN: Duration = Duration::from_secs(3);
/// A still picture goes out again this often: at least once a second (7.3).
const FRAME_AGAIN: Duration = Duration::from_millis(600);
/// Longer than the 5 s after which the hub is on its own again.
const QUIET: Duration = Duration::from_millis(5600);
const MAX_FPS: f32 = 30.0;

const HEADER: &str = "header";
const PUMP: &str = "pump";

/// The port, the allow-list and the replies.
struct Link {
    io: Box<dyn SerialIo>,
    model: Model,
    second_pump: bool,
    failures: u32,
    /// A reply was missed or odd: a late one must not count for the next request.
    unsettled: bool,
}

impl Link {
    fn new(io: Box<dyn SerialIo>, model: Model) -> Self {
        Self {
            io,
            model,
            second_pump: false,
            failures: 0,
            unsettled: false,
        }
    }

    /// The only write.
    fn send(&mut self, message: &[u8]) -> DeviceResult<()> {
        if !wire::allowed(self.model, self.second_pump, message) {
            debug_assert!(false, "not on the allow-list: {message:02x?}");
            return Err(DeviceError::Unsupported(
                "this message isn't on the driver's allow-list".into(),
            ));
        }
        match self.io.write_message(message) {
            Ok(()) => {
                self.failures = 0;
                Ok(())
            }
            Err(e) => {
                self.failures += 1;
                Err(if self.failures >= WRITE_FAILURES {
                    DeviceError::Disconnected
                } else {
                    e
                })
            }
        }
    }

    /// Asks and reads one reply of at most `most` bytes; `None` when none came in
    /// time or `read` doesn't take it.
    fn ask<T>(
        &mut self,
        request: &[u8],
        most: usize,
        wait: Duration,
        read: impl Fn(&[u8]) -> Option<T>,
    ) -> DeviceResult<Option<T>> {
        let mut piece = [0u8; 256];
        if self.unsettled {
            // Read whatever still comes until it is quiet.
            for _ in 0..16 {
                if self.io.read(&mut piece, REST_WAIT)? == 0 {
                    break;
                }
            }
        }
        self.io.clear_input()?;
        self.send(request)?;
        let until = self.io.now() + wait;
        let mut got: Vec<u8> = Vec::new();
        while got.len() < most {
            let left = until.saturating_duration_since(self.io.now());
            if left.is_zero() {
                break;
            }
            let left = if got.is_empty() {
                left
            } else {
                left.min(REST_WAIT)
            };
            let n = self.io.read(&mut piece, left)?;
            if n == 0 {
                break;
            }
            got.extend(&piece[..n]);
        }
        let reply = read(&got);
        self.unsettled = reply.is_none();
        Ok(reply)
    }

    fn status(&mut self) -> DeviceResult<Option<Status>> {
        self.ask(&wire::STATUS, Status::LONGEST, STATUS_WAIT, Status::parse)
    }

    fn port(&mut self, port: u8) -> DeviceResult<Option<PortReply>> {
        let reply = self.ask(
            &wire::port_list(port),
            wire::PORT_REPLY,
            PORT_WAIT,
            wire::parse_port,
        )?;
        // The rest may still come.
        self.unsettled |= reply == Some(PortReply::Cut);
        Ok(reply)
    }
}

/// One Nexus Link port.
#[derive(Default)]
struct Chain {
    /// Its devices with their latest readings; `None` until its list was read.
    devices: Option<Vec<Slot>>,
    /// Another list than `devices`, read once: it counts when read again.
    changed: Option<Vec<(u8, wire::Kind, u8)>>,
    misses: u32,
    /// Polls in a row in which a fan stood still that should turn.
    stood_still: u32,
}

impl Chain {
    fn devices(&self) -> &[Slot] {
        self.devices.as_deref().unwrap_or_default()
    }

    fn fans(&self) -> u8 {
        self.devices().iter().map(|d| d.kind.fans()).sum()
    }

    /// A fan hangs on it, or something that may be one.
    fn needs_duty(&self) -> bool {
        self.devices().iter().any(|d| d.kind.needs_duty())
    }

    fn speeds(&self) -> impl Iterator<Item = u32> + '_ {
        self.devices().iter().flat_map(Slot::speeds)
    }
}

fn identities(devices: &[Slot]) -> Vec<(u8, wire::Kind, u8)> {
    devices.iter().map(Slot::identity).collect()
}

/// Who runs the fans.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cooling {
    /// The hub, in its own mode.
    Hub,
    /// Candela, with the user's duties.
    Candela,
    /// The hub kept software mode after it was handed back: full speed.
    Full,
}

struct Nexus {
    link: Link,
    info: DeviceInfo,
    zones: Vec<ZoneInfo>,
    /// The LEDs of channels 1 to 4 in the frame: how many each has.
    channels: [usize; 4],
    chains: Vec<Chain>,
    /// The latest status; `None` once it is too old to show.
    status: Option<Status>,
    second_pump: Option<u32>,
    polled: Option<Instant>,
    misses: u32,
    /// Started and not stopped.
    active: bool,

    frame: Vec<Rgb>,
    frame_due: bool,
    frame_at: Option<Instant>,
    /// Coolers: the lighting is Candela's.
    lights_taken: bool,

    /// The duties in percent of the channels under Candela's control.
    wanted: BTreeMap<String, u8>,
    cooling: Cooling,
    duties_due: bool,
    duties_at: Option<Instant>,
    /// Nothing is sent until then, so the hub takes its cooling back.
    quiet: Option<Instant>,
    /// The silence has just ended: the next status says whether it worked.
    check_mode: bool,
    /// How often it left Candela's mode lately: two up for each status that shows
    /// another mode, one down for each that doesn't.
    slips: u32,
    header_seen: bool,
    lost: Option<&'static str>,
}

impl Nexus {
    /// Asks the device what it is (section 7.1). Nothing but reads.
    fn new(
        io: Box<dyn SerialIo>,
        model: Model,
        id: String,
        location: String,
        serial: Option<String>,
    ) -> Result<Self, String> {
        let mut link = Link::new(io, model);
        let failed = |e: DeviceError| format!("it doesn't answer ({e})");
        let firmware = link
            .ask(wire::firmware(model), 8, FIRMWARE_WAIT, wire::parse_firmware)
            .map_err(failed)?;
        // It is one of HYTE's hubs only if it answers like one.
        let mut status = link.status().map_err(failed)?;
        if status.is_none() {
            status = link.status().map_err(failed)?;
        }
        let Some(status) = status else {
            return Err("it doesn't answer as a HYTE hub does; it is left alone".into());
        };
        link.second_pump = match model {
            Model::Np50 => false,
            Model::Q60 => firmware.is_some_and(|v| v >= [1, 0, 7, 1]),
            Model::Q80 => true,
        };
        let mut chains = Vec::new();
        for port in 1..=model.ports() {
            let mut chain = Chain::default();
            for _ in 0..2 {
                match link.port(port).map_err(failed)? {
                    Some(PortReply::Devices(d)) => {
                        chain.devices = Some(d);
                        break;
                    }
                    Some(PortReply::NotYet) => break,
                    Some(PortReply::Cut) | None => {}
                }
            }
            chains.push(chain);
        }
        let name = SUPPORTED
            .iter()
            .find(|e| e.pid == Some(model.pid()))
            .map_or("Nexus hub", |e| e.name);
        let (zones, channels) = zones(model, &chains);
        let header_seen = !model.cooler() && wire::rpm(status.speed) > 0;
        Ok(Self {
            link,
            info: DeviceInfo {
                id,
                name: format!("{VENDOR} {name}"),
                vendor: VENDOR.into(),
                kind: if model.cooler() {
                    DeviceKind::Cooler
                } else {
                    DeviceKind::Controller
                },
                driver: DRIVER.into(),
                location,
                serial,
                firmware: firmware.map(|v| v.map(|n| n.to_string()).join(".")),
                product: None,
            },
            zones,
            channels,
            chains,
            status: Some(status),
            second_pump: None,
            polled: None,
            misses: 0,
            active: false,
            frame: Vec::new(),
            frame_due: false,
            frame_at: None,
            lights_taken: false,
            wanted: BTreeMap::new(),
            cooling: Cooling::Hub,
            duties_due: false,
            duties_at: None,
            quiet: None,
            check_mode: false,
            slips: 0,
            header_seen,
            lost: None,
        })
    }

    fn model(&self) -> Model {
        self.link.model
    }

    /// The channels the hub has now that need a duty before Candela may take the
    /// cooling, and have none; `None` while a port's list isn't known.
    fn uncovered(&self) -> Option<Vec<String>> {
        let mut out = Vec::new();
        for ch in self.fan_channels() {
            let needed = ch.id != HEADER || self.header_seen;
            if needed && !self.wanted.contains_key(&ch.id) {
                out.push(ch.name);
            }
        }
        self.chains
            .iter()
            .all(|c| c.devices.is_some())
            .then_some(out)
    }

    fn covered(&self) -> bool {
        !self.wanted.is_empty() && self.uncovered().is_some_and(|u| u.is_empty())
    }

    /// The duty a channel gets, in percent: full speed for one without a mode.
    fn duty(&self, channel: &str) -> u8 {
        if self.cooling == Cooling::Full {
            return 100;
        }
        self.wanted.get(channel).copied().unwrap_or(100)
    }

    /// A port's duty as it goes out.
    fn port_duty(&self, port: u8) -> u8 {
        let duty = self.duty(&format!("port{port}"));
        let quiet = self.model().cooler() && self.status.is_some_and(|s| s.turbo_off());
        if quiet && duty < 100 {
            duty.min(wire::FAN_QUIET)
        } else {
            duty
        }
    }

    /// The duty that really goes out to a channel, for its reading: a cooler's fans
    /// and pump capped while turbo is off, its pump never below its floor.
    fn sent_duty(&self, channel: &str) -> u8 {
        if let Some(port) = channel.strip_prefix("port").and_then(|n| n.parse::<u8>().ok()) {
            return self.port_duty(port);
        }
        if channel != PUMP || !self.model().cooler() {
            return self.duty(channel);
        }
        let value = self.main_value();
        (wire::PUMP_FLOOR..=100).rev().find(|d| wire::pump_value(*d) <= value).unwrap_or(wire::PUMP_FLOOR)
    }

    /// Byte 5 of the control message: the 4-pin duty, or the pump value.
    fn main_value(&self) -> u8 {
        if !self.model().cooler() {
            return self.duty(HEADER);
        }
        let duty = self.duty(PUMP);
        let value = wire::pump_value(duty);
        if duty < 100 && self.status.is_some_and(|s| s.turbo_off()) {
            value.min(wire::PUMP_VALUE_QUIET)
        } else {
            value
        }
    }

    /// Takes the cooling over (section 7.2), or keeps it: software mode only where
    /// the status shows another, as repeating it resets a cooler's pump.
    fn take_over(&mut self, status: Status, cooling: Cooling) -> DeviceResult<()> {
        self.cooling = cooling;
        self.quiet = None;
        self.check_mode = false;
        // Until every duty went out, they come before anything else.
        self.duties_due = true;
        if status.mode != wire::SOFTWARE {
            let m = wire::control(self.model(), wire::SOFTWARE, self.main_value(), &status);
            self.link.send(&m)?;
        }
        self.send_duties(status)
    }

    fn send_duties(&mut self, status: Status) -> DeviceResult<()> {
        self.duties_due = true;
        let main = wire::control(self.model(), wire::KEEP, self.main_value(), &status);
        if self.model().cooler() {
            self.link.send(&main)?;
        }
        for port in 1..=self.model().ports() {
            let chain = &self.chains[usize::from(port) - 1];
            if chain.needs_duty() {
                let m = wire::port_duties(port, chain.devices(), self.port_duty(port));
                self.link.send(&m)?;
            }
        }
        if !self.model().cooler() {
            self.link.send(&main)?;
        }
        self.duties_due = false;
        self.duties_at = Some(self.link.io.now());
        Ok(())
    }

    /// Hands the cooling back: silence, until the hub is on its own again.
    fn hand_back(&mut self) {
        self.cooling = Cooling::Hub;
        self.go_quiet();
    }

    fn go_quiet(&mut self) {
        self.duties_due = false;
        self.slips = 0;
        self.quiet = Some(self.link.io.now() + QUIET);
        self.check_mode = true;
    }

    /// Everything that is due now: the end of a silence, the duties, the status and
    /// the lists, the picture.
    fn work(&mut self) -> DeviceResult<()> {
        if !self.active {
            return Ok(());
        }
        let now = self.link.io.now();
        if let Some(until) = self.quiet {
            if now < until {
                return Ok(());
            }
            self.quiet = None;
            self.polled = None;
            // The hub's own lighting is on: the coolers' has to be taken again.
            self.lights_taken = false;
            self.frame_due = true;
        }
        if self.cooling != Cooling::Hub
            && let Some(status) = self.status
            && (self.duties_due
                || self
                    .duties_at
                    .is_none_or(|t| now.saturating_duration_since(t) >= DUTIES_AGAIN))
        {
            self.send_duties(status)?;
        }
        let every = if self.misses > 0 { RETRY } else { POLL };
        if self
            .polled
            .is_none_or(|t| now.saturating_duration_since(t) >= every)
        {
            self.poll()?;
        }
        self.show()
    }

    /// The status request, which keeps the hub listening, and what follows from it.
    fn poll(&mut self) -> DeviceResult<()> {
        self.polled = Some(self.link.io.now());
        let Some(status) = self.link.status()? else {
            self.misses += 1;
            if self.misses >= 3 && self.cooling == Cooling::Hub {
                self.status = None;
            }
            if self.misses >= MISSES {
                self.lost = Some("it stopped answering");
                return Err(DeviceError::Disconnected);
            }
            return Ok(());
        };
        self.misses = 0;
        self.status = Some(status);
        self.header_seen |= !self.model().cooler() && wire::rpm(status.speed) > 0;
        let software = status.mode == wire::SOFTWARE;
        let after_silence = std::mem::take(&mut self.check_mode);
        if software && self.cooling == Cooling::Hub {
            if !after_silence {
                // Duties that aren't Candela's: they must not live on through its
                // status requests (as at the start, had that status been missed).
                self.go_quiet();
                return Ok(());
            }
            // Question 21: it should have gone back to its own mode.
            self.take_over(status, Cooling::Full)?;
        }
        match self.cooling {
            Cooling::Hub => {}
            Cooling::Full if !software => self.cooling = Cooling::Hub,
            Cooling::Full => {}
            // A header fan seen only now has no mode yet.
            Cooling::Candela if !self.covered() => {
                self.hand_back();
                return Ok(());
            }
            Cooling::Candela if software => self.slips = self.slips.saturating_sub(1),
            Cooling::Candela => {
                self.slips = (self.slips + 2).min(10);
                self.take_over(status, Cooling::Candela)?;
            }
        }
        for port in 1..=self.model().ports() {
            if !self.read_port(port)? {
                // The next poll tries again; the other ports' lists wait for it too.
                break;
            }
            if self.quiet.is_some() {
                return Ok(());
            }
        }
        if self.link.second_pump && self.misses == 0 {
            let read =
                self.link
                    .ask(&wire::SECOND_PUMP, 7, STATUS_WAIT, wire::parse_second_pump)?;
            match read {
                Some(rpm) => self.second_pump = Some(rpm),
                // It has none, or its firmware doesn't know the request.
                None => {
                    self.second_pump = None;
                    self.link.second_pump = false;
                }
            }
        }
        Ok(())
    }

    /// Reads a port's list. A list that differs counts once it was read twice.
    fn read_port(&mut self, port: u8) -> DeviceResult<bool> {
        let reply = self.link.port(port)?;
        let driven = self.cooling != Cooling::Hub;
        let chain = &mut self.chains[usize::from(port) - 1];
        let devices = match reply {
            None => {
                chain.misses += 1;
                return Ok(false);
            }
            Some(PortReply::NotYet) => return Ok(true),
            // The list from before stays, and the other ports are read.
            Some(PortReply::Cut) => {
                chain.misses += 1;
                return Ok(true);
            }
            Some(PortReply::Devices(d)) => d,
        };
        chain.misses = 0;
        let now = identities(&devices);
        if chain
            .devices
            .as_deref()
            .is_some_and(|d| identities(d) == now)
        {
            chain.devices = Some(devices);
            chain.changed = None;
            chain.stood_still = if driven && chain.speeds().any(|s| s == 0) {
                chain.stood_still + 1
            } else {
                0
            };
            return Ok(true);
        }
        if chain.changed.as_ref() != Some(&now) {
            chain.changed = Some(now);
            return Ok(true);
        }
        chain.devices = Some(devices);
        chain.changed = None;
        if zones(self.model(), &self.chains).0 != self.zones {
            self.lost =
                Some("the lights on its ports changed; it is opened again with the new ones");
            return Err(DeviceError::Disconnected);
        }
        if self.cooling == Cooling::Candela {
            if self.covered() {
                self.duties_due = true;
            } else {
                self.hand_back();
            }
        }
        Ok(true)
    }

    /// The picture, when it changed or is due again: a frame for each of the four
    /// channels (section 4.6).
    fn show(&mut self) -> DeviceResult<()> {
        let now = self.link.io.now();
        let again = self
            .frame_at
            .is_none_or(|t| now.saturating_duration_since(t) >= FRAME_AGAIN);
        if self.frame.is_empty() || self.quiet.is_some() || !(self.frame_due || again) {
            return Ok(());
        }
        if self.model().cooler() && !self.lights_taken {
            self.link.send(&wire::LIGHTS_TAKE)?;
            self.lights_taken = true;
        }
        let mut from = 0;
        for (i, n) in self.channels.into_iter().enumerate() {
            let m = wire::colours(i as u8 + 1, &self.frame[from..from + n]);
            self.link.send(&m)?;
            from += n;
        }
        self.frame_due = false;
        self.frame_at = Some(now);
        Ok(())
    }

    fn reset(&mut self) {
        self.wanted.clear();
        self.cooling = Cooling::Hub;
        self.duties_due = false;
        self.duties_at = None;
        self.quiet = None;
        self.check_mode = false;
        self.slips = 0;
        self.misses = 0;
        self.polled = None;
        self.frame.clear();
        self.frame_at = None;
        self.lights_taken = false;
        for c in &mut self.chains {
            c.stood_still = 0;
            c.changed = None;
        }
    }
}

/// The zones and how many LEDs each channel has (section 9): the fixed ones, and
/// the strips and kits on the ports, up to a channel's limit.
fn zones(model: Model, chains: &[Chain]) -> (Vec<ZoneInfo>, [usize; 4]) {
    let mut zones = Vec::new();
    let mut channels = [0; 4];
    if !model.cooler() {
        zones.push(ZoneInfo::new("Logo", 6, ZoneLayout::Linear));
        channels[0] = 6;
    }
    for (i, chain) in chains.iter().enumerate() {
        for d in chain.devices().iter().filter(|d| d.leds > 0) {
            let n = usize::from(d.leds).min(wire::CHANNEL_LEDS - channels[i]);
            if n > 0 {
                zones.push(ZoneInfo::new(
                    format!("Port {}: {} ({})", i + 1, d.kind.name(), d.number),
                    n,
                    ZoneLayout::Linear,
                ));
                channels[i] += n;
            }
        }
    }
    if model.cooler() {
        zones.push(ZoneInfo::new("Display", 42, display()));
        zones.push(ZoneInfo::new(
            "Logo",
            4,
            // Bottom, left, top, right.
            ZoneLayout::Points {
                points: vec![[0.5, 1.0], [0.0, 0.5], [0.5, 0.0], [1.0, 0.5]],
            },
        ));
        channels[2] = 42;
        channels[3] = 4;
    }
    (zones, channels)
}

/// The LEDs around the coolers' display (section 9.2): five columns, numbered from
/// the top right, down and up in turn; the middle one starts at the fourth row.
fn display() -> ZoneLayout {
    let mut map = vec![None; 5 * 9];
    let mut led = 0;
    for (column, first, down) in [
        (4, 0, true),
        (3, 0, false),
        (2, 3, true),
        (1, 0, false),
        (0, 0, true),
    ] {
        let rows: Vec<usize> = if down {
            (first..9).collect()
        } else {
            (first..9).rev().collect()
        };
        for row in rows {
            map[row * 5 + column] = Some(led);
            led += 1;
        }
    }
    ZoneLayout::Matrix {
        width: 5,
        height: 9,
        map,
    }
}

impl Device for Nexus {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn capabilities(&self) -> Capabilities {
        // Asked at least every 0.7 s or so, for a status request every 2 s at most.
        let caps = Capabilities::live(MAX_FPS);
        let caps = if self.model().cooler() && self.status.is_some_and(|s| s.turbo_off()) { caps.with_note(NOTE_TURBO_OFF) } else { caps };
        caps
            .with_keepalive(Duration::from_millis(1400))
            .with_note(
                "Untested. Nothing is saved on it: about 5 seconds after Candela stops, its own \
                 cooling and lighting are back.",
            )
            .with_note(
                "Fans and pump are one switch on the hub: Candela runs them once each has a mode.",
            )
    }

    fn start(&mut self) -> DeviceResult<()> {
        self.reset();
        self.lost = None;
        // Duties from before (another program's, or a crashed Candela's) must not
        // live on through Candela's status requests.
        if let Some(status) = self.link.status()? {
            self.status = Some(status);
            if status.mode == wire::SOFTWARE {
                self.go_quiet();
            }
        }
        self.active = true;
        Ok(())
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        if colors.len() != self.channels.iter().sum::<usize>() {
            return Err(DeviceError::Protocol(
                "a frame of the wrong length for this hub".into(),
            ));
        }
        self.frame_due |= self.frame != colors;
        self.frame.clear();
        self.frame.extend_from_slice(colors);
        self.work()
    }

    fn keepalive(&mut self) -> DeviceResult<()> {
        self.work()
    }

    /// The driver sends a still picture again itself.
    fn resend(&self) -> Resend {
        Resend::NEVER
    }

    /// At stop, only the coolers are told anything (section 7.5); the silence does
    /// the rest.
    fn stop(&mut self) -> DeviceResult<()> {
        let was = std::mem::take(&mut self.active);
        self.reset();
        if was && self.model().cooler() {
            self.link.send(&wire::LIGHTS_GIVE)?;
        }
        Ok(())
    }

    fn lost_because(&self) -> Option<String> {
        self.lost.map(String::from)
    }

    fn warning(&self) -> Option<String> {
        let mut out: Vec<String> = Vec::new();
        if let Some(s) = &self.status
            && s.warning != 0
        {
            out.push(
                match s.warning {
                    1 => "It reports more than 18 devices on one port.",
                    2 => "It reports too many devices.",
                    3 => "It reports more than 249 LEDs on one channel.",
                    4 => "It reports too much current on Port 1.",
                    5 => "It reports too much current on Port 2.",
                    6 => "It reports too much current on Port 3.",
                    _ => "It reports a problem.",
                }
                .into(),
            );
        }
        if self.cooling == Cooling::Full {
            out.push(
                "It didn't go back to its own fan control, so everything on it runs at full speed. \
                 Unplug it, or choose a mode for every fan."
                    .into(),
            );
        }
        if self.active && !self.wanted.is_empty() && self.cooling == Cooling::Hub {
            match self.uncovered() {
                Some(missing) if !missing.is_empty() => out.push(format!(
                    "Its own fan control is on until these have a mode too: {}.",
                    missing.join(", ")
                )),
                None => out.push(
                    "Its own fan control is on: it hasn't listed the devices on every port yet."
                        .into(),
                ),
                _ => {}
            }
        }
        if self.slips >= 5 {
            out.push("It keeps leaving Candela's fan control.".into());
        }
        let still: Vec<String> = self
            .chains
            .iter()
            .enumerate()
            .filter(|(_, c)| c.stood_still >= 5)
            .map(|(i, _)| format!("Port {}", i + 1))
            .collect();
        if !still.is_empty() {
            out.push(format!("A fan doesn't turn: {}.", still.join(", ")));
        }
        (!out.is_empty()).then(|| out.join(" "))
    }

    fn fan_channels(&self) -> Vec<FanChannel> {
        let mut out = Vec::new();
        if self.model().cooler() {
            out.push(FanChannel::pump(PUMP, "Pump", f32::from(wire::PUMP_FLOOR)));
        }
        for (i, c) in self
            .chains
            .iter()
            .enumerate()
            .filter(|(_, c)| c.needs_duty())
        {
            let n = i + 1;
            out.push(
                FanChannel::fan(format!("port{n}"), format!("Port {n}"), c.fans())
                    .with_min_duty(f32::from(wire::FAN_MIN)),
            );
        }
        if !self.model().cooler() {
            out.push(
                FanChannel::fan(HEADER, "4-pin header", 1).with_min_duty(f32::from(wire::FAN_MIN)),
            );
        }
        // The emergency service leaves the hub to itself (`docs/protocols/hyte-nexus.md`):
        // "the hub expects a status request at least every 5 s, and when none arrives for
        // 5 s it drops software control and returns, for both cooling and lighting, to its
        // own stored behaviour (HN, HQ)."
        out.into_iter().map(FanChannel::rescued_by_itself).collect()
    }

    fn set_fan(&mut self, channel: &str, set: FanSet) -> DeviceResult<()> {
        let main = if self.model().cooler() { PUMP } else { HEADER };
        let ours =
            channel == main || (1..=self.model().ports()).any(|n| channel == format!("port{n}"));
        if !ours {
            return Err(DeviceError::Unsupported(format!(
                "no fan channel {channel}"
            )));
        }
        let FanSet::Duty(duty) = set else {
            // Also asked for every second while nothing changes: only what Candela
            // drives is handed back.
            self.wanted.remove(channel);
            if self.cooling == Cooling::Candela {
                self.hand_back();
            }
            return Ok(());
        };
        if !self.active {
            return Ok(());
        }
        let floor = if channel == PUMP {
            wire::PUMP_FLOOR
        } else {
            wire::FAN_MIN
        };
        let duty = if duty.is_nan() {
            100
        } else {
            duty.round().clamp(f32::from(floor), 100.0) as u8
        };
        let changed = self.wanted.insert(channel.to_string(), duty) != Some(duty);
        if !self.covered() {
            return Ok(());
        }
        if self.cooling == Cooling::Candela {
            if (changed || self.duties_due)
                && let Some(status) = self.status
            {
                return self.send_duties(status);
            }
            return Ok(());
        }
        // The mode as it is now decides what goes out (section 7.2).
        let Some(status) = self.link.status()? else {
            return Err(DeviceError::Timeout);
        };
        self.status = Some(status);
        self.polled = Some(self.link.io.now());
        self.slips = 0;
        // After a silence cut short, the coolers' lighting may be their own already.
        if self.quiet.is_some() {
            self.lights_taken = false;
            self.frame_due = true;
        }
        self.take_over(status, Cooling::Candela)
    }

    fn fan_readings(&mut self) -> Vec<FanReading> {
        let driven = self.cooling != Cooling::Hub;
        self.fan_channels()
            .into_iter()
            .map(|ch| {
                let rpm = if ch.id == PUMP || ch.id == HEADER {
                    self.status.map(|s| wire::rpm(s.speed))
                } else {
                    // The slowest, so that a fan that stands still shows.
                    self.chains
                        .iter()
                        .enumerate()
                        .find(|(i, _)| ch.id == format!("port{}", i + 1))
                        .filter(|(_, c)| c.misses < 3)
                        .and_then(|(_, c)| c.speeds().min())
                };
                let duty = driven.then(|| f32::from(self.sent_duty(&ch.id)));
                FanReading::new(ch.id, rpm, duty)
            })
            .collect()
    }

    fn sensor_readings(&mut self) -> Vec<SensorReading> {
        let reading = |id: String, kind, label: String, value| {
            SensorReading::new(
                format!("{}/{id}", self.info.id),
                self.info.name.clone(),
                kind,
                label,
                value,
            )
        };
        let mut out = Vec::new();
        if let Some(s) = self.status {
            let probes: &[(&str, &str, [u8; 2])] = if self.model().cooler() {
                &[
                    ("liquid_in", "Liquid in", s.inlet),
                    ("liquid_out", "Liquid out", s.outlet),
                ]
            } else {
                &[("probe", "Temperature probe", s.outlet)]
            };
            for &(id, label, raw) in probes {
                if let Some(t) = wire::celsius(&wire::PUMP_CHART, raw) {
                    out.push(reading(id.into(), SensorKind::Temperature, label.into(), t));
                }
            }
        }
        if let Some(rpm) = self.second_pump.filter(|&r| r > 0) {
            out.push(reading(
                "pump2".into(),
                SensorKind::Fan,
                "Pump 2".into(),
                f64::from(rpm),
            ));
        }
        for (i, chain) in self.chains.iter().enumerate().filter(|(_, c)| c.misses < 3) {
            for d in chain.devices() {
                if let Some(t) = d.temperature() {
                    let (port, n) = (i + 1, d.number);
                    out.push(reading(
                        format!("port{port}_{n}"),
                        SensorKind::Temperature,
                        format!("Port {port} fan {n}"),
                        t,
                    ));
                }
            }
        }
        out
    }

    fn sleep_lighting(&self) -> SleepLighting {
        SleepLighting::none(NOTE_FALLS_BACK)
    }
}

/// Why a device of the table isn't opened: the THICC Q80 (question 26).
fn not_driven(model: Model) -> Option<&'static str> {
    (model == Model::Q80).then_some("no public driver was tried on it")
}

/// What Candela does with a model, for the lists of supported devices
/// ([`crate::listed`]): nothing with the THICC Q80 ([`not_driven`]), and the Nexus
/// Portal, which is no cooler, has no pump.
pub(crate) fn driven(pid: u16) -> crate::listing::Driven {
    use crate::Control::{Fans, Lighting, Temperatures};
    use crate::listing::Driven;
    match Model::of(pid) {
        Some(m) if not_driven(m).is_some() => Driven::Not,
        Some(m) if !m.cooler() => Driven::Only(&[Lighting, Fans, Temperatures]),
        _ => Driven::All,
    }
}

/// Opens a hub's port and asks it what it is.
pub fn open(port: &UsbPort) -> Result<Box<dyn Device>, String> {
    let model = Model::of(port.pid)
        .filter(|_| port.vid == VID)
        .ok_or("not one of the HYTE devices this driver knows")?;
    if let Some(why) = not_driven(model) {
        let name = SUPPORTED.iter().find(|e| e.pid == Some(port.pid)).map_or("", |e| e.name);
        return Err(format!("{VENDOR} {name}: Candela doesn't drive it and sends it nothing: {why}"));
    }
    let io = serial_port::open(port, true, "HYTE Nexus (or OpenRGB, np50ctl)")?;
    let nexus = Nexus::new(
        io,
        model,
        port.device_id(DRIVER),
        port.path.clone(),
        port.serial.clone(),
    )?;
    Ok(Box::new(nexus))
}
