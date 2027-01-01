//! Device discovery and the per-device worker threads.
//!
//! Every device runs on its own thread with a one-slot mailbox: the render thread
//! drops the newest frame in, and the worker sends it when the device's frame-rate
//! limit allows. Old frames are overwritten, never queued, so a slow device can't
//! build up lag or slow down the others.
//!
//! A worker can be paused while an auto-profile rule's game runs: it releases the
//! device to its hardware mode (`Device::stop`), then drops frames and does no I/O
//! at all until it is resumed (`Device::start`).
//!
//! A device's lighting can also be held still while a game runs (`devices/hold.rs`,
//! for SMBus lighting): its worker keeps the device but gets no frames, so it keeps
//! its last colours.
//!
//! A device can be handed back (`devices/handback.rs`, `crate::handback`): it is
//! stopped as a turned-off one is, closed, and left alone by every scan until it is
//! taken back, so its own lighting or its maker's app can take over.
//!
//! Fan channels are set through the same mailbox (`DeviceManager::fan_tick`, about
//! once a second from the fan controller). Each request also carries the managed
//! channels' exit settings; the worker applies them itself, then releases the
//! channels, whenever it lets go of the device: when it is paused, and when it stops
//! (service shutdown, rescan, disabled, failed). So the fans are never left at a
//! duty that nothing updates any more.
//!
//! Workers keep their devices going (see `devices/worker.rs`): errors are logged
//! (rate-limited), a device that fails or whose driver panics is started again after
//! a growing pause, and one that was unplugged ends its worker and is opened afresh
//! when it is back ([`DeviceManager::reconnect_due`], driven by the presence check in
//! `hotplug.rs`). Each device's [`Health`] (connected, reconnecting, failed), its
//! last error and how often it was reconnected show in `/api/devices`.
//!
//! Rescans are incremental ([`DeviceManager::scan`]): devices that run and haven't
//! changed keep running; only devices that were added, removed, turned off or on,
//! or changed (their device rule, the components they use, the SMBus settings) are
//! stopped or opened. Stopping waits a bounded time for each worker. Looking for
//! the SMBus devices that don't run leaves the buses of those that do alone, so
//! turning one device off or on never restarts another (but the memory sticks on
//! the memory SMBus, which one look finds together).

pub mod for_now;
mod handback;
mod hold;
pub mod ram_retry;
mod scan;
mod sleep;
pub mod sound;
pub mod still_record;
pub(crate) mod twin;
mod unopened;
mod worker;

use unopened::{Known, Try};

pub use for_now::ForNow;
pub use worker::Timing;
pub(crate) use worker::handle_dead;

use crate::config::{BoardShape, Config, DeviceSettings, Overrides};
use crate::keyboards::stored;
use crate::makers::InUse;
use candela_core::device::Battery;
use candela_core::heard::HearsKeys;
use candela_drivers::controllers::Controller;
use candela_lcd::drivers::elgato_stream_deck::{self, keys::DeckKeys};
use candela_core::products::Drawing;
use candela_core::products::component::ComponentSet;
use candela_core::virtual_device::VirtualDevice;
use candela_core::{
    Capabilities, Device, DeviceError, DeviceInfo, DeviceOption, DeviceResult, FanChannel, FanReading, FanSet,
    LightCycle, OPTION_GROUP_AUDIO, OwnEffect, OwnPlay, Playback, Rgb, SensorReading, Setup, ZoneInfo,
};
use candela_drivers::RuleMatch;
use candela_drivers::rules::DeviceRule;
use serde::Serialize;
use serde_json::Value;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// How long a request waits for a device's thread to answer.
const REPLY_TIMEOUT: Duration = Duration::from_secs(5);
/// The same for a keyboard's keys: putting a whole map back writes some hundred of them,
/// one after the other, and now and then the keyboard tidies its memory in between.
const KEYS_TIMEOUT: Duration = Duration::from_secs(60);
/// A device that went away is looked for again after this, and the pause doubles
/// with every attempt that doesn't bring it back, up to [`RETRY_MAX`].
const RETRY_MIN: Duration = Duration::from_secs(1);
const RETRY_MAX: Duration = Duration::from_secs(30);
/// After a sleep, the devices Candela had given up get their one more try this far
/// apart, the first this long after the wake, so they don't all come at once.
const WAKE_TRY_EVERY: Duration = Duration::from_secs(2);
/// How often an OpenRGB server of the settings that hasn't answered is asked
/// again, and how long such an ask waits for it.
const OPENRGB_AGAIN: Duration = Duration::from_secs(30);
const OPENRGB_AGAIN_LIMIT: Duration = Duration::from_millis(500);
/// The presence check counts a running device unplugged when its interface is
/// missing from this many device lists in a row (one may be taken mid-change).
const VANISHED_AFTER: u32 = 2;

/// Lifecycle of a worker.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkerState {
    #[default]
    Starting,
    Running,
    /// Released to its hardware mode by an auto-profile rule; no I/O.
    Paused,
    Error,
    Stopped,
    /// Its worker still lets go of it (`devices/handback.rs`): handed back, it
    /// closes as soon as the worker ends; taken back meanwhile, it is opened again
    /// after that.
    Stopping,
}

/// Whether Candela has a device, for the website.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Health {
    /// Its worker runs it (or has it paused for a game).
    #[default]
    Connected,
    /// It failed or went away: Candela starts or opens it again, after a pause
    /// that grows with every attempt (`retry_in_s`), or when it is plugged in again.
    Reconnecting,
    /// Candela gave up on it (its driver kept crashing, or it failed again each
    /// time it was opened afresh): looking for devices again (or turning it off
    /// and on) tries once more.
    Failed,
    /// It stopped taking commands while still plugged in, and only resetting it
    /// helps ([`DeviceError::NotAnswering`]; its error says what to do): Candela
    /// closed it and opens it again only now and then (`retry_in_s`: 30 s, then
    /// minutes), or as soon as it is back after being unplugged.
    NotAnswering,
    /// Turned off, or the service is stopping.
    Off,
}

impl Health {
    /// Whether Candela opens it again by itself when its pause is over (see
    /// [`DeviceManager::reconnect_due`]).
    pub fn reopens(self) -> bool {
        matches!(self, Health::Reconnecting | Health::NotAnswering)
    }
}

/// Live status of one device, shown in the UI.
#[derive(Clone, Debug, Default, Serialize)]
pub struct WorkerStatus {
    pub state: WorkerState,
    pub error: Option<String>,
    /// Frames written since start.
    pub frames: u64,
    /// Frames written per second, measured over the last second. For a device that
    /// plays loops (`playback`): the rate its LEDs really change at, the loop's
    /// frames a second or the live uploads that went out (see [`Playback::fps`]).
    pub fps: f32,
    /// For a device that plays loops: the frames a second handed to its driver,
    /// which plays them as a loop or sends what its link allows of them. Left out
    /// for other devices (there `fps` is that).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fed_fps: Option<f32>,
    /// Lowest, average and highest of the per-second rates since the device
    /// started, counting only seconds in which the lighting changed (frames were
    /// sent, at most a tenth of them skipped as unchanged): what the device and
    /// its connection manage, not how busy the scene is. `None` until measured.
    pub fps_min: Option<f32>,
    pub fps_avg: Option<f32>,
    pub fps_max: Option<f32>,
    /// Average time one frame took to send over the last second, and the longest
    /// since start, in milliseconds.
    pub write_ms: Option<f32>,
    pub write_ms_max: Option<f32>,
    /// Frames per second that weren't sent because nothing changed.
    pub unchanged: f32,
    /// Still frames written again since start, in case the device missed one (see
    /// [`Device::resend`]). Not counted in `frames` and `fps`.
    pub resends: u64,
    pub health: Health,
    /// The last error, kept after the device recovered (`error` is the current one).
    pub last_error: Option<String>,
    /// How often the device was started or opened again after a failure.
    pub reconnects: u32,
    /// Panics caught in its driver.
    pub panics: u32,
    /// While reconnecting: seconds until the next attempt (`null` while it waits to
    /// be plugged in again).
    pub retry_in_s: Option<f32>,
    /// For devices that play uploaded loops (wireless fans): whether the lighting
    /// plays as a loop on the device now, or goes out live and why (see
    /// [`Device::playback`]). Left out for other devices. While it is set, the
    /// per-second minimum, average and maximum are left out: they would measure
    /// the frames handed over, not what the device shows.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub playback: Option<Playback>,
    /// What the driver says the user should know now ([`candela_core::Device::warning`]),
    /// while the device runs. Left out when there is nothing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
    /// How much it weighs ([`candela_core::Device::warning_weight`]): `danger` and
    /// `pump_fault` raise an alert. Left out for a hint, or without a warning.
    #[serde(skip_serializing_if = "candela_core::Weight::is_hint")]
    pub warning_weight: candela_core::Weight,
    /// The program its driver steps aside for now, which may set its fans
    /// ([`candela_core::Device::fans_left_to`]), while the device runs: fan control
    /// leaves the fans to it.
    #[serde(skip)]
    pub fans_left_to: Option<String>,
    /// The effect of its own it was last told to play, by id, until it got a frame or
    /// was started again (see [`DeviceSnapshot::plays`]).
    #[serde(skip)]
    playing: Option<String>,
    /// A port's LEDs are being counted ([`DeviceManager::count_leds`]).
    #[serde(skip)]
    pub counting: Option<Counting>,
    #[serde(skip)]
    retry_at: Option<Instant>,
    /// Counts the device's starts (after sleep, a pause, an error): one started
    /// again has forgotten the loop it played.
    #[serde(skip)]
    pub(crate) starts: u64,
    /// Handles in a row that ended before they ran well (see the worker's
    /// `MAX_CYCLES`), handed on to the device's next handle.
    #[serde(skip)]
    cycles: u32,
    /// Times in a row it was found not answering ([`Health::NotAnswering`]), handed
    /// on to the device's next handle: the pause before the next try grows with it.
    #[serde(skip)]
    stuck: u32,
    /// The channels of the last fan request got their exit settings when the worker let
    /// go of them, and a device given back only as a whole (`taken`) was stopped since.
    /// Otherwise fan control still owes it to them, if it managed any.
    #[serde(skip)]
    pub fans_left: bool,
    /// The device is given back only as a whole, by its `stop`
    /// (`candela_drivers::opening_takes`: Corsair's hubs), and may still be Candela's: its
    /// opening or a start took it, and no stop went through since. The records of its
    /// channels stay meanwhile (`fans::tick`).
    #[serde(skip)]
    pub taken: bool,
    /// They didn't, and no fan request has come since: handed on to the device's next
    /// handle, so that it isn't given up with its fans at Candela's last speeds.
    #[serde(skip)]
    fans_owed: bool,
    /// Its USB connection is being reset (`usb_reset.rs`): nothing opens it meanwhile.
    #[serde(skip)]
    resetting: bool,
    /// Given up, it gets one more try after a sleep ([`DeviceManager::wake_all`]);
    /// it is given up again if that doesn't open it.
    #[serde(skip)]
    pub(crate) woke_try: bool,
    /// What changed on the device by itself, until the manager takes it
    /// ([`Managed::take_live`]).
    #[serde(skip)]
    live: Option<Live>,
}

/// What a driver may change without being told: the battery level that came in, a
/// setting changed on the device itself, a note. The worker looks about once a
/// second.
#[derive(Clone, Debug, PartialEq)]
struct Live {
    caps: Capabilities,
    options: Vec<DeviceOption>,
    battery: Option<Battery>,
}

impl Live {
    fn of(device: &dyn Device) -> Self {
        Self {
            caps: device.capabilities(),
            options: device.options(),
            battery: device.battery(),
        }
    }
}

fn lock_boards(m: &Mutex<HashMap<String, BoardShape>>) -> std::sync::MutexGuard<'_, HashMap<String, BoardShape>> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// A device's zones and drawing as they are served: a motherboard Candela doesn't
/// know by name is drawn in its shape (see [`board_drawing`]), and what hangs on its
/// headers sits below the board as drawn.
fn dressed(info: &DeviceInfo, mut zones: Vec<ZoneInfo>, drawing: Option<&Arc<Drawing>>, shape: Option<&BoardShape>) -> (Vec<ZoneInfo>, Option<Arc<Drawing>>) {
    match board_drawing(info, &zones, drawing, shape) {
        Some(d) => {
            candela_core::products::asus::board::place_hanging(&mut zones, &d);
            (zones, Some(d))
        }
        None => (zones, drawing.cloned()),
    }
}

/// The drawing of a motherboard Candela doesn't know by name (no drawing, or a
/// generic one), made in `shape` (an ATX board without extras when the user
/// hasn't described it): its form factor, screen, lit parts and slots, with every
/// LED where the engine places it. `None` for every other device, which keeps its
/// own drawing.
fn board_drawing(info: &DeviceInfo, zones: &[ZoneInfo], drawing: Option<&Arc<Drawing>>, shape: Option<&BoardShape>) -> Option<Arc<Drawing>> {
    use candela_core::products::asus::board;
    if info.kind != candela_core::DeviceKind::Motherboard {
        return None;
    }
    let shape = shape.copied().unwrap_or_default();
    match drawing {
        Some(d) if board::is_unknown_board(d) => Some(Arc::new(board::dress(d, &shape))),
        Some(_) => None,
        None => Some(Arc::new(board::dress(&candela_core::products::generic::drawing(info.kind, zones), &shape))),
    }
}

/// A device's zones and drawing: its own, or for a fan hub Candela has no drawing
/// of, its fans in rows with the zones placed in them, so effects reach each fan
/// where the drawing shows it (see [`candela_core::products::generic::fan_rows`]);
/// a motherboard without a drawing gets a generic one, its headers below the board.
fn shape_drawing(device: &dyn Device) -> (Vec<ZoneInfo>, Option<Arc<Drawing>>) {
    let zones = device.zones();
    match device.drawing() {
        Some(d) => (zones.to_vec(), Some(Arc::new(d))),
        None if device.info().kind == candela_core::DeviceKind::Motherboard => {
            let placed = candela_core::products::generic::board_zones(zones);
            let d = candela_core::products::generic::drawing(device.info().kind, &placed);
            (placed, Some(Arc::new(d)))
        }
        None => match candela_core::products::generic::fan_rows(device.info().kind, zones) {
            Some((placed, d)) => (placed, Some(Arc::new(d))),
            None => (zones.to_vec(), None),
        },
    }
}

/// A device's zones, options, drawing and setup, read back after a change.
struct DeviceShape {
    zones: Vec<ZoneInfo>,
    /// The frame rate and notes may follow the zones and options too.
    caps: Capabilities,
    options: Vec<DeviceOption>,
    drawing: Option<Arc<Drawing>>,
    setup: Option<Setup>,
    /// Fan channels may follow options too (fans per hub port, an AIO's version).
    fan_channels: Vec<FanChannel>,
    /// Read again with the options (`refresh`).
    battery: Option<Battery>,
    /// Follows the zones on some lights (a Govee light's segments).
    sleep: candela_core::SleepLighting,
    /// May follow the options, or what is read from the device.
    own_effects: Vec<OwnEffect>,
    /// Whether the LEDs of its ports can be counted; the options may change it.
    count: Vec<candela_core::CountPort>,
}

impl DeviceShape {
    fn of(device: &dyn Device) -> Self {
        let (zones, drawing) = shape_drawing(device);
        Self {
            zones,
            caps: device.capabilities(),
            options: device.options(),
            drawing,
            setup: device.setup(),
            fan_channels: device.fan_channels(),
            battery: device.battery(),
            sleep: device.sleep_lighting(),
            own_effects: device.own_effects(),
            count: device.count_ports(),
        }
    }
}

/// The port whose LEDs are being counted.
#[derive(Clone, Copy, Debug)]
pub struct Counting {
    /// The channel of the shared channel setup, from 0.
    pub port: usize,
    /// How many of its LEDs are lit.
    pub leds: usize,
    /// When it ends by itself.
    pub until: Instant,
}

enum Command {
    Resize {
        zone: usize,
        leds: usize,
        reply: mpsc::Sender<Result<DeviceShape, String>>,
    },
    /// Sets a driver option, then reads the device's shape back.
    SetOption {
        key: String,
        value: Value,
        reply: mpsc::Sender<Result<DeviceShape, String>>,
    },
    /// Changes the structured setup, then reads the device's shape back.
    SetSetup {
        value: Value,
        reply: mpsc::Sender<Result<DeviceShape, String>>,
    },
    /// Reads again what the device keeps itself (see `Device::refresh`), then reads
    /// the device's shape back.
    Refresh {
        reply: mpsc::Sender<Result<DeviceShape, String>>,
    },
    /// Reads what is plugged into the device (see `Device::detect_attached`).
    Detect {
        reply: mpsc::Sender<Result<candela_core::Attached, String>>,
    },
    /// Lights the first LEDs of a port, so they can be counted; `None` ends it (see
    /// `Device::count_leds`).
    Count {
        port: Option<(usize, usize)>,
        reply: mpsc::Sender<Result<(), String>>,
    },
    /// Reads or changes what the keyboard's keys do (see `Device::keeps_keys`).
    Keys {
        job: stored::Job,
        reply: mpsc::Sender<Result<stored::Done, String>>,
    },
    /// Something on the device's own page (see `Device::page`).
    Page {
        ask: PageAsk,
        reply: mpsc::Sender<Result<PageDone, String>>,
    },
    /// Releases the device to its hardware mode; frames are dropped until `Resume`.
    Pause,
    /// Takes control again.
    Resume,
    /// Sets fan channels, keeps the managed channels' exit settings, and reads the
    /// speeds and the device's sensors back.
    Fans {
        sets: Vec<(String, FanSet)>,
        exit: Vec<(String, Option<FanSet>)>,
        /// See [`FanRequest::owed`].
        owed: bool,
        reply: mpsc::Sender<FanReply>,
    },
    /// The CPU's and the graphics card's temperature (`Device::tell_temperatures`).
    Temperatures { cpu: Option<f32>, gpu: Option<f32> },
    /// The system is about to sleep: the managed fans get their exit settings, then
    /// no I/O at all until `Wake`.
    Suspend { reply: mpsc::Sender<()> },
    /// Back from sleep: the device is stopped and started again (it may have lost
    /// power), and fan control takes its channels again.
    Wake,
    /// The service is stopping: the managed fans get their exit settings now, before
    /// anything else is handed back, and no fan command is taken any more.
    HandBackFans { reply: mpsc::Sender<()> },
    /// Fan control can't run: every managed channel at full speed until it can.
    FullSpeed,
    /// The running profile wants something else of the devices (`devices/for_now.rs`).
    ForNow,
    /// Just before the PC sleeps or the service ends, after `Suspend` or
    /// `HandBackFans`: the user's look for the sleep, unless `by` has passed; then
    /// no I/O until `Wake`, and no `stop` if the service ends (see `devices/sleep.rs`).
    Sleep {
        look: crate::sleep_lighting::SleepLook,
        /// The dimming the device's last frames got (the screen is off, the PC is
        /// locked): 1 for none.
        frame_dim: f32,
        by: Instant,
        reply: mpsc::Sender<()>,
    },
    /// Writes an effect for the sleep into the device's flash: the user chose it.
    StoreSleepEffect {
        effect: String,
        reply: mpsc::Sender<Result<(), String>>,
    },
}

impl Command {
    /// Whether counting a port's LEDs ends before it: everything that changes the
    /// device or lets go of it.
    fn ends_counting(&self) -> bool {
        !matches!(
            self,
            Command::Count { .. }
                | Command::Page { .. }
                | Command::Fans { .. }
                | Command::HandBackFans { .. }
                | Command::FullSpeed
                | Command::ForNow
                | Command::Temperatures { .. }
                | Command::Resume
        )
    }
}

/// What somebody does on a device's own page.
#[derive(Clone, Debug, PartialEq)]
pub enum PageAsk {
    Press(String),
    Draw(String),
    Touch(candela_core::page::Touch),
}

/// What came of it.
enum PageDone {
    Drawn(Vec<candela_core::page::Shape>),
    /// The device as it is after that: a button may change its settings.
    Shape(Box<DeviceShape>),
}

/// One device's part of a fan-control tick.
#[derive(Clone, Debug, PartialEq)]
pub struct FanRequest {
    pub device: String,
    /// Commands, in order, by channel id.
    pub sets: Vec<(String, FanSet)>,
    /// Every managed channel with what it is left at when the worker lets go of the
    /// device (`None`: its last duty).
    pub exit: Vec<(String, Option<FanSet>)>,
    /// `sets` are only exit settings a paused device didn't take when it was let go of:
    /// they go out although it is paused.
    pub owed: bool,
}

/// What a worker answers to a [`FanRequest`].
#[derive(Clone, Debug, Default)]
pub struct FanReply {
    /// The device's channels now (a fan count may have changed with an option).
    pub channels: Vec<FanChannel>,
    pub readings: Vec<FanReading>,
    pub sensors: Vec<SensorReading>,
    /// Commands the driver refused, by channel id.
    pub errors: Vec<(String, String)>,
    /// Those of them that didn't get through. The others are ones the device can't do,
    /// which sending them again wouldn't change.
    pub failed: Vec<(String, String)>,
    /// Paused: nothing was read, and nothing set but what was owed
    /// ([`FanRequest::owed`]).
    pub paused: bool,
    /// Paused, and the channels of the last request that was carried out are at their
    /// exit settings (`WorkerStatus::fans_left`).
    pub left: bool,
}

/// Sends each managed channel its exit setting, then releases them all
/// (`FanSet::Release`), leaving the device with no fan state of Candela's. A driver
/// that only notes duties sends them with the last release at the latest: by then it
/// knows every exit setting, so one message carries them all. `Err`: the first command
/// that didn't reach the device, whichever channel's; not one for a channel it doesn't
/// have (any more). `again`: that they fail was logged before.
fn release_fans(device: &mut dyn Device, exit: &[(String, Option<FanSet>)], again: bool) -> DeviceResult<()> {
    let said = device.info().said();
    let mut failed = None;
    let mut note = |e: DeviceError| {
        if failed.is_none() && !matches!(e, DeviceError::Unsupported(_)) {
            failed = Some(e);
        }
    };
    for (channel, set) in exit {
        match set.map(|s| (s, device.set_fan(channel, s))) {
            Some((_, Err(e))) => {
                if again {
                    tracing::debug!("{said}: fan channel {channel}: exit setting failed: {e}");
                } else {
                    tracing::warn!("{said}: fan channel {channel}: exit setting failed: {e}");
                }
                note(e);
            }
            Some((FanSet::Duty(d), Ok(()))) => {
                tracing::info!("{said}: fan channel {channel} left at {d:.0} %")
            }
            Some((_, Ok(()))) => tracing::info!("{said}: fan channel {channel} handed back"),
            None => tracing::info!("{said}: fan channel {channel} left at its last speed"),
        }
    }
    for (channel, _) in exit {
        if let Err(e) = device.set_fan(channel, FanSet::Release) {
            tracing::debug!("{said}: fan channel {channel}: release failed: {e}");
            note(e);
        }
    }
    failed.map_or(Ok(()), Err)
}

/// Whether a driver that couldn't pass a headset's setting on keeps it and sends it
/// by itself: the drivers that do say so in these words.
fn sent_later(error: &str) -> bool {
    error.contains("Candela sends this when it is back") || error.contains("sends this when it drives it again")
}

/// `error` from a device, with a hint for a Corsair controller that stopped taking
/// commands (see [`corsair_timeout_hint`]).
pub(crate) fn explain(vendor: &str, error: &str) -> String {
    if vendor == "Corsair" && error.contains(&DeviceError::Timeout.to_string()) {
        format!("{error}. {}", corsair_timeout_hint(&process_names()))
    } else {
        error.to_string()
    }
}

/// What to tell the user when a Corsair controller takes no commands (its writes
/// time out): another program sending it commands at the same time, iCUE above all
/// (its services run without its window), or a controller that hung, which only
/// gets going again with its power. `running`: lowercase process names without
/// `.exe`.
fn corsair_timeout_hint(running: &[String]) -> String {
    let icue: Vec<String> = crate::vendors::conflicts(running)
        .into_iter()
        .filter(|c| c.app == "iCUE")
        .flat_map(|c| c.processes)
        .collect();
    if icue.is_empty() {
        "The controller takes no commands. If iCUE or another program that drives Corsair \
         devices runs, close it (Settings › This PC lists them). If none does, the controller \
         may have hung: unplug its USB cable (or switch the PC off at the wall) and plug it in \
         again"
            .into()
    } else {
        format!(
            "iCUE runs ({}) and sends this controller commands too, which can keep it from \
             answering Candela: close iCUE and its services (Settings › This PC can stop them), \
             then turn the device off and on in Candela. If it still takes no commands, unplug \
             its USB cable (or switch the PC off at the wall) and plug it in again",
            icue.join(", ")
        )
    }
}

/// The running processes' names, lowercase and without `.exe`, as
/// [`crate::vendors::conflicts`] takes them.
pub(crate) fn process_names() -> Vec<String> {
    candela_smbus::conflicts::running_processes()
        .into_iter()
        .map(|n| {
            let n = n.to_lowercase();
            n.strip_suffix(".exe").map_or_else(|| n.clone(), str::to_string)
        })
        .collect()
}

/// What the render loop hands a device: a frame, or an effect of its own for one that
/// only takes lighting that stands still ([`Device::play_own`]).
#[derive(Clone, Debug, PartialEq)]
pub enum Show {
    Frame(Vec<Rgb>),
    Own(OwnPlay),
}

/// A frame from the render loop and the moment it was drawn for.
pub(super) struct Posted {
    pub colors: Vec<Rgb>,
    /// For a device that dithers: its values before they were rounded, in 8.8
    /// fixed point (see `Engine::device_frame_fine`), which a slow device mixes.
    pub fine: Option<Vec<[u16; 3]>>,
    pub at: Instant,
}

/// A frame a worker took from its mailbox, with what it missed since it last
/// looked: a device slower than the render loop is drawn between the frame and
/// the one before (see `worker::Sampler`).
pub(super) struct Taken {
    pub frame: Posted,
    /// The frame posted just before `frame`, if the worker never took it.
    pub skipped: Option<Posted>,
    /// Frames replaced before the worker took them, since it last took one.
    pub dropped: u32,
}

#[derive(Default)]
struct MailState {
    frame: Option<Posted>,
    /// The frame `frame` replaced before the worker took it.
    skipped: Option<Posted>,
    /// Frames replaced before the worker took them, since it last took one.
    dropped: u32,
    /// An effect of its own to play in place of a frame: only the newer of the two is
    /// kept.
    play: Option<OwnPlay>,
    /// The newest cycle of the lighting for a device that plays loops.
    cycle: Option<Result<LightCycle, String>>,
    commands: Vec<Command>,
    stop: bool,
    /// Told to stop for good, and since when ([`Mailbox::close`]).
    closed: Option<Instant>,
    /// The presence check found the device unplugged.
    vanished: bool,
}

impl WorkerStatus {
    /// Whether automatic scans leave the device alone for now: Candela gave it up,
    /// or its handles keep failing and the pause before the next one isn't over.
    fn holds_off(&self, now: Instant) -> bool {
        self.health == Health::Failed
            || (self.health == Health::Reconnecting && self.cycles > 1 && self.retry_at.is_some_and(|t| t > now))
            || (self.health == Health::NotAnswering && (self.resetting || self.retry_at.is_some_and(|t| t > now)))
    }

    /// Takes what a device that plays loops does now: its real rate becomes the
    /// headline `fps`.
    pub(crate) fn set_playback(&mut self, playback: Option<Playback>) {
        if let Some(p) = &playback {
            self.fps = p.fps();
            (self.fps_min, self.fps_avg, self.fps_max) = (None, None, None);
        }
        self.playback = playback;
    }
}

/// What a worker found in its mailbox.
struct Mail {
    frame: Option<Taken>,
    play: Option<OwnPlay>,
    cycle: Option<Result<LightCycle, String>>,
    commands: Vec<Command>,
    stop: bool,
    vanished: bool,
}

#[derive(Default)]
struct Mailbox {
    state: Mutex<MailState>,
    cv: Condvar,
    /// A game holds the device's lighting still (`devices/hold.rs`): a restart
    /// waits for the hold to end.
    held: AtomicBool,
    /// When the device took its first frame, or began an effect of its own, since it last
    /// started (`None`: neither yet).
    shown: Mutex<Option<Instant>>,
}

impl Mailbox {
    fn lock(&self) -> std::sync::MutexGuard<'_, MailState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    #[cfg(test)]
    fn post_frame(&self, frame: Vec<Rgb>) {
        self.post_frame_at(frame, None, Instant::now());
    }

    /// Hands the worker `frame`, drawn for the moment `at`; a frame it hasn't
    /// taken yet is replaced (and kept as the one before).
    fn post_frame_at(&self, frame: Vec<Rgb>, fine: Option<Vec<[u16; 3]>>, at: Instant) {
        let mut s = self.lock();
        if let Some(old) = s.frame.take() {
            s.skipped = Some(old);
            s.dropped += 1;
        }
        s.frame = Some(Posted { colors: frame, fine, at });
        s.play = None;
        drop(s);
        self.cv.notify_one();
    }

    fn post_play(&self, play: OwnPlay) {
        let mut s = self.lock();
        s.frame = None;
        s.play = Some(play);
        drop(s);
        self.cv.notify_one();
    }

    fn post_cycle(&self, cycle: Result<LightCycle, String>) {
        self.lock().cycle = Some(cycle);
        self.cv.notify_one();
    }

    fn post_command(&self, cmd: Command) {
        self.lock().commands.push(cmd);
        self.cv.notify_one();
    }

    /// The device took a frame at `at` (`Some`), or it stops or starts afresh and
    /// shows none until the next (`None`).
    fn set_shown(&self, at: Option<Instant>) {
        let mut shown = self.shown.lock().unwrap_or_else(|e| e.into_inner());
        *shown = at.and(shown.or(at));
    }

    /// Whether the device has taken frames for `span` since it last started.
    fn shown_for(&self, span: Duration) -> bool {
        self.shown.lock().unwrap_or_else(|e| e.into_inner()).is_some_and(|at| at.elapsed() >= span)
    }

    /// Whether a game holds the device's lighting still now.
    fn held(&self) -> bool {
        self.held.load(Ordering::SeqCst)
    }

    /// The worker ends; its device is opened afresh.
    fn stop(&self) {
        self.lock().stop = true;
        self.cv.notify_one();
    }

    /// The worker ends, and its device stays closed: nobody makes up for fans it couldn't
    /// hand back.
    fn close(&self) {
        let mut s = self.lock();
        s.stop = true;
        s.closed.get_or_insert_with(Instant::now);
        drop(s);
        self.cv.notify_one();
    }

    /// When the worker was told so.
    fn closed(&self) -> Option<Instant> {
        self.lock().closed
    }

    fn vanish(&self) {
        self.lock().vanished = true;
        self.cv.notify_one();
    }

    fn take_frame(&self) -> Option<Taken> {
        Self::take(&mut self.lock())
    }

    fn take(s: &mut MailState) -> Option<Taken> {
        let frame = s.frame.take()?;
        Some(Taken {
            frame,
            skipped: s.skipped.take(),
            dropped: std::mem::take(&mut s.dropped),
        })
    }

    fn wait(&self, timeout: Duration) -> Mail {
        let mut s = self.lock();
        if s.frame.is_none() && s.play.is_none() && s.cycle.is_none() && s.commands.is_empty() && !s.stop && !s.vanished {
            s = self
                .cv
                .wait_timeout(s, timeout)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
        Mail {
            frame: Self::take(&mut s),
            play: s.play.take(),
            cycle: s.cycle.take(),
            commands: std::mem::take(&mut s.commands),
            stop: s.stop,
            vanished: std::mem::take(&mut s.vanished),
        }
    }
}

/// Where a device came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceSource {
    Hid,
    /// Native SMBus/I²C drivers (graphics card, RAM).
    Smbus,
    /// The motherboard's fan headers, through its Super I/O chip
    /// (`candela_sensors::superio`).
    SuperIo,
    Openrgb,
    Virtual,
    /// A light on the network the user added (`candela_net`).
    Network,
}

/// How a device was found, which decides how it is found again.
#[derive(Clone, Debug, PartialEq)]
enum Origin {
    /// A demo device.
    Virtual,
    /// A native HID driver's device: the interface it opened, and the device rule
    /// that opened it, if one did.
    Hid {
        path: String,
        ids: (u16, u16),
        experimental: bool,
        rule: Option<DeviceRule>,
    },
    /// A device of a manufacturer's package (makers.rs).
    Maker {
        /// The HID interface it opened, or its place on raw USB or its serial port; none for
        /// a practice device.
        path: Option<String>,
        ids: (u16, u16),
        /// The package it was opened with, and whether its fans may be driven.
        sha256: String,
        fans: bool,
    },
    /// An AIO's lighting (candela-lcd): opens nothing until it is needed.
    Aio {
        path: String,
        ids: (u16, u16),
        experimental: bool,
    },
    /// A raw USB device its driver opens on its own (the Elgato Wave devices, on
    /// Linux; the FLEX fans' own cables): `path` is its place,
    /// `usb:<vid>:<pid>:<bus>-<ports>`.
    Usb {
        path: String,
        ids: (u16, u16),
        experimental: bool,
    },
    /// A cluster on the Lian Li wireless controller (all of them share its dongles).
    Wireless,
    Smbus,
    /// The fan headers of one Super I/O chip. The chips of a PC are found together
    /// (one look at the board), and a device that fails is started again by its
    /// worker, which opens the chip afresh (7.7 of docs/protocols/super-io.md).
    SuperIo,
    /// A part of the computer that its firmware lights (an HP OMEN laptop's keyboard,
    /// through the BIOS). It never goes away: it is looked for in a user's scan, and a
    /// device that fails is started again by its worker; one that stopped answering is
    /// given up (`worker::Reopen::Asked`) and stays listed while its driver waits for
    /// the user ([`DeviceManager::omen_waits`]).
    Firmware,
    Openrgb { host: String, port: u16 },
    /// A light on the network, as the settings had it when it was opened. Its
    /// worker starts it again when it comes back (it never reopens).
    Network(Box<candela_net::NetLight>),
}

impl Origin {
    /// An unplugged device ends its worker and is opened afresh by a scan (its
    /// handle is dead); the others are started again by their workers.
    fn reopens(&self) -> bool {
        matches!(
            self,
            Origin::Hid { .. }
                | Origin::Maker { path: Some(_), .. }
                | Origin::Aio { .. }
                | Origin::Usb { .. }
                | Origin::Wireless
                | Origin::Openrgb { .. }
        )
    }

    /// What its worker does when its session ends with an error: an SMBus device
    /// whose bus was lost has that bus opened afresh, alone, and a part the firmware
    /// lights that stopped answering waits for the user ([`worker::Reopen`]).
    fn reopen(&self) -> worker::Reopen {
        match self {
            Origin::Smbus => worker::Reopen::Bus,
            Origin::Firmware => worker::Reopen::Asked,
            o if o.reopens() => worker::Reopen::Handle,
            _ => worker::Reopen::No,
        }
    }

    /// The HID interface it holds (or a raw USB device's place).
    fn path(&self) -> Option<&str> {
        match self {
            Origin::Hid { path, .. } | Origin::Aio { path, .. } | Origin::Usb { path, .. } => Some(path),
            Origin::Maker { path, .. } => path.as_deref(),
            _ => None,
        }
    }

    /// The path it is opened again by (`unopened.rs`).
    fn usb_path(&self) -> Option<&str> {
        match self {
            Origin::Wireless => Some(unopened::WIRELESS),
            _ => self.path(),
        }
    }
}

struct Managed {
    /// Its own number among every device this run has opened, never given twice:
    /// frames are addressed by it, not by the place in the list, which shifts
    /// whenever a scan drops a device (see [`DeviceManager::frame_keys`]).
    key: u64,
    info: DeviceInfo,
    zones: Vec<ZoneInfo>,
    caps: Capabilities,
    /// Whether it only took lighting that stands still when that was last asked
    /// ([`DeviceManager::output_changed`]).
    was_still: bool,
    options: Vec<DeviceOption>,
    /// The product drawing, `None` for products without one.
    drawing: Option<Arc<Drawing>>,
    /// Its own page ([`Device::page`]).
    page: Option<Arc<candela_core::page::Page>>,
    /// Which product of a manufacturer's package it is ([`Device::packaged`]).
    packaged: Option<candela_core::device::Packaged>,
    setup: Option<Setup>,
    source: DeviceSource,
    origin: Origin,
    mailbox: Arc<Mailbox>,
    status: Arc<Mutex<WorkerStatus>>,
    thread: Option<JoinHandle<()>>,
    /// An auto-profile rule has paused it (what its worker was last told).
    paused: bool,
    /// Its lighting is held still while a game runs: it gets no frames.
    held: bool,
    /// The brightest channel of the last frame it got, if it got one.
    level: Option<u8>,
    /// The hold waits for the device to show a bright frame (`devices/hold.rs`).
    waits: Option<hold::Wait>,
    /// How often the device had been started when its hold began.
    held_starts: u64,
    /// Fan and pump channels, refreshed by every fan tick.
    fan_channels: Vec<FanChannel>,
    /// The pause before the next attempt to open it again, while it is gone.
    retry_wait: Duration,
    /// A wireless device's battery, as last read.
    battery: Option<Battery>,
    /// It plays uploaded loops ([`Device::plays_cycles`]): it is offered cycles of
    /// the lighting.
    cycles: bool,
    /// What it can show while the PC sleeps or is off ([`Device::sleep_lighting`]).
    sleep: candela_core::SleepLighting,
    /// The effects it plays by itself ([`Device::own_effects`]).
    own_effects: Vec<OwnEffect>,
    /// How "Detect connected devices" works for it ([`Device::detection`]).
    detection: candela_core::Detection,
    /// What its driver states about it ([`Device::facts`]).
    facts: candela_core::Facts,
    /// Whether the LEDs of its ports can be counted ([`Device::count_ports`]).
    count: Vec<candela_core::CountPort>,
    /// It lets Candela change what its keys do ([`Device::keeps_keys`]).
    keeps_keys: bool,
    /// Keys only it tells of ([`Device::hears_keys`]).
    hears_keys: Option<Arc<dyn HearsKeys>>,
    /// The dimming its last frame got ([`DeviceManager::set_dim`]): a look for the
    /// sleep dims the scene's colours, not those.
    frame_dim: f32,
}

impl Managed {
    fn by_rule(&self) -> bool {
        matches!(&self.origin, Origin::Hid { rule: Some(_), .. })
    }

    /// Its name for a line of the log (see [`DeviceInfo::said`]).
    fn said(&self) -> String {
        said(&self.info, self.by_rule())
    }

    /// Whether its worker thread is up: enabled, and not ended (by an error, or
    /// being unplugged). A worker waiting to start its device again counts.
    fn running(&self) -> bool {
        self.thread.as_ref().is_some_and(|t| !t.is_finished())
    }

    fn health(&self) -> Health {
        lock_status(&self.status).health
    }

    /// Takes what changed on the device by itself (see [`Live`]).
    fn take_live(&mut self) {
        let live = lock_status(&self.status).live.take();
        if let Some(live) = live {
            self.caps = live.caps;
            self.options = live.options;
            self.battery = live.battery;
        }
    }
}

/// The next [`Managed::key`].
static NEXT_KEY: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// A hung device taken for a reset ([`DeviceManager::begin_reset`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hung {
    /// The HID interface it was driven through.
    pub path: String,
    /// As the log has it.
    pub name: String,
    pub reconnects: u32,
}

/// A copy of one device's state for the API.
#[derive(Clone, Debug)]
pub struct DeviceSnapshot {
    pub index: usize,
    pub info: DeviceInfo,
    /// A device rule opened it and gave it its name.
    pub by_rule: bool,
    pub zones: Vec<ZoneInfo>,
    pub caps: Capabilities,
    /// Driver options with their current values.
    pub options: Vec<DeviceOption>,
    /// The product drawing (`None`: generic, made from the zones).
    pub drawing: Option<Arc<Drawing>>,
    /// Its page beside Candela's own tabs ([`Device::page`]).
    pub page: Option<Arc<candela_core::page::Page>>,
    /// Which product of a manufacturer's package it is ([`Device::packaged`]).
    pub packaged: Option<candela_core::device::Packaged>,
    /// The structured setup, for devices that have one.
    pub setup: Option<Setup>,
    pub source: DeviceSource,
    pub status: WorkerStatus,
    /// Paused by an auto-profile rule.
    pub paused: bool,
    /// Its lighting is held still while a game runs (see `devices/hold.rs`).
    pub held: bool,
    /// Handed back: closed until it is taken back (see `devices/handback.rs`).
    pub handed_back: bool,
    /// Fan and pump channels (empty for most devices).
    pub fan_channels: Vec<FanChannel>,
    /// A wireless device's battery, as last read (`None`: no battery, or not read).
    pub battery: Option<Battery>,
    /// What it can show while the PC sleeps or is off.
    pub sleep: candela_core::SleepLighting,
    /// How "Detect connected devices" works for it ([`Device::detection`]).
    pub detection: candela_core::Detection,
    /// What its driver states about it ([`Device::facts`]).
    pub facts: candela_core::Facts,
    /// The effects it plays by itself in place of Candela's ([`Device::own_effects`]).
    pub own_effects: Vec<OwnEffect>,
    /// Whether the LEDs of its ports can be counted ([`Device::count_ports`]).
    pub count: Vec<candela_core::CountPort>,
    /// It lets Candela change what its keys do ([`Device::keeps_keys`]).
    pub keeps_keys: bool,
    /// Keys only it tells of, while it runs ([`Device::hears_keys`]).
    pub hears_keys: Option<Arc<dyn HearsKeys>>,
}

impl DeviceSnapshot {
    /// Its name for a line of the log (see [`DeviceInfo::said`]).
    pub fn said(&self) -> String {
        said(&self.info, self.by_rule)
    }
}

/// The name in `info` for a line of the log, in quotes too when a device rule gave it.
fn said(info: &DeviceInfo, by_rule: bool) -> String {
    if by_rule { format!("{:?}", info.name) } else { info.said() }
}

impl DeviceSnapshot {
    /// The label of the effect of its own it plays now.
    pub fn plays(&self) -> Option<&str> {
        let id = self.status.playing.as_ref().filter(|_| self.status.state == WorkerState::Running)?;
        self.own_effects.iter().find(|e| e.id == *id).map(|e| e.label.as_str())
    }
}

/// The outcome of [`DeviceManager::set_option`].
#[derive(Clone, Debug, PartialEq)]
pub struct OptionChange {
    /// The value now in effect (as normalised by the driver); this is what to save.
    pub value: Value,
    /// A setting the device keeps itself: not to be saved.
    pub on_device: bool,
    /// The device's zones, drawing or own effects changed, so the engine and layout
    /// need rebuilding.
    pub zones_changed: bool,
    /// A headset's setting it couldn't take now (it is off or out of range), with
    /// the driver's words: kept and saved all the same, and sent when it is back.
    pub pending: Option<String>,
}

/// Why a device couldn't be asked ([`DeviceManager::detect`], [`DeviceManager::keys`]).
#[derive(Debug)]
pub enum AskError {
    NoDevice,
    /// It can't tell what is plugged into it, or doesn't let Candela change its keys.
    Unsupported(String),
    /// It isn't running, or reading failed.
    Failed(String),
}

/// Why [`DeviceManager::set_setup`] did nothing.
#[derive(Clone, Debug, PartialEq)]
pub enum SetupError {
    /// No such device, or it has no structured setup.
    NotFound(String),
    /// The driver (or the setup's checks) refused the value.
    Invalid(String),
}

/// What started a scan.
#[derive(Clone, Debug, PartialEq)]
pub enum ScanKind {
    /// The user, or a setting changing: everything not open is looked for, and
    /// devices that went away and weren't found again are dropped from the list.
    User,
    /// The presence check: only what appeared (`new`, HID interfaces by path) and
    /// devices that are gone and due to be looked for again; devices that went
    /// away stay listed as reconnecting.
    Auto { new: BTreeSet<String> },
}

/// What a scan did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scanned {
    pub notes: Vec<String>,
    /// Devices were added, removed or opened again: the engine needs rebuilding.
    pub changed: bool,
}

/// A worker asked to stop that hasn't finished yet: its device is still open.
struct Stopping {
    id: String,
    /// As the log has it ([`Managed::said`]).
    name: String,
    path: Option<String>,
    origin: Origin,
    thread: JoinHandle<()>,
}

/// What the last scan saw, to tell what changed since.
#[derive(Default)]
struct ScanMemory {
    /// The device rules it used (the presence check matches with them too).
    rules: Vec<DeviceRule>,
    /// The component registry the devices were opened with.
    components: Option<Arc<ComponentSet>>,
    smbus: Option<candela_smbus::SmbusSettings>,
    /// The notes of the last automatic scan, so repeats aren't logged again.
    auto_notes: Vec<String>,
    /// Every note a scan logged since the service started: a user's scan logs only
    /// new ones (each turned-on device runs one), repeats go to the debug log.
    logged: HashSet<String>,
    /// Every HID interface the last scan listed, by path: its ids, serial number
    /// and physical USB device, for what goes together when a device is handed
    /// back, and to know hardware handed back under other paths.
    seen: HashMap<String, handback::Seen>,
}

/// Owns all device workers.
pub struct DeviceManager {
    devices: Mutex<Vec<Managed>>,
    /// The manufacturers' packages that are on ([`DeviceManager::set_makers`]).
    makers: Mutex<Arc<Vec<InUse>>>,
    /// Ids an auto-profile rule has paused; applied again after every rescan.
    /// Lock order: `devices`, then `paused`.
    paused: Mutex<BTreeSet<String>>,
    /// Ids whose lighting is held still while a game runs; applied again after
    /// every rescan. Lock order: `devices`, then `held`.
    held: Mutex<BTreeSet<String>>,
    /// The devices handed back, and the hardware they held: closed until they are
    /// taken back (see `devices/handback.rs`). Never locked with `devices`.
    handed: Mutex<crate::handback::Handed>,
    /// Devices taken back that aren't open again yet, and whether a scan has looked
    /// for them since their old worker ended (see `devices/handback.rs`).
    returning: Mutex<BTreeMap<String, bool>>,
    /// Devices the last rescan found whose drivers are experimental, while
    /// experimental drivers are off (so they were not opened), by name.
    experimental_found: Mutex<Vec<String>>,
    /// Workers that didn't stop in time (see [`Timing::stop_wait`]).
    stopping: Mutex<Vec<Stopping>>,
    memory: Mutex<ScanMemory>,
    /// The presence check's count of device lists in a row each running HID device
    /// was missing from, by path.
    missing: Mutex<HashMap<String, u32>>,
    /// What the presence check last read of the HID devices.
    hid_seen: Mutex<HidSeen>,
    /// Devices that were found and couldn't be opened (`devices/unopened.rs`).
    unopened: Mutex<unopened::Unopened>,
    /// What the motherboards Candela doesn't know by name look like, by device id
    /// (the user's `DeviceSettings::board`): their drawings are made in that shape.
    /// Lock order: `devices`, then `boards`.
    boards: Mutex<HashMap<String, BoardShape>>,
    /// Lighting brightness while the screen is off or the PC is locked, as `f32`
    /// bits (1: as the scene has it). The render loop hands it to the engine.
    dim: AtomicU32,
    /// [`DeviceManager::stop_all`] ran (the service is stopping): scans start nothing.
    closed: AtomicBool,
    timing: Timing,
    /// The render loop's: workers wake it when their device takes frames again.
    wake: Arc<crate::render::Wake>,
    /// What the running profile sets on the devices for now.
    for_now: Arc<ForNow>,
    /// The stored writes the devices that only take still lighting have used.
    still: Arc<still_record::StillRecord>,
    /// Asks an OpenRGB server for its devices.
    openrgb_connect: Arc<OpenRgbConnect>,
    /// Looks for graphics card and RAM lighting.
    smbus_detect: Arc<SmbusDetect>,
    /// Looks for the keyboard light of an HP OMEN laptop. Tests have a stand-in, so
    /// they never ask this PC's BIOS ([`omen_detect`]).
    omen_detect: Arc<OmenDetect>,
    /// Tells its driver that the user asked for it again
    /// ([`candela_drivers::hp_omen_laptop::look_again`]); tests have a stand-in, so they
    /// never touch the driver's mark ([`DeviceManager::omen_look_again`]).
    omen_again: Arc<OmenAgain>,
    /// The last look for it answered that its driver calls nothing until the user asks
    /// for it again (a call failed or didn't answer): the keyboard stays listed, with
    /// its error, so that its Reconnect and its switch are there to ask with.
    omen_waits: AtomicBool,
    /// The OpenRGB servers of the settings that haven't answered, with when they
    /// were last asked: asked again every [`OPENRGB_AGAIN`] until they do.
    openrgb_unanswered: Mutex<HashMap<(String, u16), Instant>>,
    /// The port ids twins were given in this run ([`twin::assign`]): kept, whatever
    /// order the two are listed in later. Lock order: `devices`, then this.
    twin_ids: Mutex<HashSet<String>>,
    /// Scans list the USB devices (HID, the Lian Li wireless controller and the
    /// Elgato Wave devices). Tests of the other sources turn it off, so they never
    /// touch the machine's devices.
    usb: bool,
    /// What tests have on USB instead.
    #[cfg(test)]
    usb_stand_in: Option<testing::FakeUsb>,
    /// Which program keeps a device's own settings while it runs (see
    /// [`DeviceManager::set_managed_by`]); none until the service sets it.
    managed_by: Mutex<Option<Arc<ManagedBy>>>,
    /// Corsair memory sticks that didn't answer, to look for again (see
    /// `devices/ram_retry.rs`).
    ram_retry: Mutex<Option<ram_retry::RamRetry>>,
    /// The look at the sound devices, for USB headsets (`devices/sound.rs`); tests
    /// have a stand-in, so they never ask this PC's sound system.
    sound: Arc<sound::Sound>,
    /// One answers now: the next scan looks at the memory bus again.
    ram_again: AtomicBool,
}

/// The program that keeps the own settings of a device by this maker
/// (`DeviceInfo::vendor`) while it runs, if one runs.
pub type ManagedBy = dyn Fn(&str) -> Option<&'static str> + Send + Sync;

/// Whether `option` is one of a headset's own settings ([`OPTION_GROUP_AUDIO`]).
fn audio_setting(option: &DeviceOption) -> bool {
    option.group.as_deref() == Some(OPTION_GROUP_AUDIO)
}

/// Whether the maker's program keeps `option` of a device by `driver` while it
/// runs ([`DeviceManager::managed_by`]): a headset's own settings, and every
/// setting of an Elgato Wave device, whose lights share the block Wave Link
/// writes whole (section 12 of docs/protocols/elgato-wave-windows.md; it sets the
/// Neo's light too).
fn kept_by_maker(driver: &str, option: &DeviceOption) -> bool {
    audio_setting(option) || driver == candela_drivers::elgato_wave::DRIVER
}

/// Whether a device is memory on the memory SMBus (`corsair_dram:piix4-0`,
/// `dram_lighting:piix4-0:58`), which its sticks share.
fn on_memory_bus(d: &Managed) -> bool {
    d.origin == Origin::Smbus
        && [candela_smbus::corsair_dram::DRIVER, candela_smbus::dram_lighting::DRIVER].contains(&d.info.driver.as_str())
        && d.info.id.split(':').nth(1) == Some(candela_smbus::RAM_BUS)
}

/// How a scan asks an OpenRGB server for its devices: [`candela_openrgb::connect`],
/// or a test's stand-in.
type OpenRgbConnect =
    dyn Fn(&candela_openrgb::OpenRgbOptions) -> anyhow::Result<Vec<Box<dyn Device>>> + Send + Sync;

/// How a scan looks for graphics card and RAM lighting: [`candela_smbus::detect`],
/// or a test's stand-in.
type SmbusDetect = dyn Fn(&candela_smbus::DetectOptions) -> candela_smbus::Detected + Send + Sync;
type OmenDetect = dyn Fn() -> candela_drivers::hp_omen_laptop::Detected + Send + Sync;
type OmenAgain = dyn Fn() + Send + Sync;

/// The look for an HP OMEN laptop's keyboard (it asks the BIOS), which tests never make:
/// theirs finds nothing unless they put in a stand-in.
fn omen_detect() -> candela_drivers::hp_omen_laptop::Detected {
    if cfg!(test) {
        candela_drivers::hp_omen_laptop::Detected::default()
    } else {
        candela_drivers::hp_omen_laptop::detect()
    }
}

impl Default for DeviceManager {
    fn default() -> Self {
        Self::with_timing(Timing::NORMAL)
    }
}

/// Names of the connected USB devices that have a driver, but an experimental one:
/// lighting, AIO lighting and LCD screens (HID ones; USB-bulk screens aren't listed),
/// then those a device rule describes (always experimental).
/// Not what a manufacturer's package drives.
fn experimental_present(api: &hidapi::HidApi, rules: &[DeviceRule], makers: &[InUse]) -> Vec<String> {
    let mut names = BTreeSet::new();
    let lighting = candela_drivers::supported_devices();
    let aio = candela_lcd::supported_lighting();
    let lcds = candela_lcd::supported_lcds();
    let ruled: Vec<candela_drivers::SupportedDevice> = rules.iter().filter_map(DeviceRule::entry).collect();
    for info in api.device_list() {
        let ids = (info.vendor_id(), info.product_id());
        if crate::makers::found::takes(makers, ids) {
            continue;
        }
        if let Some(e) = lighting.iter().find(|e| e.takes(info, rules)) {
            if e.experimental {
                // A driver for any maker's devices names them by their USB strings.
                let (vendor, name) = candela_drivers::found_names(e, info);
                names.insert(format!("{vendor} {name}"));
            }
        } else if let Some(e) = aio.iter().find(|e| (e.vid, e.pid) == ids) {
            if e.experimental {
                names.insert(format!("{} {}", e.vendor, e.name));
            }
        } else if let Some(e) = lcds.iter().find(|e| (e.vid, e.pid) == ids) {
            if e.experimental {
                names.insert(format!("{} {}", e.vendor, e.name));
            }
        } else if let Some(e) = ruled.iter().find(|e| e.matches(info)) {
            names.insert(format!("{} {}", e.vendor, e.name));
        }
    }
    names.into_iter().collect()
}

/// The HID interfaces as a scan sees them: which ones a native lighting driver (or
/// a device rule) would open now. `keys`: also which physical device each belongs
/// to (`Iface::key`, empty otherwise; the presence check has no use for it, and on
/// Windows each one asks the device tree).
fn hid_interfaces(
    api: &hidapi::HidApi,
    cfg: &Config,
    ov: &Overrides,
    rules: &[DeviceRule],
    makers: &[InUse],
    keys: bool,
) -> Vec<scan::Iface> {
    let lighting = candela_drivers::supported_devices();
    let ruled: Vec<candela_drivers::SupportedDevice> = rules.iter().filter_map(DeviceRule::entry).collect();
    let experimental = ov.experimental(cfg);
    // What a manufacturer's package drives, and nothing else of its devices.
    let claimed: HashSet<String> = crate::makers::found::claims(makers, api).into_iter().map(|c| c.path).collect();
    api.device_list()
        .map(|info| {
            let own = lighting.iter().find(|e| e.takes(info, rules));
            let candidate = match own {
                _ if crate::makers::found::takes(makers, (info.vendor_id(), info.product_id())) => {
                    claimed.contains(info.path().to_string_lossy().as_ref())
                }
                Some(e) => (experimental || !e.experimental) && crate::modules::installed(cfg, e.driver),
                None => {
                    experimental
                        && ruled
                            .iter()
                            .any(|e| e.matches(info) && crate::modules::installed(cfg, e.driver))
                }
            };
            // The physical device exactly (its port, its instance id), or nothing:
            // a key made of a serial number or a path may be a twin's too.
            let usb = if keys {
                candela_drivers::hid_util::usb_key(info)
            } else {
                None
            };
            scan::Iface {
                path: info.path().to_string_lossy().into_owned(),
                vid: info.vendor_id(),
                pid: info.product_id(),
                key: candela_drivers::part_key(info, match (&usb, keys) {
                    (Some(k), _) => k.clone(),
                    (None, true) => candela_drivers::hid_util::physical_key(info),
                    (None, false) => String::new(),
                }),
                usb,
                serial: info
                    .serial_number()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string),
                candidate,
            }
        })
        .collect()
}

/// What a device rule shows for the device it opened instead of the known device's
/// name: its own name, and its vendor when it names one.
#[derive(Clone, Debug, PartialEq, Eq)]
struct RuleName {
    name: String,
    vendor: Option<String>,
}

impl RuleName {
    fn of(rule: &DeviceRule) -> Self {
        Self {
            name: rule.name.trim().to_string(),
            vendor: Some(rule.vendor.trim()).filter(|v| !v.is_empty()).map(str::to_string),
        }
    }

    fn apply(&self, info: &mut DeviceInfo) {
        info.name.clone_from(&self.name);
        if let Some(v) = &self.vendor {
            info.vendor.clone_from(v);
        }
    }
}

/// The rescan note for a device a rule opened: `"UNI HUB SL-INF (rev. 2)" opened as
/// UNI HUB SL-INF by the device rule "lianli.uni_hub_sl_inf_rev2"`.
fn rule_note(m: &RuleMatch) -> String {
    format!("{:?} opened as {} by the device rule {:?}", m.rule.name.trim(), m.known.name, m.rule.id)
}

fn lock_status(s: &Mutex<WorkerStatus>) -> std::sync::MutexGuard<'_, WorkerStatus> {
    s.lock().unwrap_or_else(|e| e.into_inner())
}

/// A device in trouble: its worker is starting it again after an error, waits for
/// it to answer, gave it up (or ended so), or its driver refuses the writes it
/// gets (an error stands). A user's rescan opens it afresh.
fn troubled(s: &WorkerStatus) -> bool {
    s.state == WorkerState::Error
        || s.error.is_some()
        || matches!(s.health, Health::Reconnecting | Health::NotAnswering | Health::Failed)
}

fn set_state(status: &Mutex<WorkerStatus>, state: WorkerState, error: Option<String>) {
    let mut s = lock_status(status);
    s.state = state;
    s.error = error;
    if state != WorkerState::Running {
        s.fps = 0.0;
    }
}

/// Measures a worker's frames over each one-second window, for [`WorkerStatus`].
#[derive(Default)]
struct RateMeter {
    /// In the current window: frames taken from the mailbox, and of those the ones
    /// not sent because nothing changed.
    offered: u32,
    unchanged: u32,
    /// Time spent sending frames in the current window, and the longest frame.
    write_total: Duration,
    write_longest: Duration,
    /// Seconds counted into the average, and the sum of their rates.
    busy_windows: u32,
    busy_sum: f64,
}

impl RateMeter {
    fn wrote(&mut self, took: Duration) {
        self.write_total += took;
        self.write_longest = self.write_longest.max(took);
    }

    /// Ends a window of `frames` written in `elapsed` and updates `s`.
    fn close_window(&mut self, s: &mut WorkerStatus, frames: u32, elapsed: Duration) {
        let secs = elapsed.as_secs_f32().max(1e-3);
        let fps = frames as f32 / secs;
        s.unchanged = self.unchanged as f32 / secs;
        if frames > 0 {
            s.write_ms = Some(self.write_total.as_secs_f32() * 1000.0 / frames as f32);
            let longest = self.write_longest.as_secs_f32() * 1000.0;
            s.write_ms_max = Some(s.write_ms_max.map_or(longest, |m| m.max(longest)));
        } else {
            s.write_ms = None;
        }
        // Only seconds in which the lighting changed say what the device manages.
        if frames > 0 && self.unchanged * 10 <= self.offered {
            self.busy_windows += 1;
            self.busy_sum += f64::from(fps);
            s.fps_min = Some(s.fps_min.map_or(fps, |m| m.min(fps)));
            s.fps_max = Some(s.fps_max.map_or(fps, |m| m.max(fps)));
            s.fps_avg = Some((self.busy_sum / f64::from(self.busy_windows)) as f32);
        }
        self.offered = 0;
        self.unchanged = 0;
        self.write_total = Duration::ZERO;
        self.write_longest = Duration::ZERO;
    }
}

/// Shortest time between two frames for a device's frame rate (which can change
/// with its zones and options).
fn frame_interval(caps: &Capabilities) -> Duration {
    caps.output
        .max_fps()
        .filter(|f| *f > 0.0)
        .map(|f| Duration::from_secs_f32(1.0 / f))
        .unwrap_or(Duration::from_millis(16))
}

/// If an OpenRGB device's `location` contains (case-insensitively) the HID path of
/// a device a native driver already opened, returns that path. The match must end
/// the path, so `/dev/hidraw1` does not match `/dev/hidraw10`.
fn native_duplicate<'a>(location: &str, native_paths: &'a [String]) -> Option<&'a str> {
    let location = location.to_lowercase();
    native_paths.iter().map(String::as_str).find(|path| {
        let path = path.to_lowercase();
        !path.is_empty()
            && location.match_indices(&path).any(|(at, _)| {
                !location[at + path.len()..].starts_with(|c: char| c.is_ascii_alphanumeric())
            })
    })
}

/// The devices an OpenRGB server listed that don't run yet (`running`: its devices
/// that do). A running one is known by its id, or by its name, location and serial
/// when its id changed with the list: ids follow a serial number only while no
/// other controller on the server has it.
fn not_running_openrgb(found: Vec<Box<dyn Device>>, running: &[DeviceInfo]) -> Vec<Box<dyn Device>> {
    let listed: HashSet<&str> = found.iter().map(|d| d.info().id.as_str()).collect();
    // Running devices the server no longer lists under their id.
    let mut moved: Vec<&DeviceInfo> = running.iter().filter(|r| !listed.contains(r.id.as_str())).collect();
    found
        .into_iter()
        .filter(|d| {
            let i = d.info();
            if running.iter().any(|r| r.id == i.id) {
                return false;
            }
            match moved.iter().position(|r| r.name == i.name && r.location == i.location && r.serial == i.serial) {
                Some(at) => {
                    moved.swap_remove(at);
                    false
                }
                None => true,
            }
        })
        .collect()
}

/// A demo device as its real driver opens it: the motherboard's ARGB headers and
/// the AIO's "other ARGB fans" take parts, as the ASUS and Lian Li AIO drivers'
/// do ([`candela_core::with_parts`]).
fn demo_device(d: VirtualDevice) -> Box<dyn Device> {
    use candela_core::with_parts::{Ports, WithParts};
    let ports = Ports::resizable().only_product(candela_core::products::catalog::ARGB_CHAIN);
    match d.info().kind {
        candela_core::DeviceKind::Motherboard => {
            let total = candela_core::products::asus::board::find(&d.info().name.to_uppercase()).and_then(|s| s.total_max);
            Box::new(WithParts::new(Box::new(d), ports.with_total(total)))
        }
        candela_core::DeviceKind::Cooler => Box::new(WithParts::new(Box::new(d), ports)),
        _ => Box::new(d),
    }
}

/// Whether a device's setup is the shared channel setup with parts on it (a
/// layout that a changed component may change).
pub fn has_parts(setup: &Setup) -> bool {
    candela_core::products::channels::is_kind(&setup.kind)
        && setup.value["channels"]
            .as_array()
            .is_some_and(|chs| chs.iter().any(|c| c["devices"].as_array().is_some_and(|d| d.iter().any(|e| e.get("component").is_some()))))
}

/// A device a scan found, before its worker starts.
struct Found {
    device: Box<dyn Device>,
    source: DeviceSource,
    origin: Origin,
}

/// What a scan makes of what the HID drivers found (see [`DeviceManager::take_hid`]).
#[derive(Default)]
struct HidFound {
    found: Vec<Found>,
    /// What the devices device rules opened show, by device id.
    names: Vec<(String, RuleName)>,
    tried: Vec<Try>,
    notes: Vec<String>,
}

impl HidFound {
    /// Adds it to the rest of the scan's.
    fn join(
        self,
        notes: &mut Vec<String>,
        found: &mut Vec<Found>,
        tried: &mut Vec<Try>,
        native_paths: &mut Vec<String>,
        rule_names: &mut HashMap<String, RuleName>,
    ) {
        notes.extend(self.notes);
        native_paths.extend(self.found.iter().filter_map(|f| f.origin.path().map(str::to_string)));
        found.extend(self.found);
        tried.extend(self.tried);
        rule_names.extend(self.names);
    }
}

/// Restores a device's saved options and zone sizes, then starts its worker
/// (unless the device is disabled). `carried`: what its status takes over from an
/// earlier handle of the device (see `settle`).
#[allow(clippy::too_many_arguments)]
fn start_device(
    mut device: Box<dyn Device>,
    source: DeviceSource,
    origin: Origin,
    settings: &DeviceSettings,
    paused: bool,
    carried: WorkerStatus,
    timing: Timing,
    wake: &Arc<crate::render::Wake>,
    for_now: &Arc<ForNow>,
    still: &Arc<still_record::StillRecord>,
    notes: &mut Vec<String>,
) -> Managed {
    // Options first: some change the zones (fans per port), which zone sizes refer to.
    // Settings the device keeps itself are never applied again.
    let on_device: Vec<String> = device
        .options()
        .into_iter()
        .filter(|o| o.on_device)
        .map(|o| o.key)
        .collect();
    for (key, value) in &settings.options {
        if on_device.contains(key) {
            continue;
        }
        if let Err(e) = device.set_option(key, value) {
            notes.push(format!(
                "{}: could not restore option {key} = {value}: {e}",
                device.info().said()
            ));
        }
    }
    // Then the setup, which may change the zones as well.
    if let Some(value) = &settings.setup
        && let Err(e) = device.set_setup(value)
    {
        notes.push(format!("{}: could not restore its setup: {e}", device.info().said()));
    }
    for (&zone, &leds) in &settings.zone_sizes {
        // Zones that are no longer resizable (an LS100's channels follow its setup)
        // or no longer there keep what they have.
        if device.zones().get(zone).is_none_or(|z| z.resizable.is_none()) {
            continue;
        }
        if let Err(e) = device.set_zone_size(zone, leds) {
            notes.push(format!(
                "{}: could not restore zone {zone} size {leds}: {e}",
                device.info().said()
            ));
        }
    }
    let info = device.info().clone();
    for_now.know(&info.id, &device.itself());
    let cycles = device.plays_cycles();
    let detection = device.detection();
    let facts = device.facts();
    let keeps_keys = device.keeps_keys().is_some();
    let hears_keys = device.hears_keys();
    let page = device.page();
    let packaged = device.packaged();
    let DeviceShape {
        zones,
        caps,
        options,
        drawing,
        setup,
        fan_channels,
        battery,
        sleep,
        own_effects,
        count,
    } = DeviceShape::of(device.as_ref());
    let mailbox = Arc::new(Mailbox::default());
    let mut carried = carried;
    if candela_drivers::opening_takes(&info.driver) {
        // Its opening took it (whatever an earlier handle left), and one turned off is
        // only dropped, which tries to hand it back once without saying whether that worked.
        (carried.taken, carried.fans_left) = (true, false);
    }
    let status = Arc::new(Mutex::new(carried));
    let thread = if settings.enabled {
        let shared = worker::Shared {
            mailbox: Arc::clone(&mailbox),
            status: Arc::clone(&status),
            timing,
            wake: Arc::clone(wake),
            for_now: Arc::clone(for_now),
            still: Arc::clone(still),
        };
        let name = format!("dev-{}", info.name);
        let reopen = origin.reopen();
        match std::thread::Builder::new()
            .name(name)
            .spawn(move || worker::run(device, shared, paused, reopen))
        {
            Ok(t) => Some(t),
            Err(e) => {
                notes.push(format!("{}: cannot start worker: {e}", info.said()));
                None
            }
        }
    } else {
        let mut s = lock_status(&status);
        s.state = WorkerState::Stopped;
        s.health = Health::Off;
        drop(s);
        drop(device);
        None
    };
    Managed {
        key: NEXT_KEY.fetch_add(1, Ordering::Relaxed),
        info,
        zones,
        was_still: caps.output.still().is_some(),
        caps,
        options,
        drawing,
        page,
        packaged,
        setup,
        source,
        origin,
        mailbox,
        status,
        thread,
        paused,
        held: false,
        level: None,
        waits: None,
        held_starts: 0,
        fan_channels,
        retry_wait: RETRY_MIN,
        battery,
        cycles,
        sleep,
        own_effects,
        detection,
        facts,
        count,
        keeps_keys,
        hears_keys,
        frame_dim: 1.0,
    }
}

/// Starts the workers of the devices a scan found (see [`start_device`]), each
/// named as a device rule names it, if one opened it, and with what its status
/// takes over from an earlier handle (`carried`, by id). A headset's saved
/// settings (and an Elgato Wave device's, see [`kept_by_maker`]) stay unsent
/// while its maker's program keeps them (`managed_by`).
#[allow(clippy::too_many_arguments)]
fn start_found(
    found: Vec<Found>,
    cfg: &Config,
    paused: &BTreeSet<String>,
    carried: &HashMap<String, WorkerStatus>,
    rule_names: &HashMap<String, RuleName>,
    timing: Timing,
    wake: &Arc<crate::render::Wake>,
    for_now: &Arc<ForNow>,
    still: &Arc<still_record::StillRecord>,
    managed_by: &dyn Fn(&str) -> Option<&'static str>,
    notes: &mut Vec<String>,
) -> Vec<Managed> {
    found
        .into_iter()
        .map(|f| {
            let id = f.device.info().id.clone();
            let mut settings = cfg.device(&id);
            let driver = f.device.info().driver.clone();
            let audio: Vec<String> = f
                .device
                .options()
                .into_iter()
                .filter(|o| kept_by_maker(&driver, o))
                .map(|o| o.key)
                .filter(|k| settings.options.contains_key(k))
                .collect();
            if !audio.is_empty()
                && let Some(app) = managed_by(&f.device.info().vendor)
            {
                settings.options.retain(|k, _| !audio.contains(k));
                notes.push(format!(
                    "{}: {app} keeps its settings while it runs, so Candela didn't send yours",
                    f.device.info().said()
                ));
            }
            let mut managed = start_device(
                f.device,
                f.source,
                f.origin,
                &settings,
                paused.contains(&id),
                carried.get(&id).cloned().unwrap_or_default(),
                timing,
                wake,
                for_now,
                still,
                notes,
            );
            if let Some(name) = rule_names.get(&id) {
                name.apply(&mut managed.info);
            }
            managed
        })
        .collect()
}

/// What becomes of the devices whose workers [`DeviceManager::stop_where`] stops.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ending {
    /// They are opened afresh right after.
    Reopened,
    /// They stay closed, and listed.
    Closed,
    /// They stay closed, and are listed no more.
    Dropped,
}

/// Waits up to `wait` for the threads to end; returns those still running.
fn join_within(threads: Vec<(String, JoinHandle<()>)>, wait: Duration) -> Vec<(String, JoinHandle<()>)> {
    let deadline = Instant::now() + wait;
    while threads.iter().any(|(_, t)| !t.is_finished()) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    let mut hung = Vec::new();
    for (name, t) in threads {
        if t.is_finished() {
            let _ = t.join();
        } else {
            hung.push((name, t));
        }
    }
    hung
}

impl DeviceManager {
    /// A manager whose workers wake the render loop with `wake` when their device
    /// takes frames again (see `devices/worker.rs`).
    pub fn waking(wake: Arc<crate::render::Wake>) -> Self {
        Self { wake, ..Self::default() }
    }

    /// The same, with what profiles changed on the devices noted in `journal`
    /// (`devices/for_now.rs`).
    pub fn noting(self, journal: std::path::PathBuf) -> Self {
        Self { for_now: Arc::new(ForNow::new(Some(journal))), ..self }
    }

    /// The same, with the stored writes of the devices that only take still lighting
    /// counted in `record` ([`still_record::STILL_FILE`]), so that a restart gives them
    /// none back.
    pub fn counting_still(self, record: std::path::PathBuf) -> Self {
        Self { still: Arc::new(still_record::StillRecord::new(Some(record))), ..self }
    }

    /// What profiles set on the devices for now.
    pub fn for_now(&self) -> &ForNow {
        &self.for_now
    }

    /// The profile that runs wants `wish` of the devices, by id; their threads see to it.
    pub fn want_for_now(&self, wish: for_now::Wishes) {
        if self.for_now.want(wish, Instant::now()) {
            for d in self.lock().iter().filter(|d| d.running()) {
                d.mailbox.post_command(Command::ForNow);
            }
        }
    }

    /// A manager whose workers keep these pauses and limits (tests use short ones).
    pub fn with_timing(timing: Timing) -> Self {
        Self {
            devices: Mutex::default(),
            makers: Mutex::default(),
            paused: Mutex::default(),
            held: Mutex::default(),
            handed: Mutex::default(),
            returning: Mutex::default(),
            experimental_found: Mutex::default(),
            stopping: Mutex::default(),
            memory: Mutex::default(),
            missing: Mutex::default(),
            hid_seen: Mutex::default(),
            unopened: Mutex::default(),
            boards: Mutex::default(),
            dim: AtomicU32::new(1f32.to_bits()),
            closed: AtomicBool::new(false),
            timing,
            wake: Arc::default(),
            for_now: Arc::default(),
            still: Arc::default(),
            openrgb_connect: Arc::new(candela_openrgb::connect),
            smbus_detect: Arc::new(candela_smbus::detect),
            omen_detect: Arc::new(omen_detect),
            omen_again: Arc::new(candela_drivers::hp_omen_laptop::look_again),
            omen_waits: AtomicBool::new(false),
            openrgb_unanswered: Mutex::default(),
            twin_ids: Mutex::default(),
            usb: true,
            #[cfg(test)]
            usb_stand_in: None,
            managed_by: Mutex::default(),
            ram_retry: Mutex::default(),
            ram_again: AtomicBool::new(false),
            sound: Arc::new(sound::Sound::new(Arc::new(sound::native), sound::WAIT)),
        }
    }

    /// The look at the sound devices (`devices/sound.rs`).
    pub fn sound(&self) -> &sound::Sound {
        &self.sound
    }

    /// Sets how to tell which program keeps a device's own settings while it runs
    /// (`crate::vendors::managed_by` over the running processes). While a
    /// headset's maker's program runs, its settings ([`OPTION_GROUP_AUDIO`]) are
    /// neither changed nor sent again: the program sends its own by itself, and
    /// the two would only undo each other. The same goes for every setting of an
    /// Elgato Wave device while Wave Link runs ([`kept_by_maker`]).
    pub fn set_managed_by(&self, f: Arc<ManagedBy>) {
        *self.managed_by.lock().unwrap_or_else(|e| e.into_inner()) = Some(f);
    }

    /// The program that keeps the own settings of a device by `vendor` now.
    pub fn managed_by(&self, vendor: &str) -> Option<&'static str> {
        let f = self.managed_by.lock().unwrap_or_else(|e| e.into_inner()).clone();
        f.and_then(|f| f(vendor))
    }

    /// How the emergency service finds device `id` again (`guard/records.rs`):
    /// where it was opened, as far as its kind lets it be opened afresh.
    pub fn rescue_place(&self, id: &str) -> Option<crate::guard::records::Place> {
        use crate::guard::records::Place;
        let devices = self.lock();
        let d = devices.iter().find(|d| d.info.id == id)?;
        Some(match &d.origin {
            Origin::Virtual => Place::Virtual,
            Origin::Hid { path, ids, experimental, .. } => {
                Place::Hid { vid: ids.0, pid: ids.1, path: path.clone(), experimental: *experimental }
            }
            Origin::Maker { path: Some(path), ids, .. } => {
                Place::Hid { vid: ids.0, pid: ids.1, path: path.clone(), experimental: false }
            }
            Origin::Maker { path: None, .. } => Place::Other { what: "practice".into() },
            Origin::Aio { path, ids, experimental } => {
                Place::Aio { vid: ids.0, pid: ids.1, path: path.clone(), experimental: *experimental }
            }
            Origin::Usb { path, ids, experimental } => {
                Place::Usb { vid: ids.0, pid: ids.1, path: path.clone(), experimental: *experimental }
            }
            Origin::Wireless => Place::Wireless,
            Origin::Smbus => Place::Other { what: "the SMBus".into() },
            Origin::SuperIo => Place::Other { what: "the motherboard".into() },
            Origin::Firmware => Place::Other { what: "the BIOS".into() },
            Origin::Openrgb { .. } => Place::Other { what: "OpenRGB".into() },
            Origin::Network(_) => Place::Other { what: "the network".into() },
        })
    }

    /// Which manufacturers' packages the next scan opens devices with.
    pub fn set_makers(&self, makers: Vec<InUse>) {
        let mut now = self.makers.lock().unwrap_or_else(|e| e.into_inner());
        if now.len() == makers.len() && now.iter().zip(&makers).all(|(a, b)| a.same(b)) {
            return;
        }
        *now = Arc::new(makers);
        drop(now);
        // Other devices are Candela's now: the presence check reads them again.
        *self.hid_seen.lock().unwrap_or_else(|e| e.into_inner()) = HidSeen::default();
    }

    fn makers(&self) -> Arc<Vec<InUse>> {
        Arc::clone(&self.makers.lock().unwrap_or_else(|e| e.into_inner()))
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<Managed>> {
        self.devices.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn paused_ids(&self) -> BTreeSet<String> {
        self.paused.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn stopping(&self) -> std::sync::MutexGuard<'_, Vec<Stopping>> {
        self.stopping.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Stops every worker, waiting a bounded time for them to release their devices
    /// (each hands its fans back first). The list is empty afterwards; returned are the
    /// devices whose fans were handed back in the end ([`WorkerStatus::fans_left`]).
    pub fn stop_all(&self) -> Vec<String> {
        self.closed.store(true, Ordering::SeqCst);
        // Memory sticks count their hand-back's time from here, inside the wait below.
        candela_smbus::dram_lighting::service_stops();
        let devices = std::mem::take(&mut *self.lock());
        let said: Vec<_> = devices.iter().map(|d| (d.info.id.clone(), Arc::clone(&d.status))).collect();
        for d in &devices {
            d.mailbox.close();
        }
        let threads = devices
            .into_iter()
            .filter_map(|mut d| d.thread.take().map(|t| (d.said(), t)))
            .collect();
        let wait = self.timing.stop_wait;
        for (said, _) in join_within(threads, wait) {
            tracing::warn!("{said}: still busy {:.1} s after it was asked to stop; not waiting for it", wait.as_secs_f32());
        }
        said.into_iter().filter(|(_, status)| lock_status(status).fans_left).map(|(id, _)| id).collect()
    }

    /// The devices listed whose fans were handed back, as their workers say
    /// ([`WorkerStatus::fans_left`]).
    pub fn fans_left(&self) -> Vec<String> {
        self.lock().iter().filter(|d| lock_status(&d.status).fans_left).map(|d| d.info.id.clone()).collect()
    }

    /// Stops the workers of the devices `pick` chooses and waits for them (bounded).
    /// Their entries stay listed without a worker, unless they are dropped
    /// ([`Ending::Dropped`]). A worker that doesn't stop in time keeps its device counted
    /// as open.
    fn stop_where(&self, pick: impl Fn(&Managed) -> bool, ending: Ending) -> usize {
        let mut threads = Vec::new();
        let mut held = Vec::new();
        {
            let mut devices = self.lock();
            for d in devices.iter_mut().filter(|d| pick(d)) {
                if ending == Ending::Reopened {
                    d.mailbox.stop();
                } else {
                    d.mailbox.close();
                }
                if let Some(t) = d.thread.take() {
                    held.push((d.info.id.clone(), d.said(), d.origin.clone()));
                    threads.push((d.info.id.clone(), t));
                }
            }
            if ending == Ending::Dropped {
                devices.retain(|d| !pick(d));
            }
        }
        let n = threads.len();
        let wait = self.timing.stop_wait;
        for (id, t) in join_within(threads, wait) {
            let (said, origin) = held.iter().find(|(i, _, _)| *i == id).map_or_else(
                || (format!("{id:?}"), Origin::Virtual),
                |(_, n, o)| (n.clone(), o.clone()),
            );
            tracing::warn!(
                "{said}: still busy {:.1} s after it was asked to stop; not waiting for it",
                wait.as_secs_f32()
            );
            self.stopping().push(Stopping {
                id,
                name: said,
                path: origin.path().map(str::to_string),
                origin,
                thread: t,
            });
        }
        n
    }

    /// Closes device `id`, which stays listed. Whether it was let go of: its worker may
    /// still be busy when the wait for it is over.
    pub fn close(&self, id: &str) -> bool {
        self.stop_where(|d| d.info.id == id && d.running(), Ending::Closed);
        !self.letting_go().contains(id)
    }

    /// The user asked for an HP OMEN laptop's keyboard again (the "look for devices"
    /// button, its Reconnect, it or its module turned on again): after a call that
    /// failed or didn't answer, its driver may call the BIOS again at the next look.
    pub fn omen_look_again(&self) {
        (self.omen_again)();
    }

    /// The user's "Reconnect" for one device: its worker ends (waited for,
    /// bounded), dropping its driver and handle (an SMBus device's bus thread
    /// too), and it is marked as in trouble, so the user's rescan that follows
    /// opens it afresh (and renews what an SMBus device shares in the process, see
    /// `candela_smbus::DetectOptions::fresh`). `Err` for a device not listed,
    /// turned off, or handed back.
    pub fn close_to_reconnect(&self, id: &str, enabled: bool) -> Result<String, String> {
        if self.handed().ids.contains(id) {
            return Err("this device is handed back; take it back first".into());
        }
        let (name, said) = {
            let devices = self.lock();
            let Some(d) = devices.iter().find(|d| d.info.id == id) else {
                return Err(format!("no device {id}"));
            };
            (d.info.name.clone(), d.said())
        };
        if !enabled {
            return Err(format!("{said} is turned off; turn it on to open it again"));
        }
        tracing::info!("{said}: closed to be opened afresh (reconnect asked)");
        self.stop_where(|d| d.info.id == id && d.running(), Ending::Reopened);
        // In trouble until the rescan opens it: the rescan treats it as one to
        // open afresh, and its count of failures starts over.
        for d in self.lock().iter().filter(|d| d.info.id == id && !d.running()) {
            let mut s = lock_status(&d.status);
            s.state = WorkerState::Error;
            s.health = Health::Reconnecting;
            s.error = Some("reconnecting: opened afresh".into());
            s.retry_at = None;
            s.cycles = 0;
            s.fps = 0.0;
        }
        Ok(name)
    }

    /// Forgets the stopping workers that have ended now. A device taken back
    /// meanwhile is reconnecting from now on, whatever its old worker said last.
    fn reap(&self) {
        let done: Vec<Stopping> = {
            let mut stopping = self.stopping();
            let (done, left): (Vec<Stopping>, Vec<Stopping>) =
                stopping.drain(..).partition(|s| s.thread.is_finished());
            *stopping = left;
            done
        };
        if done.is_empty() {
            return;
        }
        let devices = self.lock();
        let returning = self.returning.lock().unwrap_or_else(|e| e.into_inner());
        for s in done {
            tracing::info!("{}: stopped after all", s.name);
            let _ = s.thread.join();
            if returning.contains_key(&s.id) {
                for d in devices.iter().filter(|d| d.info.id == s.id && !d.running()) {
                    let mut st = lock_status(&d.status);
                    st.state = WorkerState::Stopped;
                    st.health = Health::Reconnecting;
                    st.error = None;
                    st.retry_at = None;
                    st.cycles = 0;
                    st.fps = 0.0;
                }
            }
        }
    }

    /// Finds all devices from every enabled source and starts their workers. See
    /// [`DeviceManager::scan`]; this is a user's scan, returning its notes.
    #[cfg(test)]
    pub fn rescan(&self, cfg: &Config, ov: &Overrides, rules: &[DeviceRule]) -> Vec<String> {
        self.scan(cfg, ov, rules, &ScanKind::User).notes
    }

    /// Looks for devices and brings the list up to date, without disturbing what
    /// runs and hasn't changed:
    /// - devices whose source was turned off (demo, native drivers, experimental
    ///   drivers, their module, their OpenRGB server) are stopped and dropped;
    ///   turned-off devices are stopped and stay listed, and so are devices handed
    ///   back, which stay closed with their hardware (see `devices/handback.rs`);
    /// - devices that changed are stopped and opened again: those a device rule
    ///   opened when the rules changed, the wireless and iCUE LINK ones when the
    ///   components changed, the SMBus ones when their settings changed;
    /// - devices that aren't open are looked for (`kind` decides which) and started.
    ///   Nothing else is stopped for it: the SMBus devices that don't run are looked
    ///   for on the buses no running device uses.
    ///
    /// `rules`: device rules for the native HID scan (see `candela_drivers::rules`);
    /// a device one of them opens shows the rule's name.
    /// The port ids twins were given in this run, for the settings ([`Config::twins`]).
    pub fn twin_ids(&self) -> BTreeSet<String> {
        crate::state::lock(&self.twin_ids).iter().cloned().collect()
    }

    pub fn scan(&self, cfg: &Config, ov: &Overrides, rules: &[DeviceRule], kind: &ScanKind) -> Scanned {
        self.reap();
        let user = *kind == ScanKind::User;
        let mut notes = Vec::new();
        let mut changed = false;
        if self.closed.load(Ordering::SeqCst) {
            return Scanned::default();
        }
        let experimental = ov.experimental(cfg);
        let hid_on = ov.hid(cfg);
        let enabled = |d: &Managed| cfg.device(&d.info.id).enabled;
        // Devices handed back stay closed, and so does the hardware they held.
        let mut handed = self.handed();
        let is_handed = |d: &Managed| handed.ids.contains(&d.info.id);
        // Devices taken back whose old worker has ended since: whatever its kind,
        // this scan looks for them (see `devices/handback.rs`).
        let back_due = self.returning_due();
        let back = |o: &dyn Fn(&Origin) -> bool| {
            self.lock()
                .iter()
                .any(|d| back_due.contains(&d.info.id) && o(&d.origin))
        };
        // A Corsair stick that didn't answer before answers now (see
        // `devices/ram_retry.rs`): the memory bus is looked at again.
        let ram_again = hid_on && experimental && self.take_ram_again();
        // SMBus devices whose bus was lost and whose pause is over (see
        // `worker::Reopen::Bus`): their buses, and only theirs, are opened afresh,
        // unless a game holds their lighting still.
        let smbus_due: Vec<String> = if user || !hid_on || !experimental {
            Vec::new()
        } else {
            let now = Instant::now();
            self.lock()
                .iter()
                .filter(|d| {
                    d.origin == Origin::Smbus
                        && !d.running()
                        && !d.held
                        && enabled(d)
                        && !is_handed(d)
                        && {
                            let s = lock_status(&d.status);
                            s.health.reopens() && s.retry_at.is_none_or(|t| t <= now)
                        }
                })
                .map(|d| d.info.id.clone())
                .collect()
        };

        // What changed since the last scan.
        let registry = candela_core::products::component::registry();
        let (components_changed, smbus_changed) = {
            let mut mem = self.memory.lock().unwrap_or_else(|e| e.into_inner());
            mem.rules = rules.to_vec();
            let components_changed = mem.components.as_ref().is_some_and(|c| !Arc::ptr_eq(c, &registry));
            mem.components = Some(Arc::clone(&registry));
            // Only the SMBus settings themselves (the PawnIO module, its sleep mode,
            // the trusted ENE versions, the memory-stick families) change how a
            // running SMBus device works. Its driver's module or experimental drivers
            // turned off stop it (it is no longer admitted); turned on, the scan looks
            // for what is missing.
            let smbus_changed = mem.smbus.as_ref().is_some_and(|s| *s != cfg.smbus);
            mem.smbus = Some(cfg.smbus.clone());
            (components_changed, smbus_changed)
        };
        // Those that read the components when they open: the controllers that
        // pick a layout by what they report, and every device with parts on its
        // plain LED ports (the shared channel setup).
        let uses_components = |d: &Managed| {
            [
                candela_drivers::lianli_wireless::DRIVER,
                candela_drivers::corsair_icue_link::DRIVER,
                candela_drivers::corsair_commander_core::DRIVER,
            ]
            .contains(&d.info.driver.as_str())
                || d.setup.as_ref().is_some_and(has_parts)
        };
        let openrgb = ov.openrgb(cfg);
        let makers = self.makers();
        let admitted = |d: &Managed| match &d.origin {
            Origin::Virtual => ov.demo(cfg),
            // (A device a package takes over is no longer Candela's own driver's.)
            Origin::Hid { ids, .. } | Origin::Aio { ids, .. } | Origin::Usb { ids, .. }
                if crate::makers::found::takes(&makers, *ids) =>
            {
                false
            }
            Origin::Wireless if crate::makers::found::takes_any(&makers, &candela_drivers::lianli_wireless::IDS) => false,
            Origin::Maker { path, .. } => {
                (if path.is_some() { hid_on } else { ov.demo(cfg) }) && makers.iter().any(|m| m.driver() == d.info.driver)
            }
            Origin::Hid { experimental: x, .. }
            | Origin::Aio { experimental: x, .. }
            | Origin::Usb { experimental: x, .. } => {
                hid_on && (experimental || !x) && crate::modules::installed(cfg, &d.info.driver)
            }
            Origin::Wireless => {
                hid_on && experimental && crate::modules::installed(cfg, candela_drivers::lianli_wireless::DRIVER)
            }
            Origin::Smbus | Origin::SuperIo | Origin::Firmware => {
                hid_on && experimental && crate::modules::installed(cfg, &d.info.driver)
            }
            Origin::Openrgb { host, port } => openrgb.iter().any(|s| s.host == *host && s.port == *port),
            Origin::Network(light) => {
                (experimental || !light.kind.experimental()) && cfg.network_lights.iter().any(|l| l == light.as_ref())
            }
        };

        // Let go of what is gone, turned off or changed. The wireless controller's
        // clusters share its dongles, and the Super I/O chips are found together
        // (one look at the board), so each source's devices are opened together:
        // when one of them is to be opened again in a user's scan (turned on,
        // failed), the others are stopped to be opened with it. The SMBus devices
        // each have a bus of their own (a graphics card's I2C port, the chipset
        // SMBus): the buses of those that don't run are looked at, and the others go
        // on. An OpenRGB server's devices each have a connection of their own: the
        // server is asked again and only those that don't run are opened.
        {
            let devices = self.lock();
            changed |= devices.iter().any(|d| !admitted(d));
        }
        self.stop_where(|d| !admitted(d), Ending::Dropped);
        self.stop_where(|d| d.running() && (!enabled(d) || is_handed(d)), Ending::Closed);
        // A user's rescan opens afresh what runs but is in trouble (starting again
        // after an error, not answering, given up): its worker ends, dropping its
        // driver and handle (an SMBus device's bus thread too), and it is looked for
        // again below like any device that isn't open. Restarts inside the worker
        // reuse the same handle; this is what a restart of the service did. A
        // device whose lighting a game holds still is left to the game.
        // An SMBus device lost or in trouble that this scan opens: what the process
        // shares between opens is renewed for it (`candela_smbus::DetectOptions::fresh`).
        let smbus_fresh = !smbus_due.is_empty()
            || (user
                && self.lock().iter().any(|d| {
                    d.origin == Origin::Smbus
                        && !d.held
                        && enabled(d)
                        && !is_handed(d)
                        && troubled(&lock_status(&d.status))
                }));
        // One on that doesn't run because its old worker still lets go of it (stopped by
        // "Reconnect", or turned off and on again meanwhile) can't be opened now: it stays
        // listed as reconnecting and is opened once that worker has ended, as a device
        // taken back is (`devices/handback.rs`).
        if user {
            let letting_go = self.letting_go();
            let devices = self.lock();
            let mut returning = self.returning.lock().unwrap_or_else(|e| e.into_inner());
            for d in devices.iter().filter(|d| !d.running() && enabled(d) && !is_handed(d) && letting_go.contains(&d.info.id)) {
                returning.entry(d.info.id.clone()).or_insert(false);
            }
        }
        let troubled_ids: Vec<(String, Option<String>)> = if user {
            self.lock()
                .iter()
                .filter(|d| d.running() && !d.held && enabled(d) && !is_handed(d) && troubled(&lock_status(&d.status)))
                .map(|d| (d.info.id.clone(), d.origin.usb_path().map(str::to_string)))
                .collect()
        } else {
            Vec::new()
        };
        if !troubled_ids.is_empty() {
            let ids: Vec<&str> = troubled_ids.iter().map(|(id, _)| id.as_str()).collect();
            tracing::info!("{}: closed to be opened afresh (they were in trouble)", ids.join(", "));
            self.stop_where(|d| ids.contains(&d.info.id.as_str()), Ending::Reopened);
        }
        // While one of the wireless controller's clusters or the motherboard's fan
        // headers are handed back, their source isn't opened again or probed: the
        // maker's app (or the board) drives that hardware. An SMBus device handed
        // back has its bus left alone (`smbus_skip` below).
        let (wireless_handed, superio_handed, firmware_handed) = {
            let devices = self.lock();
            let any = |o: &Origin| devices.iter().any(|d| d.origin == *o && is_handed(d));
            (any(&Origin::Wireless), any(&Origin::SuperIo), any(&Origin::Firmware))
        };
        // The memory SMBus is one bus for the memory sticks on it (one device for
        // Corsair's, one for each of the other sticks), and one look at it finds them
        // all: when one of them is to be opened again, the others are stopped to be
        // opened with it (and those turned off don't keep the bus to themselves),
        // unless one of them is handed back, which leaves the bus to the maker's app.
        let (wireless_redo, superio_redo, ram_redo) = {
            let devices = self.lock();
            let waiting = |o: &dyn Fn(&Managed) -> bool| {
                devices.iter().any(|d| {
                    (user || back_due.contains(&d.info.id) || smbus_due.contains(&d.info.id))
                        && o(d)
                        && !d.running()
                        && enabled(d)
                        && !is_handed(d)
                })
            };
            let ram_handed = devices.iter().any(|d| on_memory_bus(d) && is_handed(d));
            (
                !wireless_handed && (waiting(&|d| d.origin == Origin::Wireless) || components_changed),
                !superio_handed && waiting(&|d| d.origin == Origin::SuperIo),
                !ram_handed && (waiting(&on_memory_bus) || ram_again),
            )
        };
        let redo = |d: &Managed| {
            let rule = matches!(&d.origin, Origin::Hid { rule: Some(r), .. } if !rules.contains(r));
            // Another version of its package is installed, or its fans may be driven now.
            let package = matches!(&d.origin, Origin::Maker { sha256, fans, .. }
                if !makers.iter().any(|m| m.package.sha256 == *sha256 && m.fans == *fans));
            let shared = match &d.origin {
                Origin::Wireless => wireless_redo,
                Origin::Smbus => smbus_changed || (ram_redo && on_memory_bus(d)),
                Origin::SuperIo => superio_redo,
                _ => false,
            };
            rule || package || shared || (components_changed && uses_components(d))
        };
        if self.stop_where(|d| d.running() && redo(d), Ending::Reopened) > 0 {
            tracing::info!("devices whose rules, components, settings or companions changed are opened again");
        }

        // What to look for, and what is open (or still letting go) already.
        // Automatic scans leave alone what Candela gave up on or holds off.
        let now = Instant::now();
        let held = |d: &Managed| !user && lock_status(&d.status).holds_off(now);
        let (running, mut owned_paths, reconnecting_ids, alive_kinds, smbus_skip) = {
            let devices = self.lock();
            let running: HashSet<String> = devices
                .iter()
                .filter(|d| d.running())
                .filter_map(|d| d.origin.path().map(str::to_string))
                .collect();
            let mut owned = running.clone();
            for d in devices.iter() {
                if let Some(p) = d
                    .origin
                    .path()
                    .filter(|_| !enabled(d) || is_handed(d) || (!d.running() && held(d)))
                {
                    owned.insert(p.to_string());
                }
            }
            owned.extend(handed.paths.iter().cloned());
            for s in self.stopping().iter() {
                if let Some(p) = &s.path {
                    owned.insert(p.clone());
                }
            }
            let reconnecting: HashSet<(u16, u16)> = devices
                .iter()
                .filter(|d| {
                    !d.running()
                        && enabled(d)
                        && !is_handed(d)
                        && d.health().reopens()
                        && !held(d)
                })
                .filter_map(|d| match &d.origin {
                    Origin::Hid { ids, .. }
                    | Origin::Maker { ids, .. }
                    | Origin::Aio { ids, .. }
                    | Origin::Usb { ids, .. } => Some(*ids),
                    _ => None,
                })
                .collect();
            let alive = |o: &dyn Fn(&Origin) -> bool| {
                devices.iter().any(|d| d.running() && o(&d.origin))
                    || self.stopping().iter().any(|s| o(&s.origin))
            };
            let kinds = AliveKinds {
                wireless: alive(&|o| *o == Origin::Wireless),
                superio: alive(&|o| *o == Origin::SuperIo),
                firmware: alive(&|o| *o == Origin::Firmware),
                openrgb_stopping: self
                    .stopping()
                    .iter()
                    .filter_map(|s| match &s.origin {
                        Origin::Openrgb { host, port } => Some((host.clone(), *port)),
                        _ => None,
                    })
                    .collect(),
                openrgb_running: devices.iter().filter(|d| d.running()).fold(HashMap::new(), |mut m, d| {
                    if let Origin::Openrgb { host, port } = &d.origin {
                        m.entry((host.clone(), *port)).or_insert_with(Vec::new).push(d.info.clone());
                    }
                    m
                }),
                reconnecting_wireless: devices.iter().any(|d| {
                    !d.running()
                        && d.origin == Origin::Wireless
                        && d.health() == Health::Reconnecting
                        && !held(d)
                        && !is_handed(d)
                }),
                reconnecting_openrgb: devices
                    .iter()
                    .filter(|d| {
                        !d.running()
                            && d.health() == Health::Reconnecting
                            && !held(d)
                            && !is_handed(d)
                    })
                    .filter_map(|d| match &d.origin {
                        Origin::Openrgb { host, port } => Some((host.clone(), *port)),
                        _ => None,
                    })
                    .collect(),
                ids: devices.iter().filter(|d| d.running()).map(|d| d.info.id.clone()).collect(),
            };
            // The SMBus devices whose buses a scan leaves alone: those that run,
            // still let go, are turned off (but for the memory sticks looked for
            // again together) or handed back, and, in an automatic scan, those
            // Candela gave up on or holds off.
            // A lost bus waiting out its pause, or held still for a game, is left
            // alone by automatic scans too.
            let resting = |d: &Managed| {
                !user && d.origin == Origin::Smbus && !d.running() && d.health().reopens() && !smbus_due.contains(&d.info.id)
            };
            let smbus_skip: Vec<String> = devices
                .iter()
                .filter(|d| {
                    d.origin == Origin::Smbus
                        && (d.running()
                            || (!enabled(d) && !(ram_redo && on_memory_bus(d)))
                            || is_handed(d)
                            || held(d)
                            || resting(d))
                })
                .map(|d| d.info.id.clone())
                .chain(
                    self.stopping()
                        .iter()
                        .filter(|s| s.origin == Origin::Smbus)
                        .map(|s| s.id.clone()),
                )
                .collect();
            (running, owned, reconnecting, kinds, smbus_skip)
        };

        // What old workers still let go of.
        let busy: HashSet<String> =
            self.stopping().iter().filter_map(|s| s.origin.usb_path().map(str::to_string)).collect();

        let mut found: Vec<Found> = Vec::new();
        // What the devices device rules opened show, by device id.
        let mut rule_names: HashMap<String, RuleName> = HashMap::new();
        let mut experimental_found = Vec::new();
        let mut present_paths: Option<HashSet<String>> = None;
        // A Palit or Gainward card its maker's driver hands to Windows' Dynamic Lighting.
        let mut windows_lights_card = false;

        // Demo devices never go away: only a user's scan looks for them (or one for
        // a demo device taken back).
        if (user || back(&|o| *o == Origin::Virtual)) && ov.demo(cfg) {
            for d in VirtualDevice::demo_set() {
                if !alive_kinds.ids.contains(&d.info().id) && !handed.ids.contains(&d.info().id) {
                    found.push(Found {
                        device: demo_device(d),
                        source: DeviceSource::Virtual,
                        origin: Origin::Virtual,
                    });
                }
            }
        }

        // The packages' products, on practice devices.
        if user && ov.demo(cfg) {
            let skip = |id: &str| alive_kinds.ids.contains(id) || handed.ids.contains(id);
            for by in makers.iter() {
                for d in crate::makers::found::practice(by, &skip) {
                    match d {
                        Ok(device) => {
                            let origin = Origin::Maker {
                                path: None,
                                ids: (0, 0),
                                sha256: by.package.sha256.clone(),
                                fans: by.fans,
                            };
                            found.push(Found { device, source: DeviceSource::Virtual, origin });
                        }
                        Err(e) => {
                            tracing::warn!("practice device: {e:?}");
                            notes.push(e);
                        }
                    }
                }
            }
        }

        // HID paths the native drivers opened, to skip the same devices in OpenRGB.
        let mut native_paths: Vec<String> = running.iter().cloned().collect();
        // What this scan tries to open on USB, and whether that works; and what the drivers
        // that find their devices themselves are told to open.
        let mut tried: Vec<Try> = Vec::new();
        let told: RefCell<Vec<(String, Known)>> = RefCell::default();
        let tell = |path: &str, known: Known, wanted: bool| {
            if wanted {
                told.borrow_mut().push((path.to_string(), known));
            }
            wanted
        };
        let by_driver = |driver: &str| Known::by_driver(cfg, driver, &alive_kinds.ids);
        // The HID interfaces listed, when they could be.
        let mut ifaces: Vec<scan::Iface> = Vec::new();
        if hid_on && self.usb {
            match candela_drivers::hid_util::search::list_all() {
                Ok(mut api) => {
                    if !experimental {
                        experimental_found = experimental_present(&api, rules, &makers);
                        // The Lian Li wireless controller, the FLEX fans' own cable, the
                        // Elgato Wave devices and Corsair's older Asetek coolers are raw
                        // USB, not HID (the Wave Neo has a HID interface as well, so it may
                        // be named twice).
                        experimental_found.extend(candela_drivers::lianli_wireless::present());
                        experimental_found.extend(candela_drivers::lianli_flex_usb::present());
                        experimental_found.extend(candela_drivers::elgato_wave::present());
                        experimental_found.extend(candela_drivers::asetek::present());
                        // The AXi power supplies, found by their place on USB.
                        experimental_found.extend(candela_drivers::corsair_axi::present());
                        // So are the HYTE hubs and the MOZA wheel bases, on their
                        // serial ports.
                        experimental_found.extend(candela_drivers::serial_port::present());
                        // USB headsets, in a user's scan: what the sound system says
                        // without their controls.
                        if user && crate::modules::installed(cfg, sound::DRIVER) {
                            match self.sound.look(false, Vec::new()) {
                                Ok(look) => experimental_found.extend(
                                    sound::headsets(&look.functions, rules, &makers).map(|f| format!("{} (USB headset)", f.name)),
                                ),
                                Err(e) => tracing::debug!("USB headsets: {e}"),
                            }
                        }
                        experimental_found.sort();
                        experimental_found.dedup();
                        if !experimental_found.is_empty() {
                            notes.push(format!(
                                "Found but not opened, because their drivers are experimental \
                                 (turn on experimental drivers to use them): {}",
                                experimental_found.join(", ")
                            ));
                        }
                    }
                    ifaces = hid_interfaces(&api, cfg, ov, rules, &makers, true);
                    present_paths = Some(ifaces.iter().map(|i| i.path.clone()).collect());
                    windows_lights_card = api
                        .device_list()
                        .any(|d| d.product_string().is_some_and(candela_smbus::palit_gpu::lit_by_windows));
                    // What each interface is, for what goes together when a device
                    // is handed back; every interface of a physical device handed
                    // back stays closed, under whatever path it has now; and so does
                    // hardware handed back that turns up elsewhere (`claim`).
                    self.memory.lock().unwrap_or_else(|e| e.into_inner()).seen = ifaces
                        .iter()
                        .map(|i| (i.path.clone(), handback::Seen::of(i)))
                        .collect();
                    owned_paths.extend(
                        ifaces
                            .iter()
                            .filter(|i| i.usb.as_ref().is_some_and(|k| handed.keys.contains(k)))
                            .map(|i| i.path.clone()),
                    );
                    let claimed = handback::claim(&mut handed.models, &ifaces, &owned_paths);
                    if !claimed.is_empty() {
                        self.learn(&handed.models);
                        owned_paths.extend(claimed);
                    }
                    let wanted = |i: &scan::Iface| match kind {
                        ScanKind::User => true,
                        ScanKind::Auto { new } => new.contains(&i.path) || reconnecting_ids.contains(&(i.vid, i.pid)),
                    };
                    // The manufacturers' devices first, opened from the list as it is now.
                    let kept = scan::kept(&ifaces, &owned_paths);
                    let claims = crate::makers::found::claims(&makers, &api);
                    let ours = |c: &&crate::makers::found::Claim| {
                        !kept.contains(&c.path) && ifaces.iter().any(|i| i.path == c.path && wanted(i))
                    };
                    for c in claims.iter().filter(ours) {
                        self.take_maker(c, Some(&api), cfg, kind).join(
                            &mut notes,
                            &mut found,
                            &mut tried,
                            &mut native_paths,
                            &mut rule_names,
                        );
                    }
                    let scope = scan::hid_scope(&ifaces, &owned_paths, &wanted);
                    if !scope.ids.is_empty() {
                        let _ = api.reset_devices();
                        for &(vid, pid) in &scope.ids {
                            if let Err(e) = candela_drivers::hid_util::search::add(&mut api, vid, pid) {
                                notes.push(format!("USB HID: listing {vid:04x}:{pid:04x}: {e}"));
                            }
                        }
                        let opts = candela_drivers::DetectOptions {
                            experimental,
                            disabled_drivers: crate::modules::not_installed(cfg),
                            rules: rules.to_vec(),
                            // What Candela keeps is left alone, so a running twin of
                            // a new device (same ids) runs on undisturbed.
                            // So is what a manufacturer's package has, under whatever path.
                            skip_paths: ifaces
                                .iter()
                                .filter(|i| crate::makers::found::takes(&makers, (i.vid, i.pid)))
                                .map(|i| i.path.clone())
                                .chain(owned_paths.iter().cloned())
                                .collect(),
                        };
                        self.take_hid(candela_drivers::detect(&api, &opts), &ifaces, cfg, kind)
                            .join(&mut notes, &mut found, &mut tried, &mut native_paths, &mut rule_names);
                        let _ = candela_drivers::hid_util::search::refresh(&mut api);
                    }
                    // AIO lighting and cooling (Galahad II LCD / Vision, HydroShift II
                    // LCD) and the Universal Screen's ring. The AIOs' share the AIO's
                    // USB connection with the LCD screen, which keeps running across
                    // this rescan; nothing is opened until a lighting mode or a fan
                    // channel needs it, so finding one that runs already costs nothing
                    // (it is dropped).
                    let aio_opts = candela_lcd::DetectOptions {
                        experimental,
                        disabled_drivers: crate::modules::not_installed(cfg),
                        skip_ids: crate::makers::found::taken(&makers),
                        ..Default::default()
                    };
                    for d in candela_lcd::detect_lighting(&api, &aio_opts) {
                        tried.push(Try {
                            path: d.location.clone(),
                            opened: d.result.is_ok(),
                            known: Some(by_driver(d.supported.driver)),
                        });
                        let wanted = match kind {
                            ScanKind::User => true,
                            ScanKind::Auto { new } => {
                                new.contains(&d.location) || reconnecting_ids.contains(&(d.supported.vid, d.supported.pid))
                            }
                        };
                        match d.result {
                            Ok(dev) if !wanted || alive_kinds.ids.contains(&dev.info().id) || owned_paths.contains(&d.location) => {}
                            Ok(dev) => {
                                native_paths.push(d.location.clone());
                                found.push(Found {
                                    device: dev,
                                    source: DeviceSource::Hid,
                                    origin: Origin::Aio {
                                        path: d.location,
                                        ids: (d.supported.vid, d.supported.pid),
                                        experimental: d.supported.experimental,
                                    },
                                });
                            }
                            Err(e) => {
                                let name = format!("{} {}", d.supported.vendor, d.supported.name);
                                self.say_unopened(&d.location, &name, &e, false);
                                notes.push(format!("{name}: {e}"));
                            }
                        }
                    }
                }
                Err(e) => {
                    notes.push(format!("USB HID unavailable: {e}"));
                    if let ScanKind::Auto { new } = kind {
                        tried.extend(new.iter().map(|path| Try { path: path.clone(), opened: false, known: None }));
                    }
                }
            }
            // The manufacturers' devices on raw USB and serial ports, each by its place.
            for c in &crate::makers::found::wired(&makers) {
                if let Some(present) = present_paths.as_mut() {
                    present.insert(c.path.clone());
                }
                let wanted = match kind {
                    ScanKind::User => true,
                    ScanKind::Auto { new } => new.contains(&c.path) || reconnecting_ids.contains(&c.ids),
                };
                if wanted && !owned_paths.contains(&c.path) {
                    self.take_maker(c, None, cfg, kind).join(
                        &mut notes,
                        &mut found,
                        &mut tried,
                        &mut native_paths,
                        &mut rule_names,
                    );
                }
            }
            // A package's device is no other driver's.
            let free = |ids: (u16, u16)| !crate::makers::found::takes(&makers, ids);
            // Lian Li wireless fans: their L-Wireless SYNC controller is raw USB
            // (WinUSB on Windows), not HID, and its driver is experimental. Its
            // clusters share the controller's dongles: it is opened when none runs.
            let wireless_on = crate::modules::installed(cfg, candela_drivers::lianli_wireless::DRIVER)
                && !crate::makers::found::takes_any(&makers, &candela_drivers::lianli_wireless::IDS);
            let wireless_wanted = match kind {
                ScanKind::User => true,
                ScanKind::Auto { new } => alive_kinds.reconnecting_wireless || unopened::asked(new, unopened::WIRELESS),
            };
            if experimental
                && wireless_on
                && !alive_kinds.wireless
                && !wireless_handed
                && wireless_wanted
            {
                let wireless = candela_drivers::lianli_wireless::detect();
                let opened = !wireless.devices.is_empty();
                if opened || !candela_drivers::lianli_wireless::present().is_empty() {
                    tried.push(Try {
                        path: unopened::WIRELESS.to_string(),
                        opened,
                        known: Some(by_driver(candela_drivers::lianli_wireless::DRIVER)),
                    });
                }
                notes.extend(wireless.notes);
                found.extend(wireless.devices.into_iter().map(|d| Found {
                    device: d,
                    source: DeviceSource::Hid,
                    origin: Origin::Wireless,
                }));
            }
            if !wireless_on || wireless_handed {
                // Also when none of its devices ran, which would have said so.
                candela_drivers::lianli_wireless::leave();
            }
            // Lian Li's FLEX fans on their own USB cable, each cable opened on its
            // own. After the wireless controller, which may drive the same fans: the
            // cable's device then sends nothing for as long as it does.
            if experimental && crate::modules::installed(cfg, candela_drivers::lianli_flex_usb::DRIVER) {
                let wanted = |path: &str, ids: (u16, u16)| {
                    let wanted = free(ids)
                        && !owned_paths.contains(path)
                        && match kind {
                            ScanKind::User => true,
                            ScanKind::Auto { new } => new.contains(path) || reconnecting_ids.contains(&ids),
                        };
                    tell(path, by_driver(candela_drivers::lianli_flex_usb::DRIVER), wanted)
                };
                let flex = candela_drivers::lianli_flex_usb::detect(&wanted);
                notes.extend(flex.notes);
                if let Some(present) = present_paths.as_mut() {
                    present.extend(flex.present);
                }
                found.extend(flex.devices.into_iter().map(|f| Found {
                    device: f.device,
                    source: DeviceSource::Hid,
                    origin: Origin::Usb {
                        path: f.path,
                        ids: f.ids,
                        experimental: true,
                    },
                }));
            }
            // Elgato Wave microphones and interfaces: raw USB control transfers on
            // Linux, and on Windows the first-generation models through Elgato's
            // driver library (elsewhere nothing is looked for), each one opened on
            // its own. One that runs, or is held back, is not opened again.
            if experimental && crate::modules::installed(cfg, candela_drivers::elgato_wave::DRIVER) {
                let wanted = |path: &str, ids: (u16, u16)| {
                    let wanted = free(ids)
                        && !owned_paths.contains(path)
                        && match kind {
                            ScanKind::User => true,
                            ScanKind::Auto { new } => new.contains(path) || reconnecting_ids.contains(&ids),
                        };
                    tell(path, Known::default(), wanted)
                };
                let wave = candela_drivers::elgato_wave::detect(&wanted);
                notes.extend(wave.notes);
                if let Some(present) = present_paths.as_mut() {
                    present.extend(wave.present);
                }
                found.extend(wave.devices.into_iter().map(|f| Found {
                    device: f.device,
                    source: DeviceSource::Hid,
                    origin: Origin::Usb {
                        path: f.path,
                        ids: f.ids,
                        experimental: true,
                    },
                }));
            }
            // Corsair's older Asetek coolers: raw USB bulk transfers on Linux, raw USB
            // or Silicon Labs' library on Windows (elsewhere nothing is looked for),
            // each opened on its own by its place. One that runs, or is held back, is
            // not opened again.
            if experimental && crate::modules::installed(cfg, candela_drivers::asetek::DRIVER) {
                let wanted = |path: &str, ids: (u16, u16)| {
                    let wanted = free(ids)
                        && !owned_paths.contains(path)
                        && match kind {
                            ScanKind::User => true,
                            ScanKind::Auto { new } => new.contains(path) || reconnecting_ids.contains(&ids),
                        };
                    tell(path, by_driver(candela_drivers::asetek::DRIVER), wanted)
                };
                let coolers = candela_drivers::asetek::detect(&wanted);
                notes.extend(coolers.notes);
                if let Some(present) = present_paths.as_mut() {
                    present.extend(coolers.present);
                }
                found.extend(coolers.devices.into_iter().map(|f| Found {
                    device: f.device,
                    source: DeviceSource::Hid,
                    origin: Origin::Usb {
                        path: f.path,
                        ids: f.ids,
                        experimental: true,
                    },
                }));
            }
            // Corsair's AXi power supplies, read only: on Linux through the serial port
            // Linux's own driver makes or raw USB, on Windows through Silicon Labs'
            // library from Corsair's driver or WinUSB, each by its place on USB. One
            // that runs, or is held back, is not opened again.
            if experimental && crate::modules::installed(cfg, candela_drivers::corsair_axi::DRIVER) {
                let wanted = |path: &str, ids: (u16, u16)| {
                    let wanted = free(ids)
                        && !owned_paths.contains(path)
                        && match kind {
                            ScanKind::User => true,
                            ScanKind::Auto { new } => new.contains(path) || reconnecting_ids.contains(&ids),
                        };
                    tell(path, by_driver(candela_drivers::corsair_axi::DRIVER), wanted)
                };
                let axi = candela_drivers::corsair_axi::detect(&wanted);
                notes.extend(axi.notes);
                if let Some(present) = present_paths.as_mut() {
                    present.extend(axi.present);
                }
                found.extend(axi.devices.into_iter().map(|f| Found {
                    device: f.device,
                    source: DeviceSource::Hid,
                    origin: Origin::Usb {
                        path: f.path,
                        ids: f.ids,
                        experimental: true,
                    },
                }));
            }
            // HYTE's hubs and MOZA's wheel bases, on USB serial ports found by their
            // exact USB ids: each opened on its own, by its port, and never one that
            // runs or is held back. A port another program holds gives a note.
            if experimental {
                let wanted = |driver: &str, port: &candela_drivers::serial_port::UsbPort| {
                    let wanted = crate::modules::installed(cfg, driver)
                        && free((port.vid, port.pid))
                        && !owned_paths.contains(&port.path)
                        && match kind {
                            ScanKind::User => true,
                            ScanKind::Auto { new } => {
                                new.contains(&port.path) || reconnecting_ids.contains(&(port.vid, port.pid))
                            }
                        };
                    tell(&port.path, Known::by_ids(cfg, &[port.device_id(driver)]), wanted)
                };
                let serial = candela_drivers::serial_port::detect(&wanted);
                notes.extend(serial.notes);
                if let Some(present) = present_paths.as_mut() {
                    present.extend(serial.present);
                }
                found.extend(serial.devices.into_iter().map(|f| Found {
                    device: f.device,
                    source: DeviceSource::Hid,
                    origin: Origin::Usb {
                        path: f.path,
                        ids: f.ids,
                        experimental: true,
                    },
                }));
            }
        }
        #[cfg(test)]
        if hid_on && let Some(usb) = &self.usb_stand_in {
            ifaces = usb.ifaces();
            present_paths = Some(ifaces.iter().map(|i| i.path.clone()).collect());
            self.take_hid(usb.detect(kind, &owned_paths, &reconnecting_ids), &ifaces, cfg, kind)
                .join(&mut notes, &mut found, &mut tried, &mut native_paths, &mut rule_names);
        }
        tried.extend(told.take().into_iter().map(|(path, known)| {
            let opened = found.iter().any(|f| f.origin.path() == Some(path.as_str()));
            Try { path, opened, known: Some(known) }
        }));
        // One in trouble whose worker still hasn't let go of it couldn't even be tried: it
        // is opened once that has ended.
        for (id, path) in &troubled_ids {
            if let Some(path) = path.as_ref().filter(|p| busy.contains(*p) && !tried.iter().any(|t| t.path == **p)) {
                let known = Some(Known::by_ids(cfg, std::slice::from_ref(id)));
                tried.push(Try { path: path.clone(), opened: false, known });
            }
        }
        // Left alone: the devices that run, are turned off or handed back, with all of
        // their interfaces, but not what is still let go of.
        owned_paths.retain(|p| !busy.contains(p));
        let kept = scan::kept(&ifaces, &owned_paths);
        let wireless_kept = wireless_handed || self.lock().iter().any(|d| d.running() && d.origin == Origin::Wireless);
        let left = |path: &str| if path == unopened::WIRELESS { wireless_kept } else { kept.contains(path) };
        self.tried(&tried, &left, kind, Instant::now());
        if hid_on {
            // Graphics card and RAM lighting over SMBus/I²C. Covered by the same
            // native-drivers switch, and nothing is probed unless experimental
            // drivers are on. Only in a user's scan (or one for an SMBus device taken
            // back, or, for their buses alone, devices whose bus was lost:
            // `smbus_due`), and never on the bus of a device that runs, still lets
            // go, is turned off or handed back (`smbus_skip`): what runs goes on
            // undisturbed, and what is handed back is left to its maker's app.
            let smbus_back = back(&|o| *o == Origin::Smbus);
            if user || smbus_back || ram_again || !smbus_due.is_empty() {
                // Other makers' memory sticks are looked for only by the makers the
                // firmware's memory table names, and it says how many Corsair
                // sticks should answer: Windows gives it here, on Linux
                // candela-smbus reads the kernel's copy.
                #[cfg(windows)]
                let memory_table = (experimental
                    && ((cfg.smbus.dram_lighting.any()
                        && crate::modules::installed(cfg, candela_smbus::dram_lighting::DRIVER))
                        || crate::modules::installed(cfg, candela_smbus::corsair_dram::DRIVER)))
                .then(crate::system::win::smbios)
                .flatten();
                #[cfg(not(windows))]
                let memory_table = None;
                let mut disabled_drivers = crate::modules::not_installed(cfg);
                if windows_lights_card && crate::modules::installed(cfg, candela_smbus::palit_gpu::DRIVER) {
                    disabled_drivers.push(candela_smbus::palit_gpu::DRIVER.into());
                    notes.push("Palit/Gainward graphics card: lit by Windows' Dynamic Lighting; left alone".into());
                }
                let smbus = (self.smbus_detect)(&candela_smbus::DetectOptions {
                    experimental,
                    disabled_drivers,
                    settings: cfg.smbus.clone(),
                    skip: smbus_skip,
                    memory_table,
                    // Looking again for memory sticks only: nothing else.
                    only_ram: ram_again && !user && !smbus_back && smbus_due.is_empty(),
                    // Lost buses opened afresh: those buses only (and the memory
                    // bus, when its sticks are looked for again too).
                    only: if user || smbus_back || smbus_due.is_empty() {
                        Vec::new()
                    } else {
                        let mut only = smbus_due.clone();
                        if ram_again {
                            only.push(format!("{}:{}", candela_smbus::corsair_dram::DRIVER, candela_smbus::RAM_BUS));
                        }
                        only
                    },
                    fresh: smbus_fresh,
                });
                notes.extend(smbus.notes);
                if smbus.corsair_looked {
                    self.ram_looked(smbus.corsair_missing, Instant::now());
                }
                found.extend(smbus.devices.into_iter().map(|d| Found {
                    device: d,
                    source: DeviceSource::Smbus,
                    origin: Origin::Smbus,
                }));
            }
            // The motherboard's fan headers (Super I/O): experimental, and only with
            // their module installed, which only the user does. One look at the board
            // finds every chip (the running ones were stopped above when one is to
            // be opened again), only in a user's scan. Nothing is written to a header
            // until fan control sets it.
            let superio_on = crate::modules::installed(cfg, candela_sensors::superio::DRIVER);
            if user && experimental && superio_on && !alive_kinds.superio && superio_handed {
                notes.push("The motherboard's fan headers aren't looked for while they are handed back".to_string());
            }
            if user && experimental && superio_on && !alive_kinds.superio && !superio_handed {
                let (devices, superio_notes) = candela_sensors::superio::devices();
                notes.extend(superio_notes);
                found.extend(devices.into_iter().map(|d| Found {
                    device: d,
                    source: DeviceSource::SuperIo,
                    origin: Origin::SuperIo,
                }));
            }
            // The keyboard light of an HP OMEN laptop, through its BIOS (on Linux the
            // files of a kernel module that isn't Linux's own): experimental, with its
            // module installed, only in a user's scan, and never while it runs, lets
            // go, is handed back or is turned off (looking for it asks the BIOS).
            // Nothing is written until a colour is. After a call that failed or didn't
            // answer the look answers at once, asking nothing, until the user asks.
            let omen = candela_drivers::hp_omen_laptop::DRIVER;
            let omen_off = self.lock().iter().any(|d| d.origin == Origin::Firmware && !enabled(d));
            self.omen_waits.store(false, Ordering::SeqCst);
            if user
                && experimental
                && crate::modules::installed(cfg, omen)
                && !alive_kinds.firmware
                && !firmware_handed
                && !omen_off
            {
                let omen = (self.omen_detect)();
                self.omen_waits.store(omen.ended.is_some(), Ordering::SeqCst);
                notes.extend(omen.notes);
                found.extend(omen.device.map(|d| Found {
                    device: d,
                    source: DeviceSource::Hid,
                    origin: Origin::Firmware,
                }));
            }
            // USB headsets through the system's sound devices (`devices/sound.rs`):
            // experimental, with their module installed. A headset no driver knows
            // becomes a device of its own; one a driver knows gets the controls its
            // driver has no setting for beside that driver's, when its driver's device
            // is opened. The sound system is asked in a user's scan, and in an
            // automatic one only for a USB sound device that came or a headset due
            // to be opened again; one look per scan, guarded.
            let sound_on = experimental && crate::modules::installed(cfg, sound::DRIVER);
            let sound_waiting = self.lock().iter().any(|d| {
                d.info.driver == sound::DRIVER
                    && !d.running()
                    && enabled(d)
                    && !is_handed(d)
                    && matches!(&d.origin, Origin::Usb { ids, .. } if reconnecting_ids.contains(ids))
            });
            let sound_wanted = sound_on
                && match kind {
                    ScanKind::User => true,
                    ScanKind::Auto { new } => sound_waiting || new.iter().any(|p| self.sound.is_sound(p)),
                };
            let brand: Vec<String> = found
                .iter()
                .filter(|f| sound_on && f.device.info().kind == candela_core::DeviceKind::Headset)
                .filter(|f| matches!(f.origin, Origin::Hid { .. }))
                .filter_map(|f| f.origin.path().map(str::to_string))
                .collect();
            if sound_wanted || !brand.is_empty() {
                match self.sound.look(true, brand) {
                    Ok(look) => {
                        found = found.into_iter().map(|f| self.with_controls(f, &look)).collect();
                        if sound_wanted {
                            self.headsets(&look, (rules, &makers), kind, (&owned_paths, &reconnecting_ids), &mut found);
                        }
                    }
                    Err(e) => notes.push(format!("USB headsets: {e}")),
                }
            }
        }

        for server in &openrgb {
            let key = (server.host.clone(), server.port);
            // A user's scan always asks the server (devices may have appeared in
            // OpenRGB since), and so does an automatic one while one of its devices
            // is to be opened again; the devices that run go on. Not while one is
            // still letting go of its controller.
            // One that hasn't answered yet (it starts after Candela at login) is
            // asked again every 30 seconds, with a short limit.
            let again = !user && self.openrgb_again_due(&key, Instant::now());
            let wanted = user || again || alive_kinds.reconnecting_openrgb.contains(&key);
            if !wanted || alive_kinds.openrgb_stopping.contains(&key) {
                continue;
            }
            let mut opts = candela_openrgb::OpenRgbOptions {
                host: server.host.clone(),
                port: server.port,
                ..Default::default()
            };
            if again {
                opts.timeout = OPENRGB_AGAIN_LIMIT;
            }
            let answer = (self.openrgb_connect)(&opts);
            {
                let mut unanswered = crate::state::lock(&self.openrgb_unanswered);
                match &answer {
                    Ok(_) => drop(unanswered.remove(&key)),
                    Err(_) => drop(unanswered.insert(key.clone(), Instant::now())),
                }
            }
            match answer {
                Ok(devs) => {
                    let total = devs.len();
                    let running = alive_kinds.openrgb_running.get(&key).map_or(&[][..], Vec::as_slice);
                    for d in not_running_openrgb(devs, running) {
                        match native_duplicate(&d.info().location, &native_paths) {
                            Some(path) => notes.push(format!(
                                "OpenRGB: skipped {}, Candela's own driver already runs it ({path})",
                                d.info().said()
                            )),
                            None => found.push(Found {
                                device: d,
                                source: DeviceSource::Openrgb,
                                origin: Origin::Openrgb {
                                    host: server.host.clone(),
                                    port: server.port,
                                },
                            }),
                        }
                    }
                    notes.push(format!(
                        "OpenRGB {:?}, port {}: {total} devices",
                        server.host, server.port
                    ));
                }
                Err(e) => notes.push(format!("OpenRGB {:?}, port {}: {e:#}", server.host, server.port)),
            }
        }

        // Lights on the network open from the settings without asking the network
        // anything: their workers reach them (see candela_net). A user's scan opens
        // those that ended; any scan opens those just added. Those whose driver is
        // experimental (Philips Hue) wait for experimental drivers.
        let mut held_back = Vec::new();
        for light in &cfg.network_lights {
            if light.kind.experimental() && !experimental {
                held_back.push(format!("{:?} ({})", light.name, light.kind.name()));
                continue;
            }
            let known = self.lock().iter().any(|d| d.info.id == light.id);
            if alive_kinds.ids.contains(&light.id)
                || handed.ids.contains(&light.id)
                || (!user && known && !back_due.contains(&light.id))
            {
                continue;
            }
            match candela_net::open(light) {
                Ok(device) => found.push(Found {
                    device,
                    source: DeviceSource::Network,
                    origin: Origin::Network(Box::new(light.clone())),
                }),
                Err(e) => notes.push(format!("{:?} ({:?}): {e}", light.name, light.host)),
            }
        }
        if !held_back.is_empty() {
            notes.push(format!(
                "Not opened, because their drivers are experimental (turn on experimental drivers to use them): {}",
                held_back.join(", ")
            ));
            experimental_found.extend(held_back);
        }

        changed |= self.settle(found, cfg, user, &rule_names, present_paths.as_ref(), &mut notes);
        self.looked_for(&back_due);
        self.bus_looked_for(&smbus_due);
        let mut devices = self.lock();
        if user || changed {
            tracing::info!("{} devices active", devices.iter().filter(|d| d.running()).count());
        }
        // A rule may have changed while we scanned.
        Self::apply_paused(&mut devices, &self.paused_ids());
        self.apply_held(&mut devices);
        drop(devices);
        *self
            .experimental_found
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = experimental_found;
        // Scans repeat themselves (a user's runs each time a device is turned off
        // or on): only what is new goes to the log, repeats to the debug log.
        let mut mem = self.memory.lock().unwrap_or_else(|e| e.into_inner());
        for n in &notes {
            let new = if user { !mem.logged.contains(n) } else { !mem.auto_notes.contains(n) };
            if new {
                tracing::info!("{n}");
                // Notes are few; one that names changing numbers mustn't make it grow
                // for ever.
                if mem.logged.len() >= 1000 {
                    mem.logged.clear();
                }
                mem.logged.insert(n.clone());
            } else {
                tracing::debug!("{n}");
            }
        }
        if !user {
            mem.auto_notes.clone_from(&notes);
        }
        Scanned { notes, changed }
    }

    /// Opens a device of a manufacturer's package.
    fn take_maker(
        &self,
        c: &crate::makers::found::Claim,
        api: Option<&hidapi::HidApi>,
        cfg: &Config,
        kind: &ScanKind,
    ) -> HidFound {
        let mut out = HidFound::default();
        let opened = c.open(api, false);
        let known = Known::by_driver(cfg, &c.by.driver(), &HashSet::new());
        out.tried.push(Try { path: c.path.clone(), opened: opened.is_ok(), known: Some(known) });
        match opened {
            Ok(device) => out.found.push(Found {
                device,
                source: DeviceSource::Hid,
                origin: Origin::Maker {
                    path: Some(c.path.clone()),
                    ids: c.ids,
                    sha256: c.by.package.sha256.clone(),
                    fans: c.by.fans,
                },
            }),
            Err(e) => {
                let name = format!("{} {}", c.by.package.manifest.name, c.product.name);
                self.log_unopened(kind, &name, &c.path, &e);
                self.say_unopened(&c.path, &name, &e, false);
                out.notes.push(format!("{name}: {e}"));
            }
        }
        out
    }

    /// Takes what the HID drivers found among `ifaces`: the devices to start, what is
    /// known of those that weren't opened, and what the log and the user hear.
    fn take_hid(
        &self,
        detected: Vec<candela_drivers::Detected>,
        ifaces: &[scan::Iface],
        cfg: &Config,
        kind: &ScanKind,
    ) -> HidFound {
        let mut out = HidFound::default();
        for d in detected {
            out.notes.extend(d.notes);
            let (vendor, name) = (d.supported.vendor, d.supported.name);
            let takes = candela_drivers::opening_takes(d.supported.driver).then_some(vendor);
            let busy = d.result.as_ref().err().is_some_and(|why| candela_drivers::opens_later(why));
            out.tried.push(Try {
                path: d.path.clone(),
                opened: d.result.is_ok(),
                known: Some(Known { takes, busy, ..Known::by_ids(cfg, &d.ids) }),
            });
            match d.result {
                Ok(dev) => {
                    if let Some(m) = &d.rule {
                        out.notes.push(rule_note(m));
                        out.names.push((dev.info().id.clone(), RuleName::of(&m.rule)));
                    }
                    let ids = ifaces.iter().find(|i| i.path == d.path).map_or((0, 0), |i| (i.vid, i.pid));
                    out.found.push(Found {
                        device: dev,
                        source: DeviceSource::Hid,
                        origin: Origin::Hid {
                            path: d.path,
                            ids,
                            experimental: d.supported.experimental,
                            rule: d.rule.map(|m| m.rule),
                        },
                    });
                }
                Err(e) => {
                    let full = format!("{vendor} {name}");
                    self.log_unopened(kind, &full, &d.path, &e);
                    self.say_unopened(&d.path, d.rule.as_ref().map_or(&full, |m| &m.rule.name), &explain(vendor, &e), busy);
                    out.notes.push(match &d.rule {
                        Some(m) => format!("{vendor} {name} (the device rule {:?}, as {}): {e}", m.rule.id, m.known.name),
                        None => format!("{vendor} {name}: {}", explain(vendor, &e)),
                    });
                }
            }
        }
        out
    }

    /// After a look at lost buses (`smbus_due`): a device not running again (its
    /// bus still lost, or it wasn't found) counts one more try and waits the next,
    /// longer pause; after [`worker::MAX_BUS_TRIES`] it is given up.
    fn bus_looked_for(&self, smbus_due: &[String]) {
        if smbus_due.is_empty() {
            return;
        }
        let now = Instant::now();
        for d in self.lock().iter().filter(|d| smbus_due.contains(&d.info.id) && !d.running()) {
            let mut s = lock_status(&d.status);
            if !s.health.reopens() {
                continue;
            }
            let tries = s.cycles + 1;
            let why = s
                .last_error
                .clone()
                .map(|e| e.split("; Candela opens its bus afresh").next().unwrap_or_default().to_string())
                .unwrap_or_else(|| "its bus was lost".into());
            if tries >= worker::MAX_BUS_TRIES {
                drop(s);
                worker::give_up_bus(&d.status, &d.said(), tries, &format!("{why}; not found when its bus was opened afresh"));
                continue;
            }
            let pause = worker::bus_pause(&self.timing, tries);
            tracing::info!(
                "{}: not found when its bus was opened afresh; the next try in {} (try {tries} of {})",
                d.said(),
                worker::plain(pause),
                worker::MAX_BUS_TRIES
            );
            s.cycles = tries;
            s.retry_at = Some(now + pause);
            s.error = Some(format!(
                "{why}; not found when its bus was opened afresh; Candela tries again in {}",
                worker::plain(pause)
            ));
        }
    }

    /// Takes what a scan found: each device takes the place of its entry (opened
    /// again) or joins the list, once if it was found twice, and one that runs
    /// already (a duplicate) is dropped, as is, in automatic scans, one turned off or
    /// one Candela gave up on or holds off (its handles keep failing: see
    /// `WorkerStatus::holds_off`). A device opened again keeps
    /// its counts, last error and failed handles in a row; a user's scan starts the
    /// latter afresh. A user's scan then drops the devices that went away and
    /// weren't found again, and turned-off ones whose interface is gone
    /// (`present`: the HID interfaces now, when known). Devices still gone wait
    /// longer for their next attempt. Returns whether the list changed.
    fn settle(
        &self,
        mut found: Vec<Found>,
        cfg: &Config,
        user: bool,
        rule_names: &HashMap<String, RuleName>,
        present: Option<&HashSet<String>>,
        notes: &mut Vec<String>,
    ) -> bool {
        let mut changed = false;
        let paused = self.paused_ids();
        // A device handed back that a scan finds anyway (an OpenRGB server lists it
        // again) stays closed, and listed.
        let handed = self.handed().ids;
        let carried: HashMap<String, WorkerStatus> = {
            let devices = self.lock();
            let now = Instant::now();
            // Two of one driver that report one serial number: each other one gets its
            // USB port in its id.
            // One whose port id is known keeps it, whatever order they are listed in.
            let mut given_out = crate::state::lock(&self.twin_ids);
            let (twinned, given) = twin::tell_apart(
                found,
                |id, at| devices.iter().any(|d| d.info.id == id && d.running() && d.info.location != at),
                |port| {
                    given_out.contains(port)
                        || cfg.twins.contains(port)
                        || cfg.devices.contains_key(port)
                        || cfg.fans.contains_key(port)
                        || devices.iter().any(|d| d.info.id == port)
                },
            );
            found = twinned;
            given_out.extend(given);
            drop(given_out);
            // A device found twice (a server listed twice) is started once. An
            // automatic scan also leaves a turned-off device's entry as it is (an
            // OpenRGB server asked for another device lists it again): replacing it
            // would change nothing but rebuild the lighting. (One turned off while it
            // was away is still looked for: its fresh entry ends that.)
            let mut seen: HashMap<String, String> = HashMap::new();
            found.retain(|f| {
                let info = f.device.info();
                let id = &info.id;
                let leave = |d: &Managed| {
                    let off = !cfg.device(id).enabled && !d.health().reopens();
                    d.running() || (!user && (off || lock_status(&d.status).holds_off(now)))
                };
                // Two devices that report one serial number: only one can be told
                // from the other's settings, so only one is driven.
                let twin = seen.get(id).is_some_and(|at| *at != info.location)
                    || devices.iter().any(|d| d.info.id == *id && d.running() && d.info.location != info.location);
                if twin && matches!(f.origin, Origin::Hid { .. }) {
                    notes.push(format!(
                        "{}: a second one with the same serial number ({}) isn't used; Candela can't tell the two apart",
                        info.said(),
                        info.serial.as_deref().unwrap_or("none"),
                    ));
                }
                let first = !seen.contains_key(id);
                seen.entry(id.clone()).or_insert_with(|| info.location.clone());
                first
                    && !handed.contains(id)
                    && !devices.iter().any(|d| d.info.id == *id && leave(d))
            });
            devices
                .iter()
                .filter(|d| !d.running())
                .map(|d| {
                    let troubled = matches!(d.health(), Health::Reconnecting | Health::Failed | Health::NotAnswering);
                    let old = lock_status(&d.status);
                    // How its last worker left its fans: fan control may not have seen that
                    // yet, as the worker often ended in this very scan.
                    let mut carried =
                        WorkerStatus { fans_left: old.fans_left, fans_owed: old.fans_owed, ..Default::default() };
                    if troubled {
                        carried.reconnects = old.reconnects + 1;
                        carried.panics = old.panics;
                        carried.last_error = old.last_error.clone();
                        if !user {
                            (carried.cycles, carried.stuck) = (old.cycles, old.stuck);
                        }
                    }
                    (d.info.id.clone(), carried)
                })
                .collect()
        };
        // What Candela's own driver opened now isn't driven through OpenRGB any longer.
        let own: Vec<String> = found.iter().filter_map(|f| f.origin.path().map(str::to_string)).collect();
        let twice = |d: &Managed| {
            d.running() && matches!(d.origin, Origin::Openrgb { .. }) && native_duplicate(&d.info.location, &own).is_some()
        };
        for d in self.lock().iter().filter(|d| twice(d)) {
            notes.push(format!("{}: Candela's own driver runs it now, no longer OpenRGB", d.said()));
        }
        changed |= self.stop_where(twice, Ending::Dropped) > 0;
        let managed_by = |vendor: &str| self.managed_by(vendor);
        let mut managed = start_found(
            found,
            cfg,
            &paused,
            &carried,
            rule_names,
            self.timing,
            &self.wake,
            &self.for_now,
            &self.still,
            &managed_by,
            notes,
        );
        let mut devices = self.lock();
        // A new worker never takes the place of one that runs, which would go on
        // driving its device unseen: such a worker (finds of running devices were
        // dropped above, so only one started meanwhile) is stopped again below. So is what a
        // scan opened while Candela stops (`stop_all` says so before it takes the list).
        let closed = self.closed.load(Ordering::SeqCst);
        let mut spare: Vec<Arc<Mailbox>> = Vec::new();
        for m in managed.drain(..) {
            if closed {
                spare.push(Arc::clone(&m.mailbox));
                devices.push(m);
                continue;
            }
            match devices.iter().position(|d| d.info.id == m.info.id) {
                Some(i) if devices[i].running() => {
                    tracing::warn!("{}: found again while it runs; the new worker is stopped", m.said());
                    spare.push(Arc::clone(&m.mailbox));
                    devices.push(m);
                }
                Some(i) => {
                    changed = true;
                    if carried.get(&m.info.id).is_some_and(|c| c.reconnects > 0) {
                        tracing::info!("{}: opened again", m.said());
                    }
                    devices[i] = m;
                }
                None => {
                    changed = true;
                    devices.push(m);
                }
            }
        }
        if user {
            let before = devices.len();
            let letting_go = self.letting_go();
            let makers = self.makers();
            devices.retain(|d| {
                d.running()
                    || handed.contains(&d.info.id)
                    // It gets new firmware (makers/firmware.rs), and restarts meanwhile.
                    || d.packaged.as_ref().is_some_and(|p| makers.iter().any(|m| m.updates(&d.info.driver, &p.product)))
                    // Taken back and not open again (`devices/handback.rs`).
                    || self.keeps_returning(&d.info.id, d.origin.path(), present, &letting_go)
                    // Given up, while its driver waits for the user to ask for it.
                    || (d.origin == Origin::Firmware && self.omen_waits.load(Ordering::SeqCst))
                    || (!cfg.device(&d.info.id).enabled
                        && match (d.origin.path(), present) {
                            (Some(p), Some(present)) => present.contains(p),
                            _ => true,
                        })
            });
            changed |= devices.len() != before;
        }
        let now = Instant::now();
        // (An SMBus device waiting for its lost bus keeps its own pauses: see
        // `DeviceManager::bus_looked_for`.) So does one that stopped answering, is still
        // plugged in and couldn't be opened.
        let there = |d: &Managed| d.origin.path().is_some_and(|p| present.is_some_and(|l| l.contains(p)));
        for d in devices.iter_mut().filter(|d| {
            !d.running()
                && d.origin != Origin::Smbus
                && (d.health() == Health::Reconnecting || (d.health() == Health::NotAnswering && there(d)))
        }) {
            let mut s = lock_status(&d.status);
            // Its one try after a sleep came, and it isn't open: given up again.
            if s.woke_try && s.retry_at.is_some_and(|t| t <= now) {
                tracing::info!("{}: its try after the sleep didn't open it; given up again", d.said());
                (s.health, s.retry_at, s.woke_try) = (Health::Failed, None, false);
                continue;
            }
            if s.retry_at.is_some_and(|t| t <= now) {
                d.retry_wait = (d.retry_wait * 2).min(RETRY_MAX);
            }
            // A longer pause its failing handles earned stays.
            let next = now + d.retry_wait;
            s.retry_at = Some(s.retry_at.map_or(next, |t| t.max(next)));
        }
        drop(devices);
        if !spare.is_empty() {
            self.stop_where(|d| spare.iter().any(|s| Arc::ptr_eq(s, &d.mailbox)), Ending::Dropped);
        }
        changed
    }

    /// Devices the last rescan found but didn't open because their drivers are
    /// experimental and experimental drivers are off, by name.
    pub fn experimental_found(&self) -> Vec<String> {
        self.experimental_found
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// The names of the devices with lights that Candela doesn't drive now, so the
    /// lights off leave them as they are: paused for another program by an
    /// automatic profile rule, handed back to their own lighting, or playing only
    /// effects of their own. Candela sends them nothing: that would take them away
    /// from what they were left to.
    pub fn lit_anyway(&self) -> Vec<String> {
        let handed = self.handed().ids;
        let mut names: Vec<String> = self
            .lock()
            .iter()
            .filter(|d| d.zones.iter().any(|z| z.led_count > 0))
            .filter(|d| !d.caps.output.lit() || d.paused || handed.contains(&d.info.id))
            .map(|d| d.info.name.clone())
            .collect();
        names.dedup();
        names
    }

    /// Pauses exactly the devices with these ids and resumes all others. The set
    /// is kept and applied again after every rescan.
    pub fn set_paused(&self, ids: &BTreeSet<String>) {
        let mut devices = self.lock();
        *self.paused.lock().unwrap_or_else(|e| e.into_inner()) = ids.clone();
        Self::apply_paused(&mut devices, ids);
    }

    fn apply_paused(devices: &mut [Managed], ids: &BTreeSet<String>) {
        for d in devices {
            let want = ids.contains(&d.info.id);
            if want == d.paused {
                continue;
            }
            d.paused = want;
            if d.thread.is_some() {
                tracing::info!(
                    "{}: {}",
                    d.said(),
                    if want { "paused while a game runs" } else { "resumed" }
                );
                d.mailbox
                    .post_command(if want { Command::Pause } else { Command::Resume });
            }
        }
    }

    /// Hands a frame drawn now to a device's worker (see [`DeviceManager::post_at`]).
    #[cfg(test)]
    pub fn post_frame(&self, index: usize, frame: Vec<Rgb>) {
        let key = self.lock().get(index).map(|d| d.key);
        if let Some(key) = key {
            self.post_at(key, Show::Frame(frame), Instant::now());
        }
    }

    /// Whether, since it was last asked, a device turned into one that only takes lighting
    /// that stands still, or into another kind (a lamp that says whether it keeps its
    /// colours once it is connected): the engine's list of devices is older then.
    pub fn output_changed(&self) -> bool {
        let mut changed = false;
        for d in self.lock().iter_mut() {
            d.take_live();
            let still = d.caps.output.still().is_some();
            changed |= std::mem::replace(&mut d.was_still, still) != still;
        }
        changed
    }

    /// The key frames for each device are addressed by ([`DeviceManager::post_fine_at`]),
    /// by device id. A key stays with its device for as long as it is listed,
    /// whatever a scan drops before it; a device opened anew gets a new one.
    pub fn frame_keys(&self) -> HashMap<String, u64> {
        self.lock().iter().map(|d| (d.info.id.clone(), d.key)).collect()
    }

    /// [`DeviceManager::post_fine_at`] for a device that doesn't dither.
    #[cfg(test)]
    pub fn post_at(&self, key: u64, show: Show, at: Instant) {
        self.post_fine_at(key, show, None, at);
    }

    /// Hands a frame to a device's worker (key from [`DeviceManager::frame_keys`]),
    /// drawn for the moment `at` (the render loop's): a device slower than the
    /// render loop is shown the lighting for the moment its write goes out, drawn
    /// between two frames (see `worker::Sampler`), from `fine` if it dithers (see
    /// [`Posted::fine`]). Or an effect of its own to play. Paused and held devices
    /// get nothing, and neither does a device that is no longer listed.
    pub fn post_fine_at(&self, key: u64, show: Show, fine: Option<Vec<[u16; 3]>>, at: Instant) {
        // The engine dimmed the frame already (`Engine::set_dim`); the level is kept
        // for the look while the PC sleeps, a share of the scene's own colours.
        let k = f32::from_bits(self.dim.load(Ordering::Relaxed));
        if let Some(d) = self.lock().iter_mut().find(|d| d.key == key).filter(|d| !d.paused && !d.held) {
            d.frame_dim = k;
            // One it plays by itself needs no frames: a hold may begin with it.
            let level = match &show {
                Show::Frame(frame) => hold::level(frame),
                Show::Own(_) => u8::MAX,
            };
            let before = d.level.replace(level);
            match show {
                Show::Frame(frame) => d.mailbox.post_frame_at(frame, fine, at),
                Show::Own(play) => d.mailbox.post_play(play),
            }
            if d.waits.is_some() && d.mailbox.shown_for(self.timing.shown) && hold::bright_enough(before, d.level) {
                d.hold(true);
            }
        }
    }

    /// The devices that play uploaded loops and take frames now (not paused, not
    /// failed): their key (as in [`DeviceManager::frame_keys`]), the frames a
    /// second a cycle for them should have (their live rate), and how often they
    /// were started (a device started again needs its loop again).
    pub fn cycle_devices(&self) -> Vec<(u64, f32, u64)> {
        self.lock()
            .iter()
            .filter(|d| d.cycles && !d.paused && !d.held && d.running())
            .map(|d| (d.key, d.caps.output.max_fps().unwrap_or(20.0), lock_status(&d.status).starts))
            .collect()
    }

    /// How many frames a second the devices want from the render loop now: the
    /// fastest live rate of those that take frames as they come (running, neither
    /// paused nor held), `unknown` for one that tells none. `None` when no device
    /// takes frames as they come: one that only takes lighting that stands still gets
    /// a frame once the lighting has settled (a time, not a count of frames), and
    /// devices the engine doesn't light get none.
    pub fn frame_rate(&self, unknown: f32) -> Option<f32> {
        self.lock()
            .iter()
            .filter(|d| !d.paused && !d.held && d.running() && d.caps.output.still().is_none() && d.caps.output.lit())
            .map(|d| d.caps.output.max_fps().filter(|f| f.is_finite() && *f > 0.0).unwrap_or(unknown))
            .reduce(f32::max)
    }

    /// Hands a device that plays loops one cycle of its lighting, or why there is
    /// none (see [`Device::offer_cycle`]).
    pub fn post_cycle(&self, key: u64, cycle: Result<LightCycle, String>) {
        if let Some(d) = self.lock().iter().find(|d| d.key == key).filter(|d| d.cycles && !d.paused && !d.held) {
            d.mailbox.post_cycle(cycle);
        }
    }

    /// The lighting at `factor` of its brightness from now on (1: as the scene has
    /// it, 0: dark), without touching the brightness setting: the screen went off
    /// or the PC was locked (see `session_events.rs`). The render loop hands it to
    /// the engine (`Engine::set_dim`), which scales the light with the brightness;
    /// a change wakes it.
    pub fn set_dim(&self, factor: f32) {
        let factor = if factor.is_finite() { factor.clamp(0.0, 1.0) } else { 1.0 };
        let before = f32::from_bits(self.dim.swap(factor.to_bits(), Ordering::Relaxed));
        if before != factor {
            tracing::info!("lighting at {:.0} % of the scene's brightness", factor * 100.0);
            self.wake.wake();
        }
    }

    /// Sets what the motherboards Candela doesn't know by name look like (see
    /// [`board_drawing`]), by device id; boards left out are drawn as ATX boards.
    pub fn set_board_shapes(&self, shapes: HashMap<String, BoardShape>) {
        *lock_boards(&self.boards) = shapes;
    }

    pub fn dim(&self) -> f32 {
        f32::from_bits(self.dim.load(Ordering::Relaxed))
    }

    /// Changes a resizable zone's LED count on the device's own thread.
    pub fn resize_zone(&self, id: &str, zone: usize, leds: usize) -> Result<Vec<ZoneInfo>, String> {
        let shape = self.resize_shape(id, zone, leds)?;
        let zones = shape.zones.clone();
        self.store_shape(id, shape);
        Ok(zones)
    }

    /// Keeps a device's shape as its worker read it back.
    fn store_shape(&self, id: &str, shape: DeviceShape) {
        if let Some(d) = self.lock().iter_mut().find(|d| d.info.id == id) {
            d.zones = shape.zones;
            d.caps = shape.caps;
            d.options = shape.options;
            d.drawing = shape.drawing;
            d.setup = shape.setup;
            d.fan_channels = shape.fan_channels;
            d.battery = shape.battery;
            d.sleep = shape.sleep;
            d.own_effects = shape.own_effects;
            d.count = shape.count;
            // Newer than the shape: the worker drops what came before it.
            d.take_live();
        }
    }

    fn resize_shape(&self, id: &str, zone: usize, leds: usize) -> Result<DeviceShape, String> {
        let rx = {
            let devices = self.lock();
            let d = devices
                .iter()
                .find(|d| d.info.id == id)
                .ok_or_else(|| format!("no device {id}"))?;
            if !d.running() {
                return Err("the device is not running (disabled or failed)".into());
            }
            let (tx, rx) = mpsc::channel();
            d.mailbox.post_command(Command::Resize {
                zone,
                leds,
                reply: tx,
            });
            rx
        };
        rx.recv_timeout(REPLY_TIMEOUT)
            .map_err(|_| "device did not answer".to_string())?
    }

    /// Changes a device's structured setup on its own thread, and returns the value
    /// now in effect (what to save). When the device is not running, the value is
    /// only checked, to be applied when it is next opened.
    pub fn set_setup(&self, id: &str, value: &Value) -> Result<Value, SetupError> {
        let rx = {
            let mut devices = self.lock();
            let d = devices
                .iter_mut()
                .find(|d| d.info.id == id)
                .ok_or_else(|| SetupError::NotFound(format!("no device {id}")))?;
            let Some(setup) = &mut d.setup else {
                return Err(SetupError::NotFound(format!("{} has no setup", d.info.name)));
            };
            if !d.thread.as_ref().is_some_and(|t| !t.is_finished()) {
                // Checked against the limits the device gave when it last ran.
                let checked = candela_core::products::check_setup(&setup.kind, value, Some(&setup.limits))
                    .map_err(SetupError::Invalid)?;
                setup.value = checked.clone();
                return Ok(checked);
            }
            let (tx, rx) = mpsc::channel();
            d.mailbox.post_command(Command::SetSetup {
                value: value.clone(),
                reply: tx,
            });
            rx
        };
        let shape = rx
            .recv_timeout(REPLY_TIMEOUT)
            .map_err(|_| SetupError::Invalid("device did not answer".into()))?
            .map_err(SetupError::Invalid)?;
        let applied = shape.setup.as_ref().map(|s| s.value.clone()).unwrap_or(Value::Null);
        self.store_shape(id, shape);
        Ok(applied)
    }

    /// Changes a driver option; `None` restores the option's default.
    ///
    /// A running device applies it on its own thread, then its zones and options
    /// are read back. When the device is not running, or `save_only` is set, the
    /// value is only checked against the option's description (and normalised), to
    /// be applied when the device is next opened.
    ///
    /// A headset's own settings ([`OPTION_GROUP_AUDIO`]), and an Elgato Wave
    /// device's ([`kept_by_maker`]), can't be changed while its maker's program
    /// keeps them ([`DeviceManager::managed_by`]). One the headset forgets when it
    /// is switched off (not `on_device`) and can't take now (it is off or out of
    /// range) is kept all the same: the change says why it is
    /// [`OptionChange::pending`], and the driver sends it when the headset is back.
    /// So is one the headset keeps itself, when its driver says that it sends it
    /// later ([`sent_later`]).
    pub fn set_option(
        &self,
        id: &str,
        key: &str,
        value: Option<Value>,
        save_only: bool,
    ) -> Result<OptionChange, String> {
        let (rx, sent, kept) = {
            let mut devices = self.lock();
            let d = devices
                .iter_mut()
                .find(|d| d.info.id == id)
                .ok_or_else(|| format!("no device {id}"))?;
            d.take_live();
            let live = d.running() && !save_only;
            let name = d.said();
            let vendor = d.info.vendor.clone();
            let driver = d.info.driver.clone();
            let option = d
                .options
                .iter_mut()
                .find(|o| o.key == key)
                .ok_or_else(|| format!("{name} has no option {key}"))?;
            if kept_by_maker(&driver, option)
                && let Some(app) = self.managed_by(&vendor)
            {
                return Err(format!(
                    "{app} keeps {name}'s settings while it runs: quit it to change them in Candela"
                ));
            }
            let value = value.unwrap_or_else(|| option.default.clone());
            let on_device = option.on_device;
            if !live && on_device {
                return Err(format!(
                    "{name} keeps {} itself: turn the device on to change it",
                    option.label
                ));
            }
            if !live {
                let value = option.check(&value).map_err(|e| e.to_string())?;
                option.value = value.clone();
                return Ok(OptionChange {
                    value,
                    on_device,
                    zones_changed: false,
                    pending: None,
                });
            }
            let kept = audio_setting(option).then(|| option.clone());
            let (tx, rx) = mpsc::channel();
            d.mailbox.post_command(Command::SetOption {
                key: key.to_string(),
                value: value.clone(),
                reply: tx,
            });
            (rx, value, kept)
        };
        let reply = rx
            .recv_timeout(REPLY_TIMEOUT)
            .map_err(|_| "device did not answer".to_string())?;
        let shape = match (reply, kept) {
            (Ok(shape), _) => shape,
            // The driver wasn't told: nothing would send it later.
            (Err(e), _) if e == worker::ASLEEP => return Err(e),
            (Err(e), Some(option)) if !option.on_device || sent_later(&e) => {
                // The headset can't take it now: kept as the value in effect, to be
                // sent when it is back (the driver keeps it too).
                let value = option.check(&sent).map_err(|_| e.clone())?;
                let mut devices = self.lock();
                if let Some(o) = devices
                    .iter_mut()
                    .find(|d| d.info.id == id)
                    .and_then(|d| d.options.iter_mut().find(|o| o.key == key))
                {
                    o.value = value.clone();
                }
                return Ok(OptionChange {
                    value,
                    on_device: option.on_device,
                    zones_changed: false,
                    pending: Some(e),
                });
            }
            (Err(e), _) => return Err(e),
        };
        let value = shape
            .options
            .iter()
            .find(|o| o.key == key)
            .map(|o| o.value.clone())
            .unwrap_or(sent);
        let zones_changed = self
            .lock()
            .iter()
            .find(|d| d.info.id == id)
            .is_some_and(|d| d.zones != shape.zones || d.drawing != shape.drawing || d.own_effects != shape.own_effects);
        let on_device = shape.options.iter().any(|o| o.key == key && o.on_device);
        self.store_shape(id, shape);
        Ok(OptionChange {
            value,
            on_device,
            zones_changed,
            pending: None,
        })
    }

    /// Has a running device read again what it keeps itself (a mouse's settings and
    /// battery), on its own thread, and keeps the shape it reads back.
    pub fn refresh(&self, id: &str) -> Result<(), String> {
        let rx = {
            let devices = self.lock();
            let d = devices
                .iter()
                .find(|d| d.info.id == id)
                .ok_or_else(|| format!("no device {id}"))?;
            if !d.running() {
                return Err("the device is not running (turned off, or it failed)".into());
            }
            let (tx, rx) = mpsc::channel();
            d.mailbox.post_command(Command::Refresh { reply: tx });
            rx
        };
        let shape = rx
            .recv_timeout(REPLY_TIMEOUT)
            .map_err(|_| "device did not answer".to_string())??;
        self.store_shape(id, shape);
        Ok(())
    }

    /// Lights the first LEDs of a port of a running device so the user can count them
    /// (`(port, LEDs)`), or ends that (`None`). It ends by itself after two minutes, and
    /// before anything else changes the device. Nothing is saved.
    pub fn count_leds(&self, id: &str, port: Option<(usize, usize)>) -> Result<(), SetupError> {
        let rx = {
            let devices = self.lock();
            let d = devices
                .iter()
                .find(|d| d.info.id == id)
                .ok_or_else(|| SetupError::NotFound(format!("no device {id}")))?;
            if !d.running() {
                // Nothing is lit then.
                return match port {
                    None => Ok(()),
                    Some(_) => Err(SetupError::Invalid("the device is not running (turned off, or it failed)".into())),
                };
            }
            let (tx, rx) = mpsc::channel();
            d.mailbox.post_command(Command::Count { port, reply: tx });
            rx
        };
        rx.recv_timeout(REPLY_TIMEOUT)
            .map_err(|_| SetupError::Invalid("device did not answer".into()))?
            .map_err(SetupError::Invalid)
    }

    /// Has a running device read what is plugged into it ("Detect connected
    /// devices"), on its own thread. Only reads: nothing is set or saved on it.
    pub fn detect(&self, id: &str) -> Result<candela_core::Attached, AskError> {
        const CANT: &str = "this device can't tell what is plugged into it";
        self.ask(id, |d| d.detection.reads, CANT, REPLY_TIMEOUT, |reply| Command::Detect { reply })
    }

    /// Has a running keyboard read or change what its keys do, on its own thread,
    /// between two frames of its lighting (see `crate::keyboards::stored`).
    pub fn keys(&self, id: &str, job: stored::Job) -> Result<stored::Done, AskError> {
        const CANT: &str = "Candela can't change what this device's keys do";
        self.ask(id, |d| d.keeps_keys, CANT, KEYS_TIMEOUT, |reply| Command::Keys { job, reply })
    }

    /// Has a running device press a button of its own page, draw one of its areas (the
    /// answer is what it drew) or take a click on one.
    pub fn page(&self, id: &str, ask: PageAsk) -> Result<Vec<candela_core::page::Shape>, AskError> {
        use candela_core::page::Item;
        let there = |i: &Item| match (&ask, i) {
            (PageAsk::Press(button), Item::Button { key, .. }) => key == button,
            (PageAsk::Draw(area), Item::Area { id, .. }) => id == area,
            (PageAsk::Touch(t), Item::Area { id, touch, .. }) => *touch && *id == t.area,
            _ => false,
        };
        let has = |d: &Managed| d.page.iter().flat_map(|p| &p.sections).flat_map(|s| &s.items).any(there);
        let there = self.lock().iter().find(|d| d.info.id == id).ok_or(AskError::NoDevice).map(has)?;
        const CANT: &str = "the device has no page with that";
        match self.ask(id, |_| there, CANT, REPLY_TIMEOUT, |reply| Command::Page { ask, reply })? {
            PageDone::Drawn(shapes) => Ok(shapes),
            PageDone::Shape(shape) => {
                self.store_shape(id, *shape);
                Ok(Vec::new())
            }
        }
    }

    /// Asks a running device something and waits for its answer. `able`: whether it can
    /// be asked that, `cant` the words for when it can't.
    fn ask<T>(
        &self,
        id: &str,
        able: impl Fn(&Managed) -> bool,
        cant: &str,
        wait: Duration,
        command: impl FnOnce(mpsc::Sender<Result<T, String>>) -> Command,
    ) -> Result<T, AskError> {
        let rx = {
            let devices = self.lock();
            let d = devices.iter().find(|d| d.info.id == id).ok_or(AskError::NoDevice)?;
            if !able(d) {
                return Err(AskError::Unsupported(cant.into()));
            }
            if !d.running() {
                return Err(AskError::Failed("the device is not running (turned off, or it failed)".into()));
            }
            let (tx, rx) = mpsc::channel();
            d.mailbox.post_command(command(tx));
            rx
        };
        rx.recv_timeout(wait)
            .map_err(|_| AskError::Failed("device did not answer".into()))?
            .map_err(AskError::Failed)
    }

    pub fn snapshot(&self) -> Vec<DeviceSnapshot> {
        let now = Instant::now();
        let handed = self.handed().ids;
        // Taken back and not looked for yet (see `devices/handback.rs`).
        let returning: HashSet<String> = self
            .returning
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|(_, looked)| !**looked)
            .map(|(id, _)| id.clone())
            .collect();
        let letting_go = if handed.is_empty() && returning.is_empty() {
            HashSet::new()
        } else {
            self.letting_go()
        };
        let mut devices = self.lock();
        let boards = lock_boards(&self.boards);
        devices
            .iter_mut()
            .enumerate()
            .map(|(index, d)| {
                d.take_live();
                let mut status = lock_status(&d.status).clone();
                if returning.contains(&d.info.id) && !d.running() {
                    // Reconnecting now (it is due, see `reconnect_due`) until a scan
                    // opens it, also while its old worker still lets go (and
                    // whatever that worker says last).
                    status.state = if letting_go.contains(&d.info.id) {
                        WorkerState::Stopping
                    } else {
                        WorkerState::Stopped
                    };
                    status.health = Health::Reconnecting;
                    status.error = None;
                    status.retry_at = Some(now);
                    status.fps = 0.0;
                }
                if handed.contains(&d.info.id) {
                    // Handed back: stopping while its old worker still lets go (it
                    // may still set the fans' exit speeds), then stopped, whatever
                    // the worker said last (it ends "reconnecting" when the maker's
                    // app took the device first).
                    status.state = if letting_go.contains(&d.info.id) {
                        WorkerState::Stopping
                    } else {
                        WorkerState::Stopped
                    };
                    status.health = Health::Off;
                    status.error = None;
                    status.retry_at = None;
                    status.fps = 0.0;
                }
                status.retry_in_s = status
                    .retry_at
                    .filter(|_| status.health.reopens())
                    .map(|t| t.saturating_duration_since(now).as_secs_f32());
                let (zones, drawing) = dressed(&d.info, d.zones.clone(), d.drawing.as_ref(), boards.get(&d.info.id));
                DeviceSnapshot {
                    index,
                    info: d.info.clone(),
                    by_rule: d.by_rule(),
                    zones,
                    caps: d.caps.clone(),
                    options: d.options.clone(),
                    drawing,
                    page: d.page.clone(),
                    packaged: d.packaged.clone(),
                    setup: d.setup.clone(),
                    source: d.source,
                    status,
                    paused: d.paused,
                    held: d.held,
                    handed_back: handed.contains(&d.info.id),
                    fan_channels: d.fan_channels.clone(),
                    battery: d.battery,
                    sleep: d.sleep.clone(),
                    detection: d.detection,
                    facts: d.facts,
                    own_effects: d.own_effects.clone(),
                    count: d.count.clone(),
                    keeps_keys: d.keeps_keys,
                    hears_keys: d.hears_keys.clone(),
                }
            })
            .collect()
    }

    /// The keyboards that tell of keys of their own ([`Device::hears_keys`]) and run now,
    /// so that they do; each with the number of its handle, which one that is opened afresh
    /// has another of.
    pub fn hearing(&self) -> Vec<(u64, Arc<dyn HearsKeys>)> {
        let runs = |d: &&Managed| d.running() && lock_status(&d.status).state == WorkerState::Running;
        self.lock().iter().filter(runs).filter_map(|d| Some((d.key, d.hears_keys.clone()?))).collect()
    }

    /// The devices with numbered buttons, as the presence check saw them last.
    pub fn with_buttons(&self) -> ButtonDevices {
        self.hid_seen.lock().unwrap_or_else(|e| e.into_inner()).found.buttons.clone()
    }

    /// Tells the running device `id` the CPU's and the graphics card's temperature
    /// (see `Device::tell_temperatures`).
    pub fn tell_temperatures(&self, id: &str, cpu: Option<f32>, gpu: Option<f32>) {
        if let Some(d) = self.lock().iter().find(|d| d.info.id == id && d.running()) {
            d.mailbox.post_command(Command::Temperatures { cpu, gpu });
        }
    }

    /// Hands each device its part of a fan-control tick and collects the answers,
    /// waiting at most `wait` in all. A device that isn't running, or doesn't answer
    /// in time, gets an error.
    pub fn fan_tick(
        &self,
        requests: Vec<FanRequest>,
        wait: Duration,
    ) -> Vec<(String, Result<FanReply, String>)> {
        let pending: Vec<(String, Option<mpsc::Receiver<FanReply>>)> = {
            let devices = self.lock();
            requests
                .into_iter()
                .map(|r| {
                    let rx = devices
                        .iter()
                        .find(|d| d.info.id == r.device && d.running())
                        .map(|d| {
                            let (tx, rx) = mpsc::channel();
                            d.mailbox.post_command(Command::Fans {
                                sets: r.sets,
                                exit: r.exit,
                                owed: r.owed,
                                reply: tx,
                            });
                            rx
                        });
                    (r.device, rx)
                })
                .collect()
        };
        let deadline = Instant::now() + wait;
        let replies: Vec<(String, Result<FanReply, String>)> = pending
            .into_iter()
            .map(|(id, rx)| {
                let reply = match rx {
                    None => Err("the device is not running".to_string()),
                    Some(rx) => rx
                        .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                        .map_err(|e| match e {
                            mpsc::RecvTimeoutError::Timeout => "the device did not answer".to_string(),
                            // Its worker waits before it starts it again, or has ended.
                            mpsc::RecvTimeoutError::Disconnected => "the device is not running".to_string(),
                        }),
                };
                (id, reply)
            })
            .collect();
        // A fan count may follow an option (fans per hub port).
        let mut devices = self.lock();
        for (id, reply) in &replies {
            if let (Ok(r), Some(d)) = (reply, devices.iter_mut().find(|d| &d.info.id == id))
                && !r.paused
            {
                d.fan_channels.clone_from(&r.channels);
            }
        }
        replies
    }

    /// Posts a command made by `make` to every running worker and waits up to `wait`
    /// for their answers. Returns the names of those that didn't answer in time.
    fn ask_all(&self, wait: Duration, make: impl Fn(mpsc::Sender<()>) -> Command) -> Vec<String> {
        let pending: Vec<(String, mpsc::Receiver<()>)> = self
            .lock()
            .iter()
            .filter(|d| d.running())
            .map(|d| {
                let (tx, rx) = mpsc::channel();
                d.mailbox.post_command(make(tx));
                (d.said(), rx)
            })
            .collect();
        let deadline = Instant::now() + wait;
        pending
            .into_iter()
            .filter(|(_, rx)| rx.recv_timeout(deadline.saturating_duration_since(Instant::now())).is_err())
            .map(|(name, _)| name)
            .collect()
    }

    /// The service is stopping: every device's managed fans get their exit settings
    /// now (before any lighting or screen is handed back), and fan control can't
    /// take them again. Waits up to `wait`.
    pub fn hand_back_fans(&self, wait: Duration) {
        let late = self.ask_all(wait, |reply| Command::HandBackFans { reply });
        for said in late {
            tracing::warn!("{said}: didn't hand its fans back within {} ms", wait.as_millis());
        }
    }

    /// The system is about to sleep: managed fans get their exit settings (the PC
    /// may not come back to Candela) and the devices are left as they are, with no
    /// I/O until [`DeviceManager::wake_all`]. Waits up to `wait`.
    pub fn suspend_all(&self, wait: Duration) {
        let late = self.ask_all(wait, |reply| Command::Suspend { reply });
        for said in late {
            tracing::warn!("{said}: didn't hand its fans back before the sleep within {} ms", wait.as_millis());
        }
    }

    /// Back from sleep: every running device is stopped and started again (it may
    /// have lost power and its state), and fan control takes its channels again.
    /// Each device Candela had given up gets one more try, as a sleep that cut its
    /// power may have set it right: one after another, [`WAKE_TRY_EVERY`] apart.
    pub fn wake_all(&self) {
        let devices = self.lock();
        for d in devices.iter().filter(|d| d.running()) {
            d.mailbox.post_command(Command::Wake);
        }
        let now = Instant::now();
        let given_up = devices.iter().filter(|d| !d.running() && d.health() == Health::Failed);
        for (n, d) in (1u32..).zip(given_up) {
            tracing::info!("{}: given up before the sleep; it gets one more try", d.said());
            let mut s = lock_status(&d.status);
            s.health = Health::Reconnecting;
            // Its count stays: one more failure gives it up again.
            s.retry_at = Some(now + WAKE_TRY_EVERY * n);
            s.woke_try = true;
        }
    }

    /// The system slept without notice (seen afterwards by the clock): as
    /// [`DeviceManager::suspend_all`] then [`DeviceManager::wake_all`], so every
    /// device starts afresh and fan control sends every channel again.
    pub fn restart_all(&self) {
        self.suspend_all(Duration::from_secs(2));
        self.wake_all();
    }

    /// Fan control can't run: every managed channel runs at full speed until it
    /// sets them again.
    pub fn fans_full_speed(&self) {
        for d in self.lock().iter().filter(|d| d.running()) {
            d.mailbox.post_command(Command::FullSpeed);
        }
    }

    /// The presence check's view of the HID interfaces now (`present`, by path):
    /// running devices whose interface was missing [`VANISHED_AFTER`] times in a row
    /// are told they were unplugged (their workers end, and they are opened again
    /// when they are back). A device closed as not answering whose interface is
    /// missing was unplugged, which resets it: it is opened again as soon as it is
    /// back, not after its pause. So is one waiting out a pause after its handles
    /// ended several times in a row, and one given up after that.
    ///
    /// True while a running device's interface is missing but not yet often enough:
    /// the lists are then read again at the next look, whether or not a
    /// device-change notification comes (the one an unplugging brings was used up
    /// by this reading).
    pub fn mark_vanished(&self, present: &HashSet<String>) -> bool {
        let devices = self.lock();
        for d in devices.iter().filter(|d| !d.running()) {
            let gone = d.origin.path().is_some_and(|p| !present.contains(p));
            let mut s = lock_status(&d.status);
            if s.resetting {
                continue; // Gone for a moment, and back.
            }
            let paused = s.retry_at.is_some_and(|t| t > Instant::now());
            if gone && paused && s.health == Health::NotAnswering {
                tracing::info!("{}: unplugged; it is opened again as soon as it is back", d.said());
                s.retry_at = Some(Instant::now());
                s.stuck = 0;
            }
            // Its handles kept ending (an unplugging ends one too): plugging it in
            // again is a fresh start, not one more failure to wait out.
            // So is plugging in again one Candela had given up.
            let given_up = s.health == Health::Failed;
            if gone && (given_up || (paused && s.health == Health::Reconnecting && s.cycles > 1)) {
                tracing::info!("{}: unplugged; it is opened again as soon as it is back", d.said());
                s.health = Health::Reconnecting;
                s.retry_at = Some(Instant::now());
                s.cycles = 0;
                s.stuck = 0;
            }
        }
        let mut missing = self.missing.lock().unwrap_or_else(|e| e.into_inner());
        let running: Vec<(&Managed, &str)> = devices
            .iter()
            .filter(|d| d.running())
            .filter_map(|d| d.origin.path().map(|p| (d, p)))
            .collect();
        missing.retain(|p, _| running.iter().any(|(_, q)| q == p));
        let mut unsure = false;
        for (d, path) in running {
            if present.contains(path) {
                missing.remove(path);
                continue;
            }
            let n = missing.entry(path.to_string()).or_default();
            *n += 1;
            if *n == VANISHED_AFTER {
                tracing::info!("{}: no longer on USB", d.said());
                d.mailbox.vanish();
            }
            unsure |= *n < VANISHED_AFTER;
        }
        unsure
    }

    /// Takes a hung HID device to reset its USB connection: nothing opens it until
    /// [`DeviceManager::reset_over`]. `None` when it isn't there, isn't hung (any
    /// more), or is being reset already.
    pub fn begin_reset(&self, id: &str) -> Option<Hung> {
        let devices = self.lock();
        let d = devices.iter().find(|d| d.info.id == id && !d.running())?;
        let Origin::Hid { path, .. } = &d.origin else { return None };
        let mut s = lock_status(&d.status);
        if s.health != Health::NotAnswering || s.resetting {
            return None;
        }
        s.resetting = true;
        Some(Hung { path: path.clone(), name: d.said(), reconnects: s.reconnects })
    }

    /// The reset is over: when it was done, the device is opened again at the next look.
    pub fn reset_over(&self, id: &str, done: bool) {
        for d in self.lock().iter().filter(|d| d.info.id == id) {
            let mut s = lock_status(&d.status);
            s.resetting = false;
            if done && s.health == Health::NotAnswering {
                s.retry_at = Some(Instant::now());
            }
        }
    }

    /// What a hung device shows as its error.
    pub fn note_hung(&self, id: &str, text: &str) {
        for d in self.lock().iter().filter(|d| d.info.id == id) {
            let mut s = lock_status(&d.status);
            if s.health == Health::NotAnswering && s.error.as_deref() != Some(text) {
                s.error = Some(text.to_string());
                s.last_error = Some(text.to_string());
            }
        }
    }

    /// The last error of a device that hung and runs again.
    pub fn note_recovered(&self, id: &str, text: &str) {
        for d in self.lock().iter().filter(|d| d.info.id == id) {
            lock_status(&d.status).last_error = Some(text.to_string());
        }
    }

    /// Whether an OpenRGB server of the settings that hasn't answered is due to be
    /// asked again.
    fn openrgb_again_due(&self, key: &(String, u16), now: Instant) -> bool {
        crate::state::lock(&self.openrgb_unanswered)
            .get(key)
            .is_some_and(|asked| now.saturating_duration_since(*asked) >= OPENRGB_AGAIN)
    }

    /// Whether one of the OpenRGB servers in `servers` that hasn't answered is due
    /// to be asked again: an automatic search does.
    pub fn openrgb_due(&self, servers: &[crate::config::OpenRgbServer], now: Instant) -> bool {
        servers.iter().any(|s| self.openrgb_again_due(&(s.host.clone(), s.port), now))
    }

    /// Whether a device that went away is due to be looked for again: its pause has
    /// passed and its hardware may be there (`present`: a HID device of its ids, the
    /// wireless controller; OpenRGB servers are just tried).
    pub fn reconnect_due(&self, now: Instant, hid_ids: &HashSet<(u16, u16)>, wireless: bool) -> bool {
        let handed = self.handed().ids;
        // Taken back, and its old worker has ended: looked for at once, whatever
        // its kind (see `devices/handback.rs`); not while its old worker has it.
        let back = self.returning_due();
        let letting_go = self.letting_go();
        self.lock().iter().any(|d| {
            let s = lock_status(&d.status);
            let returning = back.contains(&d.info.id);
            let due = returning || (s.health.reopens() && !s.resetting && s.retry_at.is_none_or(|t| t <= now));
            due && !d.running()
                && !handed.contains(&d.info.id)
                && !letting_go.contains(&d.info.id)
                && match &d.origin {
                    Origin::Hid { ids, .. }
                    | Origin::Maker { ids, path: Some(_), .. }
                    | Origin::Aio { ids, .. }
                    | Origin::Usb { ids, .. } => hid_ids.contains(ids),
                    Origin::Wireless => wireless,
                    Origin::Openrgb { .. } => true,
                    // Its bus was lost: opened afresh when its pause is over, but
                    // not while a game holds its lighting still.
                    Origin::Smbus => returning || !d.held,
                    Origin::Virtual
                    | Origin::Maker { path: None, .. }
                    | Origin::SuperIo
                    | Origin::Firmware
                    | Origin::Network(_) => returning,
                }
        })
    }

    /// The HID part of [`DeviceManager::presence`], from hidapi's list.
    /// `had`: the reading before.
    fn hid_presence(cfg: &Config, ov: &Overrides, rules: &[DeviceRule], makers: &[InUse], had: &Presence) -> Presence {
        let mut p = Presence::default();
        match candela_drivers::hid_util::search::list_all() {
            Ok(api) => {
                let lighting = candela_drivers::supported_devices();
                let aio = candela_lcd::supported_lighting();
                let lcds = candela_lcd::supported_lcds();
                let ifaces = hid_interfaces(&api, cfg, ov, rules, makers, false);
                for (iface, info) in ifaces.iter().zip(api.device_list()) {
                    p.paths.insert(iface.path.clone());
                    let ids = (iface.vid, iface.pid);
                    let known = iface.candidate
                        || lighting.iter().any(|e| e.matches(info))
                        || aio.iter().any(|e| (e.vid, e.pid) == ids)
                        || lcds.iter().any(|e| e.matches_hid(info));
                    if known {
                        p.supported.insert(iface.path.clone());
                        p.ids.insert(ids);
                    }
                }
                let known = |info: &hidapi::DeviceInfo| lighting.iter().any(|e| e.matches(info));
                p.buttons = ButtonDevices {
                    controllers: candela_drivers::controllers::list(&api, &had.buttons.controllers, &known),
                    decks: elgato_stream_deck::keys::list(&api, &had.buttons.decks),
                };
            }
            Err(e) => tracing::debug!("presence check: USB HID unavailable: {e}"),
        }
        p
    }

    /// What is plugged in now, as far as Candela's drivers go, read from the USB
    /// device lists (the presence check's view; see `hotplug.rs`). Uses the device
    /// rules of the last scan. On Windows, hidapi opens every HID device for a
    /// moment to ask what it is: it is only asked when the interfaces Windows lists
    /// changed since the last reading.
    pub fn presence(&self, cfg: &Config, ov: &Overrides) -> Presence {
        let rules = self.memory.lock().unwrap_or_else(|e| e.into_inner()).rules.clone();
        let makers = self.makers();
        let mut seen = self.hid_seen.lock().unwrap_or_else(|e| e.into_inner());
        #[cfg(test)]
        if let Some(usb) = &self.usb_stand_in {
            return seen.read(Some(usb.plugged_in()), rules, |_, _| usb.presence());
        }
        let look = |rules: &[DeviceRule], had: &Presence| Self::hid_presence(cfg, ov, rules, &makers, had);
        let mut p = seen.read(candela_drivers::hid_util::listed_paths(), rules.clone(), look);
        drop(seen);
        let bulk: Vec<(u16, u16)> = candela_lcd::supported_lcds()
            .iter()
            .filter(|e| e.usb_bulk)
            .map(|e| (e.vid, e.pid))
            // Serial screens and those that are a USB disk too (nothing is opened
            // here), so a screen plugged in or woken up brings a rescan.
            .chain(candela_lcd::supported_serial_lcds().iter().map(|e| (e.vid, e.pid)))
            .chain(candela_lcd::supported_disk_lcds().iter().map(|e| (e.vid, e.pid)))
            .collect();
        // Lighting on raw USB (the HydroShift II's cooler, the Universal Screen's
        // ring): found and kept like the HID devices, by this key.
        let bulk_lighting: Vec<(u16, u16)> = candela_lcd::supported_lighting()
            .iter()
            .filter(|e| e.usb_bulk)
            .map(|e| (e.vid, e.pid))
            .collect();
        let wireless: Vec<(u16, u16)> = candela_drivers::lianli_wireless::TX_IDS
            .iter()
            .chain(candela_drivers::lianli_wireless::RX_IDS.iter())
            .copied()
            .collect();
        use nusb::MaybeFuture;
        match nusb::list_devices().wait() {
            Ok(list) => {
                let mut serial = false;
                let sound_on = ov.experimental(cfg) && crate::modules::installed(cfg, sound::DRIVER);
                let mut sounds = HashSet::new();
                for d in list {
                    let ids = (d.vendor_id(), d.product_id());
                    serial |= candela_drivers::serial_port::drives(ids.0, ids.1);
                    // A USB headset's device is there while its USB device is, by its
                    // place, as a raw USB device's is (`devices/sound.rs`).
                    if sound_on && sound::has_audio(&d) && !sound::known(ids, &rules, &makers) {
                        let key = sound::usb_key(&d);
                        p.paths.insert(key.clone());
                        p.supported.insert(key.clone());
                        p.ids.insert(ids);
                        sounds.insert(key);
                        continue;
                    }
                    // A Wave device, a FLEX fans' cable, an Asetek cooler or an AXi power
                    // supply is opened on its own, by its place: it counts as present by
                    // it, as a HID interface does by its path.
                    let place = candela_drivers::elgato_wave::usb_path(&d)
                        .or_else(|| candela_drivers::lianli_flex_usb::usb_path(&d))
                        .or_else(|| candela_drivers::asetek::usb_path(&d))
                        .or_else(|| candela_drivers::corsair_axi::usb_path(&d));
                    if let Some(place) = place {
                        p.paths.insert(place.clone());
                        p.supported.insert(place);
                        p.ids.insert(ids);
                        continue;
                    }
                    let lighting = bulk_lighting.contains(&ids);
                    if !bulk.contains(&ids) && !wireless.contains(&ids) && !lighting {
                        continue;
                    }
                    let key = candela_lcd::drivers::usb_key(&d);
                    if lighting {
                        p.paths.insert(key.clone());
                        p.ids.insert(ids);
                    }
                    p.supported.insert(key);
                    p.wireless |= candela_drivers::lianli_wireless::TX_IDS.contains(&ids);
                }
                for c in crate::makers::found::wired(&makers) {
                    p.paths.insert(c.path.clone());
                    p.supported.insert(c.path.clone());
                    p.ids.insert(c.ids);
                }
                self.sound.saw(sounds);
                // A hub or wheel base on a serial port counts as present by its port;
                // the ports are listed only while one is on USB.
                if serial {
                    for (path, ids) in candela_drivers::serial_port::places() {
                        p.paths.insert(path.clone());
                        p.supported.insert(path);
                        p.ids.insert(ids);
                    }
                }
            }
            Err(e) => tracing::debug!("presence check: listing USB devices: {e}"),
        }
        p
    }

    /// A brand driver's headset found in this scan, with the controls of its sound
    /// that its driver has no setting for (`look`: where its HID path is on USB, and
    /// the sound devices there). Anything else, and a headset without such controls,
    /// stays as it is.
    fn with_controls(&self, f: Found, look: &sound::Look) -> Found {
        let Some(path) = f.origin.path().filter(|_| f.device.info().kind == candela_core::DeviceKind::Headset) else {
            return f;
        };
        let Some(link) = look.links.iter().find(|(p, _)| p == path).map(|(_, l)| l) else {
            return f;
        };
        let Some(function) = look.functions.iter().find(|x| &x.link == link) else {
            tracing::debug!("{}: no sound device of its own found", f.device.info().said());
            return f;
        };
        let roles = candela_audio::controls::roles_beside(f.device.as_ref());
        let Some(controls) = self.sound.system().and_then(|s| candela_audio::controls::HeadsetControls::new(s, function, &roles))
        else {
            return f;
        };
        tracing::info!("{}: with the standard controls of its sound, {roles:?}", f.device.info().said());
        Found { device: Box::new(candela_audio::controls::WithControls::new(f.device, controls)), ..f }
    }

    /// The headsets no driver knows, each a device of its own, that this scan opens
    /// (`look`): not one that runs, is turned off or handed back (`owned`), and in an
    /// automatic scan only one that came (`new`) or is due again (`reconnecting`).
    fn headsets(
        &self,
        look: &sound::Look,
        (rules, makers): (&[DeviceRule], &[InUse]),
        kind: &ScanKind,
        (owned, reconnecting): (&HashSet<String>, &HashSet<(u16, u16)>),
        found: &mut Vec<Found>,
    ) {
        let headsets: Vec<&candela_audio::controls::Function> = sound::headsets(&look.functions, rules, makers).collect();
        if headsets.is_empty() {
            return;
        }
        // (Windows names a headset's USB device by its instance id, the USB device list
        // by its place.)
        use nusb::MaybeFuture;
        let usb: Vec<nusb::DeviceInfo> = if headsets.iter().any(|f| !f.place.starts_with("usb:")) {
            nusb::list_devices().wait().map(Iterator::collect).unwrap_or_default()
        } else {
            Vec::new()
        };
        for f in headsets {
            let Some(ids) = f.ids else { continue };
            let Some(place) = sound::place_of(f, &usb) else {
                tracing::debug!("{:?}: its USB device {:?} isn't in the USB device list", f.name, f.place);
                continue;
            };
            let wanted = !owned.contains(&place)
                && match kind {
                    ScanKind::User => true,
                    ScanKind::Auto { new } => new.contains(&place) || reconnecting.contains(&ids),
                };
            if !wanted {
                continue;
            }
            let Some(system) = self.sound.system() else { continue };
            let function = candela_audio::controls::Function { place: place.clone(), ..f.clone() };
            match candela_audio::controls::UsbHeadset::new(&function, system) {
                Some(d) => found.push(Found {
                    device: Box::new(d),
                    source: DeviceSource::Hid,
                    origin: Origin::Usb { path: place, ids, experimental: true },
                }),
                None => tracing::debug!("{:?}: no control Candela shows", f.name),
            }
        }
    }

    /// The next [`DeviceManager::presence`] reads everything afresh, and once more what it
    /// misses, as if it were the first.
    pub fn forget_presence(&self) {
        *self.hid_seen.lock().unwrap_or_else(|e| e.into_inner()) = HidSeen::default();
    }

    pub fn len(&self) -> usize {
        self.lock().len()
    }
}

/// What is plugged in, from [`DeviceManager::presence`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Presence {
    /// Every HID interface, by path, the lighting on raw USB by its key below, and the
    /// raw USB devices opened one by one (the Elgato Wave devices, the FLEX fans' own
    /// cables), by place.
    pub paths: HashSet<String>,
    /// What Candela has a driver for: HID interfaces by path, raw USB devices as
    /// `usb:<vid>:<pid>:<bus>-<ports>`.
    pub supported: BTreeSet<String>,
    /// The vendor and product ids of the supported HID interfaces, of the lighting
    /// on raw USB and of the raw USB devices opened one by one.
    pub ids: HashSet<(u16, u16)>,
    /// The Lian Li wireless controller's transmitter is on USB.
    pub wireless: bool,
    /// Those whose buttons can be hotkeys.
    pub buttons: ButtonDevices,
}

/// The devices with numbered buttons that are plugged in: game controllers of any maker,
/// and Stream Decks. None of them is opened for this.
#[derive(Clone, Debug, Default)]
pub struct ButtonDevices {
    pub controllers: Vec<Arc<Controller>>,
    pub decks: Vec<Arc<DeckKeys>>,
}

impl PartialEq for ButtonDevices {
    fn eq(&self, other: &Self) -> bool {
        fn same<T>(a: &[Arc<T>], b: &[Arc<T>]) -> bool {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| Arc::ptr_eq(a, b))
        }
        same(&self.controllers, &other.controllers) && same(&self.decks, &other.decks)
    }
}

/// The presence check's last reading of the HID devices, which stands while Windows
/// lists the same interfaces.
#[derive(Default)]
struct HidSeen {
    /// The interfaces Windows listed, and the device rules, at that reading.
    of: Option<(BTreeSet<String>, Vec<DeviceRule>)>,
    /// A second reading for the same list confirmed it.
    confirmed: bool,
    found: Presence,
}

impl HidSeen {
    /// The HID devices now: the last reading while `listed` (`None`: not known) and
    /// `rules` are as they were, else a new one by `enumerate`. A reading that
    /// missed some of the listed interfaces (a device not ready yet) is made once
    /// more; what is missing then can't be opened.
    fn read(
        &mut self,
        listed: Option<BTreeSet<String>>,
        rules: Vec<DeviceRule>,
        enumerate: impl FnOnce(&[DeviceRule], &Presence) -> Presence,
    ) -> Presence {
        let same = listed.is_some() && self.of.as_ref().is_some_and(|(l, r)| Some(l) == listed.as_ref() && *r == rules);
        if !(same && self.confirmed) {
            self.found = enumerate(&rules, &self.found);
            self.confirmed = same || listed.as_ref().is_some_and(|l| l.iter().all(|p| self.found.paths.contains(p)));
            self.of = listed.map(|l| (l, rules));
        }
        self.found.clone()
    }
}

/// Which kinds of devices run now, for a scan.
struct AliveKinds {
    wireless: bool,
    superio: bool,
    /// The HP OMEN laptop's keyboard runs or still lets go.
    firmware: bool,
    /// OpenRGB servers with a device that is still letting go.
    openrgb_stopping: HashSet<(String, u16)>,
    /// What runs of each OpenRGB server.
    openrgb_running: HashMap<(String, u16), Vec<DeviceInfo>>,
    reconnecting_wireless: bool,
    reconnecting_openrgb: HashSet<(String, u16)>,
    /// Ids of the running devices.
    ids: HashSet<String>,
}

/// Devices and helpers for tests in this crate.
#[cfg(test)]
pub(crate) mod testing;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod sound_tests;

/// Letting go of the managed fans when something fails (`worker::FanHold`).
#[cfg(test)]
mod for_now_tests;
#[cfg(test)]
mod leaving_tests;
/// Corsair's hubs, given back only by their stop (`worker::Ctl::taken`).
#[cfg(test)]
mod taken_tests;
/// Still frames going out again (`worker::Resends`).
#[cfg(test)]
mod resend_tests;
#[cfg(test)]
mod still_tests;

/// Devices slower than the render loop (`worker::Sampler`).
#[cfg(test)]
mod pacing_tests;
#[cfg(test)]
mod dither_tests;
