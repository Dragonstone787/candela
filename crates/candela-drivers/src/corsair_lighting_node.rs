//! Corsair Lighting Node family: Commander Pro, Lighting Node Pro, Lighting Node
//! Core, the LS100 Smart Lighting kit and the LT100 Smart Lighting Towers.
//!
//! These controllers share one lighting protocol: two LED channels (one on the
//! Lighting Node Core and the LT100) of up to 204 LEDs each. Commands are 64-byte output reports
//! (65 bytes with report id 0); the controller answers each with 16 bytes.
//!
//! # Channels
//!
//! None of them can tell what is attached. On the Commander Pro and the Lighting
//! Nodes each channel starts as one plain run of LEDs whose count the user sets (a
//! resizable zone, as before). Their LED layout can instead set up the fans and
//! strips on each channel, as iCUE's Lighting Setup does
//! ([`candela_core::products::channels`]): then every device is a zone
//! of its own, drawn from its layout (any plain ARGB part, `argb`: Corsair's own,
//! Candela's generic fans or a user's), and the zones follow that setup from then
//! on. Nothing about the parts reaches the controller: only each channel's LEDs.
//!
//! # LS100
//!
//! The LS100's channels are set up like iCUE's Lighting Setup: which strips run
//! around which monitor edges, in which direction (see
//! [`candela_core::products::corsair::ls100`]); the zones, their LED positions and
//! the screen-ambience edge map follow from that setup. The zones are named as iCUE
//! names the channels, and iCUE's "Lighting Channel 1" is most likely the
//! controller's channel byte `0x01` (the Corsair Lighting Protocol's author found
//! iCUE's numbering swapped; unverified on real hardware), so by default zone 0
//! drives channel `0x01`; the `icue_channel_order` option undoes that. Corsair
//! allows 138 LEDs per channel and 192 in all, and states 25 updates per second.
//!
//! # LT100
//!
//! One channel of 1 to 4 towers of 27 LEDs, one after the other (description
//! `corsair-lighting-node.md`, sections 2 and 9). It could count its towers itself, but
//! the commands for that (`3C`, `3D`) are forbidden, so the user sets the count. iCUE
//! never sends it a colour value above 7F (7.6), and neither does Candela: every colour
//! is scaled to that ([`Model::ceiling`]).
//!
//! # Live frames
//!
//! As iCUE sends them (description `corsair-lighting-node.md`, 7.3), per frame, for
//! every channel with LEDs:
//! 1. `[38 ch 02]` (software mode), and right after it, when Candela has just taken
//!    the channel, `[34 ch]` (begin) once, as iCUE does;
//! 2. `[32 ch start n plane …]` for each block of up to 50 LEDs: red, then green,
//!    then blue;
//!
//! then one `[33 FF]` (commit) for all channels. Every frame goes out whole: no
//! program sends only the blocks that changed, and whether the controller keeps the
//! others between commits isn't known (its 14.3, question 6). A frame that repeats
//! the one before is a lone commit, as iCUE sends while nothing changes. Channels
//! resized to 0 get `[38 ch 01]` (hardware mode) instead.
//!
//! # One command at a time
//!
//! Each command waits for its answer before the next goes out, as iCUE does (8.1):
//! queued reports are read away first (a late answer, or one meant for another
//! program), then the command is written and its answer awaited. An answer that
//! doesn't come is not an error: on Linux the `corsair-cpro` kernel driver shares the
//! Commander Pro's reports, and clones may not answer. How long it waits:
//! - a controller that has answered since it was opened gets [`PATIENT_TIMEOUT_MS`]
//!   (500 ms), as iCUE gives it: it may be busy or about to hang, and another command
//!   on top can't help it;
//! - one that hasn't answered yet, one the kernel driver shares, and one that left
//!   [`MAX_MISSES`] answers out (a clone that answers now and then) get 15 ms, which
//!   only keeps the pace;
//! - the firmware request, fans and sensors 100 ms.
//!
//! After an answer the next command waits too: [`MAX_GAP`] (3 ms, iCUE's typical
//! gap, 8.1) where the frame has the time for it, down to [`MIN_GAP`] (2 ms; iCUE's
//! shortest was 1.8 ms) where it hasn't ([`answer_gap`]). On the LS100 the user may
//! let it go down to 1 ms or none ("Command pause"): one ran for 15 minutes without a
//! pause, every command answered (138 LEDs, 2026-12-23).
//!
//! None of this, nor the 25 frames a second the Lighting Nodes get by default (as
//! iCUE drives them), is proven to keep the controller from hanging. The third hang
//! (2026-12-23) came after 37 minutes at 25 to 28 frames a second with a gap of 2 ms
//! and USB power saving off; the first two came within minutes. They only bring
//! Candela closer to iCUE, which isn't known to hang it.
//!
//! Candela's own searches for HID devices wait too: on Windows each asks every device
//! for its serial number, maker and name, this one as well, and iCUE never asks its
//! hubs that while it drives them. So a search and a command never overlap
//! ([`crate::hid_util::search`]). Whether that is what hung it isn't known.
//!
//! # When it stops answering
//!
//! A write that the controller doesn't take within the HID library's second means it
//! stopped taking commands (8.5, 14.1): it then stays so until its USB connection is
//! reset or it loses its SATA power, and opening it again doesn't help. The driver
//! closes it at once (on Windows that cancels the write still queued) and sends
//! nothing more: every call ends in [`DeviceError::NotAnswering`], whose text tells
//! the user how to reset it. The service then opens it again only now and then (see
//! its device worker), each time with one firmware request. The controller falls
//! back to its stored lighting by itself after about 20 seconds without commands.
//! What sets it off isn't known, so the last [`TRACE_LEN`] commands, with their
//! answers and the pauses between them, go to the log when it happens, and how long
//! and how fast it was driven until then. On Windows the service can then reset the
//! USB port of a Lighting Node Pro (its `usb_reset.rs`).
//!
//! # Keepalive
//!
//! The controller returns to its own effect after about 20 seconds without
//! commands, and Candela never leaves it quiet for long, as iCUE doesn't: while the
//! lighting stands still the driver asks the service for a lone commit every second
//! ([`KEEPALIVE`]) and the whole frame, with `[38 ch 02]`, every 2 seconds
//! ([`RESEND`]), which also takes the channels again should another program have
//! handed them back. iCUE's service commits every 40 ms and sends the whole frame at
//! least every 2 s; it also turns USB power saving off for the Lighting Node Pro and
//! the Commander Pro (selective suspend, among others), which suggests they don't
//! come back from it well. Candela's longer quiet spells (4 and 5 s before) were the
//! one clear difference when the Lighting Node Pro hung on a PC without iCUE
//! (research note `icue-lighting-node-findings.md`).
//!
//! # Fans and probes (Commander Pro, Obsidian 1000D)
//!
//! The Commander Pro reports which of its six fan headers have a fan (3-pin or
//! 4-pin) and which of its four temperature probes are connected; both are found
//! when it powers up (research note `corsair-commander-pro.md`). Each fan header is a
//! fan channel. Only the headers the user puts under Candela's fan control are ever
//! set, with a fixed duty (`23`), never below 20 % (50 % on a header the user marked
//! as a pump's: the controller can't tell one), and only when the duty changes;
//! while some header is under Candela's control, the speeds of all headers with a
//! fan (those left alone too) and the probes are read about once a second; none
//! while no header is. A header that was still testing its fan (`03`) is asked about
//! again 5 s later, and while it says so. The controller keeps the last duty after
//! Candela stops, for as long as it has SATA power, so through a restart too (after
//! a power cut nobody knows), and no command brings back the setting iCUE stored:
//! only iCUE can. So the user gives these fans an exit speed, which they also get at
//! a shutdown or restart (the channels keep their duty without the PC). As the
//! controller may store each duty, one goes out only when it changed by 2 % or more
//! and at most every 3 s per header; full speed, a rise of 10 % or more and the
//! first duty never wait, and a duty held back goes out before the header is let go
//! of (the Lian Li controllers' rule, [`crate::lianli_kept`]). Fan commands go only
//! to a device whose own product id is a Commander Pro's (`0c10`, `1d00`), not to
//! another id a device rule opens as one ([`protocol::Gate`]). On Linux, while the
//! `corsair-cpro` kernel driver has the controller, Candela sends it no fan or sensor
//! command at all: the kernel and Candela would take each other's answers.
//!
//! # Sharing
//!
//! On Windows every command and its answer hold the lock that FanControl, OpenRGB,
//! SignalRGB and HWiNFO share for Corsair controllers
//! (`Global\CorsairLinkReadWriteGuardMutex`), one command at a time as they hold
//! it: the controller's answers carry no command, so a program that reads it between
//! Candela's commands would otherwise take Candela's answers, and the other way
//! round. iCUE doesn't take it (12): with iCUE running, both programs' commands mix.
//!
//! # What is never sent
//!
//! Only the commands of [`protocol`]'s allow-list go out, each checked by its gate
//! right before the write: the firmware request, port state, begin, colours and
//! commit, and on the Commander Pro its header and probe reads, speeds,
//! temperatures, the duty read (`22`, which nothing sends yet) and the fixed duty.
//! No hardware-effect commands (`37`, `35`): the controller stores those effects. No
//! brightness command (`39`): it may be stored too, and brightness is applied to the
//! colours instead. No fan command but the fixed duty: not the header kind (`28`,
//! stored), curves, rpm targets or their temperatures (`24`–`26`). No LED count, port type or LED detection
//! (`3A`–`3D`), no device id or firmware commands. `stop` only sends `[38 ch 01]`,
//! which hands the channel back to the effect the controller already has stored.
//! Nothing Candela sends is saved on the controller.

mod power;
mod protocol;

use crate::SupportedDevice;
use crate::corsair_guard::Guard;
use crate::hid_util::{self, HidIo};
use crate::lianli_kept::{Command, Kept};
use candela_core::products::catalog::{self, LS100, LT100};
use candela_core::products::component;
use candela_core::products::corsair::ls100::{Ls100, Ls100Setup};
use candela_core::products::channels::{self, ChannelsSetup, Limits};
use candela_core::products::{Drawing, Model as BuiltModel, ProductModel};
use candela_core::{
    Attached, AttachedChannel, AttachedFan, AttachedProbe, Capabilities, Detection, Device, DeviceError,
    DeviceInfo, DeviceKind, DeviceOption, DeviceResult, FanChannel, FanFound, FanReading, FanSet,
    OPTION_GROUP_LAYOUT, Rgb, SensorKind, SensorReading, Setup, ZoneInfo, ZoneLayout,
};
use candela_core::{CountPort, Resend, count_white};
use hidapi::HidApi;
use protocol::fans::{HEADERS, Header, PROBES, Running};
use protocol::{CHUNK, Packet, PortState};
use serde_json::Value;
use std::time::{Duration, Instant};

/// Driver name used in [`SupportedDevice::driver`].
pub const DRIVER: &str = "corsair_lighting_node";

const VENDOR: &str = "Corsair";
const VID: u16 = 0x1B1C;
const PID_COMMANDER_PRO: u16 = 0x0C10;
const PID_LIGHTING_NODE_PRO: u16 = 0x0C0B;
const PID_LIGHTING_NODE_CORE: u16 = 0x0C1A;
const PID_LS100: u16 = 0x0C1E;
const PID_LT100: u16 = 0x0C23;
/// The Commander Pro built into the Obsidian 1000D case.
const PID_1000D: u16 = 0x1D00;
/// The Lighting Node Pro built into the SPEC-OMEGA RGB case.
const PID_SPEC_OMEGA: u16 = 0x1D04;

/// Devices handled by this driver.
///
/// Matched by vendor and product id alone, as every reference does: these
/// controllers have a single HID interface, so there is nothing else to tell apart
/// on Linux or Windows. All are experimental until tested on real hardware.
pub const SUPPORTED: &[SupportedDevice] = &[
    supported(PID_COMMANDER_PRO, "Commander Pro"),
    supported(PID_LIGHTING_NODE_PRO, "Lighting Node Pro"),
    supported(PID_LIGHTING_NODE_CORE, "Lighting Node Core"),
    supported(PID_LS100, "LS100 Smart Lighting Kit"),
    supported(PID_LT100, "LT100 Smart Lighting Towers"),
    supported(PID_1000D, "Obsidian 1000D"),
    supported(PID_SPEC_OMEGA, "SPEC-OMEGA RGB"),
];

const fn supported(pid: u16, name: &'static str) -> SupportedDevice {
    SupportedDevice {
        driver: DRIVER,
        vendor: VENDOR,
        name,
        vid: VID,
        pid: Some(pid),
        interface: None,
        usage_page: None,
        usage: None,
        collection: None,
        experimental: true,
    }
}

/// How long to wait for the answer to a lighting command. Answers take at most
/// 12 ms (8 ms for a commit while streaming); OpenRGB waits up to 15 ms (8.4).
const REPLY_TIMEOUT_MS: i32 = 15;
/// How long `open` waits for the firmware version (7.1).
const FIRMWARE_TIMEOUT_MS: i32 = 100;
/// How long a lighting command waits for its answer once the controller has shown
/// that it answers: iCUE's read timeout (see the module docs).
const PATIENT_TIMEOUT_MS: i32 = 500;
/// So many answers left out, and Candela no longer waits [`PATIENT_TIMEOUT_MS`] for
/// one until the controller is opened again. [`FORGIVE_AFTER`] answers in a row make
/// up for the ones left out before.
const MAX_MISSES: u32 = 3;
const FORGIVE_AFTER: u32 = 1000;
/// The shortest and the longest pause between an answer and the next command (see
/// [`answer_gap`]).
const MIN_GAP: Duration = Duration::from_millis(2);
const MAX_GAP: Duration = Duration::from_millis(3);
/// The lighting's frame rate before a hang is told over this long.
const RATE_WINDOW: Duration = Duration::from_secs(60);
/// Commands kept for the log of a controller that stops taking them.
const TRACE_LEN: usize = 64;
/// Most queued input reports discarded in one drain.
const DRAIN_LIMIT: usize = 64;
/// Large enough for any input report of these devices (16 bytes).
const READ_BUF: usize = 64;
/// How long one command waits for the lock other Corsair programs share.
const LOCK_WAIT_MS: u32 = 500;
/// How long a fan or sensor command waits for its answer (the kernel driver waits
/// up to 300 ms).
const QUERY_TIMEOUT_MS: i32 = 100;
/// A header that was still testing its fan is asked about again this much later
/// (section 10, 14.3 question 10), at most [`RECHECKS`] times.
const RECHECK_AFTER: Duration = Duration::from_secs(5);
const RECHECKS: u32 = 6;
/// Readings older than this are not shown.
const STALE_READINGS: Duration = Duration::from_secs(5);
/// Keepalive interval reported to the service, which refreshes at half of it: a
/// lone commit every second (see the module docs). The controller itself gives up
/// after ~20 s.
const KEEPALIVE: Duration = Duration::from_secs(2);
/// While the lighting stands still: the whole frame half a second after the last
/// change, then every 2 seconds, as iCUE sends it at least (see the module docs).
const RESEND: Resend = Resend {
    first: Some(Duration::from_millis(500)),
    every: Some(Duration::from_secs(2)),
};
/// Time a command takes to its answer, as the Lighting Node Pro of the 2026-12-23 log
/// took it (1.4 to 2.0 ms, now and then 5).
const PACKET_COST_MS: f32 = 2.0;
/// The same for the commit (8.5 to 9 ms in that log, 8 in 8.1).
const COMMIT_COST_MS: f32 = 9.0;
/// Frame-rate ceiling: every packet is a USB round trip.
const MAX_FPS: f32 = 30.0;
/// The same for the Lighting Nodes: iCUE's rate (8.1). The user may choose another.
const NODE_MAX_FPS: f32 = 25.0;
/// LEDs of one LT100 tower; up to four hang on one another.
const LT100_TOWER_LEDS: usize = 27;
/// The LS100's strips update 25 times per second [src: Corsair's manuals].
const LS100_MAX_FPS: f32 = 25.0;
/// The LEDs a Commander Pro's supply is taken to light at full white, on both channels
/// together: other programs' limits suggest a budget the channels share, and no source
/// states it (research note `corsair-commander-pro.md`, open question 6).
const CPRO_SHARED_LEDS: usize = 204;
/// Frame-rate floor of the estimate.
const MIN_FPS: f32 = 5.0;

const OPT_POWER_LIMIT: &str = "power_limit";
const OPT_MAX_FPS: &str = "max_fps";
const OPT_PAUSE: &str = "command_pause";
/// The shortest pauses the user may choose on the LS100, in ms ([`MIN_GAP`] is the
/// default).
const PAUSE_RANGE: (f64, f64, f64) = (0.0, 2.0, 1.0);
/// The update rates the user may choose: Corsair's 25 for the LS100 is the default,
/// and every packet is a USB round trip, so 60 is the most one strip can take.
const FPS_RANGE: (f64, f64, f64) = (10.0, 60.0, 1.0);
/// An option of earlier versions ("send only changes"): every frame goes out whole
/// now (see the module docs), so a saved value is taken and ignored.
const OPT_DELTA_RETIRED: &str = "delta_updates";
const OPT_ICUE_ORDER: &str = "icue_channel_order";

const POWER_HELP: &str = "Caps each channel's average brightness, as a fraction of every LED \
    at full white. When a frame asks for more, the whole channel is dimmed evenly; a few \
    bright LEDs are never affected. 1.0 turns it off, the default except on a Commander Pro \
    with more than 204 LEDs: both its channels probably share one supply. Try 0.5 if long, bright \
    strips flicker or dim unevenly: iCUE never drives the LS100 above half brightness (colour \
    values up to 127), and Corsair recommends the extra power cable for long runs.";
const LS100_FPS_HELP: &str = "How many times a second the strips are updated. Corsair states \
    25 for the LS100 (\"with no flickering\"), so 25 is the default. Every update is several USB \
    messages, so how fast it can go depends on the LEDs and the Command pause: 138 LEDs on one \
    channel reach 19 a second with a pause of 2 ms, 25 with 1 ms and 36 with none.";
const PAUSE_HELP: &str = "The shortest time Candela waits between two messages to the LS100. \
    Shorter is faster: 138 LEDs reach about 19 updates a second with 2 ms, 25 with 1 ms and, with \
    the Update rate at 40 or more, 36 with 0. 0 ran for 15 minutes on one LS100; if yours stops \
    answering, go back to 2 and unplug its USB cable for a moment, or switch the PC fully off.";
const FPS_HELP: &str = "How many times a second the strips are updated. Every update is \
    several USB messages, so the real rate also drops with more LEDs: about 25 a second for 84 \
    LEDs on one channel, about 7 for 204 on both. Go back to the default if strips flicker or freeze.";
const ICUE_ORDER_HELP: &str = "Number the channels as iCUE does: \"Lighting Channel 1\" is the \
    controller's second channel (byte 0x01), as the Corsair Lighting Protocol's author found. \
    Not verified on real hardware: if strips set up in iCUE on Lighting Channel 1 stay dark \
    (try Identify in LED layout), turn this off.";
const CPRO_LINUX_NOTE: &str = "The corsair-cpro kernel driver has this controller's fans and \
    probes (Candela reads them through it, under Sensors), so Candela sends it no fan or sensor \
    command; busy lighting can still occasionally disturb the kernel's readings.";
const CPRO_FANS_NOTE: &str = "Fan headers you put under Candela's fan control run at a fixed \
    speed Candela sets, never below 20 %, or 50 % on a header marked as a pump. The Commander \
    Pro keeps that speed after Candela stops, also while the PC restarts, and nothing but iCUE \
    brings back the fan setting iCUE stored: give these fans an exit speed under Fans.";
const CPRO_PUMP_HELP: &str = "The controller can't tell a pump from a fan. A pump never gets \
    less than 50 %, a fan never less than 20 %.";
const FAN: &str = "Fan";
const PUMP: &str = "Pump";
const CPRO_OTHER_ID_NOTE: &str = "A device rule opened this device as a Commander Pro, but its \
    USB id isn't a Commander Pro's: Candela sends it no fan or probe command.";

/// The key of the option that marks `header` (from 0) as a pump's.
fn pump_option(header: usize) -> String {
    format!("fan{}_drives", header + 1)
}

/// Whether `pid`, a device's own product id, is a Commander Pro's: only then do fan
/// commands go out (14.3, question 11).
fn has_fan_headers(pid: u16) -> bool {
    matches!(pid, PID_COMMANDER_PRO | PID_1000D)
}

/// What Candela does with a model, for the lists of supported devices
/// ([`crate::listed`]): only the Commander Pros have fans and probes
/// ([`has_fan_headers`]); the others are lit only.
pub(crate) fn driven(pid: u16) -> crate::listing::Driven {
    if has_fan_headers(pid) {
        crate::listing::Driven::All
    } else {
        crate::listing::Driven::Only(&[crate::Control::Lighting])
    }
}

/// What differs between the models.
#[derive(Debug)]
struct Model {
    pid: u16,
    /// The controller in the words the user is told it stopped answering in.
    what: &'static str,
    kind: DeviceKind,
    /// The catalogue id its drawing shows.
    product: &'static str,
    /// Fan headers and temperature probes (the Commander Pro).
    fans: bool,
    /// Zone sizes before the user sets them; one entry per channel.
    ///
    /// A zone of 0 is left alone (it keeps the controller's own effect). The
    /// non-zero defaults are the retail bundles: four 10-LED strips come with the
    /// Lighting Node Pro, the Lighting Node Core ships with three 16-LED LL120 fans,
    /// and a monitor backlight is either the LS100 starter kit's rectangle
    /// (2 × 450 mm + 2 × 250 mm = 27 + 27 + 15 + 15 LEDs) or one 1.4 m strip, both
    /// 84 LEDs. The Commander Pro is often only a fan controller, so it starts
    /// with no lighting.
    default_leds: &'static [usize],
    /// Most LEDs on one channel.
    max_leds: usize,
    /// The highest colour value it is sent: frames are scaled to it.
    ceiling: u8,
    /// Starting value of the power limit; 1 is off.
    default_power_limit: f64,
    /// Starting value of the `max_fps` option, the frame-rate ceiling.
    max_fps: f32,
    /// Fixed notes for the UI.
    notes: &'static [&'static str],
}

impl Model {
    fn is_ls100(&self) -> bool {
        self.pid == PID_LS100
    }

    /// The power limit of `leds` LEDs in all while the user chose none: on a
    /// Commander Pro with more than [`CPRO_SHARED_LEDS`] the share of full white that
    /// many take, in the option's steps.
    fn power_limit_for(&self, leds: usize) -> f64 {
        if matches!(self.pid, PID_COMMANDER_PRO | PID_1000D) && leds > CPRO_SHARED_LEDS {
            (CPRO_SHARED_LEDS * 20 / leds) as f64 / 20.0
        } else {
            self.default_power_limit
        }
    }

    /// What the user is told when it stopped taking commands (description 14.1):
    /// powered over SATA, it only comes back when its USB connection is reset or its
    /// power cut, and iCUE, which doesn't take the lock other programs share, may be
    /// sending it commands too.
    ///
    /// On Windows the service adds what it knows of its USB power saving
    /// (`usb_power.rs`) and may reset it (`usb_reset.rs`).
    fn not_answering(&self) -> String {
        if self.pid == PID_LT100 {
            return format!(
                "The {} stopped answering. Unplug its USB cable and its power to reset it. Close iCUE if it runs.",
                self.what
            );
        }
        format!(
            "The {} stopped answering. Unplug its USB cable or switch the PC fully off (it's \
             powered over SATA) to reset it. Close iCUE if it runs.",
            self.what
        )
    }
}

const MODELS: &[Model] = &[
    Model {
        pid: PID_COMMANDER_PRO,
        what: "Commander Pro",
        kind: DeviceKind::Controller,
        product: catalog::COMMANDER_PRO,
        fans: true,
        default_leds: &[0, 0],
        max_leds: 204,
        ceiling: 0xFF,
        default_power_limit: 1.0,
        max_fps: MAX_FPS,
        notes: &[],
    },
    Model {
        pid: PID_1000D,
        what: "Obsidian 1000D's Commander Pro",
        kind: DeviceKind::Controller,
        product: catalog::COMMANDER_PRO,
        fans: true,
        default_leds: &[0, 0],
        max_leds: 204,
        ceiling: 0xFF,
        default_power_limit: 1.0,
        max_fps: MAX_FPS,
        notes: &["The Obsidian 1000D's built-in Commander Pro."],
    },
    Model {
        pid: PID_SPEC_OMEGA,
        what: "SPEC-OMEGA RGB's Lighting Node Pro",
        kind: DeviceKind::LedStrip,
        product: catalog::LIGHTING_NODE_PRO,
        fans: false,
        // Channel 1 is the case's own 30-LED front strip (one source).
        default_leds: &[30, 0],
        max_leds: 204,
        ceiling: 0xFF,
        default_power_limit: 1.0,
        max_fps: NODE_MAX_FPS,
        notes: &["The SPEC-OMEGA RGB's built-in Lighting Node Pro: channel 1 is the case's 30-LED front strip (one source), channel 2 takes your own fans and strips."],
    },
    Model {
        pid: PID_LIGHTING_NODE_PRO,
        what: "Lighting Node Pro",
        kind: DeviceKind::LedStrip,
        product: catalog::LIGHTING_NODE_PRO,
        fans: false,
        default_leds: &[40, 0],
        max_leds: 204,
        ceiling: 0xFF,
        default_power_limit: 1.0,
        max_fps: NODE_MAX_FPS,
        notes: &[],
    },
    Model {
        pid: PID_LIGHTING_NODE_CORE,
        what: "Lighting Node Core",
        kind: DeviceKind::Fan,
        product: catalog::LIGHTING_NODE_CORE,
        fans: false,
        default_leds: &[48],
        max_leds: 204,
        ceiling: 0xFF,
        default_power_limit: 1.0,
        max_fps: NODE_MAX_FPS,
        notes: &[],
    },
    Model {
        pid: PID_LS100,
        what: "LS100 controller",
        kind: DeviceKind::LedStrip,
        product: LS100,
        fans: false,
        // Only used before the setup is applied: the setup decides the channels.
        default_leds: &[84, 0],
        // Corsair: 138 LEDs per channel, 192 in all (204 per channel on the others).
        max_leds: 138,
        ceiling: 0xFF,
        // Off: with the extra power cable Corsair recommends for long runs, full
        // brightness works (iCUE itself never sends more than half; 0.5 matches it).
        default_power_limit: 1.0,
        max_fps: LS100_MAX_FPS,
        notes: &[
            "The LS100 cannot detect its strips: set them up in LED layout, as in iCUE's \
             Lighting Setup. Corsair allows 138 LEDs per channel and 192 in all.",
            "Which socket is Lighting Channel 1 isn't documented: use Identify in LED layout \
             to check, and the channel-numbering option if the wrong strips light.",
        ],
    },
    Model {
        pid: PID_LT100,
        what: "LT100 controller",
        kind: DeviceKind::LedStrip,
        product: LT100,
        fans: false,
        // One tower: how many there are, the user says (its detection is forbidden).
        default_leds: &[LT100_TOWER_LEDS],
        max_leds: 4 * LT100_TOWER_LEDS,
        ceiling: 0x7F,
        default_power_limit: 1.0,
        max_fps: MAX_FPS,
        notes: &[
            "Each LT100 tower has 27 LEDs: set channel 1 to 27 for each tower (54 for two, 108 for four).",
            "The LT100 is lit at half brightness at most, as iCUE lights it.",
        ],
    },
];

fn model_for(pid: u16) -> Option<&'static Model> {
    MODELS.iter().find(|m| m.pid == pid)
}

/// Opens one matched HID interface and reads the firmware version.
///
/// A controller that doesn't take that request (its write times out: it hung, see
/// the module docs) is still returned, closed: it then shows as not answering, with
/// what the user can do, and the service tries it again only now and then.
pub fn open(
    api: &HidApi,
    info: &hidapi::DeviceInfo,
    entry: &'static SupportedDevice,
) -> Result<Box<dyn Device>, String> {
    let (model, gate) = opened_as(entry, info.product_id())?;
    let mut link = Link::new(hid_util::open_device(api, info)?, Guard::new(), model.not_answering(), gate);
    let firmware = match link.firmware() {
        Ok(firmware) => firmware,
        // Closed already; `start` says so.
        Err(DeviceError::NotAnswering(_)) => None,
        // The detection names the device in front of it.
        Err(e) => return Err(e.to_string()),
    };
    let kernel = kernel_driver_bound(&info.path().to_string_lossy());
    if link.closed() {
        tracing::debug!("{} {}: the firmware request wasn't taken", entry.vendor, entry.name);
    } else if let Some(f) = &firmware {
        tracing::info!("{} {}: firmware {f}", entry.vendor, entry.name);
    } else {
        tracing::debug!("{} {}: no firmware reply", entry.vendor, entry.name);
    }
    let serial = info
        .serial_number()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let device_info = DeviceInfo {
        id: hid_util::device_id(DRIVER, info),
        name: entry.name.to_string(),
        vendor: entry.vendor.to_string(),
        kind: model.kind,
        driver: DRIVER.to_string(),
        location: info.path().to_string_lossy().into_owned(),
        serial,
        firmware,
        product: model.is_ls100().then(|| LS100.to_string()),
    };
    let mut node = LightingNode::new(link, model, device_info);
    if model.fans && !node.link.closed() {
        if kernel {
            node.kernel_fans = true;
            node.link.shared = true;
        } else if node.link.gate.fans {
            node.fans = node.find_fans(Instant::now());
        } else {
            tracing::info!("{}: not a Commander Pro's own id, so no fan commands", node.info.name);
        }
    }
    Ok(Box::new(node))
}

/// The model a device opens as, and the gate in front of it. The entry's id, not the
/// device's, decides the model: a device rule opens a new id as the device it names
/// (the same id for every built-in entry). Fan commands only for a Commander Pro's
/// own id (`own_pid`): a device rule may have opened another one as it. A model
/// without fans (every entry a rule may name, `rules::RULE_GETS_LIGHTING_ONLY`) gets
/// none either way.
fn opened_as(entry: &SupportedDevice, own_pid: u16) -> Result<(&'static Model, protocol::Gate), String> {
    let pid = entry.pid.unwrap_or(own_pid);
    let model = model_for(pid).ok_or_else(|| format!("{DRIVER}: unknown product id {pid:04x}"))?;
    Ok((model, protocol::Gate::new(model.fans && has_fan_headers(own_pid))))
}

/// Whether Linux's `corsair-cpro` driver has the controller at `path` (`/dev/hidrawN`):
/// then it owns the fans and probes, and Candela sends them nothing.
fn kernel_driver_bound(path: &str) -> bool {
    #[cfg(target_os = "linux")]
    {
        let Some(name) = std::path::Path::new(path).file_name() else {
            return false;
        };
        let driver = std::path::Path::new("/sys/class/hidraw").join(name).join("device/driver");
        std::fs::read_link(driver).is_ok_and(|t| t.file_name().is_some_and(|n| n == "corsair-cpro"))
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = path;
        false
    }
}

/// How one command went (see [`Link::exchange`]).
#[derive(Clone, Debug, PartialEq, Eq)]
enum Sent {
    /// Its answer, as the HID library returns it (16 bytes).
    Answered(Vec<u8>),
    /// Written, but no answer came in time: a clone that doesn't answer, an answer
    /// the kernel driver or another program took. Not an error.
    Unanswered,
    /// Another program kept the shared lock: nothing was sent.
    Busy,
}

/// Sends commands one at a time, each with its answer, and closes the controller
/// for good once it stops taking them (see the module docs).
struct Link<I> {
    /// The open handle; `None` once the controller stopped taking commands. Closing
    /// it cancels the write still queued for it (Windows; description 14.1).
    io: Option<I>,
    /// The lock other Corsair programs share (see the module docs).
    guard: Guard,
    /// What the user is told once it stopped taking commands ([`Model::not_answering`]).
    not_answering: String,
    /// A command or read found it unplugged ([`DeviceError::Disconnected`]): every
    /// later call says so without any I/O, so a driver that only now and then talks
    /// to it (fans left alone, channels without LEDs) still reports it gone.
    gone: bool,
    /// When the last answer came (or the wait for it ended): the next command waits
    /// until `gap` after it.
    last_answer: Option<Instant>,
    gap: Duration,
    /// The kernel driver shares its answers: one left out says nothing.
    shared: bool,
    /// It has answered a command since it was opened.
    answers: bool,
    /// Answers left out ([`MAX_MISSES`]), and answers in a row since the last one.
    misses: u32,
    answered: u32,
    driven: Driven,
    /// The last [`TRACE_LEN`] commands and how they went, for the log.
    trace: std::collections::VecDeque<Step>,
    /// What may go out, asked right before every write.
    gate: protocol::Gate,
}

/// How long and how fast the lighting was driven, for the log of a hang.
struct Driven {
    since: Instant,
    /// Whole frames sent, and commits alone (nothing had changed).
    frames: u64,
    commits: u64,
    /// When the frames of the last [`RATE_WINDOW`] went out.
    recent: std::collections::VecDeque<Instant>,
}

impl Driven {
    fn new(since: Instant) -> Self {
        Self { since, frames: 0, commits: 0, recent: Default::default() }
    }

    /// Notes a whole frame that went out at `now`.
    fn frame(&mut self, now: Instant) {
        self.frames += 1;
        self.recent.push_back(now);
        self.forget(now);
    }

    fn forget(&mut self, now: Instant) {
        while self.recent.front().is_some_and(|&t| now.saturating_duration_since(t) > RATE_WINDOW) {
            self.recent.pop_front();
        }
    }

    /// `driven for 37.2 min: 55800 frames and 120 lone commits; 25.0 frames a
    /// second over the last 60 s`.
    fn text(&mut self, now: Instant) -> String {
        self.forget(now);
        let ran = now.saturating_duration_since(self.since);
        let window = ran.min(RATE_WINDOW).as_secs_f32().max(1.0);
        format!(
            "driven for {:.1} min: {} frames and {} lone commits; {:.1} frames a second over the last {window:.0} s",
            ran.as_secs_f32() / 60.0,
            self.frames,
            self.commits,
            self.recent.len() as f32 / window,
        )
    }
}

/// The pause between an answer and the next command for frames of `packets` commands
/// (the commit included) at `fps` frames a second: what the answers leave of the
/// frame's time, shared out evenly, within `min` ([`MIN_GAP`], or what the user chose
/// on an LS100) and [`MAX_GAP`].
///
/// At 25 frames a second a frame has 40 ms. One channel of up to 50 LEDs is 5
/// commands: 4 × 2 ms and the commit's 9 ms leave 23 ms, so 3 ms fit. Two channels of
/// 100 LEDs are 15 commands: their answers alone take 37 ms, 3 ms pauses would make it
/// 82 ms (12 frames a second), 2 ms make it 67 ms (15 a second). 25 a second would
/// need pauses of 0.2 ms, far below iCUE's shortest, so 2 ms it is there.
fn answer_gap(packets: usize, fps: f32, min: Duration) -> Duration {
    let packets = packets.max(1) as f32;
    let left = 1000.0 / fps.max(1.0) - (packets - 1.0) * PACKET_COST_MS - COMMIT_COST_MS;
    Duration::from_secs_f32((left / packets / 1000.0).max(0.0)).clamp(min, MAX_GAP)
}

/// One command in [`Link::trace`].
#[derive(Clone, Debug)]
struct Step {
    /// When it was written (or found the lock taken).
    at: Instant,
    /// Its first bytes after the report id.
    head: [u8; 4],
    outcome: Outcome,
}

/// How one command in [`Link::trace`] went.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Outcome {
    /// Answered after `ms`, with this status byte.
    Answered { ms: f32, status: u8 },
    /// Written; no answer within the wait of `ms`.
    Unanswered { ms: f32 },
    /// Not sent: another program kept the shared lock.
    Busy,
    /// The write wasn't taken within `ms`.
    WriteTimeout { ms: f32 },
    /// The write or the read failed otherwise.
    Failed,
}

impl Step {
    /// `-1234.5 ms  33 ff 00 00  answered 00 in 8.0 ms`, its time counted back
    /// from `end`.
    fn line(&self, end: Instant) -> String {
        let back = end.saturating_duration_since(self.at).as_secs_f32() * 1000.0;
        let head = self.head.map(|b| format!("{b:02x}")).join(" ");
        let how = match self.outcome {
            Outcome::Answered { ms, status } => format!("answered {status:02x} in {ms:.1} ms"),
            Outcome::Unanswered { ms } => format!("no answer in {ms:.0} ms"),
            Outcome::Busy => "not sent (lock taken)".to_string(),
            Outcome::WriteTimeout { ms } => format!("write not taken in {ms:.0} ms"),
            Outcome::Failed => "failed".to_string(),
        };
        format!("-{back:.1} ms  {head}  {how}")
    }
}

impl<I: HidIo> Link<I> {
    fn new(io: I, guard: Guard, not_answering: String, gate: protocol::Gate) -> Self {
        Self {
            io: Some(io),
            guard,
            not_answering,
            gone: false,
            last_answer: None,
            gap: MIN_GAP,
            shared: false,
            answers: false,
            misses: 0,
            answered: 0,
            driven: Driven::new(Instant::now()),
            trace: std::collections::VecDeque::with_capacity(TRACE_LEN),
            gate,
        }
    }

    /// How long a lighting command waits for its answer (see the module docs).
    fn reply_wait(&self) -> i32 {
        if self.answers && !self.shared && self.misses < MAX_MISSES { PATIENT_TIMEOUT_MS } else { REPLY_TIMEOUT_MS }
    }

    /// Notes whether a command was answered, for [`Link::reply_wait`].
    fn heard(&mut self, answered: bool) {
        if answered {
            self.answers = true;
            self.answered = self.answered.saturating_add(1);
            if self.answered >= FORGIVE_AFTER {
                self.misses = 0;
            }
        } else {
            self.answered = 0;
            self.misses = self.misses.saturating_add(1);
        }
    }

    /// Notes one command in the trace.
    fn record(&mut self, packet: &Packet, at: Instant, outcome: Outcome) {
        if self.trace.len() == TRACE_LEN {
            self.trace.pop_front();
        }
        let mut head = [0u8; 4];
        head.copy_from_slice(&packet[1..5]);
        self.trace.push_back(Step { at, head, outcome });
    }

    /// The trace as log lines, the newest last.
    fn trace_text(&self) -> String {
        let end = self.trace.back().map_or_else(Instant::now, |s| s.at);
        self.trace.iter().map(|s| s.line(end)).collect::<Vec<_>>().join("\n")
    }

    /// Whether nothing more reaches it: closed because the controller stopped taking
    /// commands, or found unplugged.
    fn closed(&self) -> bool {
        self.io.is_none() || self.gone
    }

    /// The open handle, or the error that says the controller stopped answering
    /// or was unplugged.
    fn io(&mut self) -> DeviceResult<&mut I> {
        self.usable()?;
        match &mut self.io {
            Some(io) => Ok(io),
            None => Err(DeviceError::NotAnswering(self.not_answering.clone())),
        }
    }

    /// Whether it can still be talked to, without any I/O: the error that says why
    /// not when it stopped answering or was found unplugged.
    fn usable(&self) -> DeviceResult<()> {
        if self.gone {
            Err(DeviceError::Disconnected)
        } else if self.io.is_none() {
            Err(DeviceError::NotAnswering(self.not_answering.clone()))
        } else {
            Ok(())
        }
    }

    /// Notes an unplugged controller in `result` (see [`Link::gone`]).
    fn noting<T>(&mut self, result: DeviceResult<T>) -> DeviceResult<T> {
        if matches!(result, Err(DeviceError::Disconnected)) {
            self.gone = true;
        }
        result
    }

    /// One command and its answer, as iCUE sends them (8.1): under the shared lock,
    /// held for this command only as FanControl and OpenRGB hold it, the queued
    /// reports are read away (a late answer, another program's), the command is
    /// written, and the next report within `wait_ms` is its answer. Without the lock
    /// (another program kept it [`LOCK_WAIT_MS`]) nothing is sent, unless `anyway`.
    ///
    /// A write the controller doesn't take within the HID library's second closes
    /// the handle at once (see the module docs): then this and every later call
    /// end in [`DeviceError::NotAnswering`], without any I/O.
    fn exchange(&mut self, packet: &Packet, wait_ms: i32, anyway: bool) -> DeviceResult<Sent> {
        let sent = self.exchange_once(packet, wait_ms, anyway);
        self.noting(sent)
    }

    /// [`Link::exchange`], without noting an unplugged controller.
    fn exchange_once(&mut self, packet: &Packet, wait_ms: i32, anyway: bool) -> DeviceResult<Sent> {
        self.io()?;
        // The only write is below: nothing the gate refuses gets there.
        if let Err(why) = self.gate.check(packet) {
            tracing::error!("{DRIVER}: refused {why}");
            return Err(DeviceError::Protocol(why));
        }
        // No search for devices asks it for its strings meanwhile.
        let _turn = hid_util::search::command();
        let held = self.guard.lock(LOCK_WAIT_MS);
        if held.is_none() && !anyway {
            self.record(packet, Instant::now(), Outcome::Busy);
            return Ok(Sent::Busy);
        }
        self.drain()?;
        if let Some(gap) = self.last_answer.and_then(|t| self.gap.checked_sub(t.elapsed())) {
            std::thread::sleep(gap);
        }
        let at = Instant::now();
        match self.io()?.write(packet) {
            Ok(_) => {}
            Err(DeviceError::Timeout) => {
                // Never retried: it stays queued until the handle is closed, and every
                // later write would queue behind it (14.1, cause 3).
                self.io = None;
                let ms = at.elapsed().as_secs_f32() * 1000.0;
                self.record(packet, at, Outcome::WriteTimeout { ms });
                // A reopen's lone firmware request says nothing new: only a debug line.
                if self.trace.len() > 1 {
                    tracing::warn!(
                        "Corsair lighting controller stopped taking commands, {}; {}; the last {} sent:\n{}",
                        self.driven.text(at),
                        hid_util::search::last_text(at),
                        self.trace.len(),
                        self.trace_text()
                    );
                } else {
                    tracing::debug!("Corsair lighting controller: {}", self.trace_text());
                }
                return Err(DeviceError::NotAnswering(self.not_answering.clone()));
            }
            Err(e) => {
                self.record(packet, at, Outcome::Failed);
                return Err(e);
            }
        }
        let mut reply = [0u8; READ_BUF];
        let read = self.io()?.read_timeout(&mut reply, wait_ms);
        self.last_answer = Some(Instant::now());
        let ms = at.elapsed().as_secs_f32() * 1000.0;
        match read {
            Ok(n) => {
                let status = reply[0];
                self.heard(true);
                self.record(packet, at, Outcome::Answered { ms, status });
                Ok(Sent::Answered(reply[..n.min(READ_BUF)].to_vec()))
            }
            Err(DeviceError::Timeout) => {
                self.heard(false);
                self.record(packet, at, Outcome::Unanswered { ms });
                Ok(Sent::Unanswered)
            }
            Err(e) => {
                self.record(packet, at, Outcome::Failed);
                Err(e)
            }
        }
    }

    /// One command whose answer matters (fans and sensors): the answer, which must
    /// say OK. `Ok(None)` when another program kept the shared lock.
    fn query(&mut self, packet: &Packet) -> DeviceResult<Option<Vec<u8>>> {
        match self.exchange(packet, QUERY_TIMEOUT_MS, false)? {
            Sent::Answered(reply) => match reply.first() {
                Some(0x00) => Ok(Some(reply)),
                Some(s) => Err(DeviceError::Protocol(format!("the controller answered status {s:02x}"))),
                None => Err(DeviceError::Protocol("an empty answer".into())),
            },
            Sent::Unanswered => Err(DeviceError::Protocol(format!(
                "no answer within {QUERY_TIMEOUT_MS} ms"
            ))),
            Sent::Busy => Ok(None),
        }
    }

    /// Discards queued input reports (stale or foreign answers) without waiting.
    fn drain(&mut self) -> DeviceResult<()> {
        let io = self.io()?;
        let mut buf = [0u8; READ_BUF];
        let mut drained = Ok(());
        for _ in 0..DRAIN_LIMIT {
            match io.read_timeout(&mut buf, 0) {
                Ok(_) => {}
                Err(DeviceError::Timeout) => break,
                Err(e) => {
                    drained = Err(e);
                    break;
                }
            }
        }
        self.noting(drained)
    }

    /// Asks for the firmware version (7.1). `Ok(None)` when no valid answer arrived
    /// in time, or another program kept the shared lock.
    fn firmware(&mut self) -> DeviceResult<Option<String>> {
        match self.exchange(&protocol::firmware_request(), FIRMWARE_TIMEOUT_MS, false)? {
            Sent::Answered(reply) => Ok(protocol::parse_firmware(&reply)),
            Sent::Unanswered | Sent::Busy => Ok(None),
        }
    }
}

/// A Corsair lighting controller under host control.
struct LightingNode<I> {
    link: Link<I>,
    model: &'static Model,
    info: DeviceInfo,
    /// One zone per channel (linear and resizable, or from the LS100's setup), or
    /// one per device set up on the channels.
    zones: Vec<ZoneInfo>,
    /// LEDs on each channel, in channel order (the zones of one channel follow each
    /// other).
    leds: Vec<usize>,
    /// The LS100's strips and the zones and drawing they make.
    ls100: Option<(Ls100, BuiltModel)>,
    /// The devices set up on the channels of the other models.
    channels: Option<Channels>,
    /// Until it ends, frames aren't shown.
    counting: Option<Counting>,
    /// Zone `i` drives channel byte `1 - i` (iCUE's numbering, LS100 only).
    icue_order: bool,
    /// Fraction of full white each channel may average (see [`power`]), once the user
    /// chose one; until then [`Model::power_limit_for`], for all channels together.
    power_limit: Option<f64>,
    /// Frame-rate ceiling chosen by the user (the `max_fps` option).
    max_fps: f32,
    /// The shortest pause after an answer: [`MIN_GAP`], or the user's (LS100 only).
    min_gap: Duration,
    /// What each channel shows, after the power limit; `None` when unknown.
    shown: Vec<Option<Vec<Rgb>>>,
    /// Channels that may be in software mode and must be handed back.
    taken: Vec<bool>,
    /// The Commander Pro's fan headers and probes, when Candela may use them.
    fans: Option<Fans>,
    /// Linux's corsair-cpro driver has them instead.
    kernel_fans: bool,
    /// Why the last reading of the fans and probes failed to reach the controller
    /// (unplugged, an I/O error), for the next [`Device::set_fan`] to report: the
    /// readings can't, and with the duties unchanged nothing else goes out.
    read_error: Option<DeviceError>,
}

/// The Commander Pro's fan headers and probes as found when it was opened, and what
/// Candela did with them.
#[derive(Clone, Debug)]
struct Fans {
    headers: [Header; HEADERS],
    probes: [bool; PROBES],
    /// Headers under Candela's fan control (set and not released).
    managed: [bool; HEADERS],
    /// The duty Candela wants on each header and the one last written: the
    /// controller probably stores what it is told, so small and quick changes
    /// are thinned out as for the Lian Li controllers ([`crate::lianli_kept`]).
    kept: [Kept; HEADERS],
    rpm: [Option<u16>; HEADERS],
    temps: [Option<f64>; PROBES],
    read_at: Option<Instant>,
    /// When the header kinds are asked for again, and how often they were: some
    /// header was still testing its fan ([`RECHECK_AFTER`]).
    recheck: Option<(Instant, u32)>,
}

impl Fans {
    fn new(headers: [Header; HEADERS], probes: [bool; PROBES], now: Instant) -> Self {
        Self {
            headers,
            probes,
            managed: [false; HEADERS],
            kept: [Kept::default(); HEADERS],
            rpm: [None; HEADERS],
            temps: [None; PROBES],
            read_at: None,
            recheck: headers.contains(&Header::Detecting).then(|| (now + RECHECK_AFTER, 0)),
        }
    }

    /// The channel of `header`; `pump`: the user marked it as a pump's.
    fn channel(header: usize, pump: bool) -> FanChannel {
        let (id, name) = (format!("fan{}", header + 1), format!("Fan {}", header + 1));
        let channel = if pump {
            FanChannel::pump(id, name, f32::from(protocol::fans::PUMP_LOWEST))
        } else {
            FanChannel::fan(id, name, 1).with_min_duty(f32::from(protocol::fans::LOWEST))
        };
        // Nothing hands a header back to what iCUE stored: it keeps the last duty, for
        // as long as the controller has SATA power, which a restart doesn't cut. Its
        // headers are read when it is opened and a duty goes out at once: the
        // emergency service rescues it with one set
        // (`the_emergency_service_rescues_commander_pro_fans_with_one_set`).
        channel.without_hand_back().kept_without_power().rescued_by_one_set()
    }

    /// Takes what `read` says of the headers that were still testing their fans;
    /// the others keep what they were found as.
    fn take_headers(&mut self, read: [Header; HEADERS]) {
        for (have, now) in self.headers.iter_mut().zip(read) {
            if *have == Header::Detecting {
                *have = now;
            }
        }
    }

    /// The header of channel id `fanN`.
    fn header(id: &str) -> Option<usize> {
        id.strip_prefix("fan")?.parse::<usize>().ok()?.checked_sub(1).filter(|&h| h < HEADERS)
    }

    fn fresh(&self) -> bool {
        self.read_at.is_some_and(|t| t.elapsed() < STALE_READINGS)
    }
}

fn channel_zone(channel: usize, leds: usize, max: usize) -> ZoneInfo {
    ZoneInfo::new(format!("Channel {}", channel + 1), leds, ZoneLayout::Linear).resizable(0, max)
}

/// A channel whose LEDs the user counts ([`Device::count_leds`]).
#[derive(Clone, Debug)]
struct Counting {
    channel: usize,
    /// Every channel's LEDs before.
    before: Vec<usize>,
    frame: Vec<Rgb>,
}

/// The fans and strips set up on the channels of a Commander Pro or Lighting Node.
#[derive(Clone, Debug)]
struct Channels {
    setup: ChannelsSetup,
    limits: Limits,
    /// The zones and drawing of an applied setup. Until one is applied (by the user
    /// or restored when the device opens) each channel is one resizable zone, and
    /// the setup only mirrors their LED counts.
    applied: Option<BuiltModel>,
}

impl<I: HidIo> LightingNode<I> {
    fn new(link: Link<I>, model: &'static Model, info: DeviceInfo) -> Self {
        let mut zones: Vec<ZoneInfo> = model
            .default_leds
            .iter()
            .enumerate()
            .map(|(ch, &leds)| channel_zone(ch, leds, model.max_leds))
            .collect();
        let ls100 = model.is_ls100().then(|| {
            let ls = Ls100::new(Ls100Setup::default());
            let built = ls.model();
            zones = built.zones.clone();
            (ls, built)
        });
        let leds: Vec<usize> = zones.iter().map(|z| z.led_count).collect();
        let channel_setup = (!model.is_ls100()).then(|| Channels {
            setup: ChannelsSetup::plain(&leds),
            limits: Limits::new(leds.len(), model.max_leds),
            applied: None,
        });
        let channels = zones.len();
        Self {
            link,
            model,
            info,
            zones,
            leds,
            ls100,
            channels: channel_setup,
            counting: None,
            icue_order: true,
            power_limit: None,
            max_fps: model.max_fps,
            min_gap: MIN_GAP,
            shown: vec![None; channels],
            taken: vec![false; channels],
            fans: None,
            kernel_fans: false,
            read_error: None,
        }
    }

    /// What the fan headers and probes have (read-only; found at power-up). `None`
    /// when the controller doesn't say.
    fn find_fans(&mut self, now: Instant) -> Option<Fans> {
        match self.read_headers() {
            Ok(Some((modes, probes))) => Some(Fans::new(modes, probes, now)),
            Ok(None) => None,
            Err(e) => {
                tracing::info!("{}: no fan headers read: {e}", self.info.name);
                None
            }
        }
    }

    /// The fan headers' kinds (`20`) and the connected probes (`10`): two reads,
    /// decided by the controller at power-up. `Ok(None)` when it doesn't say.
    fn read_headers(&mut self) -> DeviceResult<Option<([Header; HEADERS], [bool; PROBES])>> {
        let modes = self.link.query(&protocol::fans::modes_request())?;
        let modes = modes.as_deref().and_then(protocol::fans::parse_modes);
        let probes = self.link.query(&protocol::fans::probes_request())?;
        let probes = probes.as_deref().and_then(protocol::fans::parse_probes);
        Ok(modes.zip(probes))
    }

    /// While some header is under Candela's control, reads the speeds of every
    /// header with a fan (those left alone too: a read changes nothing) and the
    /// probes, at most once a second. A read that doesn't reach the controller is
    /// kept for the next [`Device::set_fan`] ([`LightingNode::read_error`]); one it
    /// didn't answer in time only leaves the readings to go stale.
    fn read_fans(&mut self) {
        let Some(fans) = &self.fans else { return };
        if !fans.managed.iter().any(|&m| m) || fans.read_at.is_some_and(|t| t.elapsed() < Duration::from_millis(900)) {
            return;
        }
        let (headers, probes) = (fans.headers, fans.probes);
        let link = &mut self.link;
        let mut read = || -> DeviceResult<_> {
            let mut rpm = [None; HEADERS];
            for (h, _) in headers.iter().enumerate().filter(|(_, k)| k.has_fan()) {
                let reply = link.query(&protocol::fans::speed_request(h as u8))?;
                rpm[h] = reply.as_deref().and_then(protocol::fans::parse_speed);
            }
            let mut temps = [None; PROBES];
            for (i, _) in probes.iter().enumerate().filter(|(_, p)| **p) {
                let reply = link.query(&protocol::fans::temperature_request(i as u8))?;
                temps[i] = reply.as_deref().and_then(protocol::fans::parse_temperature);
            }
            Ok((rpm, temps))
        };
        match (read(), &mut self.fans) {
            (Ok((rpm, temps)), Some(fans)) => {
                fans.rpm = rpm;
                fans.temps = temps;
                fans.read_at = Some(Instant::now());
            }
            (Ok(_), None) | (Err(DeviceError::Protocol(_)), _) => {}
            (Err(e), _) => {
                tracing::debug!("{}: reading the fans failed: {e}", self.info.name);
                self.read_error = Some(e);
            }
        }
    }

    /// Asks for the header kinds (`20`) again where a header was still testing its
    /// fan, [`RECHECK_AFTER`] after the last answer and while one still says so, and
    /// takes the headers that now report a fan (14.3, question 10). Until then such a
    /// header is left to the controller.
    fn recheck_headers(&mut self, now: Instant) {
        let Some((at, asked)) = self.fans.as_ref().and_then(|f| f.recheck) else { return };
        if now < at {
            return;
        }
        let read = self.link.query(&protocol::fans::modes_request());
        let Some(fans) = &mut self.fans else { return };
        match read {
            Ok(reply) => {
                if let Some(modes) = reply.as_deref().and_then(protocol::fans::parse_modes) {
                    fans.take_headers(modes);
                }
            }
            Err(DeviceError::Protocol(e)) => tracing::debug!("{}: the header kinds again: {e}", self.info.name),
            Err(e) => {
                tracing::debug!("{}: the header kinds again: {e}", self.info.name);
                self.read_error = Some(e);
            }
        }
        let again = fans.headers.contains(&Header::Detecting) && asked + 1 < RECHECKS;
        fans.recheck = again.then(|| (now + RECHECK_AFTER, asked + 1));
    }

    /// What runs on `header` (`22`): a fixed duty, or the controller's own curve or a
    /// speed target. A read for the emergency service (14.3, question 12): nothing in
    /// Candela asks it yet. `Ok(None)` when another program kept the shared lock or the
    /// answer is neither.
    #[cfg_attr(not(test), allow(dead_code))]
    fn running(&mut self, header: usize) -> DeviceResult<Option<Running>> {
        let header = u8::try_from(header)
            .ok()
            .filter(|&h| usize::from(h) < HEADERS)
            .ok_or_else(|| DeviceError::Unsupported(format!("no fan header {}", header + 1)))?;
        match self.link.exchange(&protocol::fans::running_request(header), QUERY_TIMEOUT_MS, false)? {
            Sent::Answered(reply) => Ok(protocol::fans::parse_running(&reply)),
            Sent::Unanswered => Err(DeviceError::Protocol(format!("no answer within {QUERY_TIMEOUT_MS} ms"))),
            Sent::Busy => Ok(None),
        }
    }

    /// A header just marked as a pump's: what Candela wants on it, and has written, is
    /// raised to the pump's floor at once.
    fn raise_to_pump_floor(&mut self, header: usize) -> DeviceResult<()> {
        let lowest = protocol::fans::PUMP_LOWEST;
        let Some(fans) = &mut self.fans else { return Ok(()) };
        let kept = &mut fans.kept[header];
        if let Some(Command::Duty(want)) = kept.want {
            kept.want = Some(Command::Duty(want.max(lowest)));
        }
        match (kept.want, kept.written()) {
            (Some(Command::Duty(want)), Some(Command::Duty(had))) if had < lowest => {
                self.write_duty(header, want, Instant::now())
            }
            _ => Ok(()),
        }
    }

    /// The channel byte of channel `ch`.
    fn channel_byte(&self, ch: usize) -> u8 {
        if self.ls100.is_some() && self.icue_order && self.leds.len() == 2 {
            1 - ch as u8
        } else {
            ch as u8
        }
    }

    /// The LEDs of each channel changed to `leds`: channels whose count changed are
    /// sent in full next (or handed back, when they lost all their LEDs).
    fn set_channel_leds(&mut self, leds: Vec<usize>) {
        for (ch, &n) in leds.iter().enumerate() {
            if self.leds.get(ch) != Some(&n)
                && let Some(s) = self.shown.get_mut(ch)
            {
                *s = None;
            }
        }
        self.leds = leds;
    }

    /// Ends the counting: every channel has its LEDs back. `dark` turns the counted
    /// ones off first (a channel without LEDs is handed back with the next frame).
    fn end_count(&mut self, dark: bool) -> DeviceResult<()> {
        let Some(mut c) = self.counting.take() else { return Ok(()) };
        let mut r = Ok(());
        if dark {
            c.frame.fill(Rgb::BLACK);
            r = self.show(&c.frame);
        }
        self.set_channel_leds(c.before);
        r
    }

    /// Sends one frame, `colors` for the LEDs each channel has now.
    fn show(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        // What each channel is to show, after the power limit; `None` for one
        // without LEDs.
        let mut next_shown: Vec<Option<Vec<Rgb>>> = Vec::with_capacity(self.leds.len());
        let mut colors = colors.to_vec();
        if self.power_limit.is_none() {
            power::apply(&mut colors, self.default_limit());
        }
        let ceiling = self.model.ceiling;
        let mut rest = &colors[..];
        for &n in &self.leds {
            let (slice, tail) = rest.split_at(n.min(rest.len()));
            rest = tail;
            next_shown.push((!slice.is_empty()).then(|| {
                let mut next = slice.to_vec();
                power::apply(&mut next, self.power_limit.unwrap_or(1.0));
                if ceiling < u8::MAX {
                    let scale = |v: u8| (u16::from(v) * u16::from(ceiling) / 255) as u8;
                    next.iter_mut().for_each(|c| *c = Rgb::new(scale(c.r), scale(c.g), scale(c.b)));
                }
                next
            }));
        }
        let any_live = next_shown.iter().any(Option::is_some);
        let to_hand_back = |ch: usize| next_shown[ch].is_none() && self.taken[ch];
        let unchanged = any_live
            && next_shown == self.shown
            && !(0..next_shown.len()).any(to_hand_back);
        let mut packets = Vec::new();
        if unchanged {
            // Nothing changed: no colours, a lone commit, as iCUE sends it (7.3).
            packets.push(protocol::commit());
        } else {
            for (ch, next) in next_shown.iter().enumerate() {
                let channel = self.channel_byte(ch);
                match next {
                    None if self.taken[ch] => packets.push(protocol::port_state(channel, PortState::Hardware)),
                    None => {}
                    Some(next) => {
                        packets.push(protocol::port_state(channel, PortState::Software));
                        if !self.taken[ch] {
                            // Taken just now: begin, once, as iCUE sends it (7.2).
                            packets.push(protocol::begin(channel));
                        }
                        protocol::encode_channel(channel, next, &mut packets);
                    }
                }
            }
            if any_live {
                packets.push(protocol::commit());
            }
        }
        // Until the packets are through, a channel being taken may already be in
        // software mode: count it as taken so it is handed back in any case.
        for (taken, shown) in self.taken.iter_mut().zip(&next_shown) {
            *taken |= shown.is_some();
        }
        if packets.is_empty() {
            return Ok(());
        }
        self.link.gap = self.gap();
        if !self.transmit(&packets)? {
            // Another program kept the lock: this frame is skipped, the next one sent whole.
            return Ok(());
        }
        if unchanged {
            self.link.driven.commits += 1;
        } else {
            self.link.driven.frame(Instant::now());
        }
        for (taken, shown) in self.taken.iter_mut().zip(&next_shown) {
            *taken = shown.is_some();
        }
        self.shown = next_shown;
        Ok(())
    }

    /// Hands every taken channel back to the controller and forgets what they show
    /// (before the zones or their channel bytes change). Nothing reaches a
    /// controller that stopped answering: it goes back to its stored lighting by
    /// itself after the quiet spell (7.5).
    fn release_all(&mut self) -> DeviceResult<()> {
        self.forget();
        if self.link.closed() {
            self.taken.iter_mut().for_each(|t| *t = false);
            return Ok(());
        }
        for z in 0..self.taken.len() {
            if !self.taken[z] {
                continue;
            }
            // Handing back matters more than waiting politely: without the lock too.
            let packet = protocol::port_state(self.channel_byte(z), PortState::Hardware);
            let wait = self.link.reply_wait();
            self.link.exchange(&packet, wait, true)?;
            self.taken[z] = false;
        }
        Ok(())
    }

    /// [`Device::set_fan`] at `now`. A duty goes out when it is new or changed by
    /// enough, and not too soon after the last write; full speed and a large rise
    /// never wait ([`Kept::due`]). The fan loop calls every second, so a duty held
    /// back goes out with a later call once it is due.
    fn set_fan_at(&mut self, channel: &str, set: FanSet, now: Instant) -> DeviceResult<()> {
        let header = Fans::header(channel)
            .filter(|&h| self.fans.as_ref().is_some_and(|f| f.headers[h].has_fan()))
            .ok_or_else(|| DeviceError::Unsupported(format!("no fan channel {channel}")))?;
        let Some(fans) = &mut self.fans else {
            return Err(DeviceError::Unsupported(format!("no fan channel {channel}")));
        };
        match set {
            FanSet::Duty(d) => {
                fans.managed[header] = true;
                let percent = Fans::channel(header, self.link.gate.pump[header]).clamp(d).round() as u8;
                fans.kept[header].want = Some(Command::Duty(percent));
                match fans.kept[header].due(now) {
                    Some(Command::Duty(percent)) => self.write_duty(header, percent, now),
                    _ => Ok(()),
                }
            }
            // Nothing hands a header back to its stored setting: it keeps the last
            // duty, and Candela stops reading it. The duty it was last told goes out
            // first if a small or quick change was held back, so the header is left
            // at what was asked for.
            FanSet::Hardware | FanSet::Release => {
                let settled = match fans.kept[header].settle() {
                    Some(Command::Duty(percent)) => self.write_duty(header, percent, now),
                    _ => Ok(()),
                };
                if let Some(fans) = &mut self.fans {
                    fans.kept[header].release();
                    fans.managed[header] = false;
                }
                settled
            }
        }
    }

    /// Writes one header's duty and notes it, or that nobody knows which duty the
    /// header has: one whose answer is lost or odd may have arrived.
    fn write_duty(&mut self, header: usize, percent: u8, now: Instant) -> DeviceResult<()> {
        let answer = self.link.query(&protocol::fans::duty(header as u8, percent));
        let kept = self.fans.as_mut().map(|f| &mut f.kept[header]);
        match answer {
            Ok(Some(_)) => {
                if let Some(kept) = kept {
                    kept.wrote(Command::Duty(percent), now);
                }
                Ok(())
            }
            // Nothing was sent.
            Ok(None) => Err(DeviceError::Io("another program kept the lock Corsair programs share".into())),
            Err(e) => {
                if let Some(kept) = kept {
                    kept.forget();
                }
                Err(e)
            }
        }
    }

    /// Forgets what the channels show, so the next frame sends them in full.
    fn forget(&mut self) {
        self.shown.iter_mut().for_each(|s| *s = None);
    }

    /// Sends `packets` one command at a time, each with its answer. After a failure
    /// what the channels show is unknown. `Ok(false)` when another program kept the
    /// lock: the rest isn't sent, and as the commit didn't go out the controller shows
    /// none of it; the next frame goes out whole.
    fn transmit(&mut self, packets: &[Packet]) -> DeviceResult<bool> {
        for packet in packets {
            let wait = self.link.reply_wait();
            match self.link.exchange(packet, wait, false) {
                Ok(Sent::Busy) => {
                    self.forget();
                    return Ok(false);
                }
                Ok(_) => {}
                Err(e) => {
                    self.forget();
                    return Err(e);
                }
            }
        }
        Ok(true)
    }

    /// Packets of one frame: per channel with LEDs, a port state and three planes
    /// per block of 50; then one commit.
    fn packets_per_frame(&self) -> usize {
        self.leds
            .iter()
            .filter(|&&n| n > 0)
            .map(|n| 1 + 3 * n.div_ceil(CHUNK))
            .sum::<usize>()
            + 1
    }

    /// The pause after each answer for the configured channels ([`answer_gap`]).
    fn gap(&self) -> Duration {
        answer_gap(self.packets_per_frame(), self.max_fps, self.min_gap)
    }

    /// Frames per second the configured channels allow, from the packet count: each
    /// command waits for its answer and the pause after it.
    fn estimated_fps(&self) -> f32 {
        let packets = self.packets_per_frame();
        let ms = (packets - 1) as f32 * PACKET_COST_MS
            + COMMIT_COST_MS
            + packets as f32 * self.gap().as_secs_f32() * 1000.0;
        (1000.0 / ms).clamp(MIN_FPS, self.max_fps.max(MIN_FPS))
    }

    /// The power limit while the user chose none.
    fn default_limit(&self) -> f64 {
        self.model.power_limit_for(self.leds.iter().sum())
    }

    fn power_note(&self) -> Option<String> {
        let limit = self.power_limit.unwrap_or_else(|| self.default_limit());
        let percent = (limit * 100.0).round();
        let on = limit < 1.0;
        if on && self.power_limit.is_none() {
            return Some(format!(
                "More than {CPRO_SHARED_LEDS} LEDs: both channels probably share one supply, so \
                 their brightness together is capped at {percent} % of full white. Change it with \
                 the power limit."
            ));
        }
        match (self.model.is_ls100(), on) {
            (true, true) => Some(format!(
                "Power limiter on: each channel is capped at {percent} % of full white (iCUE \
                 never sends more than 50 %). A few bright LEDs are not dimmed; a fully lit \
                 strip is."
            )),
            (true, false) => Some(
                "Full brightness (power limiter off). If long, bright strips flicker, connect \
                 the extra power cable Corsair recommends or set the power limit to 0.5, the \
                 most iCUE ever sends."
                    .to_string(),
            ),
            (false, true) => Some(format!(
                "Power limiter on: each channel is capped at {percent} % of full white."
            )),
            (false, false) => None,
        }
    }
}

impl<I: HidIo> Device for LightingNode<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn drawing(&self) -> Option<Drawing> {
        if let Some((_, m)) = &self.ls100 {
            return Some(m.drawing.clone());
        }
        self.channels.as_ref()?.applied.as_ref().map(|m| m.drawing.clone())
    }

    fn setup(&self) -> Option<Setup> {
        if let Some((ls, _)) = &self.ls100 {
            return ls.setup();
        }
        let c = self.channels.as_ref()?;
        let set = component::registry();
        Some(Setup {
            kind: channels::SETUP_KIND.to_string(),
            value: c.setup.to_value(),
            limits: c.setup.editor_limits(&c.limits, &set),
            warnings: c.setup.warnings(&c.limits, &set),
        })
    }

    fn set_setup(&mut self, value: &Value) -> DeviceResult<()> {
        if let Some((ls, _)) = &self.ls100 {
            let mut next = ls.clone();
            next.set_setup(value)?;
            let built = next.model();
            // Channels that lose all their LEDs are handed back by the next frame.
            self.set_channel_leds(built.zones.iter().map(|z| z.led_count).collect());
            self.zones = built.zones.clone();
            self.ls100 = Some((next, built));
            return Ok(());
        }
        let Some(c) = &mut self.channels else {
            return Err(DeviceError::Unsupported("this controller has no setup".into()));
        };
        let set = component::registry();
        let setup = ChannelsSetup::parse(value, &c.limits, &set).map_err(DeviceError::Unsupported)?;
        let _ = self.end_count(true);
        let Some(c) = &mut self.channels else { return Ok(()) };
        let built = setup.chain(self.model.product, &c.limits, &set).model();
        let leds = setup.leds(&set);
        c.setup = setup;
        self.zones = built.zones.clone();
        c.applied = Some(built);
        self.set_channel_leds(leds);
        Ok(())
    }

    fn capabilities(&self) -> Capabilities {
        // The chosen update rate is the target; how fast the controller really
        // answers decides what's reached (the device's About tab measures it). The
        // packet estimate is only a hint: capping at it held strips below what the
        // controller manages.
        let mut caps = Capabilities::live(self.max_fps.max(MIN_FPS)).with_keepalive(KEEPALIVE);
        let estimate = self.estimated_fps();
        if estimate + 0.5 < self.max_fps {
            let packets = self.packets_per_frame();
            caps = caps.with_note(format!(
                "Each update of these strips is {packets} USB messages, so expect roughly {} \
                 updates a second or a little more (the About tab shows what is measured).",
                estimate.round()
            ));
        }
        if self.model.pid != PID_LT100 && !self.model.is_ls100() {
            caps = caps.with_note(
                "The controller can't tell what is attached: set up the fans and strips on \
                 each channel in LED layout, as in iCUE's Lighting Setup (or only each \
                 channel's LED count); Detect connected devices there walks you through it \
                 by lighting them. Channels with nothing on them keep the controller's own \
                 effect.",
            );
        }
        for note in self.model.notes {
            caps = caps.with_note(*note);
        }
        if self.kernel_fans {
            caps = caps.with_note(CPRO_LINUX_NOTE);
        } else if self.model.fans && !self.link.gate.fans {
            caps = caps.with_note(CPRO_OTHER_ID_NOTE);
        } else if let Some(fans) = &self.fans {
            if fans.headers.iter().any(|h| h.has_fan()) {
                caps = caps.with_note(CPRO_FANS_NOTE);
            }
            if fans.headers.contains(&Header::Detecting) {
                caps = caps.with_note(
                    "Some fan headers were still testing their fans when Candela opened the controller: Candela asks again every few seconds, or look for devices again.",
                );
            }
        }
        if let Some(note) = self.power_note() {
            caps = caps.with_note(note);
        }
        if self.model.is_ls100() && self.max_fps > self.model.max_fps {
            caps = caps.with_note(format!(
                "Update rate {} a second, above the 25 Corsair states for the LS100. Go back to 25 \
                 if the strips flicker, stutter or freeze.",
                self.max_fps.round()
            ));
        }
        caps
    }

    fn set_zone_size(&mut self, zone: usize, led_count: usize) -> DeviceResult<()> {
        if self.ls100.is_some() {
            return Err(DeviceError::Unsupported(
                "the LS100's channels follow its setup: set up its strips in LED layout".into(),
            ));
        }
        if self.channels.as_ref().is_some_and(|c| c.applied.is_some()) {
            return Err(DeviceError::Unsupported(
                "the channels follow their setup: change the fans and strips on them in LED layout".into(),
            ));
        }
        let _ = self.end_count(true);
        let max = self.model.max_leds;
        let z = self
            .zones
            .get_mut(zone)
            .ok_or_else(|| DeviceError::Unsupported(format!("no zone {zone}")))?;
        if led_count > max {
            return Err(DeviceError::Unsupported(format!(
                "a channel takes at most {max} LEDs"
            )));
        }
        z.led_count = led_count;
        let leds: Vec<usize> = self.zones.iter().map(|z| z.led_count).collect();
        if let Some(c) = &mut self.channels {
            c.setup = ChannelsSetup::plain(&leds);
        }
        self.set_channel_leds(leds);
        Ok(())
    }

    /// The controller is told how many LEDs a channel has with every frame, and keeps
    /// none of it.
    fn count_ports(&self) -> Vec<CountPort> {
        let ports = self.channels.as_ref().map_or(0, |c| c.limits.channels.len());
        vec![CountPort { max: self.model.max_leds, cant: None }; ports]
    }

    fn count_leds(&mut self, port: Option<(usize, usize)>) -> DeviceResult<()> {
        let Some((channel, leds)) = port else {
            return self.end_count(true);
        };
        let max = self.model.max_leds;
        if channel >= self.count_ports().len() {
            return Err(DeviceError::Unsupported(format!("no port {channel}")));
        }
        if leds > max {
            return Err(DeviceError::Unsupported(format!("{leds} LEDs: a channel takes {max}")));
        }
        if self.counting.as_ref().is_some_and(|c| c.channel != channel) {
            self.end_count(true)?;
        }
        if self.counting.is_none() {
            let before = self.leds.clone();
            let mut now = before.clone();
            now[channel] = max;
            self.set_channel_leds(now);
            self.counting = Some(Counting { channel, before, frame: Vec::new() });
        }
        let at: usize = self.leds[..channel].iter().sum();
        let mut frame = vec![Rgb::BLACK; self.leds.iter().sum()];
        frame[at..at + leds].fill(count_white(leds));
        let r = self.show(&frame);
        if let Some(c) = &mut self.counting {
            c.frame = frame;
        }
        if r.is_err() {
            let _ = self.end_count(false);
        }
        r
    }

    /// Ends in [`DeviceError::NotAnswering`] when the controller stopped taking
    /// commands (also when it was opened so).
    fn start(&mut self) -> DeviceResult<()> {
        self.forget();
        self.link.drain()
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        let total = self.total_leds();
        if colors.len() != total {
            return Err(DeviceError::Protocol(format!(
                "expected {total} colours, got {}",
                colors.len()
            )));
        }
        match &self.counting {
            Some(c) => {
                let frame = c.frame.clone();
                self.show(&frame)
            }
            None => self.show(colors),
        }
    }

    fn keepalive(&mut self) -> DeviceResult<()> {
        self.link.usable()?;
        if !self.taken.iter().any(|&t| t) {
            return Ok(());
        }
        if self.transmit(&[protocol::commit()])? {
            self.link.driven.commits += 1;
        }
        Ok(())
    }

    /// While the lighting stands still, the whole frame goes out again half a
    /// second after the last change and then every 2 seconds ([`RESEND`]: a frame
    /// skipped while another program held the lock, a channel another program
    /// handed back, and the hub never left quiet); the keepalive's lone commit comes
    /// in between.
    fn resend(&self) -> Resend {
        RESEND
    }

    fn forget_shown(&mut self) {
        self.forget();
    }

    fn options(&self) -> Vec<DeviceOption> {
        let mut options = vec![
            DeviceOption::number(
                OPT_POWER_LIMIT,
                "Power limit",
                POWER_HELP,
                (0.1, 1.0, 0.05),
                "",
                self.power_limit.unwrap_or_else(|| self.default_limit()),
                self.default_limit(),
            ),
            DeviceOption::number(
                OPT_MAX_FPS,
                "Update rate",
                if self.model.is_ls100() { LS100_FPS_HELP } else { FPS_HELP },
                FPS_RANGE,
                "fps",
                f64::from(self.max_fps),
                f64::from(self.model.max_fps),
            ),
        ];
        if self.ls100.is_some() {
            options.push(DeviceOption::number(
                OPT_PAUSE,
                "Command pause",
                PAUSE_HELP,
                PAUSE_RANGE,
                "ms",
                self.min_gap.as_millis() as f64,
                MIN_GAP.as_millis() as f64,
            ));
            options.push(
                DeviceOption::boolean(
                    OPT_ICUE_ORDER,
                    "iCUE channel numbering",
                    ICUE_ORDER_HELP,
                    self.icue_order,
                    true,
                )
                .in_group(OPTION_GROUP_LAYOUT),
            );
        }
        // Every header, also one still testing its fan: a mark set before must hold
        // once it shows a fan.
        if self.fans.is_some() {
            options.extend((0..HEADERS).map(|h| {
                let pump = self.link.gate.pump[h];
                DeviceOption::choice(
                    pump_option(h),
                    format!("Fan header {}", h + 1),
                    CPRO_PUMP_HELP,
                    &[FAN, PUMP],
                    if pump { PUMP } else { FAN },
                    FAN,
                )
                .in_group(OPTION_GROUP_LAYOUT)
            }));
        }
        options
    }

    fn set_option(&mut self, key: &str, value: &Value) -> DeviceResult<()> {
        if key == OPT_DELTA_RETIRED {
            return Ok(());
        }
        let option = self
            .options()
            .into_iter()
            .find(|o| o.key == key)
            .ok_or_else(|| DeviceError::Unsupported(format!("no option {key}")))?;
        let value = option.check(value)?;
        if let Some(h) = (0..HEADERS).find(|&h| pump_option(h) == key) {
            let pump = value.as_str() == Some(PUMP);
            self.link.gate.pump[h] = pump;
            return if pump { self.raise_to_pump_floor(h) } else { Ok(()) };
        }
        match key {
            OPT_POWER_LIMIT => {
                // Off chosen by the user stays off when LEDs are added; a limit equal
                // to the one for this many LEDs is the default (or a reset to it).
                let default = self.default_limit();
                self.power_limit = value.as_f64().filter(|&v| v >= 1.0 || v != default);
            }
            OPT_MAX_FPS => {
                self.max_fps = value.as_f64().map_or(self.model.max_fps, |f| f.round() as f32);
            }
            OPT_PAUSE => {
                self.min_gap = value.as_f64().map_or(MIN_GAP, |ms| Duration::from_millis(ms.round() as u64));
            }
            OPT_ICUE_ORDER => {
                let on = value.as_bool().unwrap_or(true);
                if on != self.icue_order {
                    // Hand the channels back under the old numbering first.
                    self.release_all()?;
                    self.icue_order = on;
                }
            }
            _ => return Err(DeviceError::Unsupported(format!("no option {key}"))),
        }
        Ok(())
    }

    fn sleep_lighting(&self) -> candela_core::SleepLighting {
        // Without the host it soon goes back to the lighting stored in it, which only
        // iCUE writes (see "What is never sent").
        candela_core::SleepLighting::none(candela_core::sleep::NOTE_FALLS_BACK)
    }

    fn detection(&self) -> Detection {
        // No channel can tell what is on it (attached-device-detection.md 1): the
        // website sets them up by lighting LEDs with ordinary frames. The LS100's
        // strips are picked as a layout instead (its setup). The Commander Pro also
        // reports its fan headers and probes.
        match (self.model.fans, self.model.is_ls100()) {
            (true, _) => Detection::BOTH,
            (false, false) => Detection::GUIDED,
            (false, true) => Detection::NONE,
        }
    }

    fn detect_attached(&mut self) -> DeviceResult<Attached> {
        if !self.model.fans {
            return Err(DeviceError::Unsupported(
                "this controller can't tell what is plugged into it".into(),
            ));
        }
        // Its LED channels can't tell what is on them: each says so (`unknown`), and
        // they are set up step by step (`detection().guided`).
        let channels = (0..self.leds.len())
            .map(|ch| AttachedChannel::unknown(format!("Channel {}", ch + 1)))
            .collect();
        let found = Attached { channels, ..Attached::default() };
        if self.kernel_fans {
            // The kernel driver would take the answers (see "Fans and probes").
            return Ok(found.with_note(
                "The corsair-cpro kernel driver has this controller's fan headers and probes, so \
                 Candela doesn't ask it: its fans and probes are under Sensors.",
            ));
        }
        if !self.link.gate.fans {
            return Ok(found.with_note(CPRO_OTHER_ID_NOTE));
        }
        // Two reads (`20`, `10`; description D1 and D2), the same as when it opened.
        // The controller decided both when it got power, so asking again only shows
        // headers that were still testing then.
        let (headers, probes) = match self.read_headers()? {
            Some(read) => read,
            None => match &self.fans {
                Some(fans) => (fans.headers, fans.probes),
                None => {
                    return Err(DeviceError::Protocol(
                        "the controller didn't say (another program may be talking to it): try \
                         again"
                            .into(),
                    ));
                }
            },
        };
        // A header that was still testing its fan when the controller was opened gets
        // its channel now, if it reports a fan.
        if let Some(fans) = &mut self.fans {
            fans.take_headers(headers);
        }
        let mut found = found;
        found.fans = headers
            .iter()
            .enumerate()
            .map(|(h, header)| {
                let kind = match header {
                    Header::Empty => FanFound::Nothing,
                    Header::Dc => FanFound::ThreePin,
                    Header::Pwm => FanFound::FourPin,
                    Header::Detecting => FanFound::Detecting,
                };
                AttachedFan::new(format!("Fan {}", h + 1), kind)
            })
            .collect();
        found.probes = probes
            .iter()
            .enumerate()
            .map(|(i, &connected)| AttachedProbe {
                name: format!("Temperature probe {}", i + 1),
                connected,
            })
            .collect();
        if headers.contains(&Header::Detecting) {
            found = found.with_note(
                "Some headers were still testing their fans after power-up: detect again in a few \
                 seconds.",
            );
        }
        Ok(found.with_note(
            "The controller looked for fans and probes when it last got power: one plugged in \
             since then shows only after the PC was switched fully off (it's powered over SATA). \
             A pump on a fan header shows as a fan, and a header switched off in iCUE as empty.",
        ))
    }

    fn stop(&mut self) -> DeviceResult<()> {
        let _ = self.end_count(false);
        self.release_all()?;
        if self.link.closed() {
            return Ok(());
        }
        self.link.drain()
    }

    fn fan_channels(&self) -> Vec<FanChannel> {
        let Some(fans) = &self.fans else { return Vec::new() };
        (0..HEADERS)
            .filter(|&h| fans.headers[h].has_fan())
            .map(|h| Fans::channel(h, self.link.gate.pump[h]))
            .collect()
    }

    /// Also reports what kept the last reading from reaching the controller, and an
    /// unplugged or closed controller, though the duty itself wouldn't go out: so
    /// the service notices one whose fans are only read.
    fn set_fan(&mut self, channel: &str, set: FanSet) -> DeviceResult<()> {
        if let Some(e) = self.read_error.take() {
            return Err(e);
        }
        self.link.usable()?;
        self.set_fan_at(channel, set, Instant::now())
    }

    fn fan_readings(&mut self) -> Vec<FanReading> {
        self.recheck_headers(Instant::now());
        self.read_fans();
        let Some(fans) = &self.fans else { return Vec::new() };
        let fresh = fans.fresh();
        (0..HEADERS)
            .filter(|&h| fans.headers[h].has_fan())
            .map(|h| {
                let managed = fans.managed[h];
                let rpm = fans.rpm[h].filter(|_| fresh).map(u32::from);
                let duty = match fans.kept[h].written() {
                    Some(Command::Duty(d)) if managed => Some(f32::from(d)),
                    _ => None,
                };
                FanReading::new(format!("fan{}", h + 1), rpm, duty)
            })
            .collect()
    }

    fn sensor_readings(&mut self) -> Vec<SensorReading> {
        let Some(fans) = &self.fans else { return Vec::new() };
        if !fans.fresh() || !fans.managed.iter().any(|&m| m) {
            return Vec::new();
        }
        fans.temps
            .iter()
            .enumerate()
            .filter_map(|(i, t)| {
                let t = (*t)?;
                (-20.0..=150.0).contains(&t).then(|| {
                    SensorReading::new(
                        format!("{}/temp{}", self.info.id, i + 1),
                        self.info.name.clone(),
                        SensorKind::Temperature,
                        format!("Temperature probe {}", i + 1),
                        t,
                    )
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hid_util::MockIo;
    use serde_json::json;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

    fn test_info() -> DeviceInfo {
        DeviceInfo {
            id: "corsair_lighting_node:test".into(),
            name: "test".into(),
            vendor: VENDOR.into(),
            kind: DeviceKind::LedStrip,
            driver: DRIVER.into(),
            location: "mock".into(),
            serial: None,
            firmware: None,
            product: None,
        }
    }

    fn device(pid: u16) -> (LightingNode<MockIo>, MockIo) {
        let mock = MockIo::new();
        let model = model_for(pid).expect("known model");
        let dev = LightingNode::new(link(mock.clone(), model), model, test_info());
        (dev, mock)
    }

    fn link<I: HidIo>(io: I, model: &Model) -> Link<I> {
        Link::new(io, Guard::none(), model.not_answering(), protocol::Gate::new(model.fans))
    }

    /// A 65-byte report holding `bytes` after the report id.
    fn report(bytes: &[u8]) -> Vec<u8> {
        let mut v = vec![0u8; protocol::PACKET_LEN];
        v[1..=bytes.len()].copy_from_slice(bytes);
        v
    }

    /// Command, channel, start, count and plane of each direct packet; the first
    /// two bytes of other packets.
    fn heads(writes: &[Vec<u8>]) -> Vec<Vec<u8>> {
        writes
            .iter()
            .map(|w| match w[1] {
                0x32 => w[1..6].to_vec(),
                0x38 => w[1..4].to_vec(),
                _ => w[1..3].to_vec(),
            })
            .collect()
    }

    /// How a [`TestIo`]'s writes go.
    const WRITES_OK: u8 = 0;
    /// Every write fails as for an unplugged device.
    const WRITES_FAIL: u8 = 1;
    /// Every write times out, as for a controller that stopped taking commands.
    const WRITES_TIME_OUT: u8 = 2;

    /// A scripted controller: records writes in a [`MockIo`], fails or times out
    /// writes as `mode` says, and with `answer` replies to each command after it is
    /// written (firmware 0.10.4 to `[02]`, an ok status to everything else). `closed`
    /// is set when the driver drops (closes) it.
    struct TestIo {
        inner: MockIo,
        mode: Arc<AtomicU8>,
        answer: bool,
        closed: Arc<AtomicBool>,
    }

    impl TestIo {
        fn new(inner: &MockIo, answer: bool) -> (Self, Arc<AtomicU8>) {
            let mode = Arc::new(AtomicU8::new(WRITES_OK));
            let io = Self {
                inner: inner.clone(),
                mode: Arc::clone(&mode),
                answer,
                closed: Arc::new(AtomicBool::new(false)),
            };
            (io, mode)
        }
    }

    impl Drop for TestIo {
        fn drop(&mut self) {
            self.closed.store(true, Ordering::SeqCst);
        }
    }

    impl HidIo for TestIo {
        fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
            match self.mode.load(Ordering::SeqCst) {
                WRITES_FAIL => return Err(DeviceError::Io("unplugged".into())),
                // hid_util classifies the HID library's write timeout so.
                WRITES_TIME_OUT => {
                    self.inner.write(data)?;
                    return Err(DeviceError::Timeout);
                }
                _ => {}
            }
            let n = self.inner.write(data)?;
            if self.answer {
                let mut reply = vec![0u8; 16];
                if data.get(1) == Some(&0x02) {
                    reply[1..4].copy_from_slice(&[0, 10, 4]);
                }
                self.inner.push_reply(reply);
            }
            Ok(n)
        }
        fn read_timeout(&mut self, buf: &mut [u8], timeout_ms: i32) -> DeviceResult<usize> {
            self.inner.read_timeout(buf, timeout_ms)
        }
        fn send_feature_report(&mut self, data: &[u8]) -> DeviceResult<()> {
            self.inner.send_feature_report(data)
        }
        fn get_feature_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
            self.inner.get_feature_report(buf)
        }
    }

    #[test]
    fn supported_table_matches_the_models() {
        assert_eq!(SUPPORTED.len(), 7);
        for entry in SUPPORTED {
            assert_eq!(entry.driver, DRIVER);
            assert_eq!(entry.vid, 0x1B1C);
            assert!(entry.experimental);
            assert!(entry.interface.is_none() && entry.usage_page.is_none());
            let model = model_for(entry.pid.unwrap()).expect("every entry has a model");
            assert!(model.default_leds.iter().all(|&n| n <= model.max_leds));
        }
        let pids: Vec<u16> = SUPPORTED.iter().filter_map(|e| e.pid).collect();
        assert_eq!(pids, [0x0C10, 0x0C0B, 0x0C1A, 0x0C1E, 0x0C23, 0x1D00, 0x1D04]);
        assert!(model_for(PID_1000D).unwrap().fans && !model_for(PID_SPEC_OMEGA).unwrap().fans);
        assert_eq!(model_for(PID_SPEC_OMEGA).unwrap().default_leds, [30, 0]);
    }

    #[test]
    fn zones_follow_the_model() {
        let (ls100, _) = device(PID_LS100);
        let zones = ls100.zones();
        assert_eq!(zones.len(), 2);
        assert_eq!(zones[0].name, "Lighting Channel 1");
        assert_eq!(zones[0].led_count, 84);
        assert_eq!(zones[0].resizable, None, "the setup decides");
        assert_eq!(zones[1].name, "Lighting Channel 2");
        assert_eq!(zones[1].led_count, 0);
        assert!(matches!(zones[0].layout, ZoneLayout::Points { .. }));
        assert_eq!(ls100.drawing().unwrap().leds.len(), 84);
        assert_eq!(ls100.setup().unwrap().kind, "monitor_backlight");

        let (lnp, _) = device(PID_LIGHTING_NODE_PRO);
        assert_eq!(lnp.zones()[0].name, "Channel 1");
        assert_eq!(lnp.zones()[0].layout, ZoneLayout::Linear);
        assert!(lnp.drawing().is_none(), "no devices set up: a generic drawing");
        assert_eq!(lnp.setup().unwrap().kind, "led_channels");

        let (core, _) = device(PID_LIGHTING_NODE_CORE);
        assert_eq!(core.zones().len(), 1);
        assert_eq!(core.zones()[0].resizable, Some([0, 204]));

        let (cpro, _) = device(PID_COMMANDER_PRO);
        assert_eq!(cpro.total_leds(), 0);
    }

    #[test]
    fn first_frame_takes_the_channel_and_sends_everything() {
        let (mut dev, mock) = device(PID_LS100);
        dev.start().unwrap();
        dev.write_frame(&vec![Rgb::new(10, 20, 30); 84]).unwrap();
        let writes = mock.writes();
        assert!(writes.iter().all(|w| w.len() == 65));
        // iCUE's Lighting Channel 1 is channel byte 1: taken, begun, coloured.
        assert_eq!(
            heads(&writes),
            vec![
                vec![0x38, 1, 2],
                vec![0x34, 1],
                vec![0x32, 1, 0, 50, 0],
                vec![0x32, 1, 0, 50, 1],
                vec![0x32, 1, 0, 50, 2],
                vec![0x32, 1, 50, 34, 0],
                vec![0x32, 1, 50, 34, 1],
                vec![0x32, 1, 50, 34, 2],
                vec![0x33, 0xFF],
            ]
        );
        assert_eq!(writes[0], report(&[0x38, 0x01, 0x02]));
        assert_eq!(writes[1], report(&[0x34, 0x01]));
        assert!(writes[2][6..56].iter().all(|&b| b == 10));
        assert!(writes[3][6..56].iter().all(|&b| b == 20));
        assert!(writes[7][6..40].iter().all(|&b| b == 30));
        assert!(writes[7][40..].iter().all(|&b| b == 0));
        assert_eq!(writes[8], report(&[0x33, 0xFF]));
    }

    /// The description's golden packets G4 and G5 as a frame: LEDs 0 to 2 of
    /// channel 0 red, byte for byte (with the begin iCUE sends after taking it).
    #[test]
    fn a_frame_is_the_golden_packets() {
        let (mut dev, mock) = device(PID_LIGHTING_NODE_PRO);
        dev.set_zone_size(0, 3).unwrap();
        dev.start().unwrap();
        dev.write_frame(&[Rgb::new(0xFF, 0, 0); 3]).unwrap();
        assert_eq!(
            mock.writes(),
            vec![
                report(&[0x38, 0x00, 0x02]),
                report(&[0x34, 0x00]),
                report(&[0x32, 0x00, 0x00, 0x03, 0x00, 0xFF, 0xFF, 0xFF]),
                report(&[0x32, 0x00, 0x00, 0x03, 0x01]),
                report(&[0x32, 0x00, 0x00, 0x03, 0x02]),
                report(&[0x33, 0xFF]),
            ]
        );
    }

    #[test]
    fn an_unchanged_frame_is_a_lone_commit_and_a_change_goes_out_whole() {
        let (mut dev, mock) = device(PID_LS100);
        dev.start().unwrap();
        let mut frame = vec![Rgb::new(10, 20, 30); 84];
        dev.write_frame(&frame).unwrap();
        mock.clear();

        // The same frame again (the service's keepalive path): just a commit.
        dev.write_frame(&frame).unwrap();
        assert_eq!(heads(&mock.writes()), vec![vec![0x33, 0xFF]]);
        mock.clear();

        // One LED changed: the whole channel goes out, with its port state; no
        // begin, it is taken already.
        frame[60].r = 99;
        dev.write_frame(&frame).unwrap();
        let writes = mock.writes();
        assert_eq!(
            heads(&writes),
            vec![
                vec![0x38, 1, 2],
                vec![0x32, 1, 0, 50, 0],
                vec![0x32, 1, 0, 50, 1],
                vec![0x32, 1, 0, 50, 2],
                vec![0x32, 1, 50, 34, 0],
                vec![0x32, 1, 50, 34, 1],
                vec![0x32, 1, 50, 34, 2],
                vec![0x33, 0xFF],
            ]
        );
        assert_eq!(writes[4][6 + 10], 99);
    }

    #[test]
    fn a_resend_goes_out_whole_and_keeps_going_while_still() {
        let (mut dev, mock) = device(PID_LS100);
        dev.start().unwrap();
        let frame = vec![Rgb::new(1, 2, 3); 84];
        dev.write_frame(&frame).unwrap();
        mock.clear();
        dev.forget_shown();
        dev.write_frame(&frame).unwrap();
        assert_eq!(mock.writes().len(), 8, "port state, six planes, commit");
        assert_eq!(heads(&mock.writes())[0], vec![0x38, 1, 2]);
        assert_eq!(dev.resend(), RESEND);
    }

    #[test]
    fn ls100_runs_at_full_brightness_unless_limited() {
        let (mut dev, mock) = device(PID_LS100);
        dev.start().unwrap();
        dev.write_frame(&vec![Rgb::WHITE; 84]).unwrap();
        let writes = mock.writes();
        // No limit by default: full white goes out as is.
        for w in &writes[2..8] {
            let n = w[4] as usize;
            assert!(w[6..6 + n].iter().all(|&b| b == 255), "{w:?}");
        }

        // Limited to half, as iCUE drives it: colour values up to 127.
        mock.clear();
        dev.set_option(OPT_POWER_LIMIT, &json!(0.5)).unwrap();
        dev.write_frame(&vec![Rgb::WHITE; 84]).unwrap();
        let writes = mock.writes();
        assert_eq!(writes.len(), 8, "the whole frame again");
        assert!(writes[1][6..56].iter().all(|&b| b == 127));
    }

    #[test]
    fn other_models_do_not_limit_by_default() {
        let (mut dev, mock) = device(PID_LIGHTING_NODE_PRO);
        dev.start().unwrap();
        dev.write_frame(&[Rgb::WHITE; 40]).unwrap();
        assert!(mock.writes()[2][6..46].iter().all(|&b| b == 255));
        assert_eq!(dev.options()[0].default, json!(1.0));
    }

    /// Both channels of a Commander Pro share one budget: more LEDs than it lights at
    /// full white are limited together until the user chooses.
    #[test]
    fn a_commander_pro_with_many_leds_is_limited_over_both_channels() {
        let shown = |dev: &LightingNode<MockIo>, ch: usize| dev.shown[ch].clone().unwrap()[0];
        let (mut dev, _) = device(PID_COMMANDER_PRO);
        dev.set_zone_size(0, 204).unwrap();
        // One full channel: nothing changes.
        assert_eq!(dev.options()[0].default, json!(1.0));
        assert!(!dev.capabilities().notes.iter().any(|n| n.contains("204 LEDs")));
        dev.set_zone_size(1, 204).unwrap();
        assert_eq!(dev.options()[0].value, json!(0.5));
        assert_eq!(dev.options()[0].default, json!(0.5));
        assert!(dev.capabilities().notes.iter().any(|n| n.contains("204 LEDs") && n.contains("50 %")));
        dev.start().unwrap();
        dev.write_frame(&vec![Rgb::WHITE; 408]).unwrap();
        assert_eq!((shown(&dev, 0), shown(&dev, 1)), (Rgb::new(127, 127, 127), Rgb::new(127, 127, 127)));
        // One channel white, the other dark: within the budget.
        let mut half = vec![Rgb::WHITE; 408];
        half[204..].fill(Rgb::BLACK);
        dev.write_frame(&half).unwrap();
        assert_eq!(shown(&dev, 0), Rgb::WHITE);
        // The user's choice counts, off too.
        dev.set_option(OPT_POWER_LIMIT, &json!(1.0)).unwrap();
        dev.write_frame(&vec![Rgb::WHITE; 408]).unwrap();
        assert_eq!(shown(&dev, 1), Rgb::WHITE);
        assert_eq!(dev.options()[0].value, json!(1.0));
        // Reset to the default.
        dev.set_option(OPT_POWER_LIMIT, &json!(0.5)).unwrap();
        assert_eq!(dev.power_limit, None);
        // Off saved before the LEDs are set up stays off.
        let (mut dev, _) = device(PID_1000D);
        dev.set_option(OPT_POWER_LIMIT, &json!(1.0)).unwrap();
        dev.set_zone_size(0, 204).unwrap();
        dev.set_zone_size(1, 12).unwrap();
        assert_eq!(dev.options()[0].value, json!(1.0));
        assert_eq!(dev.options()[0].default, json!(0.9));
        // The other models as before.
        let (mut dev, _) = device(PID_LIGHTING_NODE_PRO);
        dev.set_zone_size(0, 204).unwrap();
        dev.set_zone_size(1, 204).unwrap();
        assert_eq!(dev.options()[0].value, json!(1.0));
    }

    #[test]
    fn options_are_checked_and_clamped() {
        let (mut dev, _) = device(PID_LS100);
        let opts = dev.options();
        assert_eq!(opts.len(), 4);
        assert_eq!(opts[0].key, "power_limit");
        assert_eq!(opts[0].value, json!(1.0));
        assert_eq!(opts[0].default, json!(1.0));
        assert_eq!(opts[1].key, "max_fps");
        assert_eq!(opts[1].default, json!(25.0), "Corsair's rate for the LS100");
        assert_eq!(opts[2].key, "command_pause");
        assert_eq!(opts[2].default, json!(2.0), "as iCUE paces it");
        assert_eq!(opts[3].key, "icue_channel_order");
        assert_eq!(opts[3].group.as_deref(), Some("layout"));
        assert!(opts[..3].iter().all(|o| o.group.is_none()));
        let lnp = device(PID_LIGHTING_NODE_PRO).0.options();
        assert_eq!(lnp.len(), 2);
        assert_eq!(lnp[1].default, json!(25.0), "iCUE's rate");
        assert_eq!(device(PID_LIGHTING_NODE_CORE).0.options()[1].default, json!(25.0));
        assert_eq!(device(PID_COMMANDER_PRO).0.options()[1].default, json!(30.0));

        dev.set_option(OPT_POWER_LIMIT, &json!(0.05)).unwrap();
        assert_eq!(dev.power_limit, Some(0.1));
        dev.set_option(OPT_POWER_LIMIT, &json!(7)).unwrap();
        assert_eq!(dev.power_limit, Some(1.0));
        assert!(dev.set_option(OPT_POWER_LIMIT, &json!("bright")).is_err());
        // "Send only changes" is gone: a saved value is taken and ignored.
        dev.set_option("delta_updates", &json!(true)).unwrap();
        assert!(!dev.options().iter().any(|o| o.key == "delta_updates"));
        assert!(dev.set_option("fan_speed", &json!(1)).is_err());
        assert_eq!(dev.options()[0].value, json!(1.0));
    }

    #[test]
    fn capabilities_explain_the_limiter() {
        let (mut dev, _) = device(PID_LS100);
        let caps = dev.capabilities();
        assert_eq!(caps.keepalive_ms, Some(2000));
        assert_eq!(caps.output.max_fps(), Some(25.0), "Corsair: 25 updates a second");
        assert!(
            caps.notes
                .iter()
                .any(|n| n.contains("limiter off") && n.contains("0.5"))
        );
        assert!(caps.notes.iter().any(|n| n.contains("LED layout")));
        dev.set_option(OPT_POWER_LIMIT, &json!(0.5)).unwrap();
        assert!(
            dev.capabilities()
                .notes
                .iter()
                .any(|n| n.contains("50 %") && n.contains("iCUE"))
        );

        let (mut cpro, _) = device(PID_COMMANDER_PRO);
        assert!(!cpro.capabilities().notes.iter().any(|n| n.contains("limiter") || n.contains("corsair-cpro")));
        cpro.kernel_fans = true;
        assert!(cpro.capabilities().notes.iter().any(|n| n.contains("corsair-cpro")));
        assert!(cpro.fan_channels().is_empty(), "the kernel has them");
    }

    #[test]
    fn frame_rate_estimate_drops_for_long_channels() {
        let (mut dev, _) = device(PID_COMMANDER_PRO);
        assert_eq!(dev.estimated_fps(), 30.0);
        dev.set_zone_size(0, 204).unwrap();
        dev.set_zone_size(1, 204).unwrap();
        // 2 × (1 + 3 × 5) + 1 = 33 packets: 32 × 2 ms, the commit's 9 ms, 33 pauses of 2 ms.
        let fps = dev.estimated_fps();
        assert!((7.0..=7.4).contains(&fps), "{fps}");
        // A higher update rate cannot beat the packets.
        dev.set_option(OPT_MAX_FPS, &json!(60)).unwrap();
        assert_eq!(dev.estimated_fps(), fps);
    }

    #[test]
    fn the_update_rate_is_the_target_not_the_packet_estimate() {
        // Two channels of 84 LEDs are 15 packets: the estimate says ~15 fps, but the
        // chosen rate is what the worker aims for; the estimate becomes a note.
        let (mut dev, _) = device(PID_LIGHTING_NODE_PRO);
        dev.set_zone_size(0, 84).unwrap();
        dev.set_zone_size(1, 84).unwrap();
        dev.set_option(OPT_MAX_FPS, &json!(60)).unwrap();
        assert_eq!(dev.packets_per_frame(), 15);
        let caps = dev.capabilities();
        assert_eq!(caps.output.max_fps(), Some(60.0));
        assert!(caps.notes.iter().any(|n| n.contains("15 USB messages")), "{:?}", caps.notes);
    }

    #[test]
    fn the_ls100_update_rate_can_be_raised() {
        let (mut dev, _) = device(PID_LS100);
        assert_eq!(dev.capabilities().output.max_fps(), Some(25.0));
        assert!(!dev.capabilities().notes.iter().any(|n| n.contains("above the 25")));
        dev.set_option(OPT_MAX_FPS, &json!(60)).unwrap();
        assert_eq!(dev.capabilities().output.max_fps(), Some(60.0));
        assert!(dev.capabilities().notes.iter().any(|n| n.contains("above the 25")));
        dev.set_option(OPT_MAX_FPS, &json!(500)).unwrap();
        assert_eq!(dev.options()[1].value, json!(60.0), "clamped to the range");
        dev.set_option(OPT_MAX_FPS, &json!(40.4)).unwrap();
        assert_eq!(dev.capabilities().output.max_fps(), Some(40.0));
        assert!(dev.set_option(OPT_MAX_FPS, &json!("fast")).is_err());
        dev.set_option(OPT_MAX_FPS, &json!(25)).unwrap();
        assert_eq!(dev.capabilities().output.max_fps(), Some(25.0));
    }

    #[test]
    fn counting_lights_one_channel_to_its_limit_and_puts_everything_back() {
        let (mut dev, mock) = device(PID_LIGHTING_NODE_PRO);
        dev.set_setup(&json!({ "channels": [{ "devices": [{ "component": "corsair.rgb.ql120" }] }] })).unwrap();
        dev.start().unwrap();
        dev.write_frame(&[Rgb::new(5, 5, 5); 34]).unwrap();
        let (zones, setup) = (dev.zones().to_vec(), dev.setup());
        assert_eq!(dev.count_ports(), vec![CountPort { max: 204, cant: None }; 2]);
        assert!(dev.count_leds(Some((1, 205))).is_err() && dev.count_leds(Some((2, 1))).is_err());
        mock.clear();
        // The second channel has nothing on it: 204 LEDs for now, three of them lit.
        dev.count_leds(Some((1, 3))).unwrap();
        let red: Vec<Vec<u8>> = mock.writes().into_iter().filter(|w| w[1..3] == [0x32, 1] && w[5] == 0).collect();
        assert_eq!(red.iter().map(|w| usize::from(w[4])).sum::<usize>(), 204);
        assert_eq!(red.iter().flat_map(|w| &w[6..6 + usize::from(w[4])]).filter(|v| **v > 0).count(), 3);
        assert_eq!((dev.zones(), dev.setup(), dev.total_leds()), (&zones[..], setup, 34));
        // The service's own frames wait.
        mock.clear();
        dev.write_frame(&[Rgb::WHITE; 34]).unwrap();
        assert_eq!(mock.writes().len(), 1, "a lone commit");
        dev.count_leds(None).unwrap();
        assert_eq!(dev.leds, [34, 0]);
        mock.clear();
        dev.write_frame(&[Rgb::WHITE; 34]).unwrap();
        assert!(mock.writes().iter().any(|w| w[1..4] == [0x38, 1, 1]), "the empty channel goes back to the controller");
        dev.count_leds(Some((0, 10))).unwrap();
        dev.stop().unwrap();
        assert_eq!(dev.leds, [34, 0]);
        assert!(device(PID_LS100).0.count_ports().is_empty());
    }

    #[test]
    fn resizing_is_bounded_and_resends_the_channel() {
        let (mut dev, mock) = device(PID_LIGHTING_NODE_PRO);
        assert!(dev.set_zone_size(0, 205).is_err());
        assert!(dev.set_zone_size(2, 10).is_err());
        dev.start().unwrap();
        dev.write_frame(&[Rgb::new(5, 5, 5); 40]).unwrap();
        mock.clear();

        dev.set_zone_size(0, 15).unwrap();
        dev.set_zone_size(1, 27).unwrap();
        dev.write_frame(&[Rgb::new(5, 5, 5); 42]).unwrap();
        assert_eq!(
            heads(&mock.writes()),
            vec![
                vec![0x38, 0, 2],
                vec![0x32, 0, 0, 15, 0],
                vec![0x32, 0, 0, 15, 1],
                vec![0x32, 0, 0, 15, 2],
                vec![0x38, 1, 2],
                vec![0x34, 1],
                vec![0x32, 1, 0, 27, 0],
                vec![0x32, 1, 0, 27, 1],
                vec![0x32, 1, 0, 27, 2],
                vec![0x33, 0xFF],
            ]
        );

        let (mut big, _) = device(PID_LIGHTING_NODE_PRO);
        big.set_zone_size(1, 204).unwrap();
        assert!(big.set_zone_size(1, 205).is_err());
    }

    #[test]
    fn a_channel_resized_to_zero_is_handed_back() {
        let (mut dev, mock) = device(PID_LIGHTING_NODE_PRO);
        dev.set_zone_size(1, 10).unwrap();
        dev.start().unwrap();
        dev.write_frame(&[Rgb::new(1, 1, 1); 50]).unwrap();
        mock.clear();

        dev.set_zone_size(1, 0).unwrap();
        dev.write_frame(&[Rgb::new(1, 1, 1); 40]).unwrap();
        assert_eq!(
            heads(&mock.writes()),
            vec![
                vec![0x38, 0, 2],
                vec![0x32, 0, 0, 40, 0],
                vec![0x32, 0, 0, 40, 1],
                vec![0x32, 0, 0, 40, 2],
                vec![0x38, 1, 1],
                vec![0x33, 0xFF],
            ]
        );
        mock.clear();

        dev.write_frame(&[Rgb::new(1, 1, 1); 40]).unwrap();
        assert_eq!(heads(&mock.writes()), vec![vec![0x33, 0xFF]], "only once");
    }

    #[test]
    fn the_ls100_follows_its_setup() {
        let (mut dev, mock) = device(PID_LS100);
        assert!(dev.set_zone_size(0, 84).is_err(), "the setup decides the LED counts");
        dev.start().unwrap();
        dev.write_frame(&vec![Rgb::new(1, 1, 1); 84]).unwrap();
        mock.clear();

        // Lighting Channel 2 gets a 1.4 m strip; Channel 1 stays as it was.
        let setup = json!({ "channels": [
            { "mode": "single", "direction": "clockwise" },
            { "mode": "strips", "direction": "clockwise", "strips": [ { "length_mm": 1400 } ] } ] });
        dev.set_setup(&setup).unwrap();
        assert_eq!(dev.zones()[1].led_count, 84);
        assert_eq!(dev.drawing().unwrap().leds.len(), 168);
        dev.write_frame(&vec![Rgb::new(1, 1, 1); 168]).unwrap();
        let heads = heads(&mock.writes());
        assert!(heads.contains(&vec![0x38, 0, 2]), "channel byte 0 for Lighting Channel 2");
        assert_eq!(heads.iter().filter(|h| h[0] == 0x38).count(), 2, "both resent in full");
        mock.clear();

        // Over the controller's 192: refused, nothing changes.
        let too_many = json!({ "channels": [
            { "mode": "ultrawide", "direction": "clockwise" },
            { "mode": "single", "direction": "clockwise" } ] });
        let err = dev.set_setup(&too_many).unwrap_err().to_string();
        assert!(err.contains("192"), "{err}");
        assert_eq!(dev.total_leds(), 168);

        // Back to one channel: Lighting Channel 2 is handed back.
        dev.set_setup(&json!({ "channels": [ { "mode": "single", "direction": "clockwise" } ] })).unwrap();
        dev.write_frame(&vec![Rgb::new(1, 1, 1); 84]).unwrap();
        assert!(mock.writes().contains(&report(&[0x38, 0x00, 0x01])));
        assert!(device(PID_LIGHTING_NODE_PRO).0.set_setup(&setup).is_err());
    }

    #[test]
    fn a_nodes_setup_mirrors_its_led_counts_until_one_is_applied() {
        let (mut dev, _) = device(PID_LIGHTING_NODE_PRO);
        let value = |d: &LightingNode<MockIo>| d.setup().unwrap().value;
        assert_eq!(value(&dev), json!({ "channels": [{ "devices": [{ "leds": 40 }] }, { "devices": [] }] }));
        dev.set_zone_size(1, 27).unwrap();
        assert_eq!(value(&dev)["channels"][1], json!({ "devices": [{ "leds": 27 }] }));
        let limits = dev.setup().unwrap().limits;
        assert_eq!(limits["channels"], json!(["Channel 1", "Channel 2"]));
        assert_eq!(limits["channel_leds"], 204);
        let core = device(PID_LIGHTING_NODE_CORE).0.setup().unwrap();
        assert_eq!(core.limits["channels"], json!(["Channel 1"]));
    }

    #[test]
    fn a_channel_setup_makes_a_zone_per_device_and_frames_follow_the_channels() {
        let (mut dev, mock) = device(PID_LIGHTING_NODE_PRO);
        dev.start().unwrap();
        dev.write_frame(&[Rgb::new(5, 5, 5); 40]).unwrap();
        mock.clear();
        // Two strips on channel 1, nothing on channel 2; a missing layout is lit by
        // the LED count it had.
        let setup = json!({ "channels": [
            { "devices": [{ "leds": 10 }, { "component": "lib.gone", "count": 2, "leds": 5 }] },
            { "devices": [] } ] });
        dev.set_setup(&setup).unwrap();
        let zones: Vec<(String, usize)> = dev.zones().iter().map(|z| (z.name.clone(), z.led_count)).collect();
        assert_eq!(
            zones,
            [
                ("Channel 1 · 1 · LED strip (10 LEDs)".to_string(), 10),
                ("Channel 1 · 2 · Missing layout lib.gone".to_string(), 5),
                ("Channel 1 · 3 · Missing layout lib.gone".to_string(), 5),
                ("Channel 2".to_string(), 0),
            ]
        );
        assert_eq!(dev.drawing().unwrap().leds.len(), 20);
        assert_eq!(dev.setup().unwrap().warnings.len(), 1, "the missing layout");
        assert!(dev.set_zone_size(0, 12).is_err(), "the setup decides now");
        dev.write_frame(&[Rgb::new(5, 5, 5); 20]).unwrap();
        assert_eq!(
            heads(&mock.writes()),
            vec![
                vec![0x38, 0, 2],
                vec![0x32, 0, 0, 20, 0],
                vec![0x32, 0, 0, 20, 1],
                vec![0x32, 0, 0, 20, 2],
                vec![0x33, 0xFF],
            ],
            "channel 1 resent in full as one run of 20"
        );
        // Over the channel's 204: refused, nothing changes.
        let err = dev.set_setup(&json!({ "channels": [{ "devices": [{ "leds": 200 }, { "leds": 10 }] }] })).unwrap_err();
        assert!(err.to_string().contains("204"), "{err}");
        assert_eq!(dev.total_leds(), 20);
        assert!(dev.set_setup(&json!({ "channels": [{}, {}, {}] })).is_err(), "two channels");
    }

    #[test]
    fn any_plain_argb_part_goes_on_a_channel_and_the_frames_are_those_of_its_led_count() {
        // The same 3 × 8 + 10 LEDs on channel 1, once as an LED count and once as
        // parts (a generic fan, which fits only `argb`, and a strip): the same bytes.
        let frame = |dev: &mut LightingNode<MockIo>, mock: &MockIo| {
            mock.clear();
            dev.forget();
            let colors: Vec<Rgb> = (0..dev.total_leds()).map(|i| Rgb::new(i as u8, 1, 2)).collect();
            dev.write_frame(&colors).unwrap();
            mock.writes()
        };
        let (mut plain, plain_mock) = device(PID_COMMANDER_PRO);
        plain.start().unwrap();
        plain.set_zone_size(0, 34).unwrap();
        let want = frame(&mut plain, &plain_mock);
        let (mut parts, mock) = device(PID_COMMANDER_PRO);
        parts.start().unwrap();
        let setup = json!({ "channels": [{ "devices": [
            { "component": "generic.argb.fan120_8", "count": 3 }, { "leds": 10 } ] }] });
        parts.set_setup(&setup).unwrap();
        assert_eq!(parts.setup().unwrap().value["channels"][0]["devices"][0]["leds"], 8);
        let names: Vec<&str> = parts.zones().iter().map(|z| z.name.as_str()).collect();
        assert_eq!(names[0], "Channel 1 · 1 · ARGB fan 120 mm, 8 LEDs");
        assert_eq!(parts.total_leds(), 34);
        assert_eq!(frame(&mut parts, &mock), want, "no new command: the frame of 34 LEDs");
        // A part made only for an iCUE LINK hub isn't a plain one.
        let link = json!({ "channels": [{ "devices": [{ "component": "corsair.icue_link.qx120_rgb" }] }] });
        assert!(parts.set_setup(&link).unwrap_err().to_string().contains("isn't a plain ARGB part"));
    }

    #[test]
    fn channel_numbering_can_be_flipped() {
        let (mut dev, mock) = device(PID_LS100);
        dev.start().unwrap();
        dev.write_frame(&vec![Rgb::new(1, 1, 1); 84]).unwrap();
        mock.clear();
        dev.set_option(OPT_ICUE_ORDER, &json!(false)).unwrap();
        assert_eq!(mock.writes(), vec![report(&[0x38, 0x01, 0x01])], "handed back first");
        mock.clear();
        dev.write_frame(&vec![Rgb::new(1, 1, 1); 84]).unwrap();
        assert_eq!(mock.writes()[0], report(&[0x38, 0x00, 0x02]));
        // Unchanged: nothing is sent.
        mock.clear();
        dev.set_option(OPT_ICUE_ORDER, &json!(false)).unwrap();
        assert!(mock.writes().is_empty());
    }

    #[test]
    fn stop_hands_back_what_was_taken_and_start_takes_again() {
        let (mut dev, mock) = device(PID_LS100);
        dev.start().unwrap();
        dev.stop().unwrap();
        assert!(
            mock.writes().is_empty(),
            "nothing taken, nothing to hand back"
        );

        dev.start().unwrap();
        let frame = vec![Rgb::new(3, 2, 1); 84];
        dev.write_frame(&frame).unwrap();
        mock.clear();
        dev.stop().unwrap();
        assert_eq!(mock.writes(), vec![report(&[0x38, 0x01, 0x01])]);
        mock.clear();

        // Paused and resumed by the service: the same frame is sent in full again,
        // the channel taken and begun afresh.
        dev.keepalive().unwrap();
        assert!(mock.writes().is_empty(), "no keepalive while released");
        dev.start().unwrap();
        dev.write_frame(&frame).unwrap();
        assert_eq!(mock.writes().len(), 9);
        assert_eq!(heads(&mock.writes())[1], vec![0x34, 1]);
    }

    #[test]
    fn keepalive_commits_while_in_control() {
        let (mut dev, mock) = device(PID_LS100);
        dev.start().unwrap();
        dev.keepalive().unwrap();
        assert!(mock.writes().is_empty());
        dev.write_frame(&vec![Rgb::BLACK; 84]).unwrap();
        mock.clear();
        dev.keepalive().unwrap();
        assert_eq!(mock.writes(), vec![report(&[0x33, 0xFF])]);
    }

    #[test]
    fn commander_pro_without_lighting_stays_silent() {
        let (mut dev, mock) = device(PID_COMMANDER_PRO);
        dev.start().unwrap();
        dev.write_frame(&[]).unwrap();
        dev.keepalive().unwrap();
        dev.stop().unwrap();
        assert!(mock.writes().is_empty());
    }

    #[test]
    fn wrong_frame_length_is_rejected() {
        let (mut dev, mock) = device(PID_LS100);
        dev.start().unwrap();
        assert!(matches!(
            dev.write_frame(&[Rgb::BLACK; 3]),
            Err(DeviceError::Protocol(_))
        ));
        assert!(mock.writes().is_empty());
    }

    #[test]
    fn a_failed_frame_is_resent_in_full() {
        let mock = MockIo::new();
        let (io, mode) = TestIo::new(&mock, true);
        let model = model_for(PID_LS100).unwrap();
        let mut dev = LightingNode::new(link(io, model), model, test_info());
        dev.start().unwrap();
        let mut frame = vec![Rgb::new(1, 2, 3); 84];
        dev.write_frame(&frame).unwrap();

        mode.store(WRITES_FAIL, Ordering::SeqCst);
        frame[0].r = 50;
        assert!(dev.write_frame(&frame).is_err());
        mode.store(WRITES_OK, Ordering::SeqCst);
        mock.clear();
        dev.write_frame(&frame).unwrap();
        let writes = mock.writes();
        assert_eq!(writes.len(), 8, "port state, six planes, commit");
        assert_eq!(writes[1][6], 50);

        // A failed stop keeps the channel marked as taken, so a later stop retries.
        mode.store(WRITES_FAIL, Ordering::SeqCst);
        assert!(dev.stop().is_err());
        mode.store(WRITES_OK, Ordering::SeqCst);
        mock.clear();
        dev.stop().unwrap();
        assert_eq!(mock.writes(), vec![report(&[0x38, 0x01, 0x01])]);
        assert!(mock.replies.lock().unwrap().is_empty(), "answers consumed");
    }

    /// One I/O call of a [`PacedIo`].
    #[derive(Clone, Debug, PartialEq, Eq)]
    enum Call {
        /// A write: its command byte.
        Write(u8),
        /// A read: how long it would wait, and whether a report was there.
        Read(i32, bool),
    }

    /// A controller that answers each command, logging every call: with `late`,
    /// the answer to the first command only comes after the driver gave up on it.
    struct PacedIo {
        calls: Arc<std::sync::Mutex<Vec<Call>>>,
        queue: std::collections::VecDeque<Vec<u8>>,
        late: Option<Vec<u8>>,
        writes: usize,
    }

    impl HidIo for PacedIo {
        fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
            self.calls.lock().unwrap().push(Call::Write(data[1]));
            self.writes += 1;
            let answer = vec![0u8; 16];
            if self.late.is_some() && self.writes == 1 {
                self.late = Some(answer);
            } else {
                self.queue.push_back(answer);
            }
            Ok(data.len())
        }
        fn read_timeout(&mut self, buf: &mut [u8], timeout_ms: i32) -> DeviceResult<usize> {
            let report = self.queue.pop_front();
            self.calls.lock().unwrap().push(Call::Read(timeout_ms, report.is_some()));
            if report.is_none() && timeout_ms > 0 {
                // The late answer arrives once the wait for it is over.
                if let Some(late) = self.late.take().filter(|l| !l.is_empty()) {
                    self.queue.push_back(late);
                    self.late = Some(Vec::new());
                }
            }
            match report {
                Some(r) => {
                    buf[..r.len()].copy_from_slice(&r);
                    Ok(r.len())
                }
                None => Err(DeviceError::Timeout),
            }
        }
        fn send_feature_report(&mut self, _: &[u8]) -> DeviceResult<()> {
            Ok(())
        }
        fn get_feature_report(&mut self, _: &mut [u8]) -> DeviceResult<usize> {
            Err(DeviceError::Timeout)
        }
    }

    fn paced(late: bool) -> (LightingNode<PacedIo>, Arc<std::sync::Mutex<Vec<Call>>>) {
        let calls = Arc::new(std::sync::Mutex::new(Vec::new()));
        let io = PacedIo {
            calls: Arc::clone(&calls),
            queue: Default::default(),
            late: late.then(Vec::new),
            writes: 0,
        };
        let model = model_for(PID_LIGHTING_NODE_PRO).unwrap();
        let mut dev = LightingNode::new(link(io, model), model, test_info());
        dev.set_zone_size(0, 10).unwrap();
        (dev, calls)
    }

    /// Strictly one command in flight (8.1): before each command the queue is read
    /// empty without waiting, then the command goes out and its answer is awaited.
    #[test]
    fn each_command_waits_for_its_own_answer() {
        let (mut dev, calls) = paced(false);
        dev.start().unwrap();
        calls.lock().unwrap().clear();
        dev.write_frame(&[Rgb::new(1, 2, 3); 10]).unwrap();
        let calls = calls.lock().unwrap().clone();
        let commands = [0x38, 0x34, 0x32, 0x32, 0x32, 0x33];
        // Once it has answered, it is given iCUE's time to answer.
        let wait = |i: usize| if i == 0 { REPLY_TIMEOUT_MS } else { PATIENT_TIMEOUT_MS };
        let expected: Vec<Call> = commands
            .iter()
            .enumerate()
            .flat_map(|(i, &c)| [Call::Read(0, false), Call::Write(c), Call::Read(wait(i), true)])
            .collect();
        assert_eq!(calls, expected);
    }

    /// An answer that comes after the wait for it is over is read away before the
    /// next command, never taken for that command's answer.
    #[test]
    fn a_late_answer_is_read_away_before_the_next_command() {
        let (mut dev, calls) = paced(true);
        dev.start().unwrap();
        calls.lock().unwrap().clear();
        dev.write_frame(&[Rgb::new(1, 2, 3); 10]).unwrap();
        let calls = calls.lock().unwrap().clone();
        assert_eq!(
            &calls[..7],
            &[
                Call::Read(0, false),
                Call::Write(0x38),
                Call::Read(REPLY_TIMEOUT_MS, false),
                // The late answer to 38, read away.
                Call::Read(0, true),
                Call::Read(0, false),
                Call::Write(0x34),
                Call::Read(REPLY_TIMEOUT_MS, true),
            ]
        );
        // Every later command waited for an answer of its own, and got it.
        let waits: Vec<&Call> = calls.iter().filter(|c| matches!(c, Call::Read(t, _) if *t > 0)).collect();
        assert_eq!(waits.len(), 6);
        assert_eq!(*waits[1], Call::Read(REPLY_TIMEOUT_MS, true));
        assert!(waits[2..].iter().all(|c| **c == Call::Read(PATIENT_TIMEOUT_MS, true)));
    }

    /// The long wait is for controllers that answer: never for one that never did (a
    /// clone) or whose answers the kernel driver shares, and not for long for one
    /// that leaves answers out.
    #[test]
    fn only_a_controller_that_answers_is_waited_for_long() {
        let (mut dev, _) = device(PID_LIGHTING_NODE_PRO);
        dev.start().unwrap();
        for i in 0..5 {
            dev.write_frame(&[Rgb::new(i, 2, 3); 40]).unwrap();
        }
        let link = &mut dev.link;
        assert!(link.misses > MAX_MISSES);
        assert_eq!(link.reply_wait(), REPLY_TIMEOUT_MS, "never answered");
        (link.misses, link.answered) = (0, 0);
        link.heard(true);
        assert_eq!(link.reply_wait(), PATIENT_TIMEOUT_MS);
        // Three left out, with answers in between: enough.
        for _ in 0..MAX_MISSES {
            assert_eq!(link.reply_wait(), PATIENT_TIMEOUT_MS);
            link.heard(false);
            link.heard(true);
        }
        assert_eq!(link.reply_wait(), REPLY_TIMEOUT_MS);
        for _ in 0..FORGIVE_AFTER {
            link.heard(true);
        }
        assert_eq!(link.reply_wait(), PATIENT_TIMEOUT_MS, "it answers well again");
        link.shared = true;
        assert_eq!(link.reply_wait(), REPLY_TIMEOUT_MS, "the kernel driver may take them");
    }

    #[test]
    fn the_pause_after_an_answer_is_icues_where_the_frame_has_the_time() {
        // One channel of 48 LEDs at 25 a second.
        assert_eq!(answer_gap(5, 25.0, MIN_GAP), MAX_GAP);
        // One of 84: 40 - 7 × 2 - 9 = 17 ms over 8 commands.
        let g = answer_gap(8, 25.0, MIN_GAP);
        assert!(g > MIN_GAP && g < MAX_GAP, "{g:?}");
        // Two of 100, and any rate the answers alone don't allow: never below 2 ms.
        assert_eq!(answer_gap(15, 25.0, MIN_GAP), MIN_GAP);
        assert_eq!(answer_gap(5, 60.0, MIN_GAP), MIN_GAP);
        assert_eq!(answer_gap(33, 60.0, MIN_GAP), MIN_GAP);
    }

    #[test]
    fn the_ls100s_shortest_pause_is_the_users() {
        let (mut dev, _) = device(PID_LS100);
        dev.set_channel_leds(vec![138, 0]);
        assert_eq!(dev.packets_per_frame(), 11);
        // Measured on a real one: 18.8 a second with 2 ms, 25.0 with 1 and 36.1 without
        // a pause and with a higher update rate.
        for (fps, pause, gap, measured) in [(25, 2, 2, 18.8), (25, 1, 1, 25.0), (60, 1, 1, 25.0), (60, 0, 0, 36.1)] {
            dev.set_option(OPT_MAX_FPS, &json!(fps)).unwrap();
            dev.set_option(OPT_PAUSE, &json!(pause)).unwrap();
            assert_eq!(dev.gap(), Duration::from_millis(gap), "{fps} a second, {pause} ms");
            assert!((dev.estimated_fps() - measured).abs() < 1.7, "{fps}, {pause} ms: {}", dev.estimated_fps());
        }
        let shown = dev.options().into_iter().find(|o| o.key == OPT_PAUSE).unwrap();
        assert_eq!((shown.value, shown.default), (json!(0.0), json!(2.0)));
        dev.set_option(OPT_PAUSE, &json!(30)).unwrap();
        assert_eq!(dev.min_gap, MIN_GAP, "never longer than the range");

        // Every other controller keeps iCUE's pace and has no such option.
        let (mut pro, _) = device(PID_LIGHTING_NODE_PRO);
        assert_eq!(pro.min_gap, MIN_GAP);
        assert!(pro.set_option(OPT_PAUSE, &json!(0)).is_err());
    }

    #[test]
    fn a_hang_tells_how_long_and_how_fast_it_was_driven() {
        let t0 = Instant::now();
        let mut d = Driven::new(t0);
        // 25 frames a second for two minutes; only the last one counts for the rate.
        for i in 0..3000u32 {
            d.frame(t0 + Duration::from_millis(40) * i);
        }
        d.commits = 7;
        let text = d.text(t0 + Duration::from_secs(120));
        assert_eq!(text, "driven for 2.0 min: 3000 frames and 7 lone commits; 25.0 frames a second over the last 60 s");
        assert!(d.recent.len() <= 1501);
        assert!(Driven::new(t0).text(t0).contains("0.0 frames a second"));
    }

    /// The first write that times out closes the controller for good (14.1): the
    /// handle is dropped at once, nothing more is written, and every call says it
    /// stopped answering, in words that say what to do.
    #[test]
    fn a_write_that_times_out_closes_the_controller_for_good() {
        let mock = MockIo::new();
        let (io, mode) = TestIo::new(&mock, true);
        let closed = Arc::clone(&io.closed);
        let model = model_for(PID_LIGHTING_NODE_PRO).unwrap();
        let mut dev = LightingNode::new(link(io, model), model, test_info());
        dev.start().unwrap();
        dev.write_frame(&[Rgb::new(1, 2, 3); 40]).unwrap();
        mock.clear();

        mode.store(WRITES_TIME_OUT, Ordering::SeqCst);
        let err = dev.write_frame(&[Rgb::new(9, 2, 3); 40]).unwrap_err();
        let DeviceError::NotAnswering(note) = &err else { panic!("{err:?}") };
        assert!(
            note.starts_with(
                "The Lighting Node Pro stopped answering. Unplug its USB cable or switch the PC \
                 fully off (it's powered over SATA) to reset it. Close iCUE if it runs."
            ),
            "{note}"
        );
        assert_eq!(mock.writes().len(), 1, "nothing after the write that timed out");
        assert!(closed.load(Ordering::SeqCst), "closed at once");
        assert!(dev.link.closed());

        // Whatever the service tries now: no I/O, the same answer.
        mode.store(WRITES_OK, Ordering::SeqCst);
        mock.clear();
        assert!(matches!(dev.write_frame(&[Rgb::BLACK; 40]), Err(DeviceError::NotAnswering(_))));
        assert!(matches!(dev.keepalive(), Err(DeviceError::NotAnswering(_))));
        assert!(matches!(dev.start(), Err(DeviceError::NotAnswering(_))));
        // Stopping has nothing to send: it falls back to its stored lighting by itself.
        dev.stop().unwrap();
        assert!(mock.writes().is_empty());
        assert!(mock.replies.lock().unwrap().is_empty());
    }

    /// When the controller stops taking commands, the trace holds the commands before
    /// it, each with how it went, the one not taken last.
    #[test]
    fn the_trace_shows_the_commands_before_the_controller_stopped() {
        let mock = MockIo::new();
        let (io, mode) = TestIo::new(&mock, true);
        let model = model_for(PID_LIGHTING_NODE_PRO).unwrap();
        let mut dev = LightingNode::new(link(io, model), model, test_info());
        dev.start().unwrap();
        dev.write_frame(&[Rgb::new(1, 2, 3); 40]).unwrap();
        let sent = dev.link.trace.len();
        assert!(sent > 1, "{sent}");
        assert!(dev.link.trace.iter().all(|s| s.outcome != Outcome::Busy));

        mode.store(WRITES_TIME_OUT, Ordering::SeqCst);
        dev.write_frame(&[Rgb::new(9, 2, 3); 40]).unwrap_err();
        let last = dev.link.trace.back().unwrap();
        assert!(matches!(last.outcome, Outcome::WriteTimeout { .. }), "{last:?}");
        assert_eq!(last.head[0], 0x38);
        let text = dev.link.trace_text();
        assert_eq!(text.lines().count(), sent + 1);
        assert!(text.lines().last().unwrap().contains("38 00 02 00  write not taken"), "{text}");
    }

    /// The trace keeps the last [`TRACE_LEN`] commands only.
    #[test]
    fn the_trace_keeps_the_last_commands_only() {
        let (mut dev, _mock) = device(PID_LIGHTING_NODE_PRO);
        dev.set_zone_size(0, 204).unwrap();
        dev.start().unwrap();
        for i in 0..4u8 {
            dev.write_frame(&vec![Rgb::new(i, 2, 3); dev.total_leds()]).unwrap();
        }
        assert_eq!(dev.link.trace.len(), TRACE_LEN);
        assert_eq!(dev.link.trace.back().unwrap().head[0], 0x33);
    }

    /// After an answer the next command waits, as iCUE does (8.1).
    #[test]
    fn commands_keep_icues_gap_after_each_answer() {
        let (mut dev, _mock) = device(PID_LIGHTING_NODE_PRO);
        dev.set_zone_size(0, 40).unwrap();
        dev.start().unwrap();
        dev.write_frame(&[Rgb::new(1, 2, 3); 40]).unwrap();
        let steps: Vec<Instant> = dev.link.trace.iter().map(|s| s.at).collect();
        assert!(steps.len() >= 5, "{}", steps.len());
        for w in steps.windows(2) {
            assert!(w[1] - w[0] >= MAX_GAP, "{:?}", w[1] - w[0]);
        }
    }

    /// A controller that is hung already when it is opened: the firmware request
    /// isn't taken, the handle is closed, and the device starts as not answering.
    #[test]
    fn a_controller_that_never_took_the_firmware_request_is_closed() {
        let mock = MockIo::new();
        let (io, mode) = TestIo::new(&mock, true);
        mode.store(WRITES_TIME_OUT, Ordering::SeqCst);
        let closed = Arc::clone(&io.closed);
        let model = model_for(PID_COMMANDER_PRO).unwrap();
        let mut link = link(io, model);
        assert!(matches!(link.firmware(), Err(DeviceError::NotAnswering(_))));
        assert!(link.closed() && closed.load(Ordering::SeqCst));
        assert_eq!(mock.writes(), vec![report(&[0x02])], "the one firmware request");
        let mut dev = LightingNode::new(link, model, test_info());
        let err = dev.start().unwrap_err();
        assert!(err.to_string().starts_with("The Commander Pro stopped answering."), "{err}");
        dev.stop().unwrap();
        assert_eq!(mock.writes().len(), 1);
    }

    #[test]
    fn every_model_says_how_to_reset_it() {
        for m in MODELS {
            let note = m.not_answering();
            // Where the LT100 gets its power isn't described.
            let power = if m.pid == PID_LT100 { "its power" } else { "SATA" };
            assert!(note.contains("stopped answering") && note.contains(power) && note.contains("iCUE"), "{note}");
        }
        assert!(model_for(PID_1000D).unwrap().not_answering().starts_with("The Obsidian 1000D's Commander Pro"));
    }

    #[test]
    fn firmware_is_asked_for_after_draining_stale_reports() {
        let mock = MockIo::new();
        // An answer meant for someone else (corsair-cpro reading a sensor) is queued.
        mock.push_reply(vec![0x00, 0x00, 0x0B, 0xB8]);
        let (io, _) = TestIo::new(&mock, true);
        let model = model_for(PID_LIGHTING_NODE_PRO).unwrap();
        let mut link = link(io, model);
        assert_eq!(link.firmware().unwrap().as_deref(), Some("0.10.4"));
        assert_eq!(mock.writes(), vec![report(&[0x02])]);

        let silent = MockIo::new();
        let mut link = super::tests::link(silent.clone(), model);
        assert_eq!(link.firmware().unwrap(), None, "no answer is not an error");
        assert_eq!(silent.writes(), vec![report(&[0x02])]);
    }
    /// A Commander Pro that answers fan and sensor commands as liquidctl's fixtures
    /// do: 4-pin fans on headers 1 and 2, a 3-pin fan on 3, probe 1 at 26.91 °C,
    /// every fan at 940 rpm.
    struct CproIo {
        inner: MockIo,
    }

    impl HidIo for CproIo {
        fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
            let n = self.inner.write(data)?;
            let mut reply = vec![0u8; 16];
            match data[1] {
                0x20 => reply[1..7].copy_from_slice(&[0x02, 0x02, 0x01, 0x00, 0x00, 0x00]),
                0x10 => reply[1..5].copy_from_slice(&[0x01, 0x00, 0x00, 0x00]),
                0x21 => reply[1..3].copy_from_slice(&[0x03, 0xAC]),
                0x11 => reply[1..3].copy_from_slice(&[0x0A, 0x83]),
                _ => {}
            }
            self.inner.push_reply(reply);
            Ok(n)
        }
        fn read_timeout(&mut self, buf: &mut [u8], timeout_ms: i32) -> DeviceResult<usize> {
            self.inner.read_timeout(buf, timeout_ms)
        }
        fn send_feature_report(&mut self, data: &[u8]) -> DeviceResult<()> {
            self.inner.send_feature_report(data)
        }
        fn get_feature_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
            self.inner.get_feature_report(buf)
        }
    }

    fn cpro() -> (LightingNode<CproIo>, MockIo) {
        let mock = MockIo::new();
        let io = CproIo { inner: mock.clone() };
        let model = model_for(PID_COMMANDER_PRO).unwrap();
        let mut dev = LightingNode::new(link(io, model), model, test_info());
        dev.fans = dev.find_fans(Instant::now());
        (dev, mock)
    }

    fn commands(mock: &MockIo) -> Vec<u8> {
        mock.writes().iter().map(|w| w[1]).collect()
    }

    /// What the emergency service does with a Commander Pro it opened afresh (never
    /// started): full speed for two headers (none can be handed back), the readings,
    /// the release. The two duties go out at once, then only reads; the release sends
    /// nothing.
    #[test]
    fn the_emergency_service_rescues_commander_pro_fans_with_one_set() {
        let (mut dev, mock) = cpro();
        assert!(dev.fan_channels().iter().all(|c| c.rescued_by == candela_core::RescueBy::OneSet));
        mock.clear();
        let sets = [("fan1".to_string(), FanSet::Duty(100.0)), ("fan3".to_string(), FanSet::Duty(100.0))];
        let done = dev.rescue_fans(&sets);
        assert!(done.iter().all(|(_, r)| r.is_ok()), "{done:?}");
        // Duty `23` for headers 1 and 3 at 100 %, then the reads: speed `21` of the
        // three headers with a fan, temperature `11` of the probe.
        let writes: Vec<Vec<u8>> = mock.writes().iter().map(|w| w[1..4].to_vec()).collect();
        assert_eq!(
            writes,
            [[0x23, 0, 100], [0x23, 2, 100], [0x21, 0, 0], [0x21, 1, 0], [0x21, 2, 0], [0x11, 0, 0]]
        );
        assert!(dev.fan_readings().iter().all(|r| r.duty.is_none()), "let go of");
    }

    #[test]
    fn commander_pro_fans_are_read_and_set_only_once_handed_over() {
        let (mut dev, mock) = cpro();
        assert_eq!(commands(&mock), [0x20, 0x10], "only the header kinds and probes when opened");
        let ids: Vec<String> = dev.fan_channels().iter().map(|c| c.id.clone()).collect();
        assert_eq!(ids, ["fan1", "fan2", "fan3"]);
        assert!(dev.fan_channels().iter().all(|c| c.min_duty == 20.0 && !c.can_stop));
        mock.clear();

        // Nothing handed over: no reads, empty readings.
        let r = dev.fan_readings();
        assert!(r.iter().all(|x| x.rpm.is_none() && x.duty.is_none()));
        assert!(dev.sensor_readings().is_empty());
        assert!(mock.writes().is_empty(), "no fan I/O for channels Candela doesn't manage");

        // A duty below the floor is raised; the same duty again isn't resent.
        dev.set_fan("fan2", FanSet::Duty(10.0)).unwrap();
        assert_eq!(&mock.writes()[0][1..4], &[0x23, 0x01, 20]);
        dev.set_fan("fan2", FanSet::Duty(19.0)).unwrap();
        dev.set_fan("fan2", FanSet::Duty(55.0)).unwrap();
        let duties: Vec<Vec<u8>> = mock.writes().iter().filter(|w| w[1] == 0x23).map(|w| w[1..4].to_vec()).collect();
        assert_eq!(duties, [vec![0x23, 1, 20], vec![0x23, 1, 55]]);
        mock.clear();

        // Now every fan's speed and the probes are read; only header 2 has a duty.
        let r = dev.fan_readings();
        assert_eq!((r[1].rpm, r[1].duty), (Some(940), Some(55.0)));
        assert_eq!((r[0].rpm, r[0].duty), (Some(940), None), "left alone, but read");
        assert_eq!(commands(&mock), [0x21, 0x21, 0x21, 0x11], "headers 1 to 3's speeds, probe 1");
        let sensors = dev.sensor_readings();
        assert_eq!(sensors.len(), 1);
        assert_eq!((sensors[0].label.as_str(), sensors[0].value), ("Temperature probe 1", 26.91));
        assert_eq!(sensors[0].id, "corsair_lighting_node:test/temp1");

        // Released: nothing is sent (no command brings back the stored setting).
        mock.clear();
        dev.set_fan("fan2", FanSet::Release).unwrap();
        dev.set_fan("fan2", FanSet::Hardware).unwrap();
        assert!(dev.fan_readings()[1].duty.is_none());
        assert!(mock.writes().is_empty(), "no reads once no header is managed");
        assert!(dev.set_fan("fan4", FanSet::Duty(50.0)).is_err(), "header 4 is empty");
        assert!(dev.set_fan("pump", FanSet::Duty(50.0)).is_err());
        assert!(dev.capabilities().notes.iter().any(|n| n.contains("exit speed")));
    }

    /// A [`CproIo`] that can be unplugged: then every write and read fails as the
    /// HID library reports an unplugged device.
    struct UnpluggableIo {
        inner: CproIo,
        unplugged: Arc<AtomicBool>,
    }

    impl HidIo for UnpluggableIo {
        fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
            if self.unplugged.load(Ordering::SeqCst) {
                return Err(DeviceError::Disconnected);
            }
            self.inner.write(data)
        }
        fn read_timeout(&mut self, buf: &mut [u8], timeout_ms: i32) -> DeviceResult<usize> {
            if self.unplugged.load(Ordering::SeqCst) {
                return Err(DeviceError::Disconnected);
            }
            self.inner.read_timeout(buf, timeout_ms)
        }
        fn send_feature_report(&mut self, data: &[u8]) -> DeviceResult<()> {
            self.inner.send_feature_report(data)
        }
        fn get_feature_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
            self.inner.get_feature_report(buf)
        }
    }

    fn unpluggable_cpro() -> (LightingNode<UnpluggableIo>, MockIo, Arc<AtomicBool>) {
        let mock = MockIo::new();
        let unplugged = Arc::new(AtomicBool::new(false));
        let io = UnpluggableIo {
            inner: CproIo { inner: mock.clone() },
            unplugged: Arc::clone(&unplugged),
        };
        let model = model_for(PID_COMMANDER_PRO).unwrap();
        let mut dev = LightingNode::new(link(io, model), model, test_info());
        dev.fans = dev.find_fans(Instant::now());
        (dev, mock, unplugged)
    }

    /// The beta.19 test VM: a Commander Pro without LEDs set and with an unchanged
    /// duty sends nothing but its readings, whose failure went unnoticed, so it
    /// stayed "connected" after it was unplugged. The next fan request says so now.
    #[test]
    fn an_unplugged_commander_pro_whose_fans_are_only_read_is_reported_gone() {
        let (mut dev, mock, unplugged) = unpluggable_cpro();
        dev.start().unwrap();
        dev.set_fan("fan2", FanSet::Duty(65.0)).unwrap();
        assert_eq!(dev.fan_readings()[1].rpm, Some(940));
        dev.fans.as_mut().unwrap().read_at = None;
        mock.clear();

        unplugged.store(true, Ordering::SeqCst);
        // Its readings fail, and the same duty again wouldn't go out.
        let _ = dev.fan_readings();
        assert!(mock.writes().is_empty());
        assert!(matches!(dev.set_fan("fan2", FanSet::Duty(65.0)), Err(DeviceError::Disconnected)));
        // And it stays so, without any I/O: the lighting's keepalive too.
        assert!(matches!(dev.set_fan("fan2", FanSet::Duty(65.0)), Err(DeviceError::Disconnected)));
        assert!(matches!(dev.keepalive(), Err(DeviceError::Disconnected)));
        // Stopping it sends nothing and isn't an error.
        dev.stop().unwrap();
    }

    /// A Commander Pro whose duty write finds it unplugged: the same as above, for
    /// the next request without a write too.
    #[test]
    fn a_failed_duty_write_marks_the_commander_pro_gone() {
        let (mut dev, _mock, unplugged) = unpluggable_cpro();
        dev.set_fan("fan1", FanSet::Duty(40.0)).unwrap();
        unplugged.store(true, Ordering::SeqCst);
        assert!(matches!(dev.set_fan("fan1", FanSet::Duty(100.0)), Err(DeviceError::Disconnected)));
        assert!(matches!(dev.set_fan("fan1", FanSet::Duty(100.0)), Err(DeviceError::Disconnected)));
        assert!(dev.link.closed());
    }

    /// The controller probably stores each duty, and the fan loop ramps a percent
    /// at a time once a second: small steps are gathered, at most one write every
    /// few seconds, while full speed and a large rise go out at once and the duty
    /// last asked for is never lost.
    #[test]
    fn commander_pro_duties_are_thinned_out_but_safety_and_the_last_one_land() {
        use crate::lianli_kept::MIN_INTERVAL;
        let (mut dev, mock) = cpro();
        mock.clear();
        let duties = |mock: &MockIo| -> Vec<u8> { mock.writes().iter().filter(|w| w[1] == 0x23).map(|w| w[3]).collect() };
        let t0 = Instant::now();
        let at = |s: u64| t0 + Duration::from_secs(s);
        dev.set_fan_at("fan1", FanSet::Duty(30.0), t0).unwrap();
        // A ramp of one percent a second for a minute.
        for s in 1..=60u64 {
            dev.set_fan_at("fan1", FanSet::Duty(30.0 + s as f32 * 0.5), at(s)).unwrap();
        }
        let sent = duties(&mock);
        assert_eq!(sent[0], 30, "the first goes out at once");
        let allowed = 60 / MIN_INTERVAL.as_secs() as usize + 1;
        assert!(sent.len() <= allowed, "{} writes in a minute: {sent:?}", sent.len());
        assert!(sent.windows(2).all(|w| w[1] >= w[0] + 2), "only changes of 2 % or more: {sent:?}");
        // The target stands: it lands once it is due, and is not sent again.
        for s in 61..=70 {
            dev.set_fan_at("fan1", FanSet::Duty(60.0), at(s)).unwrap();
        }
        assert_eq!(duties(&mock).last(), Some(&60));
        let n = duties(&mock).len();
        dev.set_fan_at("fan1", FanSet::Duty(60.0), at(71)).unwrap();
        assert_eq!(duties(&mock).len(), n);
        assert_eq!(dev.fan_readings()[0].duty, Some(60.0));
        // Full speed and a large rise don't wait.
        dev.set_fan_at("fan1", FanSet::Duty(75.0), at(71)).unwrap();
        dev.set_fan_at("fan1", FanSet::Duty(100.0), at(71)).unwrap();
        assert_eq!(duties(&mock)[n..], [75, 100]);
        // A small change held back goes out when the header is let go of.
        dev.set_fan_at("fan1", FanSet::Duty(99.0), at(72)).unwrap();
        assert_eq!(duties(&mock).len(), n + 2);
        dev.set_fan_at("fan1", FanSet::Release, at(72)).unwrap();
        assert_eq!(duties(&mock)[n + 2..], [99]);
        dev.set_fan_at("fan1", FanSet::Release, at(73)).unwrap();
        assert_eq!(duties(&mock).len(), n + 3, "and only once");
    }

    /// A duty whose answer is lost or odd may have arrived: the one from before goes
    /// out again when it is wanted again.
    #[test]
    fn after_a_failed_duty_write_the_old_duty_goes_out_again() {
        let (mut dev, mock) = cpro();
        dev.set_fan("fan1", FanSet::Duty(40.0)).unwrap();
        mock.fail_writes(1);
        assert!(dev.set_fan("fan1", FanSet::Duty(100.0)).is_err());
        assert_eq!(dev.fan_readings()[0].duty, None, "nobody knows which duty it has");
        mock.clear();
        dev.set_fan("fan1", FanSet::Duty(40.0)).unwrap();
        assert_eq!(mock.writes(), [report(&[0x23, 0x00, 40])]);
        // Let go of with a held-back duty: taken again, it goes out whatever it had.
        dev.set_fan("fan1", FanSet::Duty(41.0)).unwrap();
        dev.set_fan("fan1", FanSet::Release).unwrap();
        mock.clear();
        dev.set_fan("fan1", FanSet::Duty(41.0)).unwrap();
        assert_eq!(mock.writes(), [report(&[0x23, 0x00, 41])]);
    }

    /// Answers the header and probe reads with golden packets D1 and D2 of
    /// attached-device-detection.md: a 4-pin fan on header 1, a 3-pin fan on 2,
    /// header 3 still testing; probes 1 and 3.
    struct DetectIo {
        inner: MockIo,
    }

    impl HidIo for DetectIo {
        fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
            let n = self.inner.write(data)?;
            let mut reply = vec![0u8; 16];
            match data[1] {
                0x20 => reply[1..7].copy_from_slice(&[0x02, 0x01, 0x03, 0x00, 0x00, 0x00]),
                0x10 => reply[1..5].copy_from_slice(&[0x01, 0x00, 0x01, 0x00]),
                _ => {}
            }
            self.inner.push_reply(reply);
            Ok(n)
        }
        fn read_timeout(&mut self, buf: &mut [u8], timeout_ms: i32) -> DeviceResult<usize> {
            self.inner.read_timeout(buf, timeout_ms)
        }
        fn send_feature_report(&mut self, data: &[u8]) -> DeviceResult<()> {
            self.inner.send_feature_report(data)
        }
        fn get_feature_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
            self.inner.get_feature_report(buf)
        }
    }

    #[test]
    fn commander_pro_detection_reads_headers_and_probes_and_nothing_else() {
        let mock = MockIo::new();
        let model = model_for(PID_COMMANDER_PRO).unwrap();
        let mut dev = LightingNode::new(link(DetectIo { inner: mock.clone() }, model), model, test_info());
        assert_eq!(dev.detection(), Detection::BOTH);
        let found = dev.detect_attached().unwrap();
        assert_eq!(mock.writes(), vec![report(&[0x20]), report(&[0x10])], "golden D1 and D2, nothing else");
        let kinds: Vec<FanFound> = found.fans.iter().map(|f| f.found).collect();
        assert_eq!(
            kinds,
            [FanFound::FourPin, FanFound::ThreePin, FanFound::Detecting, FanFound::Nothing, FanFound::Nothing, FanFound::Nothing]
        );
        assert_eq!(found.fans[0].name, "Fan 1");
        let probes: Vec<bool> = found.probes.iter().map(|p| p.connected).collect();
        assert_eq!(probes, [true, false, true, false]);
        assert_eq!(found.probes[2].name, "Temperature probe 3");
        assert_eq!(found.channels.len(), 2);
        assert!(found.channels.iter().all(|c| c.unknown && c.devices.is_empty()));
        assert!(found.notes.iter().any(|n| n.contains("detect again")), "header 3 was still testing");
        assert!(found.notes.iter().any(|n| n.contains("last got power")));
        assert!(protocol::ALLOWED.contains(&0x20) && protocol::ALLOWED.contains(&0x10));

        // While the kernel driver has the fans, nothing is sent.
        mock.clear();
        dev.kernel_fans = true;
        let found = dev.detect_attached().unwrap();
        assert!(mock.writes().is_empty());
        assert!(found.fans.is_empty() && found.probes.is_empty());
        assert!(found.notes.iter().any(|n| n.contains("kernel driver")));
    }

    #[test]
    fn a_whole_commander_pro_session_sends_only_allowed_commands() {
        let (mut dev, mock) = cpro();
        dev.set_zone_size(0, 30).unwrap();
        dev.set_zone_size(1, 12).unwrap();
        dev.start().unwrap();
        for i in 0..4u8 {
            dev.write_frame(&[Rgb::new(i * 40, 0, 255 - i * 40); 42]).unwrap();
        }
        dev.write_frame(&[Rgb::new(0, 0, 0); 42]).unwrap();
        dev.keepalive().unwrap();
        dev.set_fan("fan1", FanSet::Duty(60.0)).unwrap();
        let _ = dev.fan_readings();
        let _ = dev.sensor_readings();
        dev.detect_attached().unwrap();
        dev.set_zone_size(1, 0).unwrap();
        dev.write_frame(&[Rgb::new(9, 9, 9); 30]).unwrap();
        dev.set_fan("fan1", FanSet::Release).unwrap();
        dev.stop().unwrap();
        let sent = commands(&mock);
        assert!(sent.len() > 20, "{sent:02x?}");
        for c in &sent {
            assert!(protocol::ALLOWED.contains(c), "{c:02x} is not on the allow-list");
        }
        for c in [0x01u8, 0x03, 0x05, 0x06, 0x07, 0x08, 0x09, 0x12, 0x22, 0x24, 0x28, 0x30, 0x35, 0x3A, 0x3B] {
            assert!(!sent.contains(&c), "{c:02x} sent");
        }
    }

    /// A Commander Pro whose answer to each command (without the report id) `rule`
    /// makes, after the status byte 00 unless it gives its own.
    struct RuleIo {
        inner: MockIo,
        rule: Rule,
    }

    type Rule = Box<dyn FnMut(&[u8]) -> Vec<u8> + Send>;

    impl HidIo for RuleIo {
        fn write(&mut self, data: &[u8]) -> DeviceResult<usize> {
            let n = self.inner.write(data)?;
            let mut reply = (self.rule)(&data[1..]);
            reply.resize(16, 0);
            self.inner.push_reply(reply);
            Ok(n)
        }
        fn read_timeout(&mut self, buf: &mut [u8], timeout_ms: i32) -> DeviceResult<usize> {
            self.inner.read_timeout(buf, timeout_ms)
        }
        fn send_feature_report(&mut self, data: &[u8]) -> DeviceResult<()> {
            self.inner.send_feature_report(data)
        }
        fn get_feature_report(&mut self, buf: &mut [u8]) -> DeviceResult<usize> {
            self.inner.get_feature_report(buf)
        }
    }

    /// A Commander Pro opened at `now`, its own id one with fan headers or not.
    fn ruled(
        fans: bool,
        now: Instant,
        rule: impl FnMut(&[u8]) -> Vec<u8> + Send + 'static,
    ) -> (LightingNode<RuleIo>, MockIo) {
        let mock = MockIo::new();
        let io = RuleIo { inner: mock.clone(), rule: Box::new(rule) };
        let model = model_for(PID_COMMANDER_PRO).unwrap();
        let link = Link::new(io, Guard::none(), model.not_answering(), protocol::Gate::new(fans));
        let mut dev = LightingNode::new(link, model, test_info());
        dev.fans = dev.find_fans(now);
        (dev, mock)
    }

    /// 14.3 question 8: the controller keeps a header's duty while the PC restarts,
    /// so a shutdown gives it its exit speed.
    #[test]
    fn commander_pro_channels_keep_their_duty_without_the_pc() {
        let (dev, _) = cpro();
        let channels = dev.fan_channels();
        assert_eq!(channels.len(), 3);
        assert!(channels.iter().all(|c| c.keeps_without_power && !c.can_hand_back));
    }

    /// 14.3 question 9: any header can be marked as a pump's, which never gets less
    /// than 50 %, at once and in the gate.
    #[test]
    fn a_header_marked_as_a_pump_never_gets_less_than_50() {
        let (mut dev, mock) = cpro();
        let keys: Vec<String> = dev.options().iter().filter(|o| o.key.ends_with("_drives")).map(|o| o.key.clone()).collect();
        assert_eq!(keys, ["fan1_drives", "fan2_drives", "fan3_drives", "fan4_drives", "fan5_drives", "fan6_drives"]);
        let option = dev.options().into_iter().find(|o| o.key == "fan2_drives").unwrap();
        assert_eq!((option.label.as_str(), option.group.as_deref()), ("Fan header 2", Some(OPTION_GROUP_LAYOUT)));
        assert_eq!(option.help, CPRO_PUMP_HELP);
        mock.clear();
        dev.set_fan("fan2", FanSet::Duty(30.0)).unwrap();
        assert_eq!(mock.writes(), [report(&[0x23, 0x01, 30])]);
        mock.clear();
        // Marked: raised to 50 % at once, and its channel is a pump's.
        dev.set_option("fan2_drives", &json!("Pump")).unwrap();
        assert_eq!(mock.writes(), [report(&[0x23, 0x01, 50])]);
        let pump = dev.fan_channels().into_iter().find(|c| c.id == "fan2").unwrap();
        assert_eq!((pump.kind, pump.lowest_duty()), (candela_core::FanKind::Pump, 50.0));
        assert!(pump.keeps_without_power && !pump.can_hand_back);
        mock.clear();
        dev.set_fan("fan2", FanSet::Duty(10.0)).unwrap();
        assert!(mock.writes().is_empty(), "already at 50 %");
        dev.set_fan("fan2", FanSet::Duty(80.0)).unwrap();
        assert_eq!(mock.writes(), [report(&[0x23, 0x01, 80])]);
        // Below 50 % can't go out on it, 20 % still on the others.
        assert!(dev.link.exchange(&protocol::fans::duty(1, 49), QUERY_TIMEOUT_MS, true).is_err());
        assert!(dev.link.exchange(&protocol::fans::duty(0, 20), QUERY_TIMEOUT_MS, true).is_ok());
        // A header Candela doesn't run is marked without a command.
        mock.clear();
        dev.set_option("fan3_drives", &json!("Pump")).unwrap();
        dev.set_option("fan5_drives", &json!("Pump")).unwrap();
        assert!(mock.writes().is_empty());
        assert!(dev.set_option("fan7_drives", &json!("Pump")).is_err());
        assert!(dev.set_option("fan1_drives", &json!("Heater")).is_err());
        dev.set_option("fan2_drives", &json!("Fan")).unwrap();
        assert_eq!(dev.fan_channels()[1].lowest_duty(), 20.0);
        assert!(dev.capabilities().notes.iter().any(|n| n.contains("50 % on a header marked as a pump")));
    }

    /// 14.3 question 10: a header still testing its fan (`03`) is asked about again
    /// 5 s later, and then gets its channel.
    #[test]
    fn a_header_still_testing_is_asked_about_again_5_s_later() {
        let opened = Instant::now();
        let asked = Arc::new(AtomicU8::new(0));
        let count = Arc::clone(&asked);
        let (mut dev, mock) = ruled(true, opened, move |m| match m[0] {
            0x20 if count.fetch_add(1, Ordering::SeqCst) == 0 => vec![0x00, 0x02, 0x03, 0x03, 0x00, 0x00, 0x00],
            0x20 => vec![0x00, 0x02, 0x01, 0x03, 0x00, 0x00, 0x00],
            0x10 => vec![0x00, 0x01, 0x00, 0x00, 0x00],
            _ => vec![0x00],
        });
        assert_eq!(dev.fan_channels().len(), 1);
        mock.clear();
        dev.recheck_headers(opened + Duration::from_millis(4900));
        assert!(mock.writes().is_empty(), "not before 5 s");
        dev.recheck_headers(opened + RECHECK_AFTER);
        assert_eq!(mock.writes(), [report(&[0x20])], "the header kinds alone");
        let ids: Vec<String> = dev.fan_channels().iter().map(|c| c.id.clone()).collect();
        assert_eq!(ids, ["fan1", "fan2"], "header 2 has a 3-pin fan now");
        // Header 3 still tests: asked again 5 s after that, and at most six times in all.
        mock.clear();
        dev.recheck_headers(opened + RECHECK_AFTER + Duration::from_secs(4));
        assert!(mock.writes().is_empty());
        for k in 2..=10 {
            dev.recheck_headers(opened + RECHECK_AFTER * k);
        }
        assert_eq!(asked.load(Ordering::SeqCst), 1 + RECHECKS as u8);
        // A header found once isn't taken back by a later answer.
        assert!(dev.fan_channels().iter().any(|c| c.id == "fan2"));

        // Without a 03 at the opening nothing is asked again.
        let (mut dev, mock) = cpro();
        mock.clear();
        dev.recheck_headers(Instant::now() + Duration::from_secs(60));
        assert!(mock.writes().is_empty());
    }

    /// 14.3 question 11: a device rule opened another id as a Commander Pro: its
    /// lighting is driven, but no fan or probe command goes out, reads included.
    #[test]
    fn another_id_opened_as_a_commander_pro_gets_no_fan_command() {
        assert!(has_fan_headers(PID_COMMANDER_PRO) && has_fan_headers(PID_1000D));
        for pid in [PID_LIGHTING_NODE_PRO, PID_LIGHTING_NODE_CORE, PID_LS100, PID_LT100, PID_SPEC_OMEGA, 0x0C0C, 0x1234] {
            assert!(!has_fan_headers(pid), "{pid:04x}");
        }
        let (mut dev, mock) = ruled(false, Instant::now(), |m| match m[0] {
            0x20 => vec![0x00, 0x02, 0x02, 0x00, 0x00, 0x00, 0x00],
            0x10 => vec![0x00, 0x01, 0x00, 0x00, 0x00],
            _ => vec![0x00],
        });
        assert!(mock.writes().is_empty(), "not even the header kinds");
        assert!(dev.fans.is_none() && dev.fan_channels().is_empty());
        assert!(dev.set_fan("fan1", FanSet::Duty(50.0)).is_err());
        let found = dev.detect_attached().unwrap();
        assert!(found.fans.is_empty() && found.notes.iter().any(|n| n.contains("isn't a Commander Pro's")));
        assert!(dev.capabilities().notes.iter().any(|n| n == CPRO_OTHER_ID_NOTE));
        assert!(dev.running(0).is_err());
        for p in [protocol::fans::modes_request(), protocol::fans::duty(0, 50)] {
            assert!(dev.link.exchange(&p, QUERY_TIMEOUT_MS, true).is_err());
        }
        assert!(mock.writes().is_empty());
        // Its lighting goes out as before.
        dev.set_zone_size(0, 3).unwrap();
        dev.write_frame(&[Rgb::new(1, 2, 3); 3]).unwrap();
        assert!(commands(&mock).iter().all(|c| [0x38, 0x34, 0x32, 0x33].contains(c)));
        assert!(!mock.writes().is_empty());
    }

    /// The entries a device rule may name although this driver runs fans
    /// (`rules::RULE_GETS_LIGHTING_ONLY`): exactly the models without fan headers,
    /// never a Commander Pro. A device opened like one of them, whatever its own id
    /// (a Commander Pro's too), gets its lighting and nothing else: no fan channel,
    /// no reading, no fan or probe command (reads included), every fan set and pump
    /// mark refused, also by a controller that would answer them.
    #[test]
    fn a_device_a_rule_opens_like_a_lighting_entry_gets_lighting_only() {
        let listed: Vec<u16> = crate::rules::RULE_GETS_LIGHTING_ONLY
            .iter()
            .map(|&(driver, id)| {
                assert_eq!((driver, id.vid), (DRIVER, VID));
                id.pid
            })
            .collect();
        let fanless: Vec<u16> = MODELS.iter().filter(|m| !m.fans).map(|m| m.pid).collect();
        let mut sorted = listed.clone();
        sorted.sort_unstable();
        let mut want = fanless.clone();
        want.sort_unstable();
        assert_eq!(sorted, want, "the list is this driver's models without fans");
        assert!(!listed.contains(&PID_COMMANDER_PRO) && !listed.contains(&PID_1000D));
        for &pid in &listed {
            let entry = SUPPORTED.iter().find(|e| e.pid == Some(pid)).expect("an entry");
            for own in [0x0C99, pid, PID_COMMANDER_PRO] {
                let (model, gate) = opened_as(entry, own).unwrap();
                assert_eq!(model.pid, pid, "the entry decides the model");
                assert!(!model.fans && !gate.fans, "{pid:04x} as {own:04x}");
                let mock = MockIo::new();
                // A controller that answers every fan and probe read as a Commander Pro.
                let io = RuleIo {
                    inner: mock.clone(),
                    rule: Box::new(|m| match m[0] {
                        0x20 => vec![0x00, 0x02, 0x02, 0x02, 0x02, 0x02, 0x02],
                        0x10 => vec![0x00, 0x01, 0x01, 0x01, 0x01],
                        _ => vec![0x00],
                    }),
                };
                let link = Link::new(io, Guard::none(), model.not_answering(), gate);
                // As `open` builds it: a model without fans looks for none.
                let mut dev = LightingNode::new(link, model, test_info());
                assert!(dev.fans.is_none() && dev.fan_channels().is_empty());
                for h in 1..=HEADERS {
                    assert!(dev.set_fan(&format!("fan{h}"), FanSet::Duty(100.0)).is_err());
                    assert!(dev.set_option(&pump_option(h - 1), &json!(PUMP)).is_err());
                }
                assert!(dev.options().iter().all(|o| !o.key.ends_with("_drives")));
                assert!(dev.fan_readings().is_empty() && dev.sensor_readings().is_empty());
                use protocol::fans::*;
                for p in [modes_request(), probes_request(), temperature_request(0), speed_request(0), running_request(0), duty(0, 100)] {
                    assert!(dev.link.exchange(&p, QUERY_TIMEOUT_MS, true).is_err(), "{:02x}", p[1]);
                }
                // Its lighting goes out as for the model itself.
                dev.start().unwrap();
                // The LS100's zones follow its setup; the others are sized here.
                let _ = dev.set_zone_size(0, 3);
                let leds = dev.total_leds();
                assert!(leds > 0, "{pid:04x}");
                dev.write_frame(&vec![Rgb::new(1, 2, 3); leds]).unwrap();
                let _ = dev.detect_attached();
                dev.stop().unwrap();
                assert!(!mock.writes().is_empty());
                let sent = commands(&mock);
                assert!(sent.iter().all(|c| [0x02, 0x38, 0x34, 0x32, 0x33].contains(c)), "{pid:04x} as {own:04x}: {sent:02x?}");
            }
        }
    }

    /// 14.3 question 12: what runs on a header, read with `22`.
    #[test]
    fn what_runs_on_a_header_is_told_by_22() {
        let (mut dev, mock) = ruled(true, Instant::now(), |m| match m {
            [0x20, ..] => vec![0x00, 0x02, 0x02, 0x00, 0x00, 0x00, 0x00],
            [0x10, ..] => vec![0x00, 0x00, 0x00, 0x00, 0x00],
            [0x22, 0x00, ..] => vec![0x00, 0x28],
            [0x22, 0x01, ..] => vec![0x12],
            _ => vec![0x00],
        });
        mock.clear();
        assert_eq!(dev.running(0).unwrap(), Some(Running::Duty(40)));
        assert_eq!(dev.running(1).unwrap(), Some(Running::OwnControl));
        assert_eq!(mock.writes(), [report(&[0x22, 0x00]), report(&[0x22, 0x01])]);
        mock.clear();
        assert!(matches!(dev.running(6), Err(DeviceError::Unsupported(_))));
        assert!(mock.writes().is_empty());
    }

    #[test]
    fn only_the_commander_pro_reads_what_is_attached() {
        for (pid, detection) in [
            (PID_COMMANDER_PRO, Detection::BOTH),
            (PID_1000D, Detection::BOTH),
            (PID_LIGHTING_NODE_PRO, Detection::GUIDED),
            (PID_LIGHTING_NODE_CORE, Detection::GUIDED),
            (PID_SPEC_OMEGA, Detection::GUIDED),
            (PID_LS100, Detection::NONE),
            (PID_LT100, Detection::GUIDED),
        ] {
            let (mut dev, mock) = device(pid);
            assert_eq!(dev.detection(), detection, "{pid:04x}");
            if !detection.reads {
                assert!(matches!(dev.detect_attached(), Err(DeviceError::Unsupported(_))));
                assert!(mock.writes().is_empty());
            }
        }
    }

    #[test]
    fn the_lt100_is_one_channel_of_towers_at_half_brightness() {
        let (mut dev, mock) = device(PID_LT100);
        assert_eq!(dev.zones().len(), 1);
        assert_eq!((dev.zones()[0].led_count, dev.zones()[0].resizable), (27, Some([0, 108])));
        assert!(dev.set_zone_size(0, 109).is_err());
        dev.set_zone_size(0, 54).unwrap();
        dev.start().unwrap();
        let mut colors = vec![Rgb::new(255, 0, 0); 54];
        colors[53] = Rgb::new(0, 128, 255);
        dev.write_frame(&colors).unwrap();
        let writes = mock.writes();
        assert_eq!(
            heads(&writes),
            [
                vec![0x38, 0x00, 0x02],
                vec![0x34, 0x00],
                vec![0x32, 0x00, 0x00, 0x32, 0x00],
                vec![0x32, 0x00, 0x00, 0x32, 0x01],
                vec![0x32, 0x00, 0x00, 0x32, 0x02],
                vec![0x32, 0x00, 0x32, 0x04, 0x00],
                vec![0x32, 0x00, 0x32, 0x04, 0x01],
                vec![0x32, 0x00, 0x32, 0x04, 0x02],
                vec![0x33, 0xFF],
            ]
        );
        // G4, then colours with the values of G5 at iCUE's half.
        assert_eq!(writes[0], report(&[0x38, 0x00, 0x02]));
        assert_eq!(writes[5], report(&[0x32, 0x00, 0x32, 0x04, 0x00, 0x7F, 0x7F, 0x7F, 0x00]));
        assert_eq!(writes[6], report(&[0x32, 0x00, 0x32, 0x04, 0x01, 0x00, 0x00, 0x00, 0x3F]));
        assert_eq!(writes[7], report(&[0x32, 0x00, 0x32, 0x04, 0x02, 0x00, 0x00, 0x00, 0x7F]));
        // The power limit off or on, nothing above 7F.
        for limit in [1.0, 0.5] {
            dev.set_option(OPT_POWER_LIMIT, &json!(limit)).unwrap();
            dev.forget_shown();
            dev.write_frame(&[Rgb::new(255, 255, 255); 54]).unwrap();
        }
        let colours = mock.writes().into_iter().filter(|w| w[1] == 0x32);
        assert!(colours.flat_map(|w| w[6..].to_vec()).all(|v| v <= 0x7F));
        // The same picture is a lone commit; at the end the channel is handed back.
        let from = mock.writes().len();
        dev.write_frame(&[Rgb::new(255, 255, 255); 54]).unwrap();
        dev.stop().unwrap();
        assert_eq!(mock.writes()[from..], [report(&[0x33, 0xFF]), report(&[0x38, 0x00, 0x01])]);
        // Its tower detection is never sent.
        assert!(!protocol::ALLOWED.contains(&0x3C) && !protocol::ALLOWED.contains(&0x3D));
    }

    #[test]
    fn only_the_lt100_has_a_lower_ceiling() {
        for m in MODELS {
            assert_eq!(m.ceiling, if m.pid == PID_LT100 { 0x7F } else { 0xFF }, "{}", m.what);
        }
    }

    #[test]
    fn the_lighting_nodes_have_no_fans() {
        let (dev, _) = device(PID_LIGHTING_NODE_PRO);
        assert!(dev.fan_channels().is_empty());
        assert!(!dev.capabilities().notes.iter().any(|n| n.contains("exit speed")));
    }
}
