//! ROCCAT's mice on a cable: the Kone AIMO, Kone AIMO 16K, Kone Pro, Burst Core and
//! Burst Pro with live colours, and the Kone XTD, which takes a few changes a second.
//!
//! **Experimental**, untested on real hardware. Built from section 17 of the
//! clean-room description `docs/protocols/roccat.md` (the section numbers in this
//! folder are that file's; O, E and R are its sources) and Candela's own code.
//!
//! # Which collection
//!
//! The product id decides the model. Every message is a feature report, and Candela
//! talks to the one collection whose report descriptor declares the reports the model
//! needs, with their lengths, report id included: the sources disagree on the
//! interface number (17.2). Reading a descriptor sends the mouse nothing. The mouse is
//! named after the collection detection matched (its id in the settings), so one that
//! couldn't be opened is known by the same id as when it is.
//!
//! | Mouse | Its collection declares |
//! |---|---|
//! | Kone AIMO, Kone AIMO 16K | 0x0E of 6 bytes, 0x0D of 46 |
//! | Kone Pro, Burst Core, Burst Pro | 0x0E of 6 bytes, 0x0D of 11 |
//! | Kone XTD | 0x10 of 16 bytes |
//!
//! # What goes out ([`messages`])
//!
//! The first source's sequence (17.4), with the reads it does:
//!
//! | When | Kone AIMO, AIMO 16K | Kone Pro, Burst Core, Burst Pro | Kone XTD |
//! |---|---|---|---|
//! | Start | read report 0 (3 bytes), then `0E 06 01 01 00 FF` | `0E 06 01 01 00 FF` | nothing |
//! | a frame | `0D 2E`, then red, green, blue and 00 for each of 11 LEDs; then a read of 0x0D (3 bytes) | `0D 0B`, red, green, blue per LED, zeros | `10 10 02 01`, red, green, blue for each of four zones; 110 ms, then the status (3 bytes) until it isn't busy |
//! | Stop, sleep | `0E 06 01 00 00 FF` | `0E 06 01 00 00 FF` | `10 10 00 FF`, zeros, and the status as above |
//!
//! The answers of the reads aren't used: the first source reads them because the
//! maker's program does (question M1). Every report passes [`messages::Gate`] right
//! before it goes out; everything 17.7 forbids is refused there, with all else.
//!
//! # Pace (17.5)
//!
//! A frame goes out only when it changes, at most 20 a second (a careful start, the
//! same as the keyboards'). The Kone XTD waits 110 ms after each write, reads the
//! status, and while it says busy waits again, 110 ms longer each time, at most
//! [`XTD_READS`] reads (about 2.3 s, as long as the keyboards wait); it gets at most
//! [`XTD_FPS`] changes a second, so effects can't flood it.
//!
//! # Not opened
//!
//! The Kone XP, the Kova and the Burst Pro Air: `models::NEVER_OPEN`, which the
//! keyboards share, says why.
//!
//! # Guesses
//!
//! - Whether a mouse shows its own lighting again when it is unplugged without the
//!   switch off isn't known (question M3); Candela sends the switch off (the XTD's
//!   give-back) at every stop and sleep, once something went out that it undoes.
//! - Which of the XTD's four zones is where isn't known (question M5): they are named
//!   Zone 1 to Zone 4, in the order of the message.
//! - The second source sends the XTD live colours only while the active profile's
//!   Talk FX setting is on; whether the mouse ignores them without it isn't known, so
//!   a note says to turn it on if the lights don't change.
//! - The maker's programs drive the same live mode (17.8): while one runs, the service
//!   names it as it does for the keyboards (the mice are ROCCAT's too), and the notes
//!   ask to close it.

mod messages;
#[cfg(test)]
mod tests;

use super::{DRIVER, Status, models, pause, protocol};
use crate::hid_lamparray::descriptor::Kind as Report;
use crate::hid_util::{self, HidIo, classify};
use crate::laptop_usb::{open_lighting, report_len};
use crate::read_only::describe;
use crate::SupportedDevice;
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceResult, Resend, Rgb, SleepLighting, SleepShow,
    ZoneInfo, ZoneLayout,
};
use hidapi::HidApi;
use messages::{FIRST, FRAME, Gate, LOOK_LEN, STATUS_LEN};
use std::time::{Duration, Instant};

const VENDOR: &str = "ROCCAT";

/// Frames a second, at most (17.5: a careful start).
const FPS: f32 = 20.0;
/// Changes a second the Kone XTD gets, at most: each takes a write and at least 110 ms
/// (17.5), so about 9 would be its limit.
pub(super) const XTD_FPS: f32 = 4.0;
/// The XTD's status reads after a write, at most: after 110 ms, then 220, 330, 440,
/// 550 and 660 ms more while it says busy, about 2.3 s in all.
pub(super) const XTD_READS: usize = 6;

/// The sleep choice that hands the mouse back to its own lighting.
const OWN_LIGHTING: &str = "own-lighting";

const NOTE_LIVE: &str = "Untested. Candela saves nothing on the mouse: it switches the mouse to \
    colours from the PC, and back to its own lighting when Candela stops.";
const NOTE_XTD: &str = "Untested. Candela saves nothing on the mouse. It takes a few colour changes a \
    second at most, so moving effects look slow on it; when Candela stops, it gets its own lighting back.";
const NOTE_XTD_ZONES: &str = "Which of the four zones is where isn't known yet.";
const NOTE_XTD_TALK_FX: &str = "If the lights don't change, turn on Talk FX in the mouse's profile (in \
    ROCCAT's software).";
const NOTE_SWARM: &str = "Turtle Beach Swarm II (or the older ROCCAT Swarm) drives this mouse too: \
    close it before Candela takes over, or the two send colours in turn.";
const NOTE_SLEEP: &str = "When the PC sleeps, Candela gives the mouse its own lighting back, so off \
    and dimmed aren't offered.";

/// How a mouse takes its colours (17.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    /// The Kone AIMO and AIMO 16K: frames of 46 bytes, 11 LEDs of four bytes.
    Aimo,
    /// The Kone Pro and the Burst: frames of 11 bytes, this many LEDs of three.
    Short(u8),
    /// The Kone XTD: one live-colour report for four zones, no switch.
    Xtd,
}

/// One mouse of section 17.1 that Candela drives.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Model {
    pub pid: u16,
    pub name: &'static str,
    pub kind: Kind,
    /// Its zones in the order of the frame's LEDs (17.6), with their LED counts.
    pub parts: &'static [(&'static str, usize)],
}

impl Model {
    pub fn leds(&self) -> usize {
        self.parts.iter().map(|&(_, n)| n).sum()
    }

    fn fps(&self) -> f32 {
        if self.kind == Kind::Xtd { XTD_FPS } else { FPS }
    }
}

const AIMO_PARTS: &[(&str, usize)] =
    &[("Scroll wheel", 1), ("Left strip", 4), ("Right strip", 4), ("Lower left", 1), ("Lower right", 1)];

/// The lead's decisions 1 and 2 (17.1), by the product ids under ROCCAT's vendor id.
pub(super) const MICE: &[Model] = &[
    Model { pid: 0x2E27, name: "Kone AIMO", kind: Kind::Aimo, parts: AIMO_PARTS },
    // "Exactly as the AIMO" (E calls it the remastered AIMO).
    Model { pid: 0x2E2C, name: "Kone AIMO 16K", kind: Kind::Aimo, parts: AIMO_PARTS },
    Model { pid: 0x2C88, name: "Kone Pro", kind: Kind::Short(2), parts: &[("Left button", 1), ("Right button", 1)] },
    Model { pid: 0x2DE6, name: "Burst Core", kind: Kind::Short(1), parts: &[("Scroll wheel", 1)] },
    Model { pid: 0x2DE1, name: "Burst Pro", kind: Kind::Short(2), parts: &[("Scroll wheel", 1), ("Logo", 1)] },
    // Not `2ee2`, the Vulcan II Max keyboard (section 2).
    Model {
        pid: 0x2E22,
        name: "Kone XTD",
        kind: Kind::Xtd,
        parts: &[("Zone 1", 1), ("Zone 2", 1), ("Zone 3", 1), ("Zone 4", 1)],
    },
];

const fn entry(m: &Model) -> SupportedDevice {
    SupportedDevice {
        driver: DRIVER,
        vendor: VENDOR,
        name: m.name,
        vid: models::ROCCAT,
        pid: Some(m.pid),
        // Any of its collections: `open` looks for the one that declares its reports.
        interface: None,
        usage_page: None,
        usage: None,
        collection: None,
        experimental: true,
    }
}

pub(super) const ENTRIES: [SupportedDevice; MICE.len()] = {
    let mut out = [entry(&MICE[0]); MICE.len()];
    let mut i = 1;
    while i < MICE.len() {
        out[i] = entry(&MICE[i]);
        i += 1;
    }
    out
};

/// The mouse with exactly these USB ids, if Candela drives it.
pub(super) fn find(vid: u16, pid: u16) -> Option<&'static Model> {
    if vid != models::ROCCAT || models::never_open(vid, pid).is_some() {
        return None;
    }
    MICE.iter().find(|m| m.pid == pid)
}

/// Whether a collection's report descriptor declares every feature report `model`
/// needs, each with its length (17.2).
fn takes(model: &Model, descriptor: &[u8]) -> Result<(), String> {
    let missing: Vec<String> = messages::needs(model.kind)
        .iter()
        .filter(|&&(id, len)| report_len(descriptor, Report::Feature, id) != Some(len))
        .map(|&(id, len)| format!("{id:02X} of {len} bytes"))
        .collect();
    if missing.is_empty() {
        Ok(())
    } else {
        Err(format!("no collection of it declares the feature reports {}", missing.join(", ")))
    }
}

/// The pauses of 17.4 and 17.5; tests make them shorter.
#[derive(Clone, Copy, Debug)]
struct Timing {
    /// From one frame to the next, at least.
    frame_gap: Duration,
    /// The XTD: after a write, before the first status read, and what each further
    /// wait adds.
    settle: Duration,
}

impl Timing {
    fn real(model: &Model) -> Self {
        Self {
            frame_gap: Duration::from_secs_f64(1.0 / f64::from(model.fps())),
            settle: Duration::from_millis(110),
        }
    }
}

/// The XTD's waits between its status reads while it says busy, for a first wait of
/// `step`: twice, three times … as long (220, 330 … ms).
fn xtd_waits(step: Duration) -> impl Iterator<Item = Duration> {
    (2..).map(move |k| step * k).take(XTD_READS - 1)
}

/// The mouse's collection and the allow-list: the only way to it.
struct Port<I: HidIo> {
    io: I,
    gate: Gate,
}

impl<I: HidIo> Port<I> {
    /// The only write: `bytes` must pass the gate right before they go out.
    fn send(&mut self, bytes: &[u8]) -> DeviceResult<()> {
        self.gate
            .check(bytes)
            .map_err(|why| DeviceError::Protocol(format!("Candela refused to send it: {why}")))?;
        self.io.send_feature_report(bytes).map_err(classify)?;
        self.gate.sent(bytes);
        Ok(())
    }

    /// One read of feature report `id` into `len` bytes: the reply.
    fn get(&mut self, id: u8, len: usize) -> DeviceResult<Vec<u8>> {
        self.gate
            .check_read(id, len)
            .map_err(|why| DeviceError::Protocol(format!("Candela refused to read it: {why}")))?;
        let mut buf = vec![0u8; len];
        buf[0] = id;
        let n = self.io.get_feature_report(&mut buf).map_err(classify)?;
        buf.truncate(n.min(len));
        Ok(buf)
    }
}

/// An opened ROCCAT mouse.
pub(super) struct Mouse<I: HidIo> {
    port: Port<I>,
    model: &'static Model,
    info: DeviceInfo,
    zones: Vec<ZoneInfo>,
    started: bool,
    /// Something went out since Start that Stop undoes: the switch, or the XTD's live
    /// colour (also when its write failed: the mouse may have taken it).
    owed: bool,
    /// The report the mouse shows as far as Candela knows; `None`: the next frame
    /// goes out whatever it holds.
    shown: Option<Vec<u8>>,
    /// The last colours, sent again at Start.
    last: Option<Vec<Rgb>>,
    last_frame: Option<Instant>,
    timing: Timing,
}

impl<I: HidIo> Mouse<I> {
    fn new(port: Port<I>, model: &'static Model, info: DeviceInfo, timing: Timing) -> Self {
        let zones = model
            .parts
            .iter()
            .map(|&(name, n)| ZoneInfo::new(name, n, if n == 1 { ZoneLayout::Single } else { ZoneLayout::Linear }))
            .collect();
        Self {
            port,
            model,
            info,
            zones,
            started: false,
            owed: false,
            shown: None,
            last: None,
            last_frame: None,
            timing,
        }
    }

    /// A read whose answer isn't used (17.4); only an unplugged mouse is an error.
    fn look(&mut self, id: u8) -> DeviceResult<()> {
        match self.port.get(id, LOOK_LEN) {
            Ok(reply) => tracing::debug!("{}: report {id:02X} answered {reply:02X?}", self.info.name),
            Err(DeviceError::Disconnected) => return Err(DeviceError::Disconnected),
            Err(e) => tracing::debug!("{}: reading report {id:02X} failed: {e}", self.info.name),
        }
        Ok(())
    }

    /// The XTD after a write (17.4): 110 ms, then the status until it isn't busy,
    /// each wait 110 ms longer than the last, at most [`XTD_READS`] reads.
    fn settle(&mut self) -> DeviceResult<()> {
        pause(self.timing.settle);
        let name = self.info.name.clone();
        let waits = xtd_waits(self.timing.settle);
        super::wait_while_busy(&name, waits, || match self.port.get(protocol::STATUS, STATUS_LEN) {
            Ok(reply) => {
                let status = protocol::status(&reply);
                if let Some(Status::Other(state)) = status {
                    tracing::debug!("{name}: its status says {state:02X} (00 and 02 are errors)");
                }
                Ok(status)
            }
            Err(DeviceError::Disconnected) => Err(DeviceError::Disconnected),
            Err(e) => {
                tracing::debug!("{name}: reading its status failed: {e}");
                Ok(None)
            }
        })
    }

    /// Sends the frame for `colours` when it differs from what the mouse shows, no
    /// sooner than the frame gap after the last one, and what follows a frame.
    fn send_frame(&mut self, colours: &[Rgb]) -> DeviceResult<()> {
        let report = messages::frame(self.model.kind, colours);
        if self.shown.as_ref() == Some(&report) {
            return Ok(());
        }
        if let Some(last) = self.last_frame {
            pause(self.timing.frame_gap.saturating_sub(last.elapsed()));
        }
        self.shown = None;
        self.last_frame = Some(Instant::now());
        if self.model.kind == Kind::Xtd {
            self.owed = true;
        }
        self.port.send(&report)?;
        self.shown = Some(report);
        match self.model.kind {
            Kind::Aimo => self.look(FRAME),
            Kind::Short(_) => Ok(()),
            Kind::Xtd => self.settle(),
        }
    }

    /// Gives the mouse its own lighting back, if something went out that needs it.
    fn hand_back(&mut self) -> DeviceResult<()> {
        self.started = false;
        self.shown = None;
        if !std::mem::take(&mut self.owed) {
            return Ok(());
        }
        if self.model.kind == Kind::Xtd {
            self.port.send(&messages::give_back())?;
            return self.settle();
        }
        self.port.send(&messages::switch(false))
    }
}

impl<I: HidIo> Device for Mouse<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn capabilities(&self) -> Capabilities {
        let caps = Capabilities::live(self.model.fps());
        if self.model.kind == Kind::Xtd {
            caps.with_note(NOTE_XTD).with_note(NOTE_XTD_TALK_FX).with_note(NOTE_SWARM).with_note(NOTE_XTD_ZONES)
        } else {
            caps.with_note(NOTE_LIVE).with_note(NOTE_SWARM)
        }
    }

    /// The first source's start (17.4): on the AIMO the read of report 0, then the
    /// switch; the XTD needs nothing. Then the last colours, if there are any.
    fn start(&mut self) -> DeviceResult<()> {
        self.started = true;
        self.shown = None;
        match self.model.kind {
            Kind::Aimo => {
                self.look(FIRST)?;
                self.owed = true;
                self.port.send(&messages::switch(true))?;
            }
            Kind::Short(_) => {
                self.owed = true;
                self.port.send(&messages::switch(true))?;
            }
            Kind::Xtd => {}
        }
        match self.last.clone() {
            Some(colours) => self.send_frame(&colours),
            None => Ok(()),
        }
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        if colors.len() != self.model.leds() {
            return Err(DeviceError::Protocol(format!(
                "frame has {} colours, expected {}",
                colors.len(),
                self.model.leds()
            )));
        }
        self.last = Some(colors.to_vec());
        if !self.started {
            return Ok(());
        }
        self.send_frame(colors)
    }

    fn resend(&self) -> Resend {
        // Each of the XTD's writes holds it for 110 ms and more.
        if self.model.kind == Kind::Xtd { Resend::SLOW } else { Resend::DEFAULT }
    }

    fn forget_shown(&mut self) {
        self.shown = None;
    }

    /// The lead's decision: at a sleep, as at a stop, the switch goes off.
    fn sleep_lighting(&self) -> SleepLighting {
        SleepLighting::none(NOTE_SLEEP).with_effect(OWN_LIGHTING, "Its own lighting")
    }

    fn show_sleep(&mut self, show: &SleepShow<'_>) -> DeviceResult<()> {
        match *show {
            SleepShow::Effect(OWN_LIGHTING) => self.hand_back(),
            _ => Err(DeviceError::Unsupported("only its own lighting".into())),
        }
    }

    fn stop(&mut self) -> DeviceResult<()> {
        self.hand_back()
    }
}

/// Opens `model` on the collection of `info`'s device that declares its reports.
/// Nothing is sent yet.
pub(super) fn open(
    api: &HidApi,
    info: &hidapi::DeviceInfo,
    model: &'static Model,
) -> Result<Box<dyn Device>, String> {
    let (io, _found, ()) =
        open_lighting(api, info, |_| true, |d| takes(model, d)).map_err(|e| format!("{VENDOR} {}: {e}", model.name))?;
    // Named after `info`, the collection detection matched, not the one it talks to:
    // detection gives the settings that id too (`crate::Detected::ids`), also when the
    // mouse can't be opened.
    let named = describe(info, hid_util::device_id(DRIVER, info), (VENDOR, model.name), DeviceKind::Mouse, DRIVER);
    let port = Port {
        io,
        gate: Gate::new(Some(model.kind)),
    };
    Ok(Box::new(Mouse::new(port, model, named, Timing::real(model))))
}
