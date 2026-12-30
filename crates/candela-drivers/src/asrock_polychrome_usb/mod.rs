//! ASRock Polychrome USB: the lighting controller on ASRock motherboards from 2020
//! on (`26CE:01A2`) and in the DeskMini X300 (`26CE:01A6`): the 12 V RGB headers,
//! the 5 V ARGB headers and the board's own LEDs (chipset, I/O cover, board strip,
//! audio area).
//!
//! Built from the written description in `docs/protocols/asrock-polychrome-usb.md`
//! alone (Candela's clean-room process): the bytes come from there, the structure
//! from Candela's other drivers (ASUS Aura USB above all). Every controller is
//! experimental.
//!
//! # Why so careful
//!
//! The controller's one USB id carries two protocols: lighting, and Nuvoton's
//! firmware programming, which erases, rewrites and restarts it (2.5, 4.9). And it
//! keeps its zone list, LED counts and colour order in flash, where a bad write
//! survives everything (2.5). So:
//!
//! - everything that goes out passes the allow-list in [`gate`] first, in
//!   [`Port::send`], the only place this driver writes: the three table reads, the
//!   zone reads and the two live streams, nothing else (sections 6 and 11);
//! - only the exact ids of [`SUPPORTED`] are opened, never a device a rule names,
//!   never the ids of 2.3 ([`tables::NEVER_OPENED`]), and only when the report
//!   descriptor is the controller's: one 64-byte input and one 64-byte output
//!   report without report ids (7.1 step 1);
//! - every read waits at most 100 ms and is tried three times; if it still goes
//!   unanswered, nothing more is sent on that handle, and only a later opening reads
//!   again (sections 5 and 8). Replies are matched by their byte 3, after dropping what
//!   waits: every program that has the controller open gets every reply (2.5).
//!
//! # Lighting
//!
//! The tables say which zones the board has and how many LEDs each holds (7.1).
//! Frames carry exactly those counts: a header with fewer LEDs gets black after
//! them; more can't be driven, the user stores a higher count in ASRock's app
//! (7.3). Candela never writes the counts. A per-LED frame is 16 packets, each
//! followed by a wait of up to 50 ms for the controller's reply. The zone stream,
//! one colour per zone in one packet, is a user setting, and the only stream when
//! the zones hold more than 303 LEDs. At most 20 frames a second, and only when a
//! colour changes (7.3, 7.4, 8).
//!
//! # Colour order
//!
//! Each zone has a "swap red and green" option whose default comes from the swap
//! bit stored on the board: set, red, green, blue; clear, green, red, blue (4.8,
//! open question 3). Candela has no per-zone colour-order setting of its own, so
//! these are device options in the LED layout group, one per zone. The bits
//! themselves are never written.
//!
//! # Stopping, sleep and errors
//!
//! At stop nothing goes out unless the user chose "Off": then one black frame. The
//! board keeps the last frame while it has standby power and shows its own
//! lighting again after a power cut (7.5). Before a sleep or shutdown only "off"
//! sends something, a black frame; the board has no dimmed look and no stored
//! effect Candela could switch to without writing (7.6). After a stop the tables
//! are read again before frames go out (7.6). After a failed transfer, or three
//! frames in a row with a reply missing, the service opens the controller again,
//! which reads the tables again; if that fails too, Candela stops driving the board
//! for the rest of the run and says so (section 8).
//!
//! # Not done
//!
//! ASRock's own app (Polychrome RGB) rewrites the controller's settings, and its
//! firmware, when it starts, and must not run while Candela drives the board. The
//! description names no process to look for (only a program and folder name forum
//! users give), so Candela's list of other software has no ASRock entry yet (open
//! question 13); the device's notes say it instead.

mod gate;
mod layout;
mod messages;
mod tables;
#[cfg(test)]
mod tests;

/// Ids this driver never opens; no device rule may take them either
/// ([`crate::rules::NEVER_OPEN`]).
pub(crate) use tables::NEVER_OPENED;

use crate::hid_lamparray::descriptor::{self, APPLICATION, Field, Kind};
use crate::hid_util::{self, HidIo, classify};
use crate::{Opened, SupportedDevice};
use candela_core::with_parts::{Ports, WithParts};
use candela_core::device::OPTION_GROUP_OUTPUT;
use candela_core::sleep::{SleepLighting, SleepShow};
use candela_core::{
    Attached, AttachedChannel, Capabilities, Detection, Device, DeviceError, DeviceInfo,
    DeviceKind, DeviceOption, DeviceResult, OPTION_GROUP_LAYOUT, OutputMode, Resend, Rgb,
    ZoneInfo,
};
use gate::{Gate, Shape};
use hidapi::HidApi;
use layout::Zone;
use messages::{MESSAGE_LEN, REPORT_LEN, Reply, Report, Tables};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// Driver name used in [`SupportedDevice::driver`].
pub const DRIVER: &str = "asrock_polychrome_usb";

/// ASRock's USB vendor id.
const ASROCK: u16 = 0x26CE;
/// The controller on the motherboards (2.1).
const BOARD_CONTROLLER: u16 = 0x01A2;
/// The DeskMini X300's LED controller (2.1), assumed to be the same.
const DESKMINI: u16 = 0x01A6;

/// The controller's one interface, number 0, and on Windows its one top-level
/// collection, usage page 0x0001 and usage 0x0000 (section 2). The product id is
/// matched exactly: the neighbouring ids speak other protocols (2.3).
const fn entry(pid: u16, name: &'static str) -> SupportedDevice {
    SupportedDevice {
        driver: DRIVER,
        vendor: "ASRock",
        name,
        vid: ASROCK,
        pid: Some(pid),
        interface: Some(0),
        usage_page: Some(0x0001),
        usage: Some(0x0000),
        collection: None,
        experimental: true,
    }
}

pub const SUPPORTED: &[SupportedDevice] = &[
    entry(
        BOARD_CONTROLLER,
        "Polychrome USB LED controller (motherboard)",
    ),
    entry(DESKMINI, "DeskMini X300 LED controller"),
];

/// Frames a second, at most (section 8, open question 9): a per-LED frame is 16
/// packets of about 3 ms each with their replies.
const FPS: f32 = 20.0;
/// The longest wait for a read's reply (section 8).
const READ_WAIT: Duration = Duration::from_millis(100);
/// The longest wait for the reply to a stream packet (7.3, 8).
const PACKET_WAIT: Duration = Duration::from_millis(50);
/// Tries of a read: once, then twice more (sections 5 and 8).
const READ_TRIES: usize = 3;
/// Frames in a row with a reply missing before the controller is opened again (7.3).
const MISSED_FRAMES: u32 = 3;
/// Input reports dropped before a read or a frame, at most.
const DRAIN_MAX: usize = 64;
/// Input reports looked at for one read's reply, at most: those that don't answer
/// it answer an earlier write or another program's message.
const REPLIES_MAX: usize = 64;
/// The longest report descriptor read (HID's limit).
const DESCRIPTOR_MAX: usize = 4096;
/// The usage page and usage of the controller's collection (section 3).
const COLLECTION_USAGE: u32 = 0x0001_0000;
/// Bits of the input report, and of the output report: 64 bytes (section 3).
const REPORT_BITS: u32 = 8 * MESSAGE_LEN as u32;

const OPTION_ON_EXIT: &str = "on_exit";
const OPTION_ZONE_STREAM: &str = "zone_stream";
/// Followed by the zone's number on the controller, 0 to 7.
const OPTION_SWAP: &str = "swap_red_green_";

/// Why a report didn't go out.
#[derive(Debug)]
pub(crate) enum Unsent {
    /// The gate refused it: nothing was sent.
    Refused(String),
    /// It was sent and the transfer failed.
    Failed(DeviceError),
}

/// Why a read didn't give a reply.
#[derive(Debug)]
pub(crate) enum ReadError {
    /// The gate refused the request: nothing was sent.
    Refused(String),
    /// A transfer failed.
    Failed(DeviceError),
    /// No input report answered it, three tries in a row.
    NoReply,
}

impl std::fmt::Display for ReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ReadError::Refused(why) => f.write_str(why),
            ReadError::Failed(e) => write!(f, "{e}"),
            ReadError::NoReply => f.write_str("no reply in three tries of 100 ms"),
        }
    }
}

/// A wait for `read_timeout`, in whole milliseconds rounded up.
fn wait_ms(d: Duration) -> i32 {
    d.as_micros().div_ceil(1000).min(i32::MAX as u128) as i32
}

/// The controller, behind the gate.
pub(crate) struct Port<I: HidIo> {
    io: I,
    gate: Gate,
}

impl<I: HidIo> Port<I> {
    pub(crate) fn new(io: I) -> Self {
        Port {
            io,
            gate: Gate::new(),
        }
    }

    /// Sends one report. The only place this driver writes to the controller: the
    /// gate checks the report first. (hidapi takes no time limit for a write; on
    /// Windows it waits at most 1 s, section 8's limit.)
    pub(crate) fn send(&mut self, report: &Report) -> Result<(), Unsent> {
        self.gate.check(report).map_err(Unsent::Refused)?;
        self.io
            .write(report)
            .map(|_| ())
            .map_err(|e| Unsent::Failed(classify(e)))
    }

    /// Reads and drops the input reports waiting: replies to earlier messages, or to
    /// another program's (section 5, 7.1 step 2, 7.3).
    pub(crate) fn drain(&mut self) -> DeviceResult<()> {
        let mut buf = [0u8; REPORT_LEN];
        for _ in 0..DRAIN_MAX {
            match self.io.read_timeout(&mut buf, 0) {
                Ok(_) => {}
                Err(DeviceError::Timeout) => break,
                Err(e) => return Err(classify(e)),
            }
        }
        Ok(())
    }

    /// One read (4.5, 4.6, section 5): drop what waits, send `request`, then take
    /// input reports until one answers it in byte 3, for at most 100 ms; twice more
    /// if none does. Never waits without a limit.
    pub(crate) fn read(&mut self, request: &Report) -> Result<Reply, ReadError> {
        let target = request[1 + 2];
        for _ in 0..READ_TRIES {
            self.drain().map_err(ReadError::Failed)?;
            match self.send(request) {
                Ok(()) => {}
                Err(Unsent::Refused(why)) => return Err(ReadError::Refused(why)),
                Err(Unsent::Failed(e)) => return Err(ReadError::Failed(e)),
            }
            if let Some(reply) = self.reply_to(target)? {
                return Ok(reply);
            }
        }
        Err(ReadError::NoReply)
    }

    /// The first input report of 64 bytes whose byte 3 is `target`, within 100 ms.
    fn reply_to(&mut self, target: u8) -> Result<Option<Reply>, ReadError> {
        let deadline = Instant::now() + READ_WAIT;
        let mut buf = [0u8; REPORT_LEN];
        for _ in 0..REPLIES_MAX {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.io.read_timeout(&mut buf, wait_ms(left)) {
                Ok(n) if n == MESSAGE_LEN && messages::answers(&buf[..n], target) => {
                    let mut reply = [0u8; MESSAGE_LEN];
                    reply.copy_from_slice(&buf[..MESSAGE_LEN]);
                    return Ok(Some(reply));
                }
                // The reply to a write, or to another program's message.
                Ok(_) => {}
                Err(DeviceError::Timeout) => return Ok(None),
                Err(e) => return Err(ReadError::Failed(classify(e))),
            }
        }
        Ok(None)
    }

    /// Waits up to 50 ms for the reply to a stream packet, whatever it holds (7.3).
    /// `false` when none came.
    pub(crate) fn packet_reply(&mut self) -> DeviceResult<bool> {
        let mut buf = [0u8; REPORT_LEN];
        match self.io.read_timeout(&mut buf, wait_ms(PACKET_WAIT)) {
            Ok(_) => Ok(true),
            Err(DeviceError::Timeout) => Ok(false),
            Err(e) => Err(classify(e)),
        }
    }

    /// Tables 01, 02 and 03, in that order (7.1 steps 2 and 3, 13 G1 to G3).
    pub(crate) fn read_tables(&mut self) -> Result<Tables, ReadError> {
        let mask = self.read(&messages::read_table(messages::ZONE_MASK))?;
        let counts = self.read(&messages::read_table(messages::LED_COUNTS))?;
        let swap = self.read(&messages::read_table(messages::SWAP_BITS))?;
        Ok(Tables::from_replies(&mask, &counts, &swap))
    }
}

/// What Candela keeps about one controller for as long as it runs: across the
/// reopens after a failure.
#[derive(Clone, Debug, Default)]
struct Remembered {
    /// Something failed and the controller is being opened once more (section 8).
    failed_once: bool,
    /// Why nothing more goes to it in this run.
    refused: Option<String>,
}

/// The registry of [`Remembered`], by device id.
#[cfg(not(test))]
fn remember<R>(id: &str, f: impl FnOnce(&mut Remembered) -> R) -> R {
    static KEPT: std::sync::Mutex<Option<HashMap<String, Remembered>>> =
        std::sync::Mutex::new(None);
    let mut kept = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    f(kept
        .get_or_insert_with(HashMap::new)
        .entry(id.to_string())
        .or_default())
}

/// Each test thread has a registry of its own.
#[cfg(test)]
fn remember<R>(id: &str, f: impl FnOnce(&mut Remembered) -> R) -> R {
    thread_local! {
        static KEPT: std::cell::RefCell<HashMap<String, Remembered>> =
            std::cell::RefCell::new(HashMap::new());
    }
    KEPT.with(|k| f(k.borrow_mut().entry(id.to_string()).or_default()))
}

/// A matched device as the enumeration lists it.
pub(crate) struct Found<'a> {
    pub vid: u16,
    pub pid: u16,
    pub interface: i32,
    /// Its device id ([`device_id`]).
    pub id: &'a str,
}

/// Whether this driver may open a matched device, before any I/O (7.1 step 1):
/// only the exact ids of [`SUPPORTED`], on interface 0, never one of 2.3, never a
/// device a rule names, never one given up in this run.
pub(crate) fn identify(found: &Found<'_>, entry: &SupportedDevice) -> Result<(), String> {
    let ids = (found.vid, found.pid);
    if let Some((.., what)) = tables::NEVER_OPENED
        .iter()
        .find(|(vid, pid, _)| (*vid, *pid) == ids)
    {
        return Err(format!(
            "{:04x}:{:04x} is {what}: this driver never opens it",
            found.vid, found.pid
        ));
    }
    let listed = SUPPORTED
        .iter()
        .any(|e| (e.vid, e.pid) == (ids.0, Some(ids.1)));
    if !listed || (entry.vid, entry.pid) != (ids.0, Some(ids.1)) {
        return Err(format!(
            "{:04x}:{:04x}: only the controllers in Candela's own list are opened, not devices a \
             rule names (ASRock's vendor id carries other protocols)",
            found.vid, found.pid
        ));
    }
    if found.interface != 0 {
        return Err(format!(
            "interface {} isn't the lighting controller's (0)",
            found.interface
        ));
    }
    if let Some(why) = remember(found.id, |r| r.refused.clone()) {
        return Err(why);
    }
    Ok(())
}

/// Checks that a report descriptor is the controller's (section 3, 7.1 step 1): one
/// input and one output report of 64 bytes each, no report ids, no feature reports,
/// in one application collection with usage page 0x0001 and usage 0x0000.
pub(crate) fn check_reports(desc: &[u8]) -> Result<(), String> {
    let fields =
        descriptor::parse(desc).map_err(|e| format!("its report descriptor can't be read: {e}"))?;
    if let Some(f) = fields.iter().find(|f| f.report != 0) {
        return Err(format!(
            "it numbers its reports (report {}); the controller doesn't",
            f.report
        ));
    }
    if fields.iter().any(|f| f.kind == Kind::Feature) {
        return Err("it has feature reports; the controller has none".into());
    }
    let bits = |kind: Kind| {
        fields
            .iter()
            .filter(|f| f.kind == kind)
            .map(Field::end)
            .max()
            .unwrap_or(0)
    };
    let (input, output) = (bits(Kind::Input), bits(Kind::Output));
    if input != REPORT_BITS || output != REPORT_BITS {
        return Err(format!(
            "its input and output reports hold {input} and {output} bits; the controller's hold \
             64 bytes each"
        ));
    }
    let top = |f: &Field| f.collections.first().map(|c| (c.index, c.kind, c.usage));
    let first = fields.first().and_then(top);
    if !matches!(first, Some((_, APPLICATION, COLLECTION_USAGE)))
        || fields.iter().any(|f| top(f) != first)
    {
        return Err(
            "its reports aren't in one application collection with usage page 0x0001 and usage \
             0x0000"
                .into(),
        );
    }
    Ok(())
}

/// The device id: from the board's name, as there is one controller per board (7.1
/// step 8); `None` without one. Never from the USB serial number, which every
/// controller shares (2.1).
pub(crate) fn device_id(vid: u16, pid: u16, board: Option<&str>) -> Option<String> {
    let board = board?.trim();
    (!board.is_empty())
        .then(|| hid_util::sanitize_id(&format!("{DRIVER}:{vid:04x}:{pid:04x}:{board}")))
}

/// The DMI board name ("B650I Lightning WiFi"), as section 6 reads it.
#[cfg(target_os = "linux")]
fn board_name() -> Option<String> {
    std::fs::read_to_string("/sys/class/dmi/id/board_name")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

#[cfg(windows)]
fn board_name() -> Option<String> {
    crate::asus_aura_usb::windows_bios_value("BaseBoardProduct")
}

#[cfg(not(any(target_os = "linux", windows)))]
fn board_name() -> Option<String> {
    None
}

/// What the device is called and where it is.
pub(crate) struct Meta {
    pub id: String,
    pub name: String,
    /// The USB product id: the boards' controller or the DeskMini's.
    pub pid: u16,
    /// The DMI board name, if it could be read.
    pub board: Option<String>,
    pub location: String,
}

/// What the LEDs show when Candela stops (7.5).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum OnExit {
    /// Nothing is sent: the last frame stays.
    #[default]
    KeepLast,
    /// One black frame.
    Off,
}

impl OnExit {
    const ALL: [OnExit; 2] = [OnExit::KeepLast, OnExit::Off];

    fn label(self) -> &'static str {
        match self {
            OnExit::KeepLast => "Keep the last colours",
            OnExit::Off => "Off",
        }
    }

    fn from_label(label: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.label() == label)
    }
}

/// A board on an open controller.
pub(crate) struct Polychrome<I: HidIo> {
    port: Port<I>,
    info: DeviceInfo,
    /// The tables as read when the controller was opened.
    tables: Tables,
    zones: Vec<Zone>,
    infos: Vec<ZoneInfo>,
    /// One per-LED frame holds every LED (at most 303); otherwise only the zone
    /// stream goes out (7.1 step 5).
    fits: bool,
    /// The user's setting: one colour per zone.
    zone_stream: bool,
    on_exit: OnExit,
    /// What the opening found, for the notes.
    found: Vec<String>,
    /// Just opened, the tables just read: the first start sends nothing (7.2).
    fresh: bool,
    /// The last frame sent, to send only changes.
    shown: Option<Vec<Rgb>>,
    /// Frames in a row with a reply missing.
    missed: u32,
    /// Something failed on this handle: nothing more goes out on it.
    broken: bool,
    /// Opened again after a failure: the first frame with every reply ends that.
    retrying: bool,
}

/// Reads the tables and the zones' settings of an opened controller (7.1 steps 2
/// to 7). Whatever goes wrong, nothing more is sent on this handle. A board that
/// answers without any zone isn't opened again in this run; a read that fails or
/// goes unanswered (busy after a wake, held by another program) may be tried again
/// later: it changes nothing on the board.
pub(crate) fn connect<I: HidIo>(io: I, meta: Meta) -> Result<Polychrome<I>, String> {
    let id = meta.id.clone();
    let refuse = |why: String| {
        remember(&id, |r| r.refused = Some(why.clone()));
        why
    };
    let mut port = Port::new(io);
    let tables = match port.read_tables() {
        Ok(t) => t,
        Err(e) => {
            port.gate.close("a table read went unanswered");
            return Err(format!(
                "reading the board's tables failed ({e}): nothing else was sent to it. Other \
                 lighting programs (ASRock's Polychrome RGB, OpenRGB, SignalRGB) may hold it"
            ));
        }
    };
    let known = tables::known(meta.board.as_deref());
    let counts = tables::frame_counts(&tables, known);
    let shape = Shape { counts };
    if shape.total() == 0 {
        port.gate.close("the board has no zones");
        return Err(refuse(format!(
            "the board lists no lighting zones (zones {:02X}, counts {:02X?}); nothing is sent to it",
            tables.mask, tables.counts
        )));
    }
    port.gate.set_shape(shape);
    let third_argb = known.is_some_and(|k| k.counts[7] > 0);
    let zones = layout::zones(&counts, tables.swap, third_argb);
    let mut effects = Vec::with_capacity(zones.len());
    for z in &zones {
        match port.read(&messages::read_zone(z.id as u8)) {
            Ok(reply) => effects.push(messages::stored_effect(&reply)),
            Err(e) => {
                port.gate.close("a zone read went unanswered");
                return Err(format!(
                    "reading the setting of {} failed ({e}): nothing else was sent to the board",
                    z.info.name
                ));
            }
        }
    }
    let mut found = vec![own_lighting(&zones, &effects)];
    if let Some(k) = known {
        found.push(format!(
            "Zones and LED counts come from Candela's table for the {}, which counts 80 LEDs on \
             each ARGB header: store 80 for each in ASRock's app, as SignalRGB asks.",
            k.name
        ));
        for (zone, stored) in tables::known_mismatches(&tables, k) {
            found.push(format!(
                "The board stores {stored} LEDs for {}, Candela's table {}: its colours may land on \
                 the wrong LEDs until the count in ASRock's app is {}.",
                tables::zone_name(zone, third_argb),
                k.counts[zone],
                k.counts[zone]
            ));
        }
    }
    if meta.pid == DESKMINI {
        found.push(
            "The DeskMini X300's LED controller is driven like a motherboard's; its zones haven't \
             been checked on one yet."
                .into(),
        );
    }
    let retrying = remember(&id, |r| r.failed_once);
    Ok(Polychrome {
        port,
        info: DeviceInfo {
            id: meta.id,
            name: meta.name,
            vendor: "ASRock".into(),
            kind: DeviceKind::Motherboard,
            driver: DRIVER.into(),
            location: meta.location,
            // Every controller reports the same serial number (2.1).
            serial: None,
            firmware: None,
            product: None,
        },
        tables,
        infos: zones.iter().map(|z| z.info.clone()).collect(),
        zones,
        fits: shape.fits(),
        zone_stream: false,
        on_exit: OnExit::default(),
        found,
        fresh: true,
        shown: None,
        missed: 0,
        broken: false,
        retrying,
    })
}

/// What the zone reads say (7.1 step 6): the board's own effect per zone, or that a
/// program was streaming to it.
fn own_lighting(zones: &[Zone], effects: &[u8]) -> String {
    if effects.iter().any(|&e| messages::streaming(e)) {
        return "A program was already sending live colours to the board when Candela took it \
                (ASRock's app, OpenRGB or SignalRGB?): close it, or the two fight over the LEDs."
            .into();
    }
    let each: Vec<String> = zones
        .iter()
        .zip(effects)
        .map(|(z, &e)| match messages::effect_name(e) {
            Some(name) => format!("{} {name}", z.info.name),
            None => format!("{} effect {e:02X}", z.info.name),
        })
        .collect();
    format!(
        "The board's own lighting when Candela took it: {}.",
        each.join(", ")
    )
}

/// The per-zone colour order option (4.8).
fn swap_option(z: &Zone) -> DeviceOption {
    DeviceOption::boolean(
        format!("{OPTION_SWAP}{}", z.id),
        format!("{}: swap red and green", z.info.name),
        "On: this zone's colours go out red, green, blue; off: green, red, blue. The default \
         follows the swap setting stored on the board (ASRock's app sets it): on when it is set. \
         If red and green come out swapped, flip it; Candela never changes the board's own \
         setting.",
        z.red_first,
        z.red_first_default,
    )
    .in_group(OPTION_GROUP_LAYOUT)
}

impl<I: HidIo> Polychrome<I> {
    /// Whether frames go out per LED now, rather than one colour per zone.
    fn per_led(&self) -> bool {
        self.fits && !self.zone_stream
    }

    /// Sends one report; a failed transfer ends this handle ([`Self::failed`]).
    fn send(&mut self, report: &Report) -> DeviceResult<()> {
        if self.broken {
            return Err(DeviceError::Disconnected);
        }
        match self.port.send(report) {
            Ok(()) => Ok(()),
            Err(Unsent::Refused(why)) => {
                tracing::error!("{}: {why}", self.info.name);
                Err(DeviceError::Protocol(why))
            }
            Err(Unsent::Failed(e)) => Err(self.failed(&format!("a transfer failed ({e})"))),
        }
    }

    /// Something failed on this handle: nothing more goes out on it, and the service
    /// is told the controller went away, so it opens it again, which reads the
    /// tables again (section 8). The second time in a row, the board is given up for
    /// the rest of the run.
    fn failed(&mut self, what: &str) -> DeviceError {
        self.broken = true;
        self.port.gate.close(what);
        let name = self.info.name.clone();
        let again = remember(&self.info.id, |r| {
            let again = r.failed_once;
            r.failed_once = true;
            if again {
                r.refused = Some(format!(
                    "{what}, again after the controller was opened once more: Candela stopped \
                     driving the board until it restarts. The board shows its own lighting again \
                     after a power cut"
                ));
            }
            again
        });
        if again {
            tracing::error!("{name}: {what}, again after reopening; no longer driven");
        } else {
            tracing::warn!("{name}: {what}; opening the controller again once");
        }
        DeviceError::Disconnected
    }

    /// The packets of one frame in the stream the board gets now.
    fn packets(&self, colors: &[Rgb]) -> Vec<Report> {
        if self.per_led() {
            messages::frame(&layout::leds(&self.zones, colors)).to_vec()
        } else {
            vec![messages::zone_colours(&layout::zone_colours(
                &self.zones,
                colors,
            ))]
        }
    }

    /// Sends one frame's packets (7.3): drops the input reports waiting, then sends
    /// each packet and waits up to 50 ms for a reply before the next. A missing reply
    /// doesn't stop the frame; three frames in a row with one do.
    fn send_packets(&mut self, packets: &[Report]) -> DeviceResult<()> {
        if self.broken {
            return Err(DeviceError::Disconnected);
        }
        if let Err(e) = self.port.drain() {
            return Err(self.failed(&format!("reading from the controller failed ({e})")));
        }
        let mut missing = false;
        for p in packets {
            self.send(p)?;
            match self.port.packet_reply() {
                Ok(true) => {}
                Ok(false) => missing = true,
                Err(e) => {
                    return Err(self.failed(&format!("reading from the controller failed ({e})")));
                }
            }
        }
        if !missing {
            self.missed = 0;
            if std::mem::take(&mut self.retrying) {
                remember(&self.info.id, |r| r.failed_once = false);
            }
            return Ok(());
        }
        self.missed += 1;
        if self.missed >= MISSED_FRAMES {
            return Err(self.failed("the controller didn't answer three frames in a row"));
        }
        Ok(())
    }

    /// One black frame in the stream the board gets now (7.5, 7.6, 13 G7). The
    /// description gives black only as a per-LED frame (G7); a board on the zone
    /// stream (more than 303 LEDs, or the user's setting) gets one zone-stream packet
    /// with 00 00 00 for every zone instead, the zone stream's own form (G8) with
    /// black as its colours, rather than a per-LED frame it can't take or a switch of
    /// streams just to go dark (open question 17).
    fn black(&mut self) -> DeviceResult<()> {
        let black = vec![Rgb::BLACK; self.total_leds()];
        let packets = self.packets(&black);
        self.send_packets(&packets)?;
        self.shown = Some(black);
        Ok(())
    }

    /// The tables read again after a stop (7.6: 7.1 steps 2 and 3). Other tables than
    /// at the opening (the user stored other counts in ASRock's app): the service
    /// opens the controller afresh, which builds the zones again.
    fn read_again(&mut self) -> DeviceResult<()> {
        if self.broken {
            return Err(DeviceError::Disconnected);
        }
        match self.port.read_tables() {
            Ok(t) if t == self.tables => Ok(()),
            Ok(_) => {
                self.broken = true;
                self.port.gate.close("the board's tables changed");
                tracing::info!(
                    "{}: its zones or LED counts changed; opening it afresh",
                    self.info.name
                );
                Err(DeviceError::Disconnected)
            }
            Err(ReadError::Refused(why)) => {
                tracing::error!("{}: {why}", self.info.name);
                Err(DeviceError::Protocol(why))
            }
            // Opened again, but not one of the two failures that give the board up.
            Err(e) => {
                self.broken = true;
                self.port.gate.close("a table read went unanswered");
                tracing::warn!(
                    "{}: reading the board's tables failed ({e}); opening the controller again",
                    self.info.name
                );
                Err(DeviceError::Disconnected)
            }
        }
    }

    fn on_exit_option(&self) -> DeviceOption {
        let labels: Vec<&str> = OnExit::ALL.iter().map(|m| m.label()).collect();
        DeviceOption::choice(
            OPTION_ON_EXIT,
            "When Candela stops",
            "What the LEDs show when Candela stops or pauses. No message brings the board's own \
             lighting back without writing to the controller, so it keeps the last colours, or \
             goes dark with one black frame. Its own lighting returns after a power cut, or once \
             it is set again in ASRock's app.",
            &labels,
            self.on_exit.label(),
            OnExit::default().label(),
        )
    }

    fn zone_stream_option(&self) -> DeviceOption {
        DeviceOption::boolean(
            OPTION_ZONE_STREAM,
            "One colour per zone",
            "Sends one colour for each zone, in one message a frame, instead of a colour for each \
             LED. For boards that flicker with per-LED colours, as SignalRGB reports some do.",
            self.zone_stream,
            false,
        )
        .in_group(OPTION_GROUP_OUTPUT)
    }
}

impl<I: HidIo> Device for Polychrome<I> {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.infos
    }

    fn capabilities(&self) -> Capabilities {
        let mut caps = if self.per_led() {
            Capabilities::live(FPS)
        } else {
            Capabilities {
                output: OutputMode::ZoneColors { max_fps: FPS },
                keepalive_ms: None,
                notes: Vec::new(),
            }
        };
        if !self.fits {
            let stored: usize = self.zones.iter().map(|z| z.stored).sum();
            caps = caps.with_note(format!(
                "Its zones hold {stored} LEDs, more than one frame carries (303), so each zone \
                 shows one colour."
            ));
        }
        caps = caps
            .with_note(
                "LED counts come from the board, and Candela sends each zone exactly the count \
                 stored on it. An ARGB header with fewer LEDs: set its size in LED layout, the rest \
                 stay dark. More LEDs than stored can't be lit: raise the header's count in \
                 ASRock's Polychrome RGB, then turn the board off and on again in Candela.",
            )
            .with_note(
                "ASRock's Polychrome RGB must not run while Candela drives the board: when it \
                 starts it rewrites the controller's settings, and its firmware.",
            )
            .with_note(
                "The board keeps the last colours through a shutdown or restart. Its own lighting \
                 comes back after a power cut (mains off), or once it is set again in ASRock's \
                 app.",
            );
        for note in &self.found {
            caps = caps.with_note(note.clone());
        }
        caps
    }

    fn detection(&self) -> Detection {
        // The counts stored on the board (table 02, read at open;
        // attached-device-detection.md 4.8) are the user's, not measured: an ARGB
        // header's real count is found step by step, up to the stored one.
        if self.zones.iter().any(|z| z.info.resizable.is_some()) {
            Detection::BOTH
        } else {
            Detection::READS
        }
    }

    /// Each zone's LED count as stored on the board when Candela opened it.
    fn detect_attached(&mut self) -> DeviceResult<Attached> {
        let channels = self
            .zones
            .iter()
            .map(|z| AttachedChannel::of(z.info.name.clone(), Vec::new()).with_leds(z.stored))
            .collect();
        Ok(Attached {
            channels,
            notes: vec![
                "These are the LED counts stored on the board (set in ASRock's app), not what is \
                 plugged in: an ARGB header may have fewer. Set it up step by step to find how \
                 many light."
                    .into(),
            ],
            ..Attached::default()
        })
    }

    /// The LED count only says how many colours go out: nothing is written for it.
    fn lend_ports(&self) -> Result<usize, String> {
        Ok(usize::MAX)
    }

    fn set_zone_size(&mut self, zone: usize, led_count: usize) -> DeviceResult<()> {
        let Some(z) = self.zones.get_mut(zone) else {
            return Err(DeviceError::Unsupported(format!("no zone {zone}")));
        };
        if z.info.resizable.is_none() {
            return Err(DeviceError::Unsupported("zone is not resizable".into()));
        }
        if led_count > z.stored {
            return Err(DeviceError::Unsupported(format!(
                "{} has {} LEDs stored on the board, so Candela lights at most that many: raise \
                 the count in ASRock's Polychrome RGB, then turn the board off and on again in \
                 Candela",
                z.info.name, z.stored
            )));
        }
        z.info.led_count = led_count;
        self.infos[zone].led_count = led_count;
        self.shown = None;
        Ok(())
    }

    /// Nothing to send (7.2): the first frame puts the controller into live colours.
    /// After a stop, the tables are read again first (7.6).
    fn start(&mut self) -> DeviceResult<()> {
        self.shown = None;
        self.missed = 0;
        if std::mem::take(&mut self.fresh) {
            return Ok(());
        }
        self.read_again()
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        let total = self.total_leds();
        if colors.len() != total {
            return Err(DeviceError::Protocol(format!(
                "frame has {} colours, expected {total}",
                colors.len()
            )));
        }
        if self.broken {
            return Err(DeviceError::Disconnected);
        }
        if self.shown.as_deref() == Some(colors) {
            return Ok(());
        }
        let packets = self.packets(colors);
        self.send_packets(&packets)?;
        self.shown = Some(colors.to_vec());
        Ok(())
    }

    /// A frame goes out when a colour changes, and only then (7.3, 7.4).
    fn resend(&self) -> Resend {
        Resend::NEVER
    }

    fn forget_shown(&mut self) {
        self.shown = None;
    }

    fn options(&self) -> Vec<DeviceOption> {
        let mut out = vec![self.on_exit_option()];
        // Too many LEDs for a per-LED frame: the zone stream is the only one.
        if self.fits {
            out.push(self.zone_stream_option());
        }
        out.extend(self.zones.iter().map(swap_option));
        out
    }

    fn set_option(&mut self, key: &str, value: &serde_json::Value) -> DeviceResult<()> {
        if key == OPTION_ON_EXIT {
            let value = self.on_exit_option().check(value)?;
            self.on_exit =
                OnExit::from_label(value.as_str().unwrap_or_default()).ok_or_else(|| {
                    DeviceError::Unsupported(format!("invalid value {value} for {key}"))
                })?;
            return Ok(());
        }
        if key == OPTION_ZONE_STREAM {
            let on = self.zone_stream_option().check(value)?.as_bool() == Some(true);
            if on != self.zone_stream {
                self.zone_stream = on;
                self.shown = None;
            }
            return Ok(());
        }
        let Some(i) = key
            .strip_prefix(OPTION_SWAP)
            .and_then(|n| n.parse::<usize>().ok())
            .and_then(|id| self.zones.iter().position(|z| z.id == id))
        else {
            return Err(DeviceError::Unsupported(format!("no option {key}")));
        };
        let on = swap_option(&self.zones[i]).check(value)?.as_bool() == Some(true);
        if on != self.zones[i].red_first {
            self.zones[i].red_first = on;
            self.shown = None;
        }
        Ok(())
    }

    /// "Off" or the lighting left as it is (7.6): Candela can't offer off without
    /// dimmed, so dimmed is refused and sends nothing.
    fn sleep_lighting(&self) -> SleepLighting {
        SleepLighting::off_and_dim().with_note(
            "Off sends one black frame, which the board keeps while the PC sleeps or is off, \
             even when the BIOS is set to switch its LEDs off then. It has no dimmed look: \
             dimmed leaves the lighting as it is.",
        )
    }

    fn show_sleep(&mut self, show: &SleepShow<'_>) -> DeviceResult<()> {
        match *show {
            SleepShow::Off => self.black(),
            SleepShow::Dim { .. } => Err(DeviceError::Unsupported(
                "this board shows off, or the lighting as it is (no dimmed look)".into(),
            )),
            SleepShow::Effect(id) => Err(DeviceError::Unsupported(format!(
                "no effect {id}: playing one of the board's own would mean writing a zone setting"
            ))),
        }
    }

    fn stop(&mut self) -> DeviceResult<()> {
        // Nothing more goes out on a handle where something failed.
        if self.broken {
            return Ok(());
        }
        self.fresh = false;
        self.shown = None;
        match self.on_exit {
            OnExit::KeepLast => Ok(()),
            OnExit::Off => self.black(),
        }
    }
}

/// Opens one matched controller (7.1): refused before any I/O when it isn't one
/// this driver may open, closed again unsent to when its reports aren't the
/// controller's.
pub fn open(api: &HidApi, info: &hidapi::DeviceInfo, entry: &'static SupportedDevice) -> Opened {
    let fail = |e: String| (Err(e), Vec::new());
    let (vid, pid) = (info.vendor_id(), info.product_id());
    let board = board_name();
    let id =
        device_id(vid, pid, board.as_deref()).unwrap_or_else(|| hid_util::port_id(DRIVER, info));
    let found = Found {
        vid,
        pid,
        interface: info.interface_number(),
        id: &id,
    };
    if let Err(e) = identify(&found, entry) {
        return fail(e);
    }
    let dev = match hid_util::open_device(api, info) {
        Ok(dev) => dev,
        Err(e) => return fail(e),
    };
    let mut desc = vec![0u8; DESCRIPTOR_MAX];
    match dev.get_report_descriptor(&mut desc) {
        Ok(n) => desc.truncate(n),
        Err(e) => return fail(format!("reading its report descriptor failed: {e}")),
    }
    if let Err(e) = check_reports(&desc) {
        return fail(format!(
            "not the lighting controller this driver knows ({e}); closed again without sending \
             anything"
        ));
    }
    let name = match (&board, pid) {
        (Some(b), _) => format!("ASRock {b}"),
        (None, DESKMINI) => "ASRock DeskMini X300".to_string(),
        (None, _) => "ASRock motherboard".to_string(),
    };
    let meta = Meta {
        id,
        name,
        pid,
        board,
        location: info.path().to_string_lossy().into_owned(),
    };
    match connect(dev, meta) {
        // Parts on the ARGB headers: the shared channel setup, each header's LED
        // count set by `set_zone_size`, never above the count stored on the board.
        Ok(device) => (Ok(WithParts::wrap(Box::new(device), Ports::resizable())), Vec::new()),
        Err(e) => fail(e),
    }
}
