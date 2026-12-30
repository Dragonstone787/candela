//! MOZA wheel bases and the Universal Hub, over the base's USB serial port: the rev
//! lights and button lights of the rim on it, and the two light bars of the Ultra
//! bases.
//!
//! **Experimental.** Nobody has run it on a device yet.
//!
//! # Clean room
//!
//! Built from Candela's protocol description, `docs/protocols/sim-wheels.md`, and
//! Candela's own code only. Section numbers in comments are that description's;
//! "question N" is one of its open questions (section 14).
//!
//! # Force feedback
//!
//! Is never touched. The base's HID interface, which takes it, is never opened. On
//! the serial port a frame can only be built from the allow-list
//! ([`frame::allowed`], section 6): the identity reads, the "still there" question,
//! the rim's telemetry mode (read only) and the live colours and bitmasks. The
//! motor's settings, calibration, everything stored, resets and firmware (section
//! 11) can't be built.
//!
//! # What it drives
//!
//! What the rim says it is decides (sections 2.2 and 7.1); each question goes out
//! once per connection, and once more without an answer:
//!
//! - most rims (variant A): RGB rev lights and button lights. Colours stay in the
//!   rim until changed and a bitmask lights them, so a rising bar of fixed colours is
//!   one short message a step. The rim shows its own look about a second after the
//!   last bitmask, so it goes out again at least every 750 ms;
//! - the ES and ESX (variant B): ten LEDs in their stored colours, on or off;
//! - an unknown rim: ten rev lights (question 9);
//! - the original CS, any CS but the V2, and the FSR V1, whose firmware is easily
//!   upset, and rims without rev lights: nothing;
//! - the light bars of the R16 and R21 Ultra, R25 and R27 (variant C).
//!
//! A rim taken off or put on opens the device again, as it has other lights then:
//! the rim is asked once a second whether it is still there.
//!
//! # Rev lights in games
//!
//! Nothing here knows about games: "Rev lights" is an ordinary row of LEDs, and a
//! game's signals (`rpm_ratio`, F1's `rev_lights`) drive a gauge on it like on any
//! other.
//!
//! # The port
//!
//! One program at a time: MOZA Pit House, SimHub (with AZOM) and boxflat use the
//! same port. While one holds it, the device search says so; while Candela holds it,
//! they can't reach the base. Handing the device back in Candela closes the port.

mod frame;
mod models;

#[cfg(test)]
mod tests;

use std::collections::HashSet;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use candela_core::sleep::NOTE_FALLS_BACK;
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceResult, Resend, Rgb,
    SleepLighting, ZoneInfo, ZoneLayout,
};

use crate::SupportedDevice;
use crate::rev_lights::lit;
use crate::serial_port::{self, SerialIo, UsbPort};
use frame::{BASE, ES_RIM, MOTOR, RIM, Reader, Reply};
use models::{Buttons, Rim};

pub const DRIVER: &str = "moza_wheel";
const VENDOR: &str = "MOZA";
const VID: u16 = 0x346E;
const HUB_PID: u16 = 0x0020;

const fn entry(pid: u16, name: &'static str) -> SupportedDevice {
    SupportedDevice {
        driver: DRIVER,
        vendor: VENDOR,
        name,
        vid: VID,
        pid: Some(pid),
        // The serial port; the joystick and its force feedback are interface 2.
        interface: Some(0),
        usage_page: None,
        usage: None,
        collection: None,
        experimental: true,
    }
}

/// Section 2.1: the bases, each with its two ids, and the hub. The R25's and R27's
/// ids aren't known (question 2).
pub const SUPPORTED: &[SupportedDevice] = &[
    entry(0x0005, "R3 wheel base"),
    entry(0x0015, "R3 wheel base"),
    entry(0x0004, "R5 wheel base"),
    entry(0x0014, "R5 wheel base"),
    entry(0x0002, "R9 wheel base"),
    entry(0x0012, "R9 wheel base"),
    entry(0x0006, "R12 wheel base"),
    entry(0x0016, "R12 wheel base"),
    entry(0x0000, "R16 or R21 wheel base"),
    entry(0x0010, "R16 or R21 wheel base"),
    entry(HUB_PID, "Universal Hub"),
];

/// The base talks before it answers (section 7.1, step 2).
const START_UP: Duration = Duration::from_secs(1);
const REPLY_WAIT: Duration = Duration::from_millis(500);
/// Between two frames (section 8).
const FRAME_GAP: Duration = Duration::from_millis(4);
/// An unchanged bitmask goes out again after this: the service calls at least every
/// 650 ms (see `capabilities`), and the rim gives up after about 1000.
const AGAIN: Duration = Duration::from_millis(400);
/// After a longer pause than this, the colours go out before the bitmask again.
const PAUSED: Duration = Duration::from_secs(1);
const HEARTBEAT: Duration = Duration::from_secs(1);
const HEARTBEATS_MISSED: u32 = 3;
const WRITE_FAILURES: u32 = 5;
/// The light bars get at most 20 updates a second (section 8).
const BAR_GAP: Duration = Duration::from_millis(50);

/// Ports where a rim answered the "still there" question after nothing else had
/// answered: their next connection knows that one is there.
static RIM_ANSWERED: Mutex<Option<HashSet<String>>> = Mutex::new(None);

fn rim_answered(path: &str) {
    let mut set = RIM_ANSWERED.lock().unwrap_or_else(|e| e.into_inner());
    set.get_or_insert_default().insert(path.to_string());
}

fn take_rim_answered(path: &str) -> bool {
    let mut set = RIM_ANSWERED.lock().unwrap_or_else(|e| e.into_inner());
    set.as_mut().is_some_and(|s| s.remove(path))
}

/// The serial bus.
struct Bus {
    io: Box<dyn SerialIo>,
    reader: Reader,
    wrote: Option<Instant>,
    failures: u32,
}

impl Bus {
    /// The only write: what isn't on the allow-list can't be built.
    fn send(&mut self, group: u8, device: u8, payload: &[u8]) -> DeviceResult<()> {
        let Some(wire) = frame::build(group, device, payload) else {
            debug_assert!(
                false,
                "not on the allow-list: {group:02x} {device:02x} {payload:02x?}"
            );
            return Err(DeviceError::Unsupported(
                "this message isn't on the driver's allow-list".into(),
            ));
        };
        if let Some(t) = self.wrote {
            let since = self.io.now().saturating_duration_since(t);
            if since < FRAME_GAP {
                self.io.pause(FRAME_GAP - since);
            }
        }
        let r = self.io.write_message(&wire);
        self.wrote = Some(self.io.now());
        match r {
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

    /// What has arrived by now, or within `wait`.
    fn read(&mut self, wait: Duration) -> DeviceResult<Vec<Reply>> {
        let mut buf = [0u8; 512];
        let n = self.io.read(&mut buf, wait)?;
        Ok(self.reader.feed(&buf[..n]))
    }

    /// Everything that has arrived.
    fn read_all(&mut self) -> DeviceResult<Vec<Reply>> {
        let mut buf = [0u8; 512];
        let mut out = Vec::new();
        for _ in 0..64 {
            let n = self.io.read(&mut buf, Duration::from_millis(1))?;
            if n == 0 {
                break;
            }
            out.extend(self.reader.feed(&buf[..n]));
        }
        Ok(out)
    }

    /// Drops what the bus says for `d`.
    fn drain(&mut self, d: Duration) -> DeviceResult<()> {
        let until = self.io.now() + d;
        loop {
            let left = until.saturating_duration_since(self.io.now());
            if left.is_zero() {
                return Ok(());
            }
            self.read(left)?;
        }
    }

    /// Asks one thing, and once more without an answer (section 8).
    fn ask(&mut self, group: u8, device: u8, payload: &[u8]) -> DeviceResult<Option<Vec<u8>>> {
        for _ in 0..2 {
            self.send(group, device, payload)?;
            let until = self.io.now() + REPLY_WAIT;
            loop {
                let left = until.saturating_duration_since(self.io.now());
                if left.is_zero() {
                    break;
                }
                let replies = self.read(left)?;
                if let Some(r) = replies
                    .into_iter()
                    .find(|r| r.answers(group, device, payload.first().copied()))
                {
                    return Ok(Some(r.payload));
                }
            }
        }
        Ok(None)
    }

    /// One of the 16-character names (section 4.5).
    fn text(&mut self, group: u8, device: u8) -> DeviceResult<Option<String>> {
        Ok(self.ask(group, device, &[0x01])?.map(|p| {
            p[1..]
                .iter()
                .take_while(|&&b| b != 0)
                .map(|&b| char::from(b))
                .filter(|c| c.is_ascii() && !c.is_ascii_control())
                .collect::<String>()
                .trim_end()
                .to_string()
        }))
    }
}

/// What the base and its rim said (section 7.1).
#[derive(Debug, PartialEq, Eq)]
struct Identity {
    /// The base's model: `R16`.
    base: Option<String>,
    /// LEDs per light bar, 0 without them.
    bar_leds: u8,
    rim: Rim,
    /// The rim is set to show its stored colours.
    shows_stored: bool,
}

/// Asks everything once. `answered`: a rim answered here a moment ago, though
/// nothing else had, so silence now means one that doesn't say what it is.
fn identify(bus: &mut Bus, answered: bool) -> DeviceResult<Option<Identity>> {
    bus.drain(START_UP)?;
    // The name goes on with the colour and the motor.
    let base = bus
        .text(0x07, BASE)?
        .and_then(|n| n.split_whitespace().next().map(str::to_ascii_uppercase));
    let mut code = bus
        .text(0x0F, MOTOR)?
        .and_then(|t| models::hardware_code(&t));
    if code.is_none() {
        code = bus
            .text(0x08, MOTOR)?
            .and_then(|t| models::hardware_code(&t));
    }
    let bar_leds = models::bar_leds(base.as_deref().unwrap_or_default(), code.as_deref());

    let present = bus.ask(0x09, RIM, &[])?.is_some();
    let mut shows_stored = false;
    let rim = if let Some(name) = bus.text(0x07, RIM)?.filter(|n| !n.is_empty()) {
        let rim = models::rim(&name);
        if matches!(rim, Rim::Colours { known: true, .. }) {
            shows_stored = bus
                .ask(0x40, RIM, &[0x1C, 0x00, 0x00])?
                .is_some_and(|p| p.get(2) == Some(&2));
        }
        rim
    } else if let Some(name) = bus.text(0x07, ES_RIM)?.filter(|n| !n.is_empty()) {
        models::es_rim(&name)
    } else if present || answered || bus.ask(0x40, RIM, &[0x1C, 0x00, 0x00])?.is_some() {
        // As the FSR V1: a rim that doesn't say what it is gets nothing more.
        Rim::LeftAlone {
            name: "This".into(),
            why: "it doesn't say what it is",
            watched: None,
        }
    } else {
        Rim::None
    };
    // The USB id only says that it is one of MOZA's; the bus has to say so too.
    let proven = base.is_some() || code.is_some() || rim != Rim::None;
    Ok(proven.then_some(Identity {
        base,
        bar_leds,
        rim,
        shows_stored,
    }))
}

/// One of a rim's zones: its colours and its bitmask (section 7.2).
struct RimZone {
    zone: u8,
    leds: Vec<u8>,
    window: u32,
    rev: bool,
    /// The colours and the bitmask the rim has; `None` before the first and after a
    /// write that failed.
    shown: Option<(Vec<Rgb>, u32)>,
    at: Option<Instant>,
}

/// A colour as it may go out: 7E is the start byte (section 5).
fn safe(c: Rgb) -> Rgb {
    let f = |v: u8| if v == 0x7E { 0x7F } else { v };
    Rgb::new(f(c.r), f(c.g), f(c.b))
}

/// Colour frames for `leds`, five LEDs each, after the command and zone bytes.
fn colour_payloads(command: u8, zone: u8, leds: &[u8], colors: &[Rgb]) -> Vec<Vec<u8>> {
    let all: Vec<_> = leds.iter().zip(colors).collect();
    all.chunks(5)
        .map(|five| {
            let mut p = vec![command, zone];
            for (i, c) in five {
                p.extend([**i, c.r, c.g, c.b]);
            }
            p
        })
        .collect()
}

impl RimZone {
    fn new(zone: u8, leds: Vec<u8>, window: u32, rev: bool) -> Self {
        Self {
            zone,
            leds,
            window,
            rev,
            shown: None,
            at: None,
        }
    }

    fn all(&self) -> u32 {
        self.leds.iter().fold(0, |m, &i| m | 1 << i)
    }

    fn mask(&self, lit: u32) -> Vec<u8> {
        let mut p = vec![0x1A, self.zone];
        p.extend(lit.to_le_bytes());
        p.extend(self.window.to_le_bytes());
        p
    }

    /// Shows `colors`: the colours when a lit LED's changed, then the bitmask; or
    /// the bitmask alone; or nothing while it is fresh.
    fn show(&mut self, bus: &mut Bus, colors: &[Rgb]) -> DeviceResult<()> {
        let mut colors: Vec<Rgb> = colors.iter().copied().map(safe).collect();
        let now = bus.io.now();
        let age = self.at.map(|t| now.saturating_duration_since(t));
        let on = |c: &Rgb| *c != Rgb::BLACK;
        let mut lit = self.all();
        // A dark rev light is a cleared bit and keeps its colour in the rim. A dark
        // button is black, and so is a rev bar that is dark as a whole: no bits at
        // all would hand it back to the rim's own effect.
        if self.rev && colors.iter().any(on) {
            lit = 0;
            for (i, (led, c)) in self.leds.iter().zip(&mut colors).enumerate() {
                if on(c) {
                    lit |= 1 << led;
                } else if let Some((had, _)) = &self.shown {
                    *c = had[i];
                }
            }
        }
        let paused = age.is_none_or(|a| a > PAUSED);
        let new_colors = paused || self.shown.as_ref().is_none_or(|(had, _)| *had != colors);
        let new_mask = self.shown.as_ref().is_none_or(|(_, had)| *had != lit);
        if !new_colors && !new_mask && age.is_some_and(|a| a < AGAIN) {
            return Ok(());
        }
        self.shown = None;
        if new_colors {
            for p in colour_payloads(0x19, self.zone, &self.leds, &colors) {
                bus.send(0x3F, RIM, &p)?;
            }
        }
        bus.send(0x3F, RIM, &self.mask(lit))?;
        self.at = Some(bus.io.now());
        self.shown = Some((colors, lit));
        Ok(())
    }
}

/// The ES's ten LEDs (section 7.3).
#[derive(Default)]
struct EsLights {
    shown: Option<u16>,
    at: Option<Instant>,
}

impl EsLights {
    fn send(&mut self, bus: &mut Bus, bits: u16) -> DeviceResult<()> {
        self.shown = None;
        let [high, low] = bits.to_be_bytes();
        bus.send(0x41, MOTOR, &[0xFD, 0xDE, 0, 0, high, low])?;
        self.shown = Some(bits);
        self.at = Some(bus.io.now());
        Ok(())
    }

    fn show(&mut self, bus: &mut Bus, colors: &[Rgb]) -> DeviceResult<()> {
        let bits = lit(colors) as u16;
        let now = bus.io.now();
        let age = self.at.map(|t| now.saturating_duration_since(t));
        if age.is_none_or(|a| a > PAUSED) {
            // All on, all off: said to put the rim into its live mode (question 7).
            self.send(bus, 0x3FF)?;
            self.send(bus, 0)?;
        }
        if self.shown != Some(bits) || age.is_some_and(|a| a >= AGAIN) {
            self.send(bus, bits)?;
        }
        Ok(())
    }
}

/// The base's two light bars (section 7.4).
struct Bars {
    leds: Vec<u8>,
    /// Both strips' colours, one after the other.
    shown: Option<Vec<Rgb>>,
    at: Option<Instant>,
}

impl Bars {
    fn show(&mut self, bus: &mut Bus, colors: &[Rgb]) -> DeviceResult<()> {
        let colors: Vec<Rgb> = colors.iter().copied().map(safe).collect();
        let now = bus.io.now();
        let age = self.at.map(|t| now.saturating_duration_since(t));
        let same = self.shown.as_ref() == Some(&colors);
        if same && age.is_some_and(|a| a < AGAIN) {
            return Ok(());
        }
        if let Some(a) = age.filter(|a| *a < BAR_GAP) {
            bus.io.pause(BAR_GAP - a);
        }
        let before = self.shown.take();
        let n = self.leds.len();
        for (strip, c) in colors.chunks(n).enumerate() {
            let had = before.as_ref().map(|b| &b[strip * n..(strip + 1) * n]);
            if had != Some(c) || age.is_none_or(|a| a > PAUSED) {
                for p in colour_payloads(0x1A, strip as u8, &self.leds, c) {
                    bus.send(0x20, BASE, &p)?;
                }
            }
        }
        for (strip, c) in colors.chunks(n).enumerate() {
            let bits = c
                .iter()
                .enumerate()
                .filter(|(_, c)| **c != Rgb::BLACK)
                .fold(0u16, |b, (i, _)| b | 1 << i);
            let [low, high] = bits.to_le_bytes();
            bus.send(0x20, BASE, &[0x1B, strip as u8, low, high, 0, 0])?;
        }
        self.at = Some(bus.io.now());
        self.shown = Some(colors);
        Ok(())
    }
}

/// The rim's lights Candela drives.
enum Lights {
    None,
    Colours(Vec<RimZone>),
    Es(EsLights),
}

struct Wheel {
    bus: Bus,
    info: DeviceInfo,
    zones: Vec<ZoneInfo>,
    notes: Vec<String>,
    lights: Lights,
    bars: Option<Bars>,
    /// The addresses asked whether a rim is there: its own, both while there is
    /// none, or neither.
    asked: &'static [u8],
    rim_there: bool,
    shows_stored: bool,
    active: bool,
    /// It was stopped: a start after that is a new connection (section 7.5), as the
    /// rim may be another one.
    stopped: bool,
    frame: Vec<Rgb>,
    beat: Option<Instant>,
    /// Heartbeats in a row without an answer, the last one included.
    unanswered: u32,
    lost: Option<&'static str>,
}

impl Wheel {
    fn new(
        io: Box<dyn SerialIo>,
        pid: u16,
        id: String,
        location: String,
        serial: Option<String>,
    ) -> Result<Self, String> {
        let mut bus = Bus {
            io,
            reader: Reader::default(),
            wrote: None,
            failures: 0,
        };
        let who = identify(&mut bus, take_rim_answered(&location))
            .map_err(|e| format!("it doesn't answer ({e})"))?
            .ok_or("it doesn't answer as a MOZA base does; it is left alone")?;
        let base = match &who.base {
            _ if pid == HUB_PID => "Universal Hub".to_string(),
            Some(b) => b.clone(),
            None => "wheel base".to_string(),
        };

        let row = |name: &str, n: usize| ZoneInfo::new(name, n, ZoneLayout::Linear);
        let mut zones = Vec::new();
        let mut notes =
            vec!["Untested. Never touches force feedback or anything stored on the wheel.".into()];
        let mut asked: &[u8] = &[RIM, ES_RIM];
        let mut lights = Lights::None;
        let mut rim_name = None;
        match &who.rim {
            Rim::Colours {
                name,
                rpm,
                buttons,
                known,
            } => {
                asked = &[RIM];
                rim_name = Some(name.clone());
                zones.push(row("Rev lights", usize::from(*rpm)));
                let rev: Vec<u8> = (0..*rpm).collect();
                let window = (1u32 << *rpm) - 1;
                let mut own = vec![RimZone::new(0, rev, window, true)];
                let Buttons { leds, window } = *buttons;
                if !leds.is_empty() {
                    zones.push(row("Buttons", leds.len()));
                    own.push(RimZone::new(1, leds.to_vec(), window, false));
                }
                if !known {
                    notes.push(
                        "Candela doesn't know this rim: it tries ten rev lights, as most rims have."
                            .into(),
                    );
                }
                lights = Lights::Colours(own);
            }
            Rim::Es { name } => {
                asked = &[ES_RIM];
                rim_name = Some(name.clone());
                zones.push(row("Rev lights", 10));
                notes.push("This rim's lights keep their own colours: on or off only.".into());
                lights = Lights::Es(EsLights::default());
            }
            Rim::LeftAlone { name, why, watched } => {
                asked = match *watched {
                    Some(ES_RIM) => &[ES_RIM],
                    Some(_) => &[RIM],
                    None => &[],
                };
                notes.push(format!("{name} rim: not driven, {why}."));
            }
            Rim::None => notes.push("No rim answers.".into()),
        }
        let bars = (who.bar_leds > 0).then(|| {
            for n in 1..=2 {
                zones.push(row(&format!("Light bar {n}"), usize::from(who.bar_leds)));
            }
            Bars {
                leds: (0..who.bar_leds).collect(),
                shown: None,
                at: None,
            }
        });
        Ok(Self {
            bus,
            info: DeviceInfo {
                id,
                name: match rim_name {
                    Some(rim) => format!("{VENDOR} {base} ({rim})"),
                    None => format!("{VENDOR} {base}"),
                },
                vendor: VENDOR.into(),
                kind: DeviceKind::Controller,
                driver: DRIVER.into(),
                location,
                serial,
                firmware: None,
                product: None,
            },
            zones,
            notes,
            lights,
            bars,
            asked,
            rim_there: who.rim != Rim::None,
            shows_stored: who.shows_stored,
            active: false,
            stopped: false,
            frame: Vec::new(),
            beat: None,
            unanswered: 0,
            lost: None,
        })
    }

    /// The device is opened again: it has other lights now.
    fn reopen(&mut self, why: &'static str) -> DeviceError {
        self.lost = Some(why);
        self.lights = Lights::None;
        DeviceError::Disconnected
    }

    /// Reads what came, asks whether the rim is still there, and shows the frame.
    fn work(&mut self) -> DeviceResult<()> {
        if !self.active {
            return Ok(());
        }
        let answered = self
            .bus
            .read_all()?
            .iter()
            .any(|r| self.asked.iter().any(|&a| r.answers(0x00, a, None)));
        if answered {
            self.unanswered = 0;
            if !self.rim_there {
                rim_answered(&self.info.location);
                return Err(self.reopen("a rim was put on; it is opened again with its lights"));
            }
        }
        let now = self.bus.io.now();
        if self
            .beat
            .is_none_or(|t| now.saturating_duration_since(t) >= HEARTBEAT)
        {
            if self.rim_there && self.unanswered >= HEARTBEATS_MISSED {
                return Err(self.reopen("its rim was taken off; it is opened again without it"));
            }
            self.beat = Some(now);
            for &address in self.asked {
                self.bus.send(0x00, address, &[])?;
            }
            self.unanswered += u32::from(!self.asked.is_empty());
        }
        if self.frame.is_empty() {
            return Ok(());
        }
        let mut from = 0;
        let mut take = |n: usize| {
            from += n;
            from - n..from
        };
        match &mut self.lights {
            Lights::None => {}
            Lights::Colours(zones) => {
                for z in zones {
                    let part = &self.frame[take(z.leds.len())];
                    z.show(&mut self.bus, part)?;
                }
            }
            Lights::Es(es) => es.show(&mut self.bus, &self.frame[take(10)])?,
        }
        if let Some(bars) = &mut self.bars {
            bars.show(&mut self.bus, &self.frame[take(2 * bars.leds.len())])?;
        }
        Ok(())
    }
}

impl Device for Wheel {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn capabilities(&self) -> Capabilities {
        let fps = if self.bars.is_some() { 20.0 } else { 30.0 };
        let caps = Capabilities::live(fps).with_keepalive(Duration::from_millis(900));
        self.notes
            .iter()
            .fold(caps, |c, note| c.with_note(note.clone()))
    }

    fn start(&mut self) -> DeviceResult<()> {
        if self.stopped {
            return Err(self.reopen("it is opened again, as its rim may have been changed"));
        }
        self.lost = None;
        self.beat = None;
        self.unanswered = 0;
        self.active = true;
        Ok(())
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        if colors.len() != self.total_leds() {
            return Err(DeviceError::Protocol(
                "a frame of the wrong length for this wheel".into(),
            ));
        }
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

    /// No lights lit hands a rim back to its own look; the bars only need silence.
    fn stop(&mut self) -> DeviceResult<()> {
        let was = std::mem::take(&mut self.active);
        self.stopped |= was;
        self.frame.clear();
        if !was {
            return Ok(());
        }
        match &mut self.lights {
            Lights::None => Ok(()),
            Lights::Colours(zones) => {
                for z in zones.iter().filter(|z| z.at.is_some()) {
                    self.bus.send(0x3F, RIM, &z.mask(0))?;
                }
                Ok(())
            }
            Lights::Es(es) if es.at.is_some() => es.send(&mut self.bus, 0),
            Lights::Es(_) => Ok(()),
        }
    }

    fn lost_because(&self) -> Option<String> {
        self.lost.map(String::from)
    }

    fn warning(&self) -> Option<String> {
        self.shows_stored.then(|| {
            "The rim is set to show its own colours: choose telemetry for its lights in MOZA Pit \
             House or boxflat."
                .into()
        })
    }

    fn sleep_lighting(&self) -> SleepLighting {
        SleepLighting::none(NOTE_FALLS_BACK)
    }
}

/// Opens a base's serial port and asks what is on it.
pub fn open(port: &UsbPort) -> Result<Box<dyn Device>, String> {
    if !SUPPORTED
        .iter()
        .any(|e| (e.vid, e.pid) == (port.vid, Some(port.pid)))
    {
        return Err("not one of the MOZA bases this driver knows".into());
    }
    let io = serial_port::open(port, false, "MOZA Pit House, SimHub and boxflat")?;
    let wheel = Wheel::new(
        io,
        port.pid,
        port.device_id(DRIVER),
        port.path.clone(),
        port.serial.clone(),
    )?;
    Ok(Box::new(wheel))
}
