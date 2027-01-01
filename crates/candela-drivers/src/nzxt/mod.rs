//! NZXT's Kraken coolers, its Smart Device, Grid+ and HUE 2 controllers and its
//! Control Hubs, all on vendor id 1E71. Built from the written descriptions in
//! [`docs/protocols/nzxt.md`](../../../../docs/protocols/nzxt.md) and, for part 2,
//! [`docs/protocols/nzxt-2.md`](../../../../docs/protocols/nzxt-2.md) alone.
//!
//! What it drives: the liquid temperature, pump and fan speeds and duties, and on
//! the fan controllers each fan's voltage and current; pump and fan control; static
//! per-LED lighting, never the built-in effects; and on the Krakens with a screen,
//! the screen-information read, to show that the screen is there and its size. The
//! screens themselves are the LCD crate's `nzxt_kraken_lcd`, a device of their own
//! on the same HID collection (part 2).
//!
//! The protocol in short (section 4), by the reader's variants ([`models::Variant`]):
//!
//! - **A** (Kraken X42–X72, M22, [`variant_a`]): output report 02 for a lighting
//!   frame or one point of a 36-point duty table; the status arrives by itself in
//!   input report 04.
//! - **B** (the Krakens from the X53 on, [`variant_b`]): 64-byte messages whose
//!   first byte is the command; two start messages, a status the BX sends by itself
//!   and the BZ and BN send on request, a 40-point duty table in one message, and
//!   D's per-LED frames.
//! - **C** (Smart Device V1, Grid+ V3, [`variant_c`]): report 01 starts the device,
//!   report 02 carries a fan duty or a frame's first half, 03 its second half; the
//!   status arrives by itself in input report 04, one fan channel per report.
//! - **D** and **E** (the HUE 2 family, the H1 V2, [`variant_de`]): B's messages,
//!   with an update interval, fan detection and a direct duty per channel.
//! - **H** (the Control Hub, part 2, [`variant_h`]): D's duty, with a start line and
//!   its own firmware read and status. No lighting: no public driver lights it with
//!   a message that isn't stored (part 2, question 30).
//! - The Kraken 2024 Plus is lit with `26 14` (part 2, [`variant_live`]), not with
//!   the HUE 2 per-LED messages (part 2, section 2.3); the Kraken 2024 Elite with the
//!   per-LED messages, slowly (part 2, question 31).
//! - The Kraken Plus 360 RGB (`1e71:3016`) and the Control Hub Lite (`2029`) are
//!   never opened: no public driver has them (part 2, questions 28 and 29).
//! - The N7 motherboards' lighting controllers (part 2, section 2.5) are D devices
//!   without fans: their lighting only, never a fan message, whatever the controller
//!   offers. A channel that reports nothing is a port the user sizes
//!   ([`layout::board`]).
//!
//! The quirks:
//!
//! - Only the vendor collection FF00:01 of the ids of section 2.1 (of both parts)
//!   is opened ([`models::admit`]). The Krakens' bootloaders 1E71:3011 and 3015, the
//!   N7 Z890's controller 1E71:2023, Asetek's 2433:B200, the E-series power supplies and every
//!   other NZXT id are never opened, whatever matched them, and the gate refuses
//!   every report to them as well.
//! - Writes have fixed sizes (section 6): A's requests and C's reports 02 and 03
//!   are 65 bytes with their report id, C's report 01 is 2 bytes, and B, D, E and
//!   H's messages are 64 bytes whose first byte, the command, is what the HID layer
//!   takes as the report id: no byte goes in front of it (section 3). The 2024
//!   Krakens and the hub declare 512-byte reports (part 2, section 3): on Windows
//!   every write to them is 512 bytes, zero-filled; on Linux 64 bytes, as the
//!   description has them working there, but the 2024 Plus's `26 14` is 512 bytes
//!   everywhere, as OR sends it (part 2, question 32).
//! - A reply is the input report whose first two bytes name it; whatever comes in
//!   between (a status the device sends by itself, an older reply) goes into the
//!   readings and is skipped, at most 12 reports per reply. Statuses,
//!   acknowledgements and refusals (`FF xx`) and the replies the screen's driver
//!   gets on the same collection pass without counting, as the 2024 Krakens send
//!   their status all the time (part 2, section 3). Queued reports are read in
//!   order, so the readings always hold the newest status.
//! - The 2024 Plus acknowledges every `26 14` with `FF 01`. A frame that comes while
//!   the last `26 14` is unanswered and younger than [`LIVE_ACK_WAIT`] is dropped,
//!   and the newest colours go with the next; nothing waits for the answer but a
//!   stop, whose colours must go out (part 2, question 32).
//! - On the Krakens whose screens Candela streams, nothing goes out while the
//!   screen's frame data is on its way ([`frame_lock`], [`frames`]; part 1, question
//!   28; part 2, section 7.3 and question 31). A duty table asks the screen to let it
//!   go first and waits [`FRAME_WAIT`], one that must go out (full speed, a
//!   hand-back) [`MUST_GO_WAIT`]; a table that still didn't go is an error, and is
//!   sent with a later set. The 2024 Plus's `26 14` waits [`FRAME_WAIT`]. The 2024
//!   Elite gets one channel's set at a time, at most one a second
//!   ([`gate::PACED_GAP`]), never less than half a second after the screen's last
//!   frame ([`gate::FRAME_QUIET`]); a set that can't go yet stays owed for a later
//!   frame, without waiting, so its lights don't change while the screen streams.
//! - A Kraken takes duty tables, never a duty ([`cooling`]). On A they go out only
//!   from firmware 4, never on the M22; both channels' tables go out together, once
//!   the user has picked a mode for both (the cooler needs the same temperatures on
//!   both channels, and nothing goes to a channel before its mode is picked), and
//!   after that only the channel that changed. B tables are paced, and only a status
//!   that came after a table counts for it: when two in a row show another duty, the
//!   table goes out again, less often each time and six times at most
//!   ([`cooling::Sent`], question 26).
//! - C: the device runs its own detection for a few seconds after its start reports,
//!   with every fan at 40 % and duties taken only sometimes; so the duties go out
//!   on every command until its first status report, and once more then. The
//!   Smart Device V1 is started at open, since its lighting needs the status; the
//!   Grid+ V3, which has no lighting, only when one of its fans is managed.
//! - D and E: fan detection resets every duty, so it runs only when a fan is first
//!   managed after the device was opened or started again, and right after it every
//!   duty Candela has set goes out again: the managed channels' and the exit duties
//!   of channels it released.
//! - Stop: the fans have their exit settings from the service by then (a Kraken
//!   handed back keeps Candela's sloped table); the lighting keeps the last frame,
//!   goes dark or shows one colour, as the user chose. No start or detection
//!   message goes out at a stop. After a stop (a sleep, a pause) the next start
//!   sends the start messages again, as the device may have lost power or been
//!   reset by an operating-system driver, then the tables and duties Candela had
//!   set (D after a new detection, C after its own), and the next frame every LED
//!   (7.6).
//! - Nothing is ever saved on these devices: every command of section 6 lives in
//!   their working memory, and no save, effect, image or firmware command exists
//!   in this driver (section 11, [`gate`]).
//! - The emergency service rescues every pump and fan channel with a rescue of its
//!   own ([`rescue`]): each variant's start (A's status and both tables together, C's
//!   start reports and the end of its detection, D and E's fan detection), then full
//!   speed, or a Kraken channel's sloped table where it is handed back. Where the
//!   start or the detection may have changed every fan's duty (C, D, E), the fans
//!   that weren't asked for get full speed too, and on A the channel not asked for.

mod attached;
mod cooling;
mod frames;
mod gate;
mod layout;
mod models;
mod rescue;
#[cfg(test)]
mod tests;
mod variant_a;
mod variant_b;
mod variant_c;
mod variant_de;
mod variant_h;
mod variant_live;

pub use frames::{
    TABLE_TURN, frame_ended, frame_lock, last_frame_end, let_tables_through, table_waiting,
};
pub use models::SUPPORTED;
pub(crate) use models::driven;

use crate::hid_util::{self, HidIo, classify};
use crate::{Opened, SupportedDevice};
use candela_core::with_parts::{Ports, WithParts};
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceKind, DeviceOption, DeviceResult,
    FanChannel, FanReading, FanSet, Resend, Rgb, SensorKind, SensorReading, SleepLighting,
    ZoneInfo,
};
use cooling::{FanSlot, Sent, TableChannel, Want};
use gate::{Gate, KRAKEN_FAN};
use hidapi::HidApi;
use layout::{Lights, Target};
use models::{Cooling, Found, KRAKEN_2024_PLUS, LONG_REPORT, Lighting, Model, Variant};
/// The ids this driver never opens, for the rules' registry ([`crate::rules::NEVER_OPEN`]).
pub(crate) use models::NEVER;
use std::sync::TryLockError;
use std::time::{Duration, Instant};

/// The driver's id.
pub const DRIVER: &str = "nzxt";

/// How long a reply may take.
const REPLY_WAIT: Duration = Duration::from_millis(500);
/// Reports read while waiting for one reply before giving up, as LC does.
const REPLY_TRIES: usize = 12;
/// Statuses, acknowledgements and the screen's replies skipped while waiting for
/// one reply, which don't count as tries: at most this many (part 2, sections 3
/// and 8, as LC skips them).
const PASSING_MAX: usize = 200;
/// A: the first status report comes within this (7.1).
const FIRST_STATUS_A: Duration = Duration::from_secs(2);
/// BX: its first status report, sent by itself every 0.5 s, is waited for this
/// long at open (7.1).
const FIRST_STATUS_BX: Duration = Duration::from_secs(1);
/// C: how long the device's own detection may take before its first status
/// report ("a few seconds", 7.1; Candela's choice). Also how long duties keep
/// going out on every command after a start.
const C_DETECTION: Duration = Duration::from_secs(6);
/// The accessory reply: up to 1 s, asked again a few times (8.1).
const ACCESSORY_WAIT: Duration = Duration::from_secs(1);
const ACCESSORY_TRIES: usize = 3;
/// Readings older than these are stale (section 5): 2 s on the Krakens, 3 s on C;
/// on D and E, whose status comes every second, 3 s too (Candela's choice).
const STALE_KRAKEN: Duration = Duration::from_secs(2);
const STALE_CONTROLLER: Duration = Duration::from_secs(3);
/// BZ and BN: at most one status request this often.
const STATUS_EVERY: Duration = Duration::from_millis(900);
/// Reports read from the queue in one go, at most.
const DRAIN_MAX: usize = 64;
/// A read's buffer: the Kraken 2024 Plus's endpoints take 512 bytes.
const READ_LEN: usize = 1024;
/// Frames a second. The highest useful rate isn't known (question 10), so this
/// stays low until it is measured, lower still on the coolers.
const KRAKEN_FPS: f32 = 10.0;
const CONTROLLER_FPS: f32 = 20.0;
/// The 2024 Plus's `26 14`: at most 20 a second per channel (part 2, section 8).
const LIVE_FPS: f32 = 20.0;
/// How long the 2024 Plus's `FF 01` to the last `26 14` is waited for, without holding
/// anything up: five times 100 ms, as OR waits (part 2, question 32). Until then a new
/// frame is dropped; after it, it goes out all the same.
const LIVE_ACK_WAIT: Duration = Duration::from_millis(500);
/// The 2024 Elite's per-LED sets: one a second at most ([`gate::PACED_GAP`]).
const PACED_FPS: f32 = 1.0;
/// The 2024 Elite's frame goes out again this long after the last change, so that the
/// channel whose set had to wait gets it too, then as usual.
const PACED_RESEND: Resend = Resend {
    first: Some(Duration::from_millis(1500)),
    ..Resend::DEFAULT
};
/// How long a duty table or the 2024 Plus's colours wait while the screen's frame
/// data is on its way (a frame's time, Candela's choice); after that they go later.
const FRAME_WAIT: Duration = Duration::from_millis(100);
/// How long a table that must go out (full speed, a hand-back) waits for the lock: as
/// long as a frame can hold it, the screen waiting 2 s at most for its end's answer,
/// and a margin.
const MUST_GO_WAIT: Duration = Duration::from_millis(2500);
const LOCK_POLL: Duration = Duration::from_millis(2);
/// The 2024 Elite's stop colours: how long the stop tries to get every channel's set
/// out before it drops the rest (part 2, question 31).
const STOP_SETS: Duration = Duration::from_millis(2500);

/// How a write waits for its unit's frame lock ([`Nzxt::between_frames`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Turn {
    /// The screen isn't streamed: no lock.
    Free,
    /// The 2024 Plus's `26 14`: up to [`FRAME_WAIT`].
    Colours,
    /// The 2024 Elite's set: only if the lock is free now.
    Set,
    /// A duty table: the screen lets it go first, up to [`FRAME_WAIT`].
    Table,
    /// A table that must go out: the same, up to [`MUST_GO_WAIT`].
    MustGo,
}

/// The table that waited for the screen's frames and didn't go out.
fn kept_out() -> DeviceError {
    DeviceError::Protocol("its screen's frame data kept the duty table from going out".into())
}

/// A Kraken's channels in [`Nzxt::tables`].
const PUMP: usize = 0;
const FAN: usize = 1;

const OPTION_ON_STOP: &str = "on_stop";
const OPTION_STOP_COLOUR: &str = "stop_colour";

const OTHER_SOFTWARE_NOTE: &str = "NZXT CAM drives these devices too, as do liquidctl, \
     CoolerControl, OpenRGB and SignalRGB: quit them while Candela runs, or each overwrites what \
     the other set.";
const FAULT: &str = "The cooler reports a fault of its liquid sensor.";
const FAULT_NOTE: &str = "Without its liquid sensor Candela shows no liquid temperature, and the \
     cooler may run its pump at full speed. A SATA power cable that \
     isn't plugged into the cooler is one known cause; switching the PC off at the power supply \
     for a few minutes cleared it for several users.";
const DISPUTED_NOTE: &str = "The sources disagree about this device's lighting, and the one \
     Candela follows hasn't been tried on it with Candela: tell us whether its colours are right.";
const UNTRIED_NOTE: &str = "No source has tried the message Candela lights these fans with on \
     this cooler yet: tell us whether their colours are right.";
const BOARD_NOTE: &str = "Only one source lists this board's lighting, and nobody has tried it: \
     tell us if a colour or a channel is wrong.";
const PACED_NOTE: &str = "Its lights change slowly (one channel a second at most), and not \
     while its screen shows a live dashboard.";

/// Writes go through here, and only here.
pub(crate) struct Port<I: HidIo> {
    io: I,
    gate: Gate,
    /// Every message goes out as the 512-byte report ([`Model::whole_reports`]).
    full: bool,
}

impl<I: HidIo> Port<I> {
    /// Writes one report, with its report id: the only place this driver writes.
    /// The gate checks it first; a refusal is logged and nothing goes out.
    fn send(&mut self, report: &[u8]) -> DeviceResult<()> {
        if let Err(why) = self.gate.check(report) {
            tracing::error!("{DRIVER}: {why}");
            return Err(DeviceError::Protocol(why));
        }
        self.io.write(report).map_err(classify)?;
        self.gate.wrote(report, Instant::now());
        Ok(())
    }

    /// A message of B, D, E or H, its first byte the command, which the HID layer
    /// takes as the report id (section 3): 64 bytes, and on Windows the whole 512-byte
    /// report where the model has one (part 2, section 3), zero after the message. A
    /// `26 14` is that report on every system (part 2, question 32).
    fn message(&mut self, msg: &[u8]) -> DeviceResult<()> {
        let len = if self.full || msg.starts_with(&variant_live::COMMAND) {
            LONG_REPORT
        } else {
            variant_de::LEN
        };
        let mut report = msg.to_vec();
        report.resize(len.max(msg.len()), 0);
        self.send(&report)
    }

    /// The next input report, waiting at most `wait`; `None` when none came.
    fn read(&mut self, wait: Duration) -> DeviceResult<Option<Vec<u8>>> {
        let mut buf = [0u8; READ_LEN];
        let ms = wait.as_millis().min(i32::MAX as u128) as i32;
        match self.io.read_timeout(&mut buf, ms) {
            Ok(n) => Ok(Some(buf[..n].to_vec())),
            Err(DeviceError::Timeout) => Ok(None),
            Err(e) => Err(classify(e)),
        }
    }
}

/// What the lighting does when Candela stops.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OnStop {
    Keep,
    Off,
    Colour,
}

impl OnStop {
    const CHOICES: [(&'static str, OnStop); 3] = [
        ("Keep the last colours", OnStop::Keep),
        ("Lights off", OnStop::Off),
        ("One colour", OnStop::Colour),
    ];

    fn label(self) -> &'static str {
        Self::CHOICES
            .iter()
            .find(|c| c.1 == self)
            .map_or("", |c| c.0)
    }

    fn from_label(label: &str) -> Option<Self> {
        Self::CHOICES.iter().find(|c| c.0 == label).map(|c| c.1)
    }
}

/// One fan channel's last status.
#[derive(Clone, Copy, Debug, Default)]
struct ChannelReading {
    at: Option<Instant>,
    rpm: u16,
    /// The duty the device reports (D, E).
    duty: Option<u8>,
    /// Fan type or control mode: 0 none, 1 DC, 2 PWM.
    kind: u8,
    volts: Option<f32>,
    amps: Option<f32>,
    electric_at: Option<Instant>,
}

/// What the status reports said last.
#[derive(Clone, Debug, Default)]
struct Readings {
    /// A Kraken's last good status, and when it came.
    kraken_at: Option<Instant>,
    liquid: Option<f32>,
    /// Speed, and the duty the cooler reports (B).
    pump: Option<(u16, Option<u8>)>,
    fan: Option<(u16, Option<u8>)>,
    /// The last B status showed a liquid-sensor fault.
    fault: bool,
    /// A controller's channels.
    channels: [ChannelReading; 8],
    /// The H1 V2's pump speed, and when it came.
    pump_rpm: Option<(u16, Instant)>,
    /// C: what the last status said hangs on the lighting channel.
    strand: Option<(variant_c::Strand, u8)>,
}

/// What the device is called and where it is.
pub(crate) struct Meta {
    pub id: String,
    pub location: String,
    pub serial: Option<String>,
    /// The key of its USB device ([`hid_util::physical_key`]), which its screen's
    /// driver shares ([`frame_lock`]).
    pub unit: String,
}

/// An open NZXT device.
pub(crate) struct Nzxt<I: HidIo> {
    port: Port<I>,
    model: &'static Model,
    info: DeviceInfo,
    lights: Lights,
    zones: Vec<ZoneInfo>,
    /// What each lighting target shows from Candela; `None`: send it whole.
    shown: Vec<Option<Vec<Rgb>>>,
    on_stop: OnStop,
    stop_colour: Rgb,
    /// Fan channels the user lets stop (a controller's by number, a Kraken's fan
    /// at [`KRAKEN_FAN`]).
    may_stop: [bool; 8],
    /// A Kraken's pump and fan.
    tables: [TableChannel; 2],
    /// A: the firmware takes tables.
    a_tables: bool,
    /// A: both channels' tables went out together since the device was started.
    a_joined: bool,
    /// A controller's fan channels.
    slots: [FanSlot; 8],
    /// C, D, E: cooling was started since the device was opened or last started
    /// again (C's start reports; D's update interval and detection).
    fans_started: bool,
    /// C: the device's own detection runs since then, until its first status.
    detecting: Option<Instant>,
    /// Every duty Candela has set goes out again (after a detection).
    resend: bool,
    /// D, E: the fan types of the detection reply.
    fan_types: Option<[u8; 8]>,
    /// D: the lighting accessories found at open, which its zones are made of.
    accessories: Option<Vec<[u8; variant_de::SLOTS]>>,
    readings: Readings,
    /// BZ, BN: when the last status request went out.
    asked: Option<Instant>,
    /// The 2024 Plus: when the last `26 14` went out, until its `FF 01` came.
    live_ack: Option<Instant>,
    /// The 2024 Elite: when the last per-LED set began, and the lighting target whose
    /// turn is next.
    paced_at: Option<Instant>,
    paced_next: usize,
    /// The device was stopped: the next start sends the start messages again.
    stopped: bool,
    /// What the user should know about it.
    notes: Vec<String>,
    /// The key of its USB device, for [`frame_lock`].
    unit: String,
}

impl<I: HidIo> Nzxt<I> {
    /// A device with the report sizes of Windows where `windows`, of other systems
    /// otherwise (part 2, section 3).
    fn new(io: I, model: &'static Model, meta: Meta, windows: bool) -> Self {
        Nzxt {
            port: Port {
                io,
                gate: Gate::on(*model, windows),
                full: model.whole_reports(windows),
            },
            model,
            info: DeviceInfo {
                id: meta.id,
                name: format!("NZXT {}", model.name),
                vendor: "NZXT".into(),
                kind: if model.variant == Variant::A || model.variant.kraken_b() {
                    DeviceKind::Cooler
                } else {
                    DeviceKind::Controller
                },
                driver: DRIVER.into(),
                location: meta.location,
                serial: meta.serial,
                firmware: None,
                product: None,
            },
            lights: Lights::default(),
            zones: Vec::new(),
            shown: Vec::new(),
            on_stop: OnStop::Keep,
            stop_colour: Rgb::WHITE,
            may_stop: [false; 8],
            tables: [TableChannel::default(); 2],
            a_tables: false,
            a_joined: false,
            slots: [FanSlot::default(); 8],
            fans_started: false,
            detecting: None,
            resend: false,
            fan_types: None,
            accessories: None,
            readings: Readings::default(),
            asked: None,
            live_ack: None,
            paced_at: None,
            paced_next: 0,
            stopped: false,
            notes: Vec::new(),
            unit: meta.unit,
        }
    }

    /// The open sequence of section 7.1.
    fn hello(&mut self) -> DeviceResult<()> {
        match self.model.variant {
            Variant::A => {
                let deadline = Instant::now() + FIRST_STATUS_A;
                let status = self.await_report(
                    |r| variant_a::parse_status(r).is_some(),
                    deadline,
                    DRAIN_MAX,
                )?;
                if status.is_none() && self.model.cooling != Cooling::Off {
                    self.notes.push(
                        "It sent no status yet, so its firmware is unknown: Candela sets its pump \
                         and fans only once the status shows firmware 4 or later."
                            .into(),
                    );
                }
                if self.model.lighting == Lighting::LogoRing {
                    self.set_lights(layout::logo_ring());
                }
            }
            Variant::Bx | Variant::Bz | Variant::Bn => {
                for m in variant_b::start() {
                    self.port.message(&m)?;
                }
                self.read_firmware()?;
                match self.model.lighting {
                    Lighting::KrakenX => {
                        let lights = match self.read_accessories()? {
                            Some(acc) => layout::kraken_x(&acc),
                            None => no_reply_lights(),
                        };
                        self.set_lights(lights);
                    }
                    Lighting::Channels(n) => {
                        let lights = match self.read_accessories()? {
                            Some(acc) if self.model.variant == Variant::Bz => {
                                layout::connector(&acc)
                            }
                            Some(acc) => layout::channels(&acc, n),
                            None => no_reply_lights(),
                        };
                        self.set_lights(lights);
                    }
                    // Part 2, section 7.1 step 4: what is on each channel.
                    Lighting::Live(_) => {
                        let accessories = self.read_accessories()?;
                        self.set_lights(layout::plus_2024(accessories.as_deref()));
                        if self.model.pid == KRAKEN_2024_PLUS && self.total_leds() > 0 {
                            self.notes.push(UNTRIED_NOTE.into());
                        }
                    }
                    Lighting::Paced(_) => {
                        let accessories = self.read_accessories()?;
                        self.set_lights(layout::elite_2024(accessories.as_deref()));
                        if self.total_leds() > 0 {
                            self.notes.push(PACED_NOTE.into());
                        }
                    }
                    _ => {}
                }
                if self.model.variant == Variant::Bx {
                    // It sends its status by itself; the first one fills the readings.
                    let deadline = Instant::now() + FIRST_STATUS_BX;
                    self.await_report(variant_b::is_status, deadline, DRAIN_MAX)?;
                }
                if let Some(side) = self.model.screen {
                    let reply = self.ask(&variant_b::screen_request(), [0x31, 0x01], REPLY_WAIT)?;
                    let screen = reply
                        .as_deref()
                        .and_then(variant_b::parse_screen)
                        .filter(|s| s.width > 0 && s.height > 0);
                    let (w, h) = screen.map_or((side, side), |s| (s.width, s.height));
                    self.notes.push(format!(
                        "Its {w} × {h} screen is a device of its own, under Screens."
                    ));
                }
            }
            Variant::C => {
                if self.model.lighting == Lighting::Chain {
                    // Its lighting accessories are in the status, which only comes
                    // after the start reports and the device's detection.
                    self.start_c()?;
                    self.await_channels()?;
                    self.set_lights(layout::chain(self.readings.strand));
                }
            }
            Variant::D | Variant::E => {
                self.read_firmware()?;
                if let Lighting::Channels(n) = self.model.lighting {
                    self.accessories = self.read_accessories()?;
                    let lights = match &self.accessories {
                        Some(acc) if self.model.board => layout::board(acc, n),
                        Some(acc) => layout::channels(acc, n),
                        None => no_reply_lights(),
                    };
                    self.set_lights(lights);
                    if self.model.board && !self.lights.targets.is_empty() {
                        self.notes.push(BOARD_NOTE.into());
                    }
                }
            }
            // Part 2, section 7.1 step 5: firmware, accessories, then the start line,
            // as LC opens it. Its lighting stays as it is (question 30).
            Variant::H => {
                self.read_firmware()?;
                self.accessories = self.read_accessories()?;
                self.start_hub()?;
            }
        }
        if self.model.disputed && self.total_leds() > 0 {
            self.notes.push(DISPUTED_NOTE.into());
        }
        Ok(())
    }

    /// Takes a device's lighting: its zones, and the channels frames may go to.
    fn set_lights(&mut self, lights: Lights) {
        let channels = lights
            .targets
            .iter()
            .filter_map(|t| match t {
                Target::Channel(mask) => Some(mask.trailing_zeros() as u8 + 1),
                _ => None,
            })
            .max()
            .unwrap_or(0);
        self.port.gate.light_channels(channels);
        self.notes.extend(lights.notes.iter().cloned());
        self.zones = lights.infos();
        self.shown = vec![None; lights.targets.len()];
        self.lights = lights;
    }

    /// B, D, E: the firmware version (`10 01`, answered by `11 01`); H: `10 02`,
    /// answered by `11 02` (part 2, section 4.6).
    fn read_firmware(&mut self) -> DeviceResult<()> {
        let version = if self.model.variant == Variant::H {
            let reply = self.ask(&variant_h::firmware_request(), [0x11, 0x02], REPLY_WAIT)?;
            reply.as_deref().and_then(variant_h::parse_firmware)
        } else {
            let reply = self.ask(&variant_de::firmware_request(), [0x11, 0x01], REPLY_WAIT)?;
            reply.as_deref().and_then(variant_de::parse_firmware)
        };
        if let Some([a, b, c]) = version {
            self.info.firmware = Some(format!("{a}.{b}.{c}"));
        }
        Ok(())
    }

    /// The lighting accessories (`20 03`, answered by `21 03`), asked again a few
    /// times: the Smart Device V2 needs a moment to find them.
    fn read_accessories(&mut self) -> DeviceResult<Option<Vec<[u8; variant_de::SLOTS]>>> {
        for _ in 0..ACCESSORY_TRIES {
            let reply = self.ask(
                &variant_de::accessories_request(),
                [0x21, 0x03],
                ACCESSORY_WAIT,
            )?;
            if let Some(acc) = reply.as_deref().and_then(variant_de::parse_accessories) {
                return Ok(Some(acc));
            }
        }
        Ok(None)
    }

    /// Sends `msg` and waits for the reply that starts with `head`.
    fn ask(
        &mut self,
        msg: &[u8; variant_de::LEN],
        head: [u8; 2],
        wait: Duration,
    ) -> DeviceResult<Option<Vec<u8>>> {
        self.port.message(msg)?;
        self.await_report(
            |r| r.len() >= 2 && r[..2] == head,
            Instant::now() + wait,
            REPLY_TRIES,
        )
    }

    /// Reads reports until one is `wanted`, at most `tries` others and until
    /// `deadline`. Every report read, the wanted one too, goes into the readings.
    /// The reports that [pass](Self::passing) don't count as tries, at most
    /// [`PASSING_MAX`] of them.
    fn await_report(
        &mut self,
        wanted: impl Fn(&[u8]) -> bool,
        deadline: Instant,
        tries: usize,
    ) -> DeviceResult<Option<Vec<u8>>> {
        let (mut counted, mut passed) = (0, 0);
        while counted < tries && passed < PASSING_MAX {
            let left = deadline.saturating_duration_since(Instant::now());
            let Some(r) = self.port.read(left)? else {
                return Ok(None);
            };
            self.take(&r);
            if wanted(&r) {
                return Ok(Some(r));
            }
            if self.passing(&r) {
                passed += 1;
            } else {
                counted += 1;
            }
        }
        Ok(None)
    }

    /// A report that is skipped while waiting for a reply without counting as a
    /// try (part 2, section 3): the device's status, an acknowledgement or refusal
    /// (`FF xx`, never a status), or a reply to the screen's own driver, which
    /// reads and writes the same collection (`31`, `33`, `37` and `39`, part 2,
    /// section 4.1). Not on A and C, whose statuses are what they wait for.
    fn passing(&self, r: &[u8]) -> bool {
        let status = match self.model.variant {
            Variant::A | Variant::C => return false,
            Variant::D => r.first() == Some(&0x67),
            Variant::H => variant_h::is_status(r),
            _ => variant_b::is_status(r),
        };
        status || matches!(r.first(), Some(0xFF | 0x31 | 0x33 | 0x37 | 0x39))
    }

    /// Reads every report waiting into the readings.
    fn drain(&mut self) -> DeviceResult<()> {
        for _ in 0..DRAIN_MAX {
            match self.port.read(Duration::ZERO)? {
                Some(r) => self.take(&r),
                None => break,
            }
        }
        Ok(())
    }

    /// Notes what a report says, if it is a status (or the 2024 Plus's `FF 01` to a
    /// `26 14`).
    fn take(&mut self, r: &[u8]) {
        let now = Instant::now();
        let fans = usize::from(self.model.cooling.fans());
        if variant_live::acknowledges(r) {
            self.live_ack = None;
        }
        // D, E: the end of a fan detection, also one that answered after `detect` stopped
        // waiting for it (or another program's): it reset every duty (section 5).
        if matches!(self.model.variant, Variant::D | Variant::E)
            && let Some(types) = variant_de::parse_detection(r)
        {
            self.fan_types = Some(types);
            self.resend = true;
            return;
        }
        match self.model.variant {
            Variant::A => {
                let Some(s) = variant_a::parse_status(r) else {
                    return;
                };
                self.info.firmware = Some(variant_a::firmware_text(s.firmware));
                // The M22 sends no useful temperature or speeds.
                if self.model.cooling == Cooling::Off {
                    return;
                }
                if variant_a::takes_tables(s.firmware) && !self.a_tables {
                    self.a_tables = true;
                    self.port.gate.allow_tables();
                }
                self.readings.liquid = Some(s.liquid);
                self.readings.pump = Some((s.pump_rpm, None));
                self.readings.fan = Some((s.fan_rpm, None));
                self.readings.kraken_at = Some(now);
            }
            Variant::Bx | Variant::Bz | Variant::Bn => {
                let has_fan = self.model.cooling == (Cooling::Kraken { fan: true });
                let Some(s) = variant_b::parse_status(r, has_fan) else {
                    return;
                };
                match s.liquid {
                    // No temperature from it, and it isn't fresh data (section 5).
                    variant_b::Liquid::Fault => {
                        if !self.readings.fault {
                            tracing::warn!(
                                "{}: the cooler reports a liquid-sensor fault",
                                self.info.name
                            );
                        }
                        self.readings.fault = true;
                    }
                    variant_b::Liquid::Celsius(t) => {
                        self.readings.fault = false;
                        self.readings.liquid = Some(t);
                        self.readings.pump = Some((s.pump_rpm, Some(s.pump_duty)));
                        self.readings.fan = s.fan.map(|(rpm, duty)| (rpm, Some(duty)));
                        self.readings.kraken_at = Some(now);
                        // Whether the cooler runs the tables Candela sent (question 26).
                        self.tables[PUMP].heard(t, s.pump_duty, now);
                        if let Some((_, duty)) = s.fan {
                            self.tables[FAN].heard(t, duty, now);
                        }
                    }
                }
            }
            Variant::C => {
                let Some(s) = variant_c::parse_status(r) else {
                    return;
                };
                self.info.firmware = Some(variant_c::firmware_text(s.firmware));
                self.readings.strand = Some((s.strand, s.count));
                let n = usize::from(s.channel);
                if n < fans {
                    self.readings.channels[n] = ChannelReading {
                        at: Some(now),
                        rpm: s.rpm,
                        duty: None,
                        kind: s.mode as u8,
                        volts: Some(s.volts),
                        amps: Some(s.amps),
                        electric_at: Some(now),
                    };
                }
                // The first status after a start: the device's detection is over,
                // and the duties it may have dropped go out again.
                if self.detecting.take().is_some() {
                    self.resend = true;
                }
            }
            Variant::D => {
                // No status before detection, which resets the duties (section 5).
                if !self.fans_started {
                    return;
                }
                if let Some(s) = variant_de::parse_speeds(r) {
                    for n in 0..fans {
                        let c = &mut self.readings.channels[n];
                        c.at = Some(now);
                        c.rpm = s.rpm[n];
                        c.duty = Some(s.duty[n]);
                        c.kind = s.types[n];
                    }
                } else if let Some(e) = variant_de::parse_electrical(r) {
                    for n in 0..fans {
                        let c = &mut self.readings.channels[n];
                        c.volts = Some(f32::from(e.millivolts[n]) / 1000.0);
                        c.amps = Some(f32::from(e.milliamps[n]) / 1000.0);
                        c.electric_at = Some(now);
                    }
                }
            }
            Variant::E => {
                let Some(s) = variant_de::parse_case_status(r) else {
                    return;
                };
                for n in 0..fans.min(2) {
                    let c = &mut self.readings.channels[n];
                    c.at = Some(now);
                    c.rpm = s.rpm[n];
                    c.duty = Some(s.duty[n]);
                    c.kind = s.modes[n];
                }
                self.readings.pump_rpm = Some((s.pump_rpm, now));
            }
            Variant::H => {
                let Some(s) = variant_h::parse_status(r) else {
                    return;
                };
                for n in 0..fans.min(variant_h::FANS) {
                    let c = &mut self.readings.channels[n];
                    c.at = Some(now);
                    c.rpm = s.rpm[n];
                    c.duty = Some(s.duty[n]);
                    c.kind = s.modes[n];
                }
            }
        }
    }

    /// Brings the readings up to date: the reports waiting, and on the BZ and BN a
    /// status request, but only while Candela manages one of their channels.
    fn refresh(&mut self) -> DeviceResult<()> {
        self.drain()?;
        let managed = self.tables.iter().any(|t| t.want.is_some());
        if self.model.variant.asks_status()
            && managed
            && self.asked.is_none_or(|t| t.elapsed() >= STATUS_EVERY)
        {
            self.asked = Some(Instant::now());
            self.port.message(&variant_b::status_request())?;
            // Either sub-kind answers it (`75 01` or `75 02`).
            self.await_report(
                variant_b::is_status,
                Instant::now() + REPLY_WAIT,
                REPLY_TRIES,
            )?;
        }
        Ok(())
    }

    fn kraken_fresh(&self) -> bool {
        self.readings
            .kraken_at
            .is_some_and(|t| t.elapsed() < STALE_KRAKEN)
    }

    /// C: the start reports. The device then runs its own detection.
    fn start_c(&mut self) -> DeviceResult<()> {
        for r in variant_c::START {
            self.port.send(&r)?;
        }
        self.fans_started = true;
        self.detecting = Some(Instant::now());
        Ok(())
    }

    /// C: reads status reports until every fan channel has reported once (its
    /// firmware, control modes and lighting accessories), or the time the device's
    /// own detection may take is up (7.1).
    fn await_channels(&mut self) -> DeviceResult<()> {
        let deadline = Instant::now() + C_DETECTION;
        let fans = usize::from(self.model.cooling.fans());
        while Instant::now() < deadline
            && !self.readings.channels[..fans]
                .iter()
                .all(|c| c.at.is_some())
        {
            if self
                .await_report(
                    |r| variant_c::parse_status(r).is_some(),
                    deadline,
                    DRAIN_MAX,
                )?
                .is_none()
            {
                break;
            }
        }
        Ok(())
    }

    /// H: the start line (part 2, section 7.1 step 5), after which the hub sends
    /// its status. Never `60 03` or `66 01` (part 2, question 8).
    fn start_hub(&mut self) -> DeviceResult<()> {
        self.port.message(&variant_h::start())?;
        self.fans_started = true;
        Ok(())
    }

    /// D, E: the update interval and fan detection, then the fan types.
    fn detect(&mut self) -> DeviceResult<()> {
        self.port.message(&variant_de::interval(self.model.variant))?;
        let reply = self.ask(&variant_de::detection(), [0x61, 0x03], REPLY_WAIT)?;
        self.fan_types = reply.as_deref().and_then(variant_de::parse_detection);
        self.fans_started = true;
        // Detection reset every duty.
        self.resend = true;
        Ok(())
    }

    // ---- Krakens ----

    /// The lowest duty in a table of `slot`.
    fn table_low(&self, slot: usize) -> u8 {
        match (self.model.variant, slot) {
            (Variant::A, PUMP) => cooling::PUMP_FLOOR_A,
            (Variant::A, _) => cooling::FAN_MIN_A,
            (_, PUMP) => cooling::PUMP_FLOOR_B,
            _ if self.may_stop[KRAKEN_FAN] => 0,
            _ => cooling::FAN_LOWEST,
        }
    }

    /// The emergency service rescues a Kraken's channels with one set
    /// ([`rescue`]; `the_emergency_service_rescues_an_a_kraken_with_one_set`,
    /// `the_emergency_service_rescues_b_krakens_with_one_set`).
    fn pump_channel(&self) -> FanChannel {
        FanChannel::pump("pump", "Pump", f32::from(self.table_low(PUMP))).rescued_by_one_set()
    }

    fn kraken_fan_channel(&self) -> FanChannel {
        let ch = FanChannel::fan("fan", "Radiator fans", 1)
            .with_min_duty(f32::from(self.table_low(FAN)))
            .rescued_by_one_set();
        ch.with_stop(self.model.variant != Variant::A && self.may_stop[KRAKEN_FAN])
    }

    /// Sends `slot`'s table for `want`; `must` where it must go out (a hand-back), as
    /// full speed must. False where the screen's frame data kept it back longer than
    /// [`FRAME_WAIT`] ([`MUST_GO_WAIT`] where it must go) and it didn't go: the cooler
    /// keeps the table it had, and the pacer knows that.
    fn write_table(
        &mut self,
        slot: usize,
        want: Want,
        now: Instant,
        must: bool,
    ) -> DeviceResult<bool> {
        let pump = slot == PUMP;
        let low = self.table_low(slot);
        if self.model.variant == Variant::A {
            // Until the whole table went out nobody knows which one the cooler has.
            self.tables[slot].pacer.forget();
            let channel = if pump {
                variant_a::Channel::Pump
            } else {
                variant_a::Channel::Fan
            };
            for r in variant_a::table(channel, &cooling::table_a(want, pump, low)) {
                self.port.send(&r)?;
            }
        } else {
            let channel = if pump {
                variant_b::PUMP
            } else {
                variant_b::FAN
            };
            let duties = cooling::table_b(want, pump, low);
            let msg = variant_b::table(self.model.variant, channel, &duties);
            // Only a status that comes after the table says whether the cooler took
            // it: the reports queued before it are read first (question 27).
            self.drain()?;
            // Between the screen's frames where Candela streams it (question 28).
            let turn = if !frames::STREAMED.contains(&self.model.pid) {
                Turn::Free
            } else if must || want == Want::Flat(cooling::FULL) {
                Turn::MustGo
            } else {
                Turn::Table
            };
            let sent = self.between_frames(turn, |d| {
                d.tables[slot].pacer.forget();
                d.port.message(&msg)
            })?;
            let name = if pump { "pump" } else { "fan" };
            let t = &mut self.tables[slot];
            if sent.is_none() {
                t.missed = t.missed.saturating_add(1);
                if t.missed == 3 {
                    tracing::warn!(
                        "{}: its screen's frames kept the {name} duty table from going out three \
                         times in a row",
                        self.info.name
                    );
                } else {
                    tracing::debug!(
                        "{}: frame data on its way to the screen; the duty table goes later",
                        self.info.name
                    );
                }
                return Ok(false);
            }
            t.missed = 0;
            // Another table than the last starts the count of resends afresh.
            if t.sent.is_none_or(|last| last.duties != duties) {
                t.again = 0;
            }
            t.sent = Some(Sent::new(duties, Instant::now()));
        }
        self.tables[slot].owed = None;
        self.tables[slot].pacer.wrote(want, now);
        Ok(true)
    }

    /// Sends the tables that are due (see [`cooling::Pacer`]), and again a table the
    /// cooler's statuses say it doesn't run ([`TableChannel::disowned`], question 26).
    fn flush_tables(&mut self) -> DeviceResult<()> {
        let now = Instant::now();
        if self.model.variant == Variant::A && !self.a_joined {
            // Both channels together, once both have a mode (7.2).
            let (Some(pump), Some(fan)) = (self.tables[PUMP].want, self.tables[FAN].want) else {
                return Ok(());
            };
            self.write_table(PUMP, pump, now, false)?;
            self.write_table(FAN, fan, now, false)?;
            self.a_joined = true;
            return Ok(());
        }
        let mut kept = None;
        for slot in [PUMP, FAN] {
            // A table a wake owes goes out though the channel was let go (7.6).
            let Some(want) = self.tables[slot].want.or(self.tables[slot].owed) else {
                continue;
            };
            let name = if slot == PUMP { "pump" } else { "fan" };
            if self.tables[slot].pacer.due(want, now) {
                if !self.write_table(slot, want, now, false)? {
                    kept = Some(kept_out());
                }
            } else if self.tables[slot].disowned(now) {
                tracing::info!(
                    "{}: two statuses in a row show another {name} duty than Candela's table; \
                     it goes out again",
                    self.info.name
                );
                if self.write_table(slot, want, now, false)? {
                    self.tables[slot].redone();
                    if self.tables[slot].again == cooling::RESENDS_MAX {
                        tracing::warn!(
                            "{}: its status never showed Candela's {name} duty; Candela stops \
                             sending the table again",
                            self.info.name
                        );
                    }
                }
            }
        }
        kept.map_or(Ok(()), Err)
    }

    fn set_table(&mut self, channel: &str, set: FanSet) -> DeviceResult<()> {
        let unknown = || DeviceError::Unsupported(format!("no fan channel {channel}"));
        let (slot, ch) = match channel {
            "pump" => (PUMP, self.pump_channel()),
            "fan" if self.model.cooling == (Cooling::Kraken { fan: true }) => {
                (FAN, self.kraken_fan_channel())
            }
            _ => return Err(unknown()),
        };
        if self.model.variant == Variant::A && !self.a_tables {
            return Err(DeviceError::Unsupported(
                "its firmware takes no duty tables (4 or later needed)".into(),
            ));
        }
        match set {
            FanSet::Duty(d) => self.tables[slot].want = Some(Want::Flat(ch.clamp(d).round() as u8)),
            // No command brings the cooler's own table back: Candela's sloped one.
            FanSet::Hardware => self.tables[slot].want = Some(Want::Sloped),
            FanSet::Release => {
                // The exit setting may still wait for its turn: it goes out now.
                // The cooler keeps it, and its pacer remembers it.
                let waiting = self.tables[slot]
                    .want
                    .filter(|&w| self.tables[slot].pacer.has() != Some(w));
                let joined = self.model.variant != Variant::A || self.a_joined;
                if let Some(want) = waiting.filter(|_| joined)
                    && !self.write_table(slot, want, Instant::now(), true)?
                {
                    // It still waits: the cooler keeps what it had.
                    return Err(kept_out());
                }
                self.tables[slot].want = None;
                return Ok(());
            }
        }
        self.flush_tables()
    }

    // ---- Fan controllers ----

    /// Fan channel `n` (from 0) of a controller.
    fn controller_channel(&self, n: usize) -> FanChannel {
        let (id, name) = match (self.model.variant, n) {
            (Variant::E, 0) => ("fan1".to_string(), "GPU exhaust fan".to_string()),
            (Variant::E, 1) => ("fan2".to_string(), "Radiator fan".to_string()),
            _ => (format!("fan{}", n + 1), format!("Fan {}", n + 1)),
        };
        // A channel the device found empty shows as empty.
        let empty = match self.model.variant {
            Variant::D | Variant::E => self.fan_types.is_some_and(|t| t[n] == 0),
            _ => self.readings.channels[n].at.is_some() && self.readings.channels[n].kind == 0,
        };
        // The emergency service rescues it with one set ([`rescue`];
        // `the_emergency_service_rescues_c_controllers_with_one_set`,
        // `the_emergency_service_rescues_d_and_e_controllers_with_one_set`,
        // `the_emergency_service_rescues_hub_fans_with_one_set`).
        let ch = FanChannel::fan(id, name, u8::from(!empty))
            .without_hand_back()
            .rescued_by_one_set();
        if self.may_stop[n] {
            ch.with_min_duty(0.0).with_stop(true)
        } else {
            ch.with_min_duty(f32::from(cooling::FAN_LOWEST))
        }
    }

    fn set_duty(&mut self, channel: &str, set: FanSet) -> DeviceResult<()> {
        let fans = usize::from(self.model.cooling.fans());
        let n = channel
            .strip_prefix("fan")
            .and_then(|n| n.parse::<usize>().ok())
            .and_then(|n| n.checked_sub(1))
            .filter(|&n| n < fans)
            .ok_or_else(|| DeviceError::Unsupported(format!("no fan channel {channel}")))?;
        match set {
            FanSet::Duty(d) => {
                let duty = self.controller_channel(n).clamp(d).round() as u8;
                self.slots[n].want = Some(duty);
            }
            // Nothing takes a controller's channel over (7.5): the last duty stays.
            FanSet::Hardware => return Ok(()),
            FanSet::Release => {
                self.slots[n].want = None;
                return Ok(());
            }
        }
        self.flush_fans()
    }

    /// Sends the duties due: changed ones; every one Candela has set after a
    /// detection; the managed ones on every command while C's detection runs.
    fn flush_fans(&mut self) -> DeviceResult<()> {
        let fans = usize::from(self.model.cooling.fans());
        // C's detection is over by now, even if no status said so.
        if self.detection_over() {
            self.detecting = None;
            self.resend = true;
        }
        let managed = self.slots[..fans].iter().any(|s| s.want.is_some());
        if !managed && !self.resend {
            return Ok(());
        }
        if !self.fans_started {
            if !managed {
                return Ok(());
            }
            match self.model.variant {
                Variant::C => self.start_c()?,
                Variant::H => self.start_hub()?,
                _ => self.detect()?,
            }
        }
        let detecting = self.detecting.is_some();
        for n in 0..fans {
            let slot = self.slots[n];
            let duty = if detecting {
                slot.want
            } else if self.resend {
                slot.want.or(slot.sent)
            } else {
                slot.want.filter(|&w| slot.sent != Some(w))
            };
            let Some(duty) = duty else { continue };
            // D, E: a channel detection found empty can't be controlled.
            if self.model.variant != Variant::C && self.fan_types.is_some_and(|t| t[n] == 0) {
                continue;
            }
            // Within today's limits (the user may have changed whether it may stop).
            let duty = self.controller_channel(n).clamp(f32::from(duty)).round() as u8;
            let sent = if self.model.variant == Variant::C {
                self.port.send(&variant_c::duty(n as u8, duty))
            } else {
                self.port.message(&variant_de::duty(n, duty))
            };
            // One that failed may have arrived: nobody knows which duty the channel
            // has. A channel let go of keeps it, to get it again.
            self.slots[n].sent = (sent.is_ok() || slot.want.is_none()).then_some(duty);
            sent?;
        }
        if !detecting {
            self.resend = false;
        }
        Ok(())
    }

    /// C: the time the device's own detection may take is up.
    fn detection_over(&self) -> bool {
        self.detecting.is_some_and(|t| t.elapsed() >= C_DETECTION)
    }

    /// After a stop: the start messages again, then what the device had from
    /// Candela (7.6). Nothing where Candela had set nothing.
    fn wake(&mut self) -> DeviceResult<()> {
        // The tables the cooler had from Candela (or was owed), and whether it had
        // duties.
        let had = |t: &TableChannel| t.pacer.has().or(t.owed);
        let tables = [had(&self.tables[PUMP]), had(&self.tables[FAN])];
        let duties = self.slots.iter().any(|s| s.sent.is_some());
        for t in &mut self.tables {
            t.pacer.forget();
            t.sent = None;
        }
        self.fans_started = false;
        self.detecting = None;
        self.live_ack = None;
        let now = Instant::now();
        match self.model.variant {
            Variant::A => {
                // Both tables together, as at the first takeover.
                match tables {
                    [Some(pump), Some(fan)] if self.a_joined => {
                        self.write_table(PUMP, pump, now, false)?;
                        self.write_table(FAN, fan, now, false)?;
                    }
                    _ => self.a_joined = false,
                }
            }
            Variant::Bx | Variant::Bz | Variant::Bn => {
                for m in variant_b::start() {
                    self.port.message(&m)?;
                }
                for (slot, want) in [PUMP, FAN].into_iter().zip(tables) {
                    // One the screen's frames keep back stays owed: the next flush sends
                    // it, also on a channel Candela let go.
                    if let Some(want) = want
                        && !self.write_table(slot, want, now, false)?
                    {
                        self.tables[slot].owed = Some(want);
                    }
                }
            }
            Variant::C => {
                // The duties go out again once its detection is over.
                if self.model.lighting == Lighting::Chain || duties {
                    self.start_c()?;
                }
            }
            Variant::D | Variant::E => {
                // Detection resets every duty: they go out again straight after.
                if duties {
                    self.detect()?;
                    self.flush_fans()?;
                }
            }
            // The start line again, then every duty Candela had set (part 2, 7.6).
            Variant::H => {
                self.start_hub()?;
                if duties {
                    self.resend = true;
                    self.flush_fans()?;
                }
            }
        }
        Ok(())
    }

    /// Runs `send` while this driver holds its unit's frame lock, so that no frame
    /// data is on its way to the screen ([`frame_lock`]), waiting for the lock as
    /// `turn` says; `None` when the screen kept it longer and nothing went. A table
    /// asks the screen to let it go first ([`frames::table_waiting`]). The gate knows
    /// while the lock is held, and when the screen's last frame ended. Where Candela
    /// doesn't stream the screen (the emergency service), nobody holds it and nothing
    /// waits.
    fn between_frames<T>(
        &mut self,
        turn: Turn,
        send: impl FnOnce(&mut Self) -> DeviceResult<T>,
    ) -> DeviceResult<Option<T>> {
        let wait = match turn {
            Turn::Free => return send(self).map(Some),
            Turn::Set => Duration::ZERO,
            Turn::Colours | Turn::Table => FRAME_WAIT,
            Turn::MustGo => MUST_GO_WAIT,
        };
        let ask = matches!(turn, Turn::Table | Turn::MustGo);
        let lock = frames::frame_lock(&self.unit);
        let deadline = Instant::now() + wait;
        let held = loop {
            if ask {
                frames::table_waiting(&self.unit);
            }
            match lock.try_lock() {
                Ok(held) => break Some(held),
                Err(TryLockError::Poisoned(e)) => break Some(e.into_inner()),
                Err(TryLockError::WouldBlock) if Instant::now() < deadline => {
                    std::thread::sleep(LOCK_POLL);
                }
                Err(TryLockError::WouldBlock) => break None,
            }
        };
        let sent = match held {
            Some(_held) => {
                self.port.gate.between_frames(true);
                self.port.gate.last_frame(frames::last_frame_end(&self.unit));
                let sent = send(self);
                self.port.gate.between_frames(false);
                Some(sent)
            }
            None => None,
        };
        if ask {
            frames::table_done(&self.unit);
        }
        sent.transpose()
    }

    /// The 2024 Plus's channel: one `26 14`, between its screen's frames (part 2,
    /// section 7.3 step 5). Changed in the review of question 32: nothing waits for
    /// the `FF 01` to the last one, which would hold up the fan sets behind it; while
    /// the last is unanswered and younger than [`LIVE_ACK_WAIT`] this frame is
    /// dropped, and after that it goes out all the same. False when it didn't go out,
    /// also when the screen's frame data kept it waiting longer than [`FRAME_WAIT`]:
    /// the newest colours go out with a later frame.
    fn live_frame(&mut self, mask: u8, colors: &[Rgb]) -> DeviceResult<bool> {
        if let Some(at) = self.live_ack {
            // Its answer may be queued: whatever came goes into the readings, and the
            // answer clears it.
            self.drain()?;
            if self.live_ack.is_some() {
                if at.elapsed() < LIVE_ACK_WAIT {
                    return Ok(false);
                }
                tracing::debug!("{}: no answer to the last `26 14`", self.info.name);
                self.live_ack = None;
            }
        }
        let msg = variant_live::frame(mask, colors);
        if self.between_frames(Turn::Colours, |d| d.port.message(&msg))?.is_none() {
            tracing::debug!(
                "{}: frame data on its way to the screen; the colours go later",
                self.info.name
            );
            return Ok(false);
        }
        self.live_ack = Some(Instant::now());
        Ok(true)
    }

    /// The 2024 Elite: the earliest its next set may go out, [`gate::PACED_GAP`] after
    /// the last one began and [`gate::FRAME_QUIET`] after its screen's last frame
    /// ended (part 2, question 31); `None`: now.
    fn paced_due(&self) -> Option<Instant> {
        let after_set = self.paced_at.map(|t| t + gate::PACED_GAP);
        let after_frame = frames::last_frame_end(&self.unit).map(|t| t + gate::FRAME_QUIET);
        after_set.max(after_frame)
    }

    /// The 2024 Elite: the lighting target whose set goes out with this frame, if one
    /// may now ([`Nzxt::paced_due`]): the first whose colours aren't shown yet, in
    /// turn from the one after the last sent (part 2, question 31).
    fn paced_pick(&self, parts: &[(Target, Vec<Rgb>)]) -> Option<usize> {
        if self.paced_due().is_some_and(|t| Instant::now() < t) {
            return None;
        }
        let n = parts.len();
        (0..n).map(|k| (self.paced_next + k) % n).find(|&i| {
            let part = &parts[i].1;
            !part.is_empty() && self.shown.get(i).is_none_or(|s| s.as_deref() != Some(&part[..]))
        })
    }

    /// The 2024 Elite's channel: one set of per-LED messages, if the lock is free now
    /// and [`Nzxt::paced_due`] allows it. False when it didn't go out: it stays owed,
    /// for a later frame, and nothing waits for it.
    fn paced_set(&mut self, mask: u8, colors: &[Rgb]) -> DeviceResult<bool> {
        let set = variant_de::frame(mask, colors);
        let sent = self.between_frames(Turn::Set, |d| {
            // A frame may have ended since the pick.
            if d.paced_due().is_some_and(|t| Instant::now() < t) {
                return Ok(false);
            }
            for (k, m) in set.iter().enumerate() {
                d.port.message(m)?;
                if k == 0 {
                    // Once it went out: the next set waits from here.
                    d.paced_at = Some(Instant::now());
                }
            }
            Ok(true)
        })?;
        if sent != Some(true) {
            tracing::debug!(
                "{}: its screen's frame data keeps the colours back; they go later",
                self.info.name
            );
        }
        Ok(sent == Some(true))
    }

    /// The 2024 Elite: a lighting target whose colours in `colors` aren't shown yet.
    fn paced_owed(&self, colors: &[Rgb]) -> bool {
        self.lights.split(colors).iter().enumerate().any(|(i, (_, part))| {
            !part.is_empty() && self.shown.get(i).is_some_and(|s| s.as_deref() != Some(&part[..]))
        })
    }

    /// The fan channels that can stop, by index into [`Nzxt::may_stop`].
    fn stoppable(&self) -> Vec<(usize, FanChannel)> {
        match self.model.cooling {
            Cooling::Kraken { fan: true } if self.model.variant != Variant::A => {
                vec![(KRAKEN_FAN, self.kraken_fan_channel())]
            }
            Cooling::Fans(n) => (0..usize::from(n))
                .map(|i| (i, self.controller_channel(i)))
                .collect(),
            _ => Vec::new(),
        }
    }

    fn may_stop_key(id: &str) -> String {
        format!("{id}_may_stop")
    }
}

/// When a lighting reply never came: nothing to light.
fn no_reply_lights() -> Lights {
    Lights {
        notes: vec![
            "It didn't say what is plugged into its lighting channels, so Candela leaves its \
             lighting alone."
                .into(),
        ],
        ..Lights::default()
    }
}

impl<I: HidIo> Device for Nzxt<I> {
    fn facts(&self) -> candela_core::Facts {
        // A Kraken reads its liquid; a controller has none.
        let coolant = matches!(self.model.cooling, Cooling::Kraken { .. });
        candela_core::Facts { coolant, ..Default::default() }
    }

    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn zones(&self) -> &[ZoneInfo] {
        &self.zones
    }

    fn warning(&self) -> Option<String> {
        self.readings.fault.then(|| FAULT.to_string())
    }

    fn capabilities(&self) -> Capabilities {
        let fps = if self.model.lighting.live() {
            LIVE_FPS
        } else if self.model.lighting.paced() {
            PACED_FPS
        } else if self.info.kind == DeviceKind::Cooler {
            KRAKEN_FPS
        } else {
            CONTROLLER_FPS
        };
        let mut caps = Capabilities::live(fps);
        for note in &self.notes {
            caps = caps.with_note(note.clone());
        }
        if self.readings.fault {
            caps = caps.with_note(FAULT_NOTE);
        }
        if self.model.variant == Variant::A
            && self.a_tables
            && !self.a_joined
            && self.tables.iter().filter(|t| t.want.is_some()).count() == 1
        {
            caps = caps.with_note(
                "This cooler needs the same temperatures in its pump and fan tables, so Candela \
                 sets both together: choose a mode for both.",
            );
        }
        if self.model.variant.asks_status() {
            caps = caps.with_note(
                "Candela asks this cooler for its readings only while it controls its pump or \
                 fans.",
            );
        }
        if self.model.variant == Variant::C
            && self.model.lighting == Lighting::Off
            && !self.fans_started
        {
            caps = caps.with_note(
                "Candela starts this controller's reports, and with them its readings, only once \
                 fan control manages one of its fans: the start makes it detect its fans, which \
                 runs them at 40 % for a few seconds.",
            );
        }
        if self.model.variant == Variant::D && self.model.cooling.fans() > 0 && !self.fans_started {
            caps = caps.with_note(
                "Candela shows this controller's fan readings once fan control manages one of its \
                 fans: before that it doesn't run the controller's fan detection, which resets \
                 every fan's speed.",
            );
        }
        caps.with_note(OTHER_SOFTWARE_NOTE)
    }

    fn resend(&self) -> Resend {
        if self.model.lighting.paced() {
            PACED_RESEND
        } else {
            Resend::DEFAULT
        }
    }

    /// The LED count only says how many colours go out: nothing is written for it.
    fn lend_ports(&self) -> Result<usize, String> {
        Ok(usize::MAX)
    }

    fn set_zone_size(&mut self, zone: usize, led_count: usize) -> DeviceResult<()> {
        self.lights
            .resize(zone, led_count)
            .map_err(DeviceError::Unsupported)?;
        self.zones = self.lights.infos();
        self.forget_shown();
        Ok(())
    }

    fn start(&mut self) -> DeviceResult<()> {
        if std::mem::take(&mut self.stopped) {
            // It may have lost power or been reset since (7.6).
            self.wake()?;
        }
        self.forget_shown();
        Ok(())
    }

    fn write_frame(&mut self, colors: &[Rgb]) -> DeviceResult<()> {
        let total = self.total_leds();
        if colors.len() != total {
            return Err(DeviceError::Protocol(format!(
                "expected {total} colours, got {}",
                colors.len()
            )));
        }
        let parts: Vec<(Target, Vec<Rgb>)> = self
            .lights
            .split(colors)
            .into_iter()
            .map(|(t, c)| (t, c.to_vec()))
            .collect();
        // The 2024 Elite: one channel's set with this frame at most.
        let paced = self.model.lighting.paced();
        let pick = if paced { self.paced_pick(&parts) } else { None };
        for (i, (target, part)) in parts.into_iter().enumerate() {
            if part.is_empty()
                || self
                    .shown
                    .get(i)
                    .is_some_and(|s| s.as_deref() == Some(&part[..]))
            {
                continue;
            }
            match target {
                Target::LogoRing => {
                    let mut ring = [Rgb::BLACK; variant_a::RING];
                    for (dst, src) in ring.iter_mut().zip(part.iter().skip(1)) {
                        *dst = *src;
                    }
                    self.port.send(&variant_a::frame(part[0], &ring))?;
                }
                Target::Chain => {
                    for half in variant_c::frame(&part) {
                        self.port.send(&half)?;
                    }
                }
                Target::Channel(mask) if self.model.lighting.live() => {
                    if !self.live_frame(mask, &part)? {
                        continue;
                    }
                }
                Target::Channel(mask) if paced => {
                    if pick != Some(i) || !self.paced_set(mask, &part)? {
                        continue;
                    }
                    self.paced_next = (i + 1) % self.lights.targets.len();
                }
                Target::Channel(mask) => {
                    for m in variant_de::frame(mask, &part) {
                        self.port.message(&m)?;
                    }
                }
            }
            if let Some(s) = self.shown.get_mut(i) {
                *s = Some(part);
            }
        }
        Ok(())
    }

    fn forget_shown(&mut self) {
        for s in &mut self.shown {
            *s = None;
        }
    }

    fn options(&self) -> Vec<DeviceOption> {
        let mut out = Vec::new();
        // A board whose ports are all still 0 LEDs gets nothing at a stop (`stop`).
        if !self.zones.is_empty() && (!self.model.board || self.total_leds() > 0) {
            let labels: Vec<&str> = OnStop::CHOICES.iter().map(|c| c.0).collect();
            out.push(DeviceOption::choice(
                OPTION_ON_STOP,
                "When Candela stops",
                "What the LEDs show when Candela stops or pauses. No command brings the device's \
                 own lighting back: it returns only after the power was cut.",
                &labels,
                self.on_stop.label(),
                OnStop::Keep.label(),
            ));
            out.push(DeviceOption::color(
                OPTION_STOP_COLOUR,
                "Colour when Candela stops",
                "The colour for \"One colour\".",
                self.stop_colour,
                Rgb::WHITE,
            ));
        }
        // A Kraken's table starts its fans again when the liquid gets hot; a
        // controller holds 0 % until Candela sends another duty (7.5).
        let help = if self.model.cooling.fans() > 0 {
            "Lets fan control send 0 %, which stops these fans. If Candela crashes then, the \
             emergency service sets them to full speed; where it can't, they stay stopped until \
             Candela runs again. Off: they never run below 20 %."
        } else {
            "Lets fan control send 0 %, which stops these fans. Off: they never run below 20 %."
        };
        for (i, ch) in self.stoppable() {
            out.push(DeviceOption::boolean(
                Self::may_stop_key(&ch.id),
                format!("{}: may stop", ch.name),
                help,
                self.may_stop[i],
                false,
            ));
        }
        out
    }

    fn set_option(&mut self, key: &str, value: &serde_json::Value) -> DeviceResult<()> {
        let option = self
            .options()
            .into_iter()
            .find(|o| o.key == key)
            .ok_or_else(|| DeviceError::Unsupported(format!("no option {key}")))?;
        let value = option.check(value)?;
        match key {
            OPTION_ON_STOP => {
                self.on_stop = value
                    .as_str()
                    .and_then(OnStop::from_label)
                    .unwrap_or(OnStop::Keep);
            }
            OPTION_STOP_COLOUR => {
                if let Some(c) = value.as_str().and_then(Rgb::from_hex) {
                    self.stop_colour = c;
                }
            }
            _ => {
                let may = value.as_bool().unwrap_or(false);
                if let Some((i, _)) = self
                    .stoppable()
                    .into_iter()
                    .find(|(_, ch)| Self::may_stop_key(&ch.id) == key)
                {
                    self.may_stop[i] = may;
                    self.port.gate.let_stop(i, may);
                }
            }
        }
        Ok(())
    }

    fn fan_channels(&self) -> Vec<FanChannel> {
        match self.model.cooling {
            Cooling::Off => Vec::new(),
            Cooling::Kraken { .. } if self.model.variant == Variant::A && !self.a_tables => {
                Vec::new()
            }
            Cooling::Kraken { fan } => {
                let mut out = vec![self.pump_channel()];
                if fan {
                    out.push(self.kraken_fan_channel());
                }
                out
            }
            Cooling::Fans(n) => (0..usize::from(n))
                .map(|i| self.controller_channel(i))
                .collect(),
        }
    }

    fn set_fan(&mut self, channel: &str, set: FanSet) -> DeviceResult<()> {
        match self.model.cooling {
            Cooling::Kraken { .. } => self.set_table(channel, set),
            Cooling::Fans(_) => self.set_duty(channel, set),
            Cooling::Off => Err(DeviceError::Unsupported(format!(
                "no fan channel {channel}"
            ))),
        }
    }

    /// Each variant's start, then full speed or a Kraken channel's hand-back
    /// ([`rescue`]).
    fn rescue_fans(&mut self, sets: &[(String, FanSet)]) -> Vec<(String, DeviceResult<()>)> {
        self.rescue(sets)
    }

    fn fan_readings(&mut self) -> Vec<FanReading> {
        // A failed read shows as missing readings.
        let _ = self.refresh();
        if self.resend || self.detection_over() {
            let _ = self.flush_fans();
        }
        // A table a wake owes, though no channel is set any more (7.6).
        if self.tables.iter().any(|t| t.owed.is_some()) {
            let _ = self.flush_tables();
        }
        let fresh_kraken = self.kraken_fresh();
        self.fan_channels()
            .into_iter()
            .map(|ch| match ch.id.as_str() {
                "pump" | "fan" => {
                    let slot = if ch.id == "pump" { PUMP } else { FAN };
                    let seen = if slot == PUMP {
                        self.readings.pump
                    } else {
                        self.readings.fan
                    };
                    let rpm = seen.filter(|_| fresh_kraken).map(|(rpm, _)| u32::from(rpm));
                    // The cooler's own report, else what the flat table Candela sent
                    // gives at the liquid's temperature.
                    let liquid = self.readings.liquid.filter(|_| fresh_kraken);
                    let duty = seen.and_then(|(_, d)| d).filter(|_| fresh_kraken).or(
                        match self.tables[slot].pacer.has() {
                            Some(Want::Flat(d)) => {
                                let last = match self.model.variant {
                                    Variant::A => cooling::LAST_A,
                                    _ => cooling::LAST_B,
                                };
                                Some(liquid.map_or(d, |t| cooling::flat_at(d, t as u8, last)))
                            }
                            _ => None,
                        },
                    );
                    FanReading::new(ch.id, rpm, duty.map(f32::from))
                }
                _ => {
                    let n = ch.id[3..].parse::<usize>().unwrap_or(1) - 1;
                    let c = self.readings.channels[n];
                    let fresh = c.at.is_some_and(|t| t.elapsed() < STALE_CONTROLLER);
                    let duty = if self.model.variant == Variant::C {
                        // C's duty can't be read back: what Candela sent.
                        self.slots[n].sent
                    } else {
                        c.duty.filter(|_| fresh)
                    };
                    FanReading::new(
                        ch.id,
                        fresh.then_some(u32::from(c.rpm)),
                        duty.map(f32::from),
                    )
                }
            })
            .collect()
    }

    fn sensor_readings(&mut self) -> Vec<SensorReading> {
        let _ = self.refresh();
        let id = &self.info.id;
        let hardware = &self.info.name;
        let mut out = Vec::new();
        if matches!(self.model.cooling, Cooling::Kraken { .. })
            && self.kraken_fresh()
            && !self.readings.fault
            && let Some(t) = self.readings.liquid
        {
            out.push(SensorReading::new(
                format!("{id}/liquid"),
                hardware.clone(),
                SensorKind::Temperature,
                "Liquid temperature",
                f64::from(t),
            ));
        }
        if let Some((rpm, at)) = self.readings.pump_rpm
            && at.elapsed() < STALE_CONTROLLER
        {
            out.push(SensorReading::new(
                format!("{id}/pump"),
                hardware.clone(),
                SensorKind::Fan,
                "Pump",
                f64::from(rpm),
            ));
        }
        let fans = usize::from(self.model.cooling.fans());
        for (n, c) in self.readings.channels.iter().take(fans).enumerate() {
            if !c
                .electric_at
                .is_some_and(|t| t.elapsed() < STALE_CONTROLLER)
            {
                continue;
            }
            if let Some(v) = c.volts {
                out.push(SensorReading::new(
                    format!("{id}/fan{}_voltage", n + 1),
                    hardware.clone(),
                    SensorKind::Voltage,
                    format!("Fan {} voltage", n + 1),
                    f64::from(v),
                ));
            }
            if let Some(a) = c.amps {
                out.push(SensorReading::new(
                    format!("{id}/fan{}_current", n + 1),
                    hardware.clone(),
                    SensorKind::Current,
                    format!("Fan {} current", n + 1),
                    f64::from(a),
                ));
            }
        }
        out
    }

    fn detection(&self) -> candela_core::Detection {
        attached::detection(self.model)
    }

    fn detect_attached(&mut self) -> DeviceResult<candela_core::Attached> {
        self.attached()
    }

    fn sleep_lighting(&self) -> SleepLighting {
        if self.total_leds() > 0 {
            SleepLighting::off_and_dim()
        } else {
            SleepLighting::none("Candela doesn't light this device.")
        }
    }

    fn stop(&mut self) -> DeviceResult<()> {
        // The fans have their exit settings from the service by now; no start or
        // detection message goes out at a stop (7.5).
        self.stopped = true;
        let n = self.total_leds();
        if n == 0 {
            return Ok(());
        }
        let colour = match self.on_stop {
            OnStop::Keep => return Ok(()),
            OnStop::Off => Rgb::BLACK,
            OnStop::Colour => self.stop_colour,
        };
        self.forget_shown();
        let frame = vec![colour; n];
        if self.model.lighting.paced() {
            // The 2024 Elite: one channel's set a second, each in turn, between its
            // screen's frames and half a second after them (part 2, question 31); what
            // can't go out within STOP_SETS is dropped.
            let deadline = Instant::now() + STOP_SETS;
            loop {
                self.write_frame(&frame)?;
                if !self.paced_owed(&frame) {
                    return Ok(());
                }
                let now = Instant::now();
                if now >= deadline {
                    tracing::debug!(
                        "{}: its screen's frame data kept some channels from their stop colours",
                        self.info.name
                    );
                    return Ok(());
                }
                let next = self.paced_due().unwrap_or(now).max(now + LOCK_POLL);
                std::thread::sleep(next.min(deadline).saturating_duration_since(now));
            }
        }
        if let Some(at) = self.live_ack {
            // The 2024 Plus: a frame drops its colours while the last `26 14` is
            // unanswered, but the stop's must go out, so here its answer is waited for,
            // at most LIVE_ACK_WAIT after it went (part 2, question 32).
            self.await_report(variant_live::acknowledges, at + LIVE_ACK_WAIT, DRAIN_MAX)?;
            if self.live_ack.take().is_some() {
                tracing::debug!("{}: no answer to the last `26 14`", self.info.name);
            }
        }
        self.write_frame(&frame)
    }
}

/// Opens a device found on an enumerated interface, after the checks of
/// [`models::admit`], and reads what it is (section 7.1).
pub(crate) fn connect<I: HidIo>(
    io: I,
    model: &'static Model,
    meta: Meta,
) -> Result<Nzxt<I>, String> {
    connect_on(io, model, meta, cfg!(windows))
}

/// [`connect`] with the report sizes of Windows where `windows`, of other systems
/// otherwise (part 2, section 3).
pub(crate) fn connect_on<I: HidIo>(
    io: I,
    model: &'static Model,
    meta: Meta,
    windows: bool,
) -> Result<Nzxt<I>, String> {
    let mut device = Nzxt::new(io, model, meta, windows);
    device
        .hello()
        .map_err(|e| format!("NZXT {}: {e}", model.name))?;
    Ok(device)
}

/// Opens one matched interface.
pub fn open(api: &HidApi, info: &hidapi::DeviceInfo, entry: &'static SupportedDevice) -> Opened {
    let found = Found {
        vid: info.vendor_id(),
        pid: info.product_id(),
        usage_page: info.usage_page(),
        usage: info.usage(),
    };
    let model = match models::admit(&found, entry) {
        Ok(m) => m,
        Err(e) => return (Err(e), Vec::new()),
    };
    let io = match hid_util::open_device(api, info) {
        Ok(io) => io,
        Err(e) => return (Err(e), Vec::new()),
    };
    let meta = Meta {
        id: hid_util::device_id(DRIVER, info),
        location: info.path().to_string_lossy().into_owned(),
        serial: info
            .serial_number()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from),
        unit: hid_util::physical_key(info),
    };
    match connect(io, model, meta) {
        Ok(device) => {
            let notes = device.notes.clone();
            // Parts on the LED channels and accessories whose LED count the user
            // sets: the shared channel setup, each count set by `set_zone_size`
            // with the channel's limit (nothing else is sent).
            (Ok(WithParts::wrap(Box::new(device), Ports::resizable())), notes)
        }
        Err(e) => (Err(e), Vec::new()),
    }
}
