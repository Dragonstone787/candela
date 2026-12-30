//! ROCCAT and Turtle Beach keyboards with AIMO lighting, over HID: the Magma family
//! by zones, the Pyro, the Vulcan 100, 120, 121, 122 and TKL, the Vulcan Pro, Vulcan
//! TKL Pro and Vulcan II family by key. And ROCCAT's two wireless devices, the Vulcan
//! II Mini Air and the Kone Pro Air mouse, which speak protocols of their own: see
//! [`air`]; and ROCCAT's mice on a cable, the Kone AIMO, Kone AIMO 16K, Kone Pro,
//! Kone XTD, Burst Core and Burst Pro: see [`mice`]. The rest of this page is about
//! the keyboards on a cable.
//!
//! Written from the clean-room description `docs/protocols/roccat.md` (the section
//! numbers below are that file's) and Candela's own code. Every keyboard is
//! experimental until it has been tried; the Magma, the owner's, comes first.
//!
//! # Protocol
//!
//! Each keyboard has two collections Candela opens: the control collection
//! (interface 1, usage page 0xFF01, usage 0x0001), which takes feature reports,
//! and the colour collection (interface 3, usage page 0xFF00, usage 0x0001), which
//! takes 64-byte output reports (section 3). Candela first looks for both by what
//! their report descriptors declare: the control collection the feature reports below
//! with their lengths (on generation 1 at least those lengths), the colour collection
//! 64-byte output reports without a report id. One source puts the Vulcan 100,
//! 120-series and TKL's collections on other usage pages and the Turtle Beach Vulcan
//! II TKL Pro's colours on interface 4 (section 17.11); nobody has checked, so either
//! place does. Where that finds no answer (Windows rebuilds the descriptors, and nobody
//! has seen whether it keeps each report's length), Candela opens the two at the
//! places above, as it did before it read descriptors. A keyboard is named after its
//! control collection at that place, so it keeps its settings. What Candela sends and
//! reads ([`protocol`]):
//!
//! | Report | Where | What |
//! |---|---|---|
//! | read 0x09 | control | firmware version (the frame length's byte order) and the layout hint |
//! | read 0x04 | control | busy or ready, before the switch |
//! | read 0x0E | control | whether software control is on |
//! | write `0E 05 01 00 00` / `0E 05 00 00 00` | control | software control on and off, never saved |
//! | read 0x05 | control | the active profile, Magma family with the option below only |
//! | write `11 1A <profile> 0B 01 45 00 …` | control | the saved effect made dark custom: Magma family, the option below, at most once per Start (section 11.1) |
//! | `A1 <n> <length> <colours>` | colour | one frame, in 1 to 9 reports (section 4) |
//!
//! That is generation 2. The product id decides the model, and with it the
//! generation, before anything is sent: report ids mean other things on each (section
//! 2). The Turtle Beach Vulcan TKL (`10f5:5023`), the second Turtle Beach Vulcan II
//! TKL Pro id (`10f5:5009`), the Horde AIMO, the KP7 keypad (which has a driver of its
//! own, `turtle_beach_kp7`) and every other id on section 2's never-open list are
//! refused by their real ids, also through a device rule.
//!
//! # Generation 1: the Vulcan 100, 120, 121, 122 and TKL (section 16.7)
//!
//! The same two collections, with other messages:
//!
//! | Report | Where | What |
//! |---|---|---|
//! | read 0x04, 3 bytes | control | busy or ready, before the first switch and 150 ms after each |
//! | write `15 00 01` / `15 00 00` | control | a program runs, or is gone |
//! | write `13 08 01 00 …` / `13 08 00 00 …` | control | live colours on, or off |
//! | `A1 01 01 B4 <colours>`, seven reports | colour | one frame; only its first report has a header |
//!
//! Start turns the two on in this order and Stop turns them off in the reverse one,
//! nothing else sends them. A frame's reports go out 1 ms apart, frames at least
//! 33 ms apart. Nothing says that these keyboards answer the information or how their
//! switches are read back, so Candela asks for neither: it doesn't know their firmware
//! or key layout (the user chooses it), nor whether another program turned live
//! colours off.
//!
//! # Saved only when the owner asks
//!
//! Every report passes [`gate::Gate`] right before the port writes it: the switch
//! and this model's colour reports, and nothing else (section 11) unless the owner
//! of a Magma, Turtle Beach Magma or Magma Mini turns on "Take over the saved
//! effect" (off by default). On the owner's Magma (firmware 1.08) Candela's
//! colours show with the option on and didn't with it off (2026-12-23), so the
//! keyboard shows frames only while its active profile's saved effect lets it, as
//! "custom" does (section 11.1, open question 1); the Turtle Beach Magma and the
//! Magma Mini are untested. With the option on, Start reads the active profile
//! (0x05) after the switch and before the first frame, and writes that profile's
//! stored lighting (0x11) once as a dark custom effect:
//! `11 1A <profile> 0B 01 45`, zeros, the checksum of section 5. That one report
//! replaces the effect the owner had there (whether it also
//! survives a power cut isn't known: Turtle Beach lists the Magma without on-board
//! memory); Candela can't read the old one back (that needs the forbidden page
//! selector), so it can't restore it, and after Stop the keyboard stays dark until
//! an effect is chosen again in Swarm II. It is written at most once per Start, not
//! when the switch is taken back, not when Candela already wrote the same profile
//! last, in this run or an earlier one (by the device's port, [`Replaced`]; turning
//! the option off lets the next run of the service write it again), never on a per-key board,
//! and Stop writes nothing new. Every other 0x11 is refused by the gate, and the
//! keyboard's brightness is never sent: Candela scales the colours itself.
//!
//! # Sequences (section 7)
//!
//! Opening finds both collections, reads 0x09 and then 0x0E (only logged: another
//! program may have left software control on). Starting reads the status until
//! the keyboard isn't busy, turns software control on, waits 20 ms and sends the
//! frame (with the option above, the profile read, the stored lighting and status
//! reads until the keyboard isn't busy come between the switch and the frame).
//! Frames go out only when they change, at most 30 a second, all reports of
//! one back to back, and the service sends the current one again about once a
//! second. Stopping turns software control off, and the keyboard shows the
//! lighting stored in its active profile again. A wake or a replug runs Start
//! again (the service stops and starts the device, or opens it afresh).
//!
//! # Guesses and quirks
//!
//! - The frame length takes two bytes on every per-key board; it goes low byte
//!   first up to firmware 1.15 and high byte first from 1.16, except on the Vulcan
//!   II Mini (always low first). When such a board doesn't tell its firmware,
//!   Candela leaves it dark rather than guess (section 14).
//! - While running, the switch is read every 5 seconds; when another program
//!   turned software control off (section 12, open question 11), Start runs again
//!   before the frame (section 14).
//! - Whether frames show while the active profile's stored effect is static or
//!   wave is open (question 1): unless the owner turns the option above on,
//!   Candela doesn't write the stored lighting to make sure; it tells the user
//!   what to choose in Swarm II, or to turn the option on.
//! - A failed or unusable profile read (anything but 0 to 4) skips the write; a
//!   write that fails is logged. Either way the frames go on.
//! - Turning the option on while Candela drives the keyboard runs Start again
//!   right away (status, switch, the write, the frame), rather than waiting for
//!   the next Start; section 14 asks whether that is right.
//! - The key layout comes from the information reply where section 4 places it
//!   (byte 6; none on the Pyro), as a hint; the user can choose another. The
//!   ANSI and Japanese numbers are section 16.2's.
//! - Feature reads that fail are tried once more after 100 ms, for a few hundred
//!   milliseconds right after the keyboard was found (section 8), then Candela
//!   carries on without the value. On Windows a short read that is refused goes
//!   again with a 9-byte buffer (section 3).
//! - The event reports on interface 1 (key presses among them) are never read.

use crate::SupportedDevice;
use crate::descriptors::Opened;
use crate::device_nodes;
use crate::hid_lamparray::descriptor::{Field, Kind};
use crate::hid_util::{self, HidIo, classify};
use crate::own_lighting::OwnLighting;
use candela_core::device::OPTION_GROUP_OUTPUT;
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceOption, DeviceResult,
    OPTION_GROUP_LAYOUT, Resend, Rgb, SleepLighting, SleepShow, ZoneInfo,
};
use hidapi::HidApi;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

mod air;
mod gate;
mod layout;
mod mice;
mod models;
mod protocol;
#[cfg(test)]
mod tests;

use gate::Gate;
use models::{Family, Lighting, Model};
/// The ids this driver never opens, for the rules' registry ([`crate::rules::NEVER_OPEN`]).
pub(crate) use models::NEVER_OPEN;
use protocol::{
    INFO, INFO_LEN, LIVE, LIVE_LEN, Out, PROFILE, PROFILE_LEN, PROFILES, PROGRAM, PROGRAM_LEN, REPORT_LEN, STATUS,
    STATUS_LEN, STATUS_LEN_FIRST, SWITCH, SWITCH_LEN, Status, WIDE_LEN,
};

/// Driver name used in [`SupportedDevice::driver`].
pub const DRIVER: &str = "roccat";

/// Every source finds a keyboard's control collection on interface 1 (sections 2 and
/// 17.11), on one usage page or another: a keyboard's entry matches that interface,
/// and [`choose`] finds both collections.
const CONTROL_INTERFACE: i32 = 1;
/// Section 2's places of a keyboard's two collections (interface, usage page, usage),
/// the only ones the driver looked at before it read report descriptors: control on
/// interface 1, 0xFF01:0x0001; colours on interface 3, 0xFF00:0x0001.
const OLD_CONTROL: (i32, u16, u16) = (CONTROL_INTERFACE, 0xFF01, 0x0001);
const OLD_COLOUR: (i32, u16, u16) = (3, 0xFF00, 0x0001);
/// The HID usage page of LampArray collections (Windows Dynamic Lighting).
const LAMP_ARRAY_PAGE: u16 = 0x59;

const DEVICES: usize = models::MODELS.len() + air::ENTRIES.len() + mice::ENTRIES.len();
const SUPPORTED_ALL: [SupportedDevice; DEVICES] = supported();

/// Devices handled by this driver (section 2), one entry per USB id: the keyboards on
/// a cable matched on interface 1, then the wireless devices, then the mice on a cable
/// (section 17), matched on any of their collections.
pub const SUPPORTED: &[SupportedDevice] = &SUPPORTED_ALL;

const fn supported() -> [SupportedDevice; DEVICES] {
    let mut out = [models::MODELS[0].supported(DRIVER); DEVICES];
    let mut i = 1;
    while i < models::MODELS.len() {
        out[i] = models::MODELS[i].supported(DRIVER);
        i += 1;
    }
    let air = models::MODELS.len() + air::ENTRIES.len();
    while i < air {
        out[i] = air::ENTRIES[i - models::MODELS.len()];
        i += 1;
    }
    while i < DEVICES {
        out[i] = mice::ENTRIES[i - air];
        i += 1;
    }
    out
}

/// At most 30 frames a second (section 8).
const MAX_FPS: f32 = 30.0;
/// Status reads before the switch while the keyboard is busy, at most (section 7).
const STATUS_READS: usize = 100;
/// A failed read is tried this many times more (section 8: once after 100 ms)...
const RETRIES: usize = 1;
/// ... and right after the keyboard was found, for a few hundred milliseconds,
/// since it may still be starting up (section 8, "Plugging in").
const RETRIES_PLUGGED_IN: usize = 3;
/// While running, the switch is read this often, to turn it on again when another
/// program turned it off (section 12; section 14 asks whether that is right).
const SWITCH_CHECK_EVERY: Duration = Duration::from_secs(5);
/// The service sends a still frame again this often (section 7: "about once a
/// second does no harm and repairs a lost frame").
const RESEND_EVERY: Duration = Duration::from_secs(1);
/// Between the seven reports of a generation-1 frame (section 16.7).
const REPORT_GAP: Duration = Duration::from_millis(1);

/// The "Key layout" option of the boards with two key tables.
const OPT_LAYOUT: &str = "key_layout";
const LAYOUT_AUTO: &str = "Automatic";
/// The sleep choice that hands the keyboard back to its stored lighting.
const OWN_LIGHTING: &str = "own-lighting";

const NOTE_SAVES_NOTHING: &str = "Candela saves nothing on the keyboard. It turns the keyboard's \
    software control on and sends colours, which the keyboard forgets when it loses power; when \
    Candela stops, it turns software control off and the keyboard shows the lighting stored in its \
    active profile again.";
/// The one note of generation 1.
const NOTE_FIRST: &str = "Untested. Candela saves nothing on the keyboard. Close ROCCAT Swarm first.";
const NOTE_SWARM: &str = "Turtle Beach Swarm II (or the older ROCCAT Swarm) drives this keyboard \
    too: close it before Candela takes over, or the two send colours in turn.";
const NOTE_STREAMED_EFFECT: &str = "If Candela's colours don't show, open Swarm II, choose an \
    effect it plays on the keyboard from the PC, such as AIMO, then close Swarm II and start \
    Candela's lighting again. Candela doesn't change the effect stored in the keyboard itself, \
    since that is saved on it.";
/// The note above for the Magma family, which has the option.
const NOTE_STREAMED_EFFECT_ZONES: &str = "If Candela's colours don't show, the effect saved on the \
    keyboard is probably one it plays by itself, such as static. Either turn on Take over the \
    saved effect, which makes it a dark custom effect when Candela starts (this works on a ROCCAT \
    Magma), or open Swarm II, choose an effect it plays on the keyboard from the PC, such as AIMO, \
    then close Swarm II and start Candela's lighting again. Unless you turn that \
    option on, Candela doesn't change the effect saved on the keyboard.";
/// Instead of [`NOTE_SAVES_NOTHING`] while the option is on.
const NOTE_REPLACES_SAVED: &str = "Take over the saved effect is on: when Candela starts, it turns \
    the keyboard's software control on and replaces the effect saved for its active profile with \
    a dark custom one, once. After Candela stops, the keyboard stays dark until you choose an \
    effect again in Swarm II; whether that is still so once the keyboard has lost power isn't \
    known. If you chose an effect in Swarm II since and Candela's colours don't show, turn the \
    option off and on and restart Candela. The colours Candela sends are not saved.";

/// The Magma family's option of section 11.1.
const OPT_TAKE_OVER: &str = "take_over_saved_effect";
const TAKE_OVER_LABEL: &str = "Take over the saved effect";
const TAKE_OVER_HELP: &str = "On a ROCCAT Magma, Candela's colours show with this on and didn't \
    with it off: the keyboard's saved effect has to be \"custom\". Turning this on replaces the \
    effect saved on the keyboard for its active profile with a dark custom one. Candela can't put \
    the old one back: choose it again in Swarm II if you want it. After Candela \
    stops, the keyboard stays dark until then.";
const NOTE_BRIGHTNESS: &str = "Candela sets the brightness through the colours it sends. If the \
    keyboard was dimmed with its own keys or in Swarm II, Candela's colours may look dimmer too; \
    Candela leaves that setting alone.";
const NOTE_MAX: &str = "The palm rest's 16 LEDs follow an order nobody has checked yet.";

/// The pauses of sections 7 and 8.
#[derive(Clone, Copy, Debug)]
struct Timing {
    /// Between two status reads while the keyboard is busy: 25 ms.
    busy: Duration,
    /// Before a failed read goes again: 100 ms.
    retry: Duration,
    /// After the switch, before the first frame: at least 20 ms.
    after_switch: Duration,
    /// After each switch of generation 1, before its status read: 150 ms.
    after_first: Duration,
    /// From one frame to the next, at least: 30 a second.
    frame_gap: Duration,
}

impl Timing {
    const REAL: Timing = Timing {
        busy: Duration::from_millis(25),
        retry: Duration::from_millis(100),
        after_switch: Duration::from_millis(20),
        after_first: Duration::from_millis(150),
        frame_gap: Duration::from_micros(33_334),
    };
}

fn pause(d: Duration) {
    if !d.is_zero() {
        std::thread::sleep(d);
    }
}

/// Reads the status with `read` until the device isn't busy, pausing for the next of
/// `waits` before each further read, then goes on whatever it says (section 5; 17.3
/// for the mice, which answer the same way). Only 0x03 is busy. When the waits run
/// out or the status can't be read, Candela goes on too; only an unplugged device is
/// an error. The keyboards and [`mice`] share it.
fn wait_while_busy(
    name: &str,
    waits: impl IntoIterator<Item = Duration>,
    mut read: impl FnMut() -> DeviceResult<Option<Status>>,
) -> DeviceResult<()> {
    let mut waits = waits.into_iter();
    let mut reads = 0;
    loop {
        reads += 1;
        match read()? {
            Some(Status::Busy) => match waits.next() {
                Some(wait) => pause(wait),
                None => {
                    tracing::info!("{name}: still busy after {reads} status reads; going on");
                    return Ok(());
                }
            },
            Some(_) => return Ok(()),
            None => {
                tracing::info!("{name}: its status couldn't be read; going on");
                return Ok(());
            }
        }
    }
}

/// Time source for the switch check; tests swap in a manual clock.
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

/// Which profile each keyboard last had its saved effect replaced for, by device id
/// (the USB port: the Magma has no serial), so a replug, a wake, reopening the device
/// or a restart of the service doesn't write it again (section 11.1). Tests make
/// their own.
#[derive(Clone, Default)]
struct Replaced {
    /// In this run of the service.
    run: Arc<Mutex<HashMap<String, u8>>>,
    /// Also in earlier ones, until the option is turned off.
    kept: OwnLighting,
}

impl Replaced {
    /// The service's one memory.
    fn service() -> Self {
        static RUN: OnceLock<Arc<Mutex<HashMap<String, u8>>>> = OnceLock::new();
        Self { run: RUN.get_or_init(Arc::default).clone(), kept: OwnLighting::service() }
    }

    fn key(id: &str) -> String {
        format!("{id}/replaced")
    }

    fn get(&self, id: &str) -> Option<u8> {
        let run = self.run.lock().unwrap_or_else(|e| e.into_inner()).get(id).copied();
        run.or_else(|| self.kept.kept(&Self::key(id)))
    }

    fn set(&self, id: &str, profile: u8) {
        self.run.lock().unwrap_or_else(|e| e.into_inner()).insert(id.to_string(), profile);
        self.kept.keep(&Self::key(id), &profile);
    }

    /// The option was turned off: the next run of the service may write again.
    fn turned_off(&self, id: &str) {
        self.kept.put_back(&Self::key(id));
    }
}

/// The keyboard's two collections and the allow-list: the only way to it.
struct Link<I: HidIo> {
    control: I,
    colour: I,
    gate: Gate,
    /// Windows: a short read refused at its own length goes again into 9 bytes
    /// (section 3).
    wide_retry: bool,
}

impl<I: HidIo> Link<I> {
    fn new(control: I, colour: I, gate: Gate, wide_retry: bool) -> Self {
        Self {
            control,
            colour,
            gate,
            wide_retry,
        }
    }

    /// The only write: `out` must pass the gate right before it goes out.
    fn send(&mut self, out: &Out) -> DeviceResult<()> {
        self.gate
            .check(out)
            .map_err(|why| DeviceError::Protocol(format!("Candela refused to send it: {why}")))?;
        let sent = match out {
            Out::Feature(bytes) => self.control.send_feature_report(bytes),
            Out::Output(bytes) => self.colour.write(bytes).map(drop),
            Out::Whole(reports) => reports.iter().enumerate().try_for_each(|(i, report)| {
                if i > 0 {
                    pause(REPORT_GAP);
                }
                self.colour.write(report).map(drop)
            }),
        }
        .map_err(classify);
        if sent.is_ok() {
            self.gate.sent(out);
        }
        sent
    }

    /// One read of feature report `id`, `len` bytes with the id: the reply.
    fn get(&mut self, id: u8, len: usize) -> DeviceResult<Vec<u8>> {
        self.gate
            .check_read(id, len)
            .map_err(|why| DeviceError::Protocol(format!("Candela refused to read it: {why}")))?;
        let mut buf = vec![0u8; len];
        buf[0] = id;
        match self.control.get_feature_report(&mut buf).map_err(classify) {
            Ok(n) => {
                buf.truncate(n.min(len));
                Ok(buf)
            }
            Err(DeviceError::Io(e)) if self.wide_retry && len < WIDE_LEN => {
                tracing::debug!("reading report {id:02X} into {len} bytes failed ({e}); trying 9");
                self.get(id, WIDE_LEN)
            }
            Err(e) => Err(e),
        }
    }
}

/// Where the keyboard was found.
struct Meta {
    id: String,
    location: String,
    serial: Option<String>,
}

/// An opened ROCCAT or Turtle Beach keyboard.
pub struct Roccat<I: HidIo> {
    link: Link<I>,
    model: &'static Model,
    info: DeviceInfo,
    /// The firmware version of the information reply (106 is 1.06), if read.
    firmware: Option<u8>,
    /// The frame length goes high byte first (two-byte lengths only).
    high_first: bool,
    /// The key arrangement the keyboard hinted at (or its model's first), and the
    /// user's choice.
    found: Family,
    chosen: Option<Family>,
    zones: Vec<ZoneInfo>,
    /// The LED number of section 4 for each of Candela's LEDs, in frame order.
    leds: Vec<u16>,
    started: bool,
    /// Start hasn't run since the keyboard was found: its status reads may wait
    /// for a keyboard still starting up.
    fresh: bool,
    /// The reports the keyboard shows as far as Candela knows; `None`: the next
    /// frame goes out whatever it holds.
    shown: Option<Vec<Out>>,
    /// The last colours, sent when Start runs again.
    last: Option<Vec<Rgb>>,
    /// When the last frame went out.
    last_frame: Option<Instant>,
    /// When the switch is read next while running.
    next_check: Option<Instant>,
    /// "Take over the saved effect" (section 11.1): only ever on for the Magma
    /// family.
    take_over_saved: bool,
    /// The profiles written in this run of the service.
    replaced: Replaced,
    timing: Timing,
    clock: Clock,
}

impl<I: HidIo> Roccat<I> {
    /// Runs the open sequence (section 7) and builds the device. `Err` when the
    /// keyboard can't be driven safely: a board whose frame length's byte order
    /// depends on a firmware version it didn't tell.
    fn connect(
        link: Link<I>,
        model: &'static Model,
        meta: Meta,
        timing: Timing,
        clock: Clock,
        replaced: Replaced,
    ) -> DeviceResult<Self> {
        let info = DeviceInfo {
            id: meta.id,
            name: model.full_name(),
            vendor: model.vendor.into(),
            kind: DeviceKind::Keyboard,
            driver: DRIVER.into(),
            location: meta.location,
            serial: meta.serial,
            firmware: None,
            product: None,
        };
        let found = match model.lighting {
            Lighting::Keys(board) => board.families()[0],
            Lighting::Zones { .. } => Family::Iso,
        };
        let mut d = Self {
            link,
            model,
            info,
            firmware: None,
            high_first: false,
            found,
            chosen: None,
            zones: Vec::new(),
            leds: Vec::new(),
            started: false,
            fresh: true,
            shown: None,
            last: None,
            last_frame: None,
            next_check: None,
            take_over_saved: false,
            replaced,
            timing,
            clock,
        };
        // Step 3: the information, the first read after the keyboard was found. Nothing
        // says that generation 1 answers it, or step 4's switch.
        let first = model.first_generation();
        let reply = if first { None } else { d.ask(INFO, INFO_LEN, RETRIES_PLUGGED_IN, protocol::info)? };
        if let Some(reply) = &reply {
            d.firmware = Some(reply.firmware);
            d.info.firmware = Some(reply.version());
            tracing::debug!("{}: firmware {}", d.info.name, reply.version());
        }
        let Some(high_first) = protocol::high_first(model, d.firmware) else {
            // Section 4 ties the byte order to the firmware version; with nothing
            // read, Candela doesn't guess which order the board takes (section 14).
            return Err(DeviceError::Unsupported(format!(
                "{} didn't tell its firmware version, which decides how its frames carry their \
                 length (low byte first up to 1.15, high byte first from 1.16); Candela leaves it \
                 dark. Plug it in again to try once more",
                d.info.name
            )));
        };
        d.high_first = high_first;
        d.link.gate.set_high_first(high_first);
        match (model.lighting, &reply) {
            (Lighting::Zones { .. }, Some(reply)) => {
                tracing::debug!("{}: says its keys are {}", d.info.name, protocol::magma_layout(reply));
            }
            (Lighting::Keys(_), Some(reply)) => match protocol::layout_hint(model, reply) {
                Some(family) => {
                    tracing::debug!("{}: its information points to the {} table", d.info.name, family.label());
                    d.found = family;
                }
                None => tracing::debug!(
                    "{}: no layout Candela has a table for in {:02X?}; taking {}",
                    d.info.name,
                    reply.raw,
                    d.found.label()
                ),
            },
            _ => {}
        }
        d.build_zones();
        // Step 4: whether another program left software control on; only logged.
        if !first && d.ask(SWITCH, SWITCH_LEN, RETRIES, protocol::switch_state)? == Some(true) {
            tracing::info!(
                "{}: software control is already on; another program (Swarm II?) may be driving it",
                d.info.name
            );
        }
        Ok(d)
    }

    /// Reads feature report `id` until `accept` takes the reply, trying again
    /// after the retry pause up to `retries` times; then carries on without it
    /// (section 8). Only an unplugged keyboard is an error.
    fn ask<T>(&mut self, id: u8, len: usize, retries: usize, accept: impl Fn(&[u8]) -> Option<T>) -> DeviceResult<Option<T>> {
        for attempt in 0..=retries {
            if attempt > 0 {
                pause(self.timing.retry);
            }
            match self.link.get(id, len) {
                Ok(reply) => match accept(&reply) {
                    Some(value) => return Ok(Some(value)),
                    None => tracing::debug!("{}: report {id:02X} answered {reply:02X?}", self.info.name),
                },
                Err(DeviceError::Disconnected) => return Err(DeviceError::Disconnected),
                Err(e) => tracing::debug!("{}: reading report {id:02X} failed: {e}", self.info.name),
            }
        }
        Ok(None)
    }

    /// The zones and the LED numbers for the current layout.
    fn build_zones(&mut self) {
        let map = layout::map(self.model, self.family());
        self.zones = map.zones;
        self.leds = map.leds;
        self.shown = None;
    }

    fn family(&self) -> Family {
        self.chosen.unwrap_or(self.found)
    }

    /// Start step 1: reads the status until the keyboard isn't busy, 25 ms apart,
    /// at most 100 times, then goes on whatever it says (section 5). Only 0x03 is
    /// busy: 0x01 is ready, and Candela doesn't wait on 0x02 either (open question
    /// 3). A failed read doesn't stop the frames.
    fn wait_while_busy(&mut self) -> DeviceResult<()> {
        let retries = if self.fresh { RETRIES_PLUGGED_IN } else { RETRIES };
        let len = if self.model.first_generation() { STATUS_LEN_FIRST } else { STATUS_LEN };
        let name = self.info.name.clone();
        let waits = std::iter::repeat_n(self.timing.busy, STATUS_READS - 1);
        wait_while_busy(&name, waits, || self.ask(STATUS, len, retries, protocol::status))
    }

    /// One of generation 1's switches, the pause and the status after it (section
    /// 16.7).
    fn switch_first(&mut self, out: &Out) -> DeviceResult<()> {
        self.link.send(out)?;
        pause(self.timing.after_first);
        self.wait_while_busy()
    }

    /// Hands the keyboard back to the lighting stored in it. Generation 1's second
    /// message goes out even if its first one failed.
    fn hand_back(&mut self) -> DeviceResult<()> {
        if !self.model.first_generation() {
            return self.link.send(&protocol::switch(false));
        }
        let live_off = self.switch_first(&protocol::live(false));
        let gone = self.switch_first(&protocol::program(false));
        live_off.and(gone)
    }

    /// Start (section 7): the status, the switch on, the pause, on a Start (not
    /// when the switch is only taken back) the saved effect made dark custom if the
    /// owner asked for it (section 11.1), then the last colours if there are any
    /// (otherwise the service's first frame follows).
    fn take_over(&mut self, start: bool) -> DeviceResult<()> {
        self.shown = None;
        self.wait_while_busy()?;
        if self.model.first_generation() {
            self.switch_first(&protocol::program(true))?;
            self.switch_first(&protocol::live(true))?;
        } else {
            self.link.send(&protocol::switch(true))?;
            pause(self.timing.after_switch);
        }
        self.fresh = false;
        if start {
            self.replace_saved_effect()?;
        }
        self.next_check = Some(self.clock.now() + SWITCH_CHECK_EVERY);
        match self.last.clone() {
            Some(colours) => self.send_frame(&colours),
            None => Ok(()),
        }
    }

    /// Section 11.1, after the switch and before the first frame: reads the active
    /// profile and writes its stored lighting as a dark custom effect, then reads
    /// the status until the keyboard isn't busy. Only on the Magma family with the
    /// option on, and not for the profile Candela wrote last.
    /// Whatever goes wrong here, the frames go on; only an unplugged keyboard is
    /// an error.
    fn replace_saved_effect(&mut self) -> DeviceResult<()> {
        if !matches!(self.model.lighting, Lighting::Zones { .. }) {
            return Ok(());
        }
        let name = self.info.name.clone();
        if !self.take_over_saved {
            tracing::debug!("{name}: Take over the saved effect is off; its saved effect is left alone");
            return Ok(());
        }
        let profile = match self.ask(PROFILE, PROFILE_LEN, RETRIES, protocol::active_profile)? {
            Some(profile) if profile < PROFILES => profile,
            Some(other) => {
                tracing::info!(
                    "{name}: the active profile read {other}, not 0 to 4; its saved effect isn't replaced, \
                     Candela sends its colours only"
                );
                return Ok(());
            }
            None => {
                tracing::info!(
                    "{name}: the active profile couldn't be read; its saved effect isn't replaced, Candela \
                     sends its colours only"
                );
                return Ok(());
            }
        };
        if self.replaced.get(&self.info.id) == Some(profile) {
            tracing::info!(
                "{name}: the saved effect of profile {profile} was already replaced; \
                 not written again"
            );
            return Ok(());
        }
        match self.link.send(&protocol::dark_custom(profile)) {
            Ok(()) => {
                self.replaced.set(&self.info.id, profile);
                tracing::info!(
                    "{name}: replaced the saved effect of profile {profile} with a dark custom one (Take over \
                     the saved effect is on)"
                );
            }
            Err(DeviceError::Disconnected) => return Err(DeviceError::Disconnected),
            Err(e) => {
                tracing::info!(
                    "{name}: writing the saved effect of profile {profile} failed ({e}); Candela sends its \
                     colours only"
                );
                return Ok(());
            }
        }
        // The vendor app reads the status after each such write; it stays busy for
        // about 150 ms (section 5).
        self.wait_while_busy()
    }

    /// Reads the switch when it is due (generation 1's can't be read); when another
    /// program turned software control off, runs Start again, which sends the last
    /// colours. `Ok(true)`: it did.
    fn check_switch(&mut self) -> DeviceResult<bool> {
        if self.model.first_generation() {
            return Ok(false);
        }
        let now = self.clock.now();
        if self.next_check.is_some_and(|due| now < due) {
            return Ok(false);
        }
        self.next_check = Some(now + SWITCH_CHECK_EVERY);
        if self.ask(SWITCH, SWITCH_LEN, RETRIES, protocol::switch_state)? != Some(false) {
            return Ok(false);
        }
        tracing::info!(
            "{}: software control was turned off, by another program or the keyboard; taking it back",
            self.info.name
        );
        // Not a Start: the saved effect isn't written again (section 11.1).
        self.take_over(false)?;
        Ok(true)
    }

    /// Builds the frame and sends it when it differs from what the keyboard
    /// shows, all its reports back to back, at most 30 frames a second.
    fn send_frame(&mut self, colours: &[Rgb]) -> DeviceResult<()> {
        let lit: Vec<(u16, Rgb)> = self.leds.iter().copied().zip(colours.iter().copied()).collect();
        let reports = protocol::frame(self.model, self.high_first, &lit);
        if self.shown.as_ref() == Some(&reports) {
            return Ok(());
        }
        if let Some(last) = self.last_frame {
            let since = last.elapsed();
            if since < self.timing.frame_gap {
                pause(self.timing.frame_gap - since);
            }
        }
        self.shown = None;
        self.last_frame = Some(Instant::now());
        for report in &reports {
            self.link.send(report)?;
        }
        self.shown = Some(reports);
        Ok(())
    }

    fn layout_help(&self) -> String {
        format!(
            "Which keys the keyboard has, for its drawing and the keys the colours go to. \
             Automatic takes {}, from what the keyboard reported or, where it reports \
             nothing Candela can use, its model's first table.",
            self.found.label()
        )
    }
}

impl<I: HidIo> Device for Roccat<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn capabilities(&self) -> Capabilities {
        if self.model.first_generation() {
            return Capabilities::live(MAX_FPS).with_note(NOTE_FIRST);
        }
        let zones = matches!(self.model.lighting, Lighting::Zones { .. });
        let saves = if self.take_over_saved { NOTE_REPLACES_SAVED } else { NOTE_SAVES_NOTHING };
        let streamed = if zones { NOTE_STREAMED_EFFECT_ZONES } else { NOTE_STREAMED_EFFECT };
        let mut caps = Capabilities::live(MAX_FPS)
            .with_note(saves)
            .with_note(NOTE_SWARM)
            .with_note(streamed);
        caps = match self.model.lighting {
            Lighting::Zones { compact: false } => caps.with_note(layout::MAGMA_ZONES),
            Lighting::Zones { compact: true } => caps.with_note(layout::MAGMA_MINI_ZONES),
            Lighting::Keys(models::Board::VulcanIIMax) => caps.with_note(NOTE_MAX),
            Lighting::Keys(_) => caps,
        };
        caps.with_note(NOTE_BRIGHTNESS)
    }

    fn start(&mut self) -> DeviceResult<()> {
        self.started = true;
        self.take_over(true)
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        if colors.len() != self.leds.len() {
            return Err(DeviceError::Protocol(format!(
                "frame has {} colours, expected {}",
                colors.len(),
                self.leds.len()
            )));
        }
        self.last = Some(colors.to_vec());
        if !self.started || self.check_switch()? {
            return Ok(());
        }
        self.send_frame(colors)
    }

    fn resend(&self) -> Resend {
        Resend {
            first: Some(RESEND_EVERY),
            every: Some(RESEND_EVERY),
        }
    }

    fn forget_shown(&mut self) {
        self.shown = None;
    }

    fn options(&self) -> Vec<DeviceOption> {
        let board = match self.model.lighting {
            // Section 11.1: the Magma family only, off by default.
            Lighting::Zones { .. } => {
                return vec![
                    DeviceOption::boolean(OPT_TAKE_OVER, TAKE_OVER_LABEL, TAKE_OVER_HELP, self.take_over_saved, false)
                        .in_group(OPTION_GROUP_OUTPUT),
                ];
            }
            Lighting::Keys(board) => board,
        };
        if board.families().len() < 2 {
            return Vec::new();
        }
        let mut choices = vec![LAYOUT_AUTO];
        choices.extend(board.families().iter().map(|f| f.label()));
        let value = self.chosen.map_or(LAYOUT_AUTO, Family::label);
        vec![
            DeviceOption::choice(OPT_LAYOUT, "Key layout", self.layout_help(), &choices, value, LAYOUT_AUTO)
                .in_group(OPTION_GROUP_LAYOUT),
        ]
    }

    fn set_option(&mut self, key: &str, value: &serde_json::Value) -> DeviceResult<()> {
        let option = self
            .options()
            .into_iter()
            .find(|o| o.key == key)
            .ok_or_else(|| DeviceError::Unsupported(format!("no option {key}")))?;
        let value = option.check(value)?;
        if key == OPT_TAKE_OVER {
            let on = value.as_bool() == Some(true);
            let was = std::mem::replace(&mut self.take_over_saved, on);
            self.link.gate.set_take_over(on);
            if was && !on {
                self.replaced.turned_off(&self.info.id);
            }
            if on && !was && self.started {
                // Turned on while Candela drives the keyboard: Start again, so the
                // write comes after the switch and before the next frame.
                tracing::info!("{}: Take over the saved effect was turned on; starting again", self.info.name);
                return self.take_over(true);
            }
            return Ok(());
        }
        let chosen = [Family::Ansi, Family::Iso, Family::Jis]
            .into_iter()
            .find(|f| value.as_str() == Some(f.label()));
        if self.chosen != chosen {
            self.chosen = chosen;
            self.build_zones();
        }
        Ok(())
    }

    /// While the PC sleeps or is off, the keyboard shows the lighting stored in it
    /// (section 7), so off and dimmed wouldn't hold; it can get that lighting back
    /// right away.
    fn sleep_lighting(&self) -> SleepLighting {
        SleepLighting::none(
            "While the PC sleeps or is off, the keyboard shows the lighting stored in it, \
             so off and dimmed aren't offered.",
        )
        .with_effect(OWN_LIGHTING, "Its own lighting")
    }

    fn show_sleep(&mut self, show: &SleepShow<'_>) -> DeviceResult<()> {
        match *show {
            SleepShow::Effect(OWN_LIGHTING) => {
                let was = std::mem::replace(&mut self.started, false);
                self.shown = None;
                if was { self.hand_back() } else { Ok(()) }
            }
            _ => Err(DeviceError::Unsupported("only its own lighting".into())),
        }
    }

    fn stop(&mut self) -> DeviceResult<()> {
        let was = std::mem::replace(&mut self.started, false);
        self.shown = None;
        // Section 7: the switch off, and the keyboard shows its stored lighting. The
        // black frame some send first is optional and not sent. Nothing to hand
        // back when Candela never took the keyboard over.
        if was { self.hand_back() } else { Ok(()) }
    }
}

/// The model for a device with these real USB ids, or why it isn't opened: the ids
/// section 2 says never to open, and ids Candela doesn't know (also when a device rule
/// handed them over: the product id decides the generation, section 2). Which of its
/// collections Candela talks to, [`pick`] decides.
fn admit(vid: u16, pid: u16) -> Result<&'static Model, String> {
    if let Some(why) = models::never_open(vid, pid) {
        return Err(why);
    }
    models::find(vid, pid).ok_or_else(|| {
        format!("{vid:04x}:{pid:04x} isn't a keyboard whose protocol Candela knows; it is never opened")
    })
}

/// One node of a keyboard as the system lists it (each node once, under the first
/// collection it is listed for), with what its report descriptor declares.
struct Listed {
    interface: i32,
    usage_page: u16,
    usage: u16,
    fields: Vec<Field>,
}

/// The feature reports a keyboard's control collection must declare, with their
/// lengths, report id included: those the driver reads and writes there on every
/// keyboard of its generation (sections 3 and 6; 16.7 for generation 1). On generation
/// 1 these are the lengths of the messages, not lengths a descriptor was seen to
/// declare: a report there may be declared longer ([`declares_control`]).
fn control_reports(model: &Model) -> &'static [(u8, usize)] {
    if model.first_generation() {
        &[(STATUS, STATUS_LEN_FIRST), (PROGRAM, PROGRAM_LEN), (LIVE, LIVE_LEN)]
    } else {
        &[(STATUS, STATUS_LEN), (INFO, INFO_LEN), (SWITCH, SWITCH_LEN)]
    }
}

/// The length a report descriptor declares for feature report `id`, its id included.
fn feature_len(fields: &[Field], id: u8) -> Option<usize> {
    device_nodes::report_len(fields, Kind::Feature, id).map(|n| n + 1)
}

/// Whether a report descriptor declares every feature report of `model`'s control
/// collection: with its length, or on generation 1 at least that long.
fn declares_control(model: &Model, fields: &[Field]) -> bool {
    control_reports(model).iter().all(|&(id, len)| match feature_len(fields, id) {
        Some(declared) if model.first_generation() => declared >= len,
        Some(declared) => declared == len,
        None => false,
    })
}

/// The control collection's feature reports as `fields` declare them, for the log:
/// "04 of 3 bytes, …".
fn declared_control(model: &Model, fields: &[Field]) -> String {
    let len = |id| feature_len(fields, id).map_or("no".to_string(), |n| n.to_string());
    control_reports(model)
        .iter()
        .map(|&(id, _)| format!("{id:02X} of {} bytes", len(id)))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Whether a report descriptor declares the colour collection's 64-byte output
/// reports without a report id (section 3).
fn declares_colour(fields: &[Field]) -> bool {
    device_nodes::report_len(fields, Kind::Output, 0) == Some(REPORT_LEN)
}

/// Which of a keyboard's collections are its control collection and its colour
/// collection, by what their report descriptors declare (section 3), wherever they
/// sit: the sources disagree on the place for the Vulcan 100, 120-series and TKL
/// (control on usage page 0xFF01 or 0x000B, colours on 0xFF00 or 0x0001) and for the
/// Turtle Beach Vulcan II TKL Pro (colours on interface 3 or 4; section 17.11). `Err`
/// when one of the two is missing, when two collections could be the same one, or
/// when one collection could be both.
fn pick(model: &Model, listed: &[Listed]) -> Result<(usize, usize), String> {
    let which = |fits: &dyn Fn(&[Field]) -> bool| -> Vec<usize> {
        listed.iter().enumerate().filter(|(_, l)| fits(&l.fields)).map(|(i, _)| i).collect()
    };
    let control = which(&|f| declares_control(model, f));
    let colour = which(&declares_colour);
    let place = |i: usize| {
        let l = &listed[i];
        format!("interface {} ({:04x}:{:04x})", l.interface, l.usage_page, l.usage)
    };
    let places = |found: &[usize]| found.iter().map(|&i| place(i)).collect::<Vec<_>>().join(", ");
    let at_least = if model.first_generation() { "at least " } else { "" };
    let wanted = control_reports(model)
        .iter()
        .map(|&(id, len)| format!("{id:02X} of {at_least}{len} bytes"))
        .collect::<Vec<_>>()
        .join(", ");
    match (control.as_slice(), colour.as_slice()) {
        (&[c], &[o]) if c != o => Ok((c, o)),
        (&[c], &[_]) => Err(format!(
            "{} declares both the feature reports {wanted} and 64-byte colour reports; Candela can't tell \
             which collection is which",
            place(c)
        )),
        ([], _) => Err(format!("none of its collections declares the feature reports {wanted}")),
        (_, []) => Err("none of its collections takes 64-byte colour reports without a report id".into()),
        ([_, _, ..], _) => Err(format!(
            "more than one of its collections declares the feature reports {wanted} ({}); Candela can't \
             tell which to use",
            places(&control)
        )),
        (_, _) => Err(format!(
            "more than one of its collections takes 64-byte colour reports ({}); Candela can't tell \
             which to use",
            places(&colour)
        )),
    }
}

/// The first collection at each of section 2's places, control and colour, as the
/// driver found them before it read report descriptors. `places`: every collection of
/// the keyboard as the system lists it (interface, usage page, usage).
fn old_places(places: &[(i32, u16, u16)]) -> (Option<usize>, Option<usize>) {
    let at = |want| places.iter().position(|&p| p == want);
    (at(OLD_CONTROL), at(OLD_COLOUR))
}

/// What [`open`] opens of a keyboard.
#[derive(Debug, PartialEq)]
enum Choice {
    /// The control and colour collections their report descriptors show, in `listed`.
    Found(usize, usize),
    /// Those at section 2's places, in `places`, as before Candela read descriptors;
    /// with why the descriptors didn't settle it.
    Old(usize, usize, String),
    /// Neither: why not by the descriptors, and why not at section 2's places.
    Neither(String, String),
}

/// What a keyboard's collections are ([`Choice`]): by their report descriptors
/// (`listed`, each node once) when they settle it ([`pick`]); else at section 2's
/// places (`places`, every collection as the system lists it), exactly as the driver
/// opened keyboards before it read descriptors, so none that opened then is refused
/// now.
fn choose(model: &Model, listed: &[Listed], places: &[(i32, u16, u16)]) -> Choice {
    let why = if listed.is_empty() {
        "none of its report descriptors could be read".to_string()
    } else {
        match pick(model, listed) {
            Ok((control, colour)) => return Choice::Found(control, colour),
            Err(why) => why,
        }
    };
    match old_places(places) {
        (Some(control), Some(colour)) => Choice::Old(control, colour, why),
        (None, _) => Choice::Neither(why, "its control collection (interface 1, usage page ff01) is missing".into()),
        (_, None) => Choice::Neither(why, "its colour collection (interface 3, usage page ff00) is missing".into()),
    }
}

/// Where a collection is: interface, usage page, usage.
fn place(info: &hidapi::DeviceInfo) -> (i32, u16, u16) {
    (info.interface_number(), info.usage_page(), info.usage())
}

/// Every collection of the device `info` belongs to, as the system lists them.
fn same_device<'a>(api: &'a HidApi, info: &hidapi::DeviceInfo) -> Vec<&'a hidapi::DeviceInfo> {
    let key = hid_util::physical_key(info);
    api.device_list()
        .filter(|i| {
            (i.vendor_id(), i.product_id()) == (info.vendor_id(), info.product_id()) && hid_util::physical_key(i) == key
        })
        .collect()
}

/// Which of a device's collections (`places`, as the system lists them) it is named
/// after, its id in the settings, when detection matched collection `matched`: a
/// keyboard after its control collection at section 2's place, as before Candela read
/// report descriptors, so it keeps its settings, or where it has none there after
/// `matched`; every other device (the mice, the wireless ones) after `matched`.
fn named_index(keyboard: bool, places: &[(i32, u16, u16)], matched: usize) -> usize {
    if keyboard { old_places(places).0.unwrap_or(matched) } else { matched }
}

/// The collection a device of this driver is named after when detection matched
/// `info` ([`named_index`]). Detection gives the settings its ids
/// ([`crate::Detected::ids`]), so a device that couldn't be opened is known by the id
/// it has when it is, and settings that turned it off or hand it to Swarm find it.
pub(crate) fn named_after(api: &HidApi, info: &hidapi::DeviceInfo) -> hidapi::DeviceInfo {
    let keyboard = models::find(info.vendor_id(), info.product_id()).is_some();
    let mut listed = same_device(api, info);
    // `info` itself last: the one to take when no other is.
    let matched = listed.len();
    listed.push(info);
    let places: Vec<_> = listed.iter().map(|i| place(i)).collect();
    listed[named_index(keyboard, &places, matched)].clone()
}

/// Whether the device has a LampArray collection: then Windows' Dynamic Lighting
/// standard drives it and this driver leaves it alone (section 2).
fn has_lamp_array(api: &HidApi, info: &hidapi::DeviceInfo) -> bool {
    let key = hid_util::physical_key(info);
    api.device_list().any(|i| {
        i.vendor_id() == info.vendor_id()
            && i.product_id() == info.product_id()
            && i.usage_page() == LAMP_ARRAY_PAGE
            && hid_util::physical_key(i) == key
    })
}

/// Opens one matched HID interface: one of a keyboard's collections on interface 1
/// (then both collections it needs are looked for, [`choose`]), a wireless device's
/// colour collection, or any collection of a mouse on a cable ([`mice`]).
pub fn open(api: &HidApi, info: &hidapi::DeviceInfo, _entry: &'static SupportedDevice) -> Opened {
    // By the real USB ids, never the entry's: a device rule can't open another id
    // as one of these keyboards.
    let (vid, pid) = (info.vendor_id(), info.product_id());
    if let Some(entry) = air::find(vid, pid) {
        return (air::open(api, info, entry), Vec::new());
    }
    if let Some(mouse) = mice::find(vid, pid) {
        return (mice::open(api, info, mouse), Vec::new());
    }
    let model = match admit(vid, pid) {
        Ok(model) => model,
        Err(why) => return (Err(why), Vec::new()),
    };
    if has_lamp_array(api, info) {
        return (
            Err(format!(
                "{} has a Dynamic Lighting (LampArray) collection; this driver leaves it to that \
                 standard",
                model.full_name()
            )),
            Vec::new(),
        );
    }
    let name = model.full_name();
    let (nodes, open_error) = device_nodes::nodes_at(api, info, None);
    let listed: Vec<Listed> = nodes
        .iter()
        .map(|(i, node)| Listed {
            interface: i.interface_number(),
            usage_page: i.usage_page(),
            usage: i.usage(),
            fields: node.fields.clone(),
        })
        .collect();
    let same = same_device(api, info);
    let places: Vec<_> = same.iter().map(|i| place(i)).collect();
    let (control_io, colour_io) = match choose(model, &listed, &places) {
        Choice::Found(control, colour) => {
            if model.first_generation() {
                tracing::info!("{name}: its control collection declares {}", declared_control(model, &listed[control].fields));
            }
            let mut nodes: Vec<_> = nodes.into_iter().map(|(_, node)| Some(node.io)).collect();
            let (Some(control_io), Some(colour_io)) = (nodes[control].take(), nodes[colour].take()) else {
                unreachable!("pick gives two different collections");
            };
            (control_io, colour_io)
        }
        Choice::Old(control, colour, why) => {
            tracing::debug!("{name}: {why}; opening the collections at section 2's places, as before");
            // Each opened as it was before; the handles of the descriptor reads close.
            drop(nodes);
            let control_io = match hid_util::open_device(api, same[control]) {
                Ok(io) => io,
                Err(e) => return (Err(e), Vec::new()),
            };
            match hid_util::open_device(api, same[colour]) {
                Ok(colour_io) => (control_io, colour_io),
                Err(e) => return (Err(e), Vec::new()),
            }
        }
        // No descriptor could be read: why the first node couldn't (a missing
        // permission on Linux says so).
        Choice::Neither(_, old) if listed.is_empty() => {
            return (Err(open_error.unwrap_or_else(|| format!("{name}: {old}"))), Vec::new());
        }
        Choice::Neither(why, old) => {
            return (Err(format!("{name}: {why}, and {old}; Candela sends nothing to it")), Vec::new());
        }
    };
    let link = Link::new(control_io, colour_io, Gate::new(vid, pid), cfg!(windows));
    // Named as detection names it (`named_after`): after its control collection at
    // section 2's place, as before the collections were looked for, so the id its
    // settings are kept under doesn't change.
    let named = named_after(api, info);
    let meta = Meta {
        id: hid_util::device_id(DRIVER, &named),
        location: named.path().to_string_lossy().into_owned(),
        serial: named
            .serial_number()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from),
    };
    match Roccat::connect(link, model, meta, Timing::REAL, Clock::default(), Replaced::service()) {
        Ok(device) => (Ok(Box::new(device)), Vec::new()),
        Err(e) => (Err(e.to_string()), Vec::new()),
    }
}
