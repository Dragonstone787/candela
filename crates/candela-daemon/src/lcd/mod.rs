//! LCD screens: the motherboard's LCD panel and AIO pump-head screens.
//!
//! "LCD screens" are small displays on hardware. They are not "screens" in the rest
//! of Candela, which means monitors (for the screen-ambience effect).
//!
//! Every screen runs on its own worker thread ([`worker`]) that owns the driver. It
//! starts the screen (the Lian Li HID models take about 12 s), then renders
//! dashboards, feeds the built-in hardware monitor, sends keepalives and publishes
//! readings such as `aio.coolant_temp` as signals.
//!
//! Nothing here waits for a slow `start`: settings are handed to the worker as the
//! desired state, rescans keep running workers and only open screens that aren't
//! open yet ([`candela_lcd::DetectOptions::skip_locations`]), and options of a
//! screen that is still starting are checked against their description and saved,
//! then applied once it runs (the same rule as for a disabled lighting device).
//!
//! A screen whose worker ended with an error (unplugged, or its start failed) is
//! opened again by an automatic rescan ([`LcdManager::reopen_due`], asked by the
//! presence check in `hotplug.rs`): at once the first time, then, while each
//! worker ends again before it ran a minute, after 30 s and 60 s; after
//! [`MAX_CYCLES`] such workers in a row the screen is given up (`gave_up`) until
//! the user rescans. Each time it is plugged in again and each time the PC wakes it
//! has one more try, without its count starting afresh (a screen that resets itself
//! would loop); a minute of running well does that. One that was found and couldn't
//! be opened (it isn't listed then) is tried again as lights are: after 10 s, then
//! after pauses that grow to an hour.
//!
//! The ASUS motherboard's panel has a rule of its own ([`panel`]): ten tries in a
//! row, whatever failed, then it stops until something changes (the user asks, the PC
//! wakes, the panel is plugged in, Armoury Crate ends). Meanwhile it stays listed
//! with its settings, also when it wasn't found or couldn't be opened.
//!
//! After the PC slept, running screens are started afresh too
//! ([`LcdManager::woke`]): they may have lost their power, and with it their mode,
//! brightness, rotation and picture.
//!
//! Dashboard windows ([`window`]) are screens too: windows on a monitor, drawn
//! only while a window shows them.
//!
//! While the PC's screen is off or it is locked, the screens follow the lights'
//! rules (Settings, "LCD screens too"; [`LcdManager::set_away`]): dimmed by darkening
//! the pictures Candela draws (their stored brightness isn't written for it), off
//! with the driver's own Off, or black pictures where a screen has none. They are
//! back as soon as the user is. Dashboard windows don't follow.

pub(crate) mod clock;
mod demo;
pub mod firmware;
pub mod firmware_download;
pub mod firmware_patch;
pub mod lighting;
pub mod pairing;
pub mod panel;
pub mod pictures;
pub mod slots_written;
pub mod window;
mod worker;

use crate::config::{Config, HwMonitorSettings, LayoutRule, LayoutTurn, LcdModeName, LcdSettings, Overrides, SlotTemplate};
use crate::state::lock;
use candela_core::products::ScreenSpot;
use candela_core::{DeviceError, DeviceOption, DeviceResult, SignalBus, SignalDesc};
use candela_lcd::encode::{Subsampling, encode_jpeg};
use candela_lcd::render::Layout;
use candela_lcd::render::defaults::{self, Suits};
use candela_lcd::render::layout::{MAX_TEXT, TEXT_SCALE_RANGE, ZOOM_RANGE};
use candela_lcd::{FlashWriteConsent, Frame, HwSlot, LcdCapabilities, LcdDevice, LcdInfo};
use serde::Serialize;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub use demo::{AIO_ID, PANEL_ID};
use panel::{PanelTries, Reason};
use worker::Command;
pub use worker::unavailable;

/// Driver name of virtual screens (demo mode).
pub const VIRTUAL_DRIVER: &str = "virtual_lcd";
/// How long an option change waits for the screen's thread.
const REPLY_TIMEOUT: Duration = Duration::from_secs(5);
/// How long a flash write or erase may take on the screen's thread.
const FLASH_TIMEOUT: Duration = Duration::from_secs(120);
/// Most hardware-monitor slot templates kept per screen.
pub const MAX_SLOTS: usize = 8;
/// Dashboards never run faster than this by default (the drivers' own defaults are
/// lower or equal); the user may go up to the screen's `max_fps`.
const DEFAULT_FPS_CEILING: f32 = 10.0;

/// Where a screen came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LcdSource {
    /// USB HID.
    Hid,
    /// Raw USB (bulk endpoints), or a USB disk to the system.
    Usb,
    /// A USB serial port.
    Serial,
    Virtual,
    /// A manufacturer's own package sends its pictures (`makers/screen.rs`).
    Maker,
    /// A dashboard window on a monitor ([`window`]).
    Window,
}

/// Lifecycle of a screen's worker.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LcdState {
    Starting,
    Running,
    /// Asked to stop; the worker finishes what it is doing (perhaps a slow start),
    /// then hands the screen back.
    Stopping,
    Stopped,
    Error,
}

/// Live status of one screen, for the UI.
#[derive(Clone, Debug, Serialize)]
pub struct LcdStatus {
    pub state: LcdState,
    pub error: Option<String>,
    /// Frames sent since start.
    pub frames: u64,
    /// Frames sent per second, over the last second.
    pub fps: f32,
    /// What the screen was last switched to (`null` before that).
    pub mode: Option<LcdModeName>,
    /// The hardware-monitor strings last sent, after filling in the values and
    /// cutting them to the panel's limits.
    pub slots: Vec<HwSlot>,
    /// A flash write or erase is running.
    pub flashing: bool,
    /// Flash slots whose writing didn't end well (see [`slots_written`]): never shown
    /// until a picture is stored in them again or they are erased.
    pub unsure_slots: Vec<u8>,
    /// Things worth knowing that are not errors (an option that could not be restored).
    pub notes: Vec<String>,
    /// Candela gave the screen up: it failed again each time it was opened (see
    /// `error`). A user's rescan tries again.
    pub gave_up: bool,
    /// Live pictures stopped after an error and the screen shows its built-in
    /// picture until they come back (see `error`). Reconnecting the screen, or a
    /// user's rescan, opens it afresh.
    pub live_stopped: bool,
    /// The ASUS motherboard panel's tries while it has no picture (see [`panel`]);
    /// filled in by [`LcdManager::snapshot`].
    pub tries: Option<panel::TriesView>,
    /// The lighting's colours the dashboard shows now, while it takes them (see
    /// [`lighting`]).
    pub lighting: Option<lighting::LitNow>,
    /// When it last began to run, to tell a screen that runs well from one that
    /// fails again soon after each start.
    #[serde(skip)]
    running_since: Option<Instant>,
}

/// Notes kept per screen; older ones are dropped.
const MAX_NOTES: usize = 8;

/// How long a screen closed to be opened afresh is waited for (it hands its
/// screen back first).
const REOPEN_WAIT: Duration = Duration::from_secs(5);

/// How long after the PC woke the screens are started afresh: their USB devices need
/// a moment to be back. One that isn't back by then ends its worker, and is opened
/// again like any screen that was unplugged.
const WOKE_PAUSE: Duration = Duration::from_secs(3);

/// A screen whose worker runs but which is in trouble: an error it keeps retrying,
/// or live pictures that stopped. A user's rescan opens it afresh.
fn troubled(s: &LcdStatus) -> bool {
    s.state == LcdState::Error || s.live_stopped
}

impl LcdStatus {
    pub(crate) fn note(&mut self, text: String) {
        if self.notes.len() >= MAX_NOTES {
            self.notes.remove(0);
        }
        self.notes.push(text);
    }

    fn new(state: LcdState) -> Self {
        Self {
            state,
            error: None,
            frames: 0,
            fps: 0.0,
            mode: None,
            slots: Vec::new(),
            flashing: false,
            unsure_slots: Vec::new(),
            notes: Vec::new(),
            gave_up: false,
            live_stopped: false,
            tries: None,
            lighting: None,
            running_since: None,
        }
    }
}

/// The last picture a screen got (or, for a virtual screen, shows), for previews.
/// Encoded to JPEG at most once per picture, when someone asks for it.
#[derive(Default)]
pub struct PreviewStore {
    inner: Mutex<PreviewInner>,
    /// A dashboard window's: drawn only while someone fetches its pictures. When
    /// that last happened (it starts as watched, so a first picture is drawn).
    viewers: Option<Mutex<Instant>>,
}

/// A dashboard window counts as watched this long after its picture was last
/// fetched (windows fetch it at the screen's frame rate, at least twice a second).
pub const WATCH_GRACE: Duration = Duration::from_secs(4);

#[derive(Default)]
struct PreviewInner {
    seq: u64,
    /// The picture's `seq` when a viewer came back to a dashboard window nobody
    /// watched: drawn before they left, maybe out of date, until the worker has
    /// drawn (or found nothing changed).
    stale: Option<u64>,
    frame: Option<Arc<Frame>>,
    jpeg: Option<(u64, Arc<Vec<u8>>)>,
    /// Its colours come from lights that show what is on the monitor: for this PC only.
    of_screen: bool,
}

impl PreviewStore {
    /// The store of a screen that is drawn only while someone watches it.
    pub fn for_viewers() -> Self {
        Self {
            viewers: Some(Mutex::new(Instant::now())),
            ..Default::default()
        }
    }

    /// Someone fetches the picture. `true` when nobody watched before, so the
    /// screen's worker may be asleep and should be woken.
    pub fn watch(&self, now: Instant) -> bool {
        let Some(v) = &self.viewers else {
            return false;
        };
        let mut last = lock(v);
        let was_watched = now.saturating_duration_since(*last) < WATCH_GRACE;
        *last = now;
        if !was_watched {
            let mut p = lock(&self.inner);
            p.stale = p.frame.as_ref().map(|_| p.seq);
        }
        !was_watched
    }

    /// Whether the picture was drawn before the viewer came back and the worker
    /// hasn't looked again since (see [`PreviewStore::watch`]).
    pub fn stale(&self) -> bool {
        let p = lock(&self.inner);
        p.stale.is_some_and(|s| s == p.seq)
    }

    /// The worker drew, or found the picture unchanged: it is current.
    pub fn confirm(&self) {
        lock(&self.inner).stale = None;
    }

    /// As if the last viewer left a while ago.
    #[cfg(test)]
    pub fn forget_viewers(&self) {
        if let Some(v) = &self.viewers {
            let mut last = lock(v);
            *last = last.checked_sub(WATCH_GRACE * 2).expect("the clock runs long enough");
        }
    }

    /// Whether the screen should be drawn: always, unless it is drawn only for
    /// viewers and nobody watched it lately.
    pub fn watched(&self, now: Instant) -> bool {
        self.viewers
            .as_ref()
            .is_none_or(|v| now.saturating_duration_since(*lock(v)) < WATCH_GRACE)
    }

    /// Replaces the picture (`None`: nothing to show, such as a screen that is off).
    pub fn set(&self, frame: Option<Frame>) {
        let mut p = lock(&self.inner);
        p.seq += 1;
        p.frame = frame.map(Arc::new);
        p.jpeg = None;
        p.stale = None;
        p.of_screen = false;
    }

    /// The same with a picture whose colours come from lights that show what is on the
    /// monitor (`of_screen`), which no other computer gets.
    pub fn set_coloured(&self, frame: Frame, of_screen: bool) {
        let mut p = lock(&self.inner);
        p.seq += 1;
        p.frame = Some(Arc::new(frame));
        p.jpeg = None;
        p.stale = None;
        p.of_screen = of_screen;
    }

    /// The picture stays, and its colours are from such lights, or not any more.
    pub fn mark_of_screen(&self, of_screen: bool) {
        lock(&self.inner).of_screen = of_screen;
    }

    /// Whether the picture is for this PC only.
    pub fn is_of_screen(&self) -> bool {
        lock(&self.inner).of_screen
    }

    /// The picture's sequence number, or `None` when there is no picture.
    pub fn seq(&self) -> Option<u64> {
        let p = lock(&self.inner);
        p.frame.as_ref().map(|_| p.seq)
    }

    #[cfg(test)]
    pub fn frame(&self) -> Option<Arc<Frame>> {
        lock(&self.inner).frame.clone()
    }

    /// The picture as a JPEG, with its sequence number; for another computer (not
    /// `this_pc`) none while it is for this PC only.
    pub fn jpeg(&self, this_pc: bool) -> Option<(u64, Arc<Vec<u8>>)> {
        let (seq, frame) = {
            let p = lock(&self.inner);
            if p.of_screen && !this_pc {
                return None;
            }
            if let Some(j) = &p.jpeg {
                return Some(j.clone());
            }
            (p.seq, p.frame.clone()?)
        };
        // Encoded outside the lock, so the worker never waits for a preview. A
        // dashboard window's picture is shown big: sharper, colours not halved.
        let bytes = match self.viewers {
            Some(_) => encode_jpeg(&frame, 90, Subsampling::S444, false),
            None => encode_jpeg(&frame, 85, Subsampling::S420, false),
        };
        let bytes = Arc::new(bytes.ok()?);
        let mut p = lock(&self.inner);
        if p.seq == seq {
            p.jpeg = Some((seq, Arc::clone(&bytes)));
        }
        Some((seq, bytes))
    }
}

/// What the workers need from the rest of the service.
#[derive(Clone)]
pub struct LcdEnv {
    /// Values for dashboards and hardware-monitor templates; screens' readings go
    /// here too.
    pub signals: Arc<Mutex<SignalBus>>,
    /// Text values (the song playing); reading audio or media values through it
    /// keeps their sources running (see `audio.rs`).
    pub texts: Arc<crate::audio::TextSignals>,
    /// Pictures for `image` backgrounds and elements.
    pub pictures: Arc<pictures::Pictures>,
    /// Flash slots whose writing didn't end well: never shown.
    pub slots_written: Arc<slots_written::SlotsWritten>,
    /// Whether a program runs (by name, from the process list): for groups of a
    /// layout shown only while some run, and other layouts for some programs.
    /// Asked only about programs a screen's settings name.
    pub running: Arc<dyn Fn(&str) -> bool + Send + Sync>,
    /// The lights, for dashboards in the lighting's colours (see [`lighting`]).
    pub lighting: Arc<lighting::LightingTap>,
}

impl LcdEnv {
    /// Current values of `names` (those that have one), with the texts among them.
    fn values(&self, names: &[String]) -> crate::audio::ShownValues {
        let bus = lock(&self.signals);
        self.texts.values(&bus, names)
    }
}

/// The parts of a screen's description that can change while it runs (a driver
/// option can change the shape, `start` can read the firmware version).
#[derive(Clone)]
struct View {
    info: LcdInfo,
    caps: LcdCapabilities,
    options: Vec<DeviceOption>,
    /// The panel is an OLED ([`LcdDevice::oled`]).
    oled: bool,
}

/// The worker's mailbox and the desired settings.
struct Mail {
    commands: Vec<Command>,
    settings: Arc<LcdSettings>,
    /// Bumped whenever `settings` changes.
    version: u64,
    stop: bool,
    /// The worker has acted on `stop`: it can no longer be cancelled.
    exiting: bool,
    /// Look again now (a dashboard window got a viewer).
    wake: bool,
    /// The PC slept: the screen is started afresh at this moment.
    woke_at: Option<Instant>,
}

/// How often somebody came to the PC (its screen turned on, the session
/// unlocked): the care against burn-in waits afresh before it dims (see
/// `worker::Care`).
static TOUCHES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Somebody is at the PC.
pub fn touched() {
    TOUCHES.fetch_add(1, Ordering::SeqCst);
}

fn touches() -> u64 {
    TOUCHES.load(Ordering::SeqCst)
}

/// How bright the screens are while nobody is there ([`LcdManager::set_away`]),
/// shared with every worker.
#[derive(Default)]
pub(crate) struct Away(std::sync::atomic::AtomicU8);

impl Away {
    /// As usual (`None`), dimmed to that percent of what they show, or off (0).
    fn get(&self) -> Option<u8> {
        self.0.load(Ordering::SeqCst).checked_sub(1)
    }

    /// Whether that changed it.
    fn set(&self, level: Option<u8>) -> bool {
        let v = level.map_or(0, |l| l.min(99) + 1);
        self.0.swap(v, Ordering::SeqCst) != v
    }
}

/// State shared by a screen's worker and the manager.
pub(crate) struct Shared {
    mail: Mutex<Mail>,
    cv: Condvar,
    status: Mutex<LcdStatus>,
    view: Mutex<View>,
    preview: Arc<PreviewStore>,
    readings: Mutex<Vec<(String, f32)>>,
    /// The worker's `start` has returned successfully.
    started: AtomicBool,
    /// The ASUS motherboard panel's tries.
    tries: Option<Arc<PanelTries>>,
    away: Arc<Away>,
}

/// What the worker found in its mailbox.
struct Delivery {
    commands: Vec<Command>,
    settings: Option<(u64, Arc<LcdSettings>)>,
    stop: bool,
    /// The PC slept: the screen is to be started afresh now.
    woke: bool,
}

impl Shared {
    fn new(view: View, preview: Arc<PreviewStore>, settings: LcdSettings, tries: Option<Arc<PanelTries>>, away: Arc<Away>) -> Self {
        Self {
            mail: Mutex::new(Mail {
                commands: Vec::new(),
                settings: Arc::new(settings),
                version: 1,
                stop: false,
                exiting: false,
                wake: false,
                woke_at: None,
            }),
            cv: Condvar::new(),
            status: Mutex::new(LcdStatus::new(LcdState::Starting)),
            view: Mutex::new(view),
            preview,
            readings: Mutex::new(Vec::new()),
            started: AtomicBool::new(false),
            tries,
            away,
        }
    }

    fn post(&self, cmd: Command) {
        lock(&self.mail).commands.push(cmd);
        self.cv.notify_one();
    }

    /// Makes the worker look again now.
    fn wake(&self) {
        lock(&self.mail).wake = true;
        self.cv.notify_one();
    }

    /// Has the worker start its screen afresh at `at` (it looks at its mail at least
    /// every half a second).
    fn woke(&self, at: Instant) {
        lock(&self.mail).woke_at = Some(at);
    }

    fn set_settings(&self, settings: &LcdSettings) {
        let mut m = lock(&self.mail);
        if *m.settings != *settings {
            m.settings = Arc::new(settings.clone());
            m.version += 1;
            self.cv.notify_one();
        }
    }

    /// Changes the desired settings from the worker's side: after a flash operation
    /// the driver has switched modes itself, and that must not be undone by a stale
    /// setting. Edits the newest settings, so no change from the API is lost.
    fn edit_settings(&self, f: impl FnOnce(&mut LcdSettings)) -> (u64, Arc<LcdSettings>) {
        let mut m = lock(&self.mail);
        let mut s = (*m.settings).clone();
        f(&mut s);
        if s != *m.settings {
            m.settings = Arc::new(s);
            m.version += 1;
        }
        (m.version, Arc::clone(&m.settings))
    }

    fn request_stop(&self) {
        let mut m = lock(&self.mail);
        if !m.exiting {
            m.stop = true;
            lock(&self.status).state = LcdState::Stopping;
        }
        self.cv.notify_one();
    }

    /// Cancels a stop the worker has not acted on yet.
    fn cancel_stop(&self) -> bool {
        let mut m = lock(&self.mail);
        if m.exiting {
            return false;
        }
        if m.stop {
            m.stop = false;
            let mut st = lock(&self.status);
            if st.state == LcdState::Stopping {
                st.state = if self.started.load(Ordering::SeqCst) {
                    LcdState::Running
                } else {
                    LcdState::Starting
                };
            }
        }
        true
    }

    /// Whether a stop was requested; when it was, the worker commits to it.
    fn take_stop(&self) -> bool {
        let mut m = lock(&self.mail);
        if m.stop {
            m.exiting = true;
        }
        m.stop
    }

    /// Waits up to `timeout` for mail. `seen` is the settings generation the worker
    /// has; newer settings are returned.
    fn wait(&self, timeout: Duration, seen: u64) -> Delivery {
        let mut m = lock(&self.mail);
        if m.commands.is_empty() && !m.stop && !m.wake && m.version == seen && !timeout.is_zero() {
            m = self
                .cv
                .wait_timeout(m, timeout)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
        m.wake = false;
        if m.stop {
            m.exiting = true;
        }
        Delivery {
            commands: std::mem::take(&mut m.commands),
            settings: (m.version != seen).then(|| (m.version, Arc::clone(&m.settings))),
            stop: m.stop,
            woke: m.woke_at.take_if(|at| *at <= Instant::now()).is_some(),
        }
    }

    fn settings(&self) -> (u64, Arc<LcdSettings>) {
        let m = lock(&self.mail);
        (m.version, Arc::clone(&m.settings))
    }

    fn set_state(&self, state: LcdState, error: Option<String>) {
        let mut s = lock(&self.status);
        if state == LcdState::Running && s.state != LcdState::Running {
            s.running_since = Some(Instant::now());
        }
        s.state = state;
        s.error = error;
        if state != LcdState::Running {
            s.fps = 0.0;
        }
    }
}

/* ───────────────────────── Modes and effective settings ───────────────────────── */

/// The modes a screen offers, in the order the website shows them.
pub fn available_modes(caps: &LcdCapabilities) -> Vec<LcdModeName> {
    use LcdModeName::*;
    let mut v = Vec::new();
    if caps.live.is_some() {
        v.push(Dashboard);
    }
    if caps.hw_monitor.is_some() {
        v.push(HardwareMonitor);
    }
    if caps.builtin_wallpapers > 0 {
        v.push(Wallpaper);
    }
    if caps.flash_images.as_ref().is_some_and(|f| f.slots > 0) {
        v.push(FlashImage);
    }
    if caps.builtin_animations > 0 {
        v.push(Animation);
    }
    if caps.has_device_mode {
        v.push(Device);
    } else if caps.live.is_some() {
        v.push(Idle);
    }
    if caps.can_turn_off {
        v.push(Off);
    }
    v
}

/// What a screen lacks for a mode it can't show now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Needs {
    /// The X870E Extreme's panel isn't in the record of streaming firmware.
    StreamingFirmware,
    /// Nothing Candela can name: the screen doesn't offer the mode.
    NotOffered,
}

impl Needs {
    pub fn of(mode: LcdModeName, info: &LcdInfo) -> Self {
        if mode == LcdModeName::Dashboard && candela_lcd::drivers::asus_rog_lcd::firmware::is_extreme(info) {
            Self::StreamingFirmware
        } else {
            Self::NotOffered
        }
    }

    /// The name used in the API.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::StreamingFirmware => "streaming_firmware",
            Self::NotOffered => "not_offered",
        }
    }
}

/// The modes the website lists though the screen can't show them now, and why: the
/// one the user chose, so their choice is never hidden or replaced, and the dashboard
/// of an X870E Extreme's panel, which a firmware update adds. Never what is sent to
/// the screen: that follows [`effective`] with its real capabilities.
pub fn unavailable_modes(s: &LcdSettings, info: &LcdInfo, caps: &LcdCapabilities) -> Vec<(LcdModeName, Needs)> {
    let offered = available_modes(caps);
    let dashboard = LcdModeName::Dashboard;
    let upgradable = (Needs::of(dashboard, info) == Needs::StreamingFirmware).then_some(dashboard);
    let mut v: Vec<LcdModeName> = upgradable.into_iter().chain(s.mode).filter(|m| !offered.contains(m)).collect();
    v.dedup();
    v.into_iter().map(|m| (m, Needs::of(m, info))).collect()
}

/// The capabilities a screen's dashboard settings are shown and checked with: its own,
/// or, when only its dashboard is unavailable (see [`unavailable_modes`]), as if it
/// could show it. For settings only, never for driving the screen.
pub fn settings_caps(s: &LcdSettings, info: &LcdInfo, caps: &LcdCapabilities) -> LcdCapabilities {
    let mut caps = caps.clone();
    if let Some((_, needs)) = unavailable_modes(s, info, &caps).iter().find(|(m, _)| *m == LcdModeName::Dashboard) {
        let mut live = candela_lcd::drivers::asus_rog_lcd::stream::live_caps();
        if *needs == Needs::NotOffered {
            // Its limit isn't known now: room for the rate that was chosen.
            live.default_fps = DEFAULT_FPS_CEILING;
            live.max_fps = s.fps.filter(|f| f.is_finite()).unwrap_or(0.0).max(30.0);
        }
        caps.live = Some(live);
    }
    caps
}

/// What a screen shows until the user picks something. Screens that can go back to
/// their own picture (or are virtual) show a dashboard; the HydroShift II models,
/// whose own coolant display only comes back after a power cycle once Candela has
/// drawn on them, are left alone until a dashboard is assigned.
pub fn default_mode(info: &LcdInfo, caps: &LcdCapabilities) -> LcdModeName {
    use LcdModeName::*;
    if caps.hw_monitor.is_some() {
        HardwareMonitor
    } else if caps.live.is_some()
        && (caps.has_device_mode || info.driver == VIRTUAL_DRIVER || info.driver == window::DRIVER)
    {
        Dashboard
    } else if caps.live.is_some() {
        Idle
    } else if caps.builtin_wallpapers > 0 {
        Wallpaper
    } else if caps.has_device_mode {
        Device
    } else {
        Idle
    }
}

/// What kind of screen this is, for picking presets.
pub fn suits(info: &LcdInfo) -> Suits {
    defaults::suits(info.width, info.height, info.shape)
}

pub fn suits_name(s: Suits) -> &'static str {
    match s {
        Suits::Round => "round",
        Suits::Square => "square",
        Suits::Tall => "tall",
        Suits::Wide => "wide",
    }
}

/// The built-in layouts, parsed once.
pub fn presets() -> &'static [defaults::Preset] {
    static PRESETS: std::sync::OnceLock<Vec<defaults::Preset>> = std::sync::OnceLock::new();
    PRESETS.get_or_init(defaults::presets)
}

fn preset(id: &str) -> Option<&'static defaults::Preset> {
    presets().iter().find(|p| p.id == id)
}

/// The preset a screen shows by default: the first one made for its kind of screen.
pub fn default_preset(info: &LcdInfo) -> &'static defaults::Preset {
    let want = suits(info);
    presets()
        .iter()
        .find(|p| p.suits == want)
        .or(presets().first())
        .expect("built-in presets")
}

/// The hardware-monitor slots a screen starts with: the values most people want.
pub fn default_slots() -> Vec<SlotTemplate> {
    [
        ("CPU TEMP", "{cpu.temp:1} °C"),
        ("GPU TEMP", "{gpu.temp:1} °C"),
        ("GPU POWER", "{gpu.power:0} W"),
        ("CPU LOAD", "{cpu.load:0} %"),
        ("MEMORY", "{mem.load:0} %"),
    ]
    .into_iter()
    .map(|(label, value)| SlotTemplate {
        label: label.into(),
        value: value.into(),
    })
    .collect()
}

/// Parses a layout object, naming the element that does not parse.
pub fn parse_layout(v: &Value) -> Result<Layout, String> {
    match serde_json::from_value::<Layout>(v.clone()) {
        Ok(l) => Ok(l),
        Err(e) => {
            if let Some(elements) = v.get("elements").and_then(Value::as_array) {
                for (i, el) in elements.iter().enumerate() {
                    if let Err(ee) = serde_json::from_value::<candela_lcd::render::Element>(el.clone()) {
                        return Err(format!("element {i}: {ee}"));
                    }
                }
            }
            Err(e.to_string())
        }
    }
}

/// A saved layout choice: a preset id or a layout object. Returns the preset id
/// (`None` for a custom layout) and the layout, validated.
pub fn resolve_layout(v: &Value) -> Result<(Option<String>, Layout), String> {
    match v {
        Value::String(id) => preset(id)
            .map(|p| (Some(p.id.to_string()), p.layout.clone()))
            .ok_or_else(|| format!("unknown preset {id:?}")),
        Value::Object(_) => {
            let layout = parse_layout(v)?;
            layout.validate()?;
            Ok((None, layout))
        }
        _ => Err("layout must be a preset id or a layout object".into()),
    }
}

/// The screen a device's drawing shows, among the screens `lcds`: the device's own
/// one when it is there, otherwise the only screen of the same product.
pub fn linked_lcd(screen: &ScreenSpot, lcds: &[String]) -> Option<String> {
    if let Some(id) = &screen.lcd
        && lcds.contains(id)
    {
        return Some(id.clone());
    }
    let prefix = screen.lcd_match.as_deref()?;
    let mut same = lcds.iter().filter(|l| l.starts_with(prefix));
    match (same.next(), same.next()) {
        (Some(one), None) => Some(one.clone()),
        _ => None,
    }
}

/// The screens of devices that are turned off. A screen built into a device (the
/// Galahad II LCD's, the motherboard's panel) is part of it, so it is off while its
/// device is, whatever the screen's own setting; it comes back with the device.
#[derive(Clone, Debug, Default)]
pub struct ScreensOff {
    /// The turned-off devices' screens as their drawings place them, by device id.
    spots: Vec<(String, ScreenSpot)>,
    /// What pairs a screen that is a USB device of its own with its device (an
    /// ELITE LCD cap with its COMMANDER CORE, see [`pairing`]). A rescan pairs the
    /// screens it finds before it opens any, so a cap whose cooler is off stays
    /// closed though it wasn't listed yet (at start, or plugged in later).
    owners: pairing::Owners,
}

impl ScreensOff {
    /// The screens of the devices turned off (`spots`, by device id); those to
    /// pair are paired among `listed()`, the screens listed, asked only then.
    pub fn new(
        spots: Vec<(String, ScreenSpot)>,
        owners: pairing::Owners,
        listed: impl FnOnce() -> Vec<pairing::Screen>,
    ) -> Self {
        let mut off = Self { spots, owners };
        if off.to_pair() {
            off.pair(&listed());
        }
        off
    }

    /// Whether a turned-off device's screen is one to pair.
    fn to_pair(&self) -> bool {
        self.spots.iter().any(|(_, s)| !s.pairs_with.is_empty())
    }

    fn pair(&mut self, screens: &[pairing::Screen]) {
        let pairs = self.owners.pair(screens);
        for (device, spot) in &mut self.spots {
            pairing::resolve(spot, device, &pairs);
        }
    }

    /// Whether screen `id` is off with its device; `all` are the screens there are,
    /// to tell which one a device's drawing means.
    pub fn holds(&self, id: &str, all: &[String]) -> bool {
        self.spots.iter().any(|(_, s)| linked_lcd(s, all).as_deref() == Some(id))
    }
}

/// Settings with the screen's defaults filled in.
#[derive(Clone, Debug, PartialEq)]
pub struct Effective {
    pub mode: LcdModeName,
    /// The preset in use, or `None` for a custom layout (or no dashboard).
    pub preset: Option<String>,
    /// The dashboard layout (screens that take live frames).
    pub layout: Option<Layout>,
    /// Why the saved layout could not be used (the default is used instead).
    pub layout_error: Option<String>,
    /// Other layouts while programs run, as [`LcdSettings::rules`] (those whose
    /// layout can be used; dashboards only).
    pub rules: Vec<(Vec<String>, Layout)>,
    /// Layouts shown in turn with `layout`, as [`LcdSettings::turn`] (those that can
    /// be used), and how long each shows.
    pub turn: Vec<Layout>,
    pub turn_every: Duration,
    pub fps: Option<f32>,
    /// Dashboard zoom and text size as factors (1 = as designed), within range.
    pub zoom: f32,
    pub text_scale: f32,
    /// The lighting's colours for the dashboard, as [`LcdSettings::lighting`] (dashboards only).
    pub lighting: Option<lighting::LcdLighting>,
    pub brightness: Option<u8>,
    pub wallpaper: u8,
    pub animation: u8,
    pub flash_slot: u8,
    pub hw_layout: Option<String>,
    pub hw_theme: Option<u8>,
    pub slots: Vec<SlotTemplate>,
}

/// Fills in defaults and drops what the screen can't do.
pub fn effective(s: &LcdSettings, info: &LcdInfo, caps: &LcdCapabilities) -> Effective {
    let modes = available_modes(caps);
    let mode = s
        .mode
        .filter(|m| modes.contains(m))
        .unwrap_or_else(|| default_mode(info, caps));
    let (mut preset, mut layout, mut layout_error, mut fps) = (None, None, None, None);
    let mut rules = Vec::new();
    let (mut turn, mut turn_every) = (Vec::new(), Duration::from_secs(TURN_RANGE_S.0.into()));
    if let Some(live) = &caps.live {
        if let Some(t) = &s.turn {
            turn = t.layouts.iter().filter_map(|l| Some(resolve_layout(l).ok()?.1)).collect();
            turn_every = Duration::from_secs(t.every_s.clamp(TURN_RANGE_S.0, TURN_RANGE_S.1).into());
        }
        rules = s
            .rules
            .iter()
            .filter_map(|r| Some((r.programs.clone(), resolve_layout(&r.layout).ok()?.1)))
            .filter(|(programs, _)| !programs.is_empty())
            .collect();
        let chosen = s.layout.as_ref().map(resolve_layout);
        let (p, l) = match chosen {
            Some(Ok(pl)) => pl,
            other => {
                if let Some(Err(e)) = other {
                    layout_error = Some(e);
                }
                let p = default_preset(info);
                (Some(p.id.to_string()), p.layout.clone())
            }
        };
        preset = p;
        layout = Some(l);
        let max = live.max_fps.max(1.0);
        let default = live.default_fps.min(DEFAULT_FPS_CEILING).clamp(1.0, max);
        fps = Some(s.fps.filter(|f| f.is_finite()).unwrap_or(default).clamp(1.0, max));
    }
    let (mut hw_layout, mut hw_theme, mut slots) = (None, None, Vec::new());
    if let Some(hw) = &caps.hw_monitor {
        let id = s
            .hw_monitor
            .layout
            .clone()
            .filter(|id| hw.layouts.iter().any(|l| l.id == *id))
            .or_else(|| {
                hw.layouts
                    .iter()
                    .find(|l| l.id == "triple")
                    .or(hw.layouts.first())
                    .map(|l| l.id.clone())
            });
        let chosen = id.as_ref().and_then(|id| hw.layouts.iter().find(|l| l.id == *id));
        let themes: &[u8] = match chosen {
            Some(l) if !l.themes.is_empty() => &l.themes,
            _ => &hw.themes,
        };
        hw_theme = s
            .hw_monitor
            .theme
            .filter(|t| themes.contains(t))
            .or(themes.first().copied());
        // A layout may bring its own defaults (a digit display's CPU temperature
        // and usage); the general ones otherwise.
        slots = s.hw_monitor.slots.clone().unwrap_or_else(|| match chosen {
            Some(l) if !l.default_slots.is_empty() => l
                .default_slots
                .iter()
                .map(|d| SlotTemplate {
                    label: d.label.clone(),
                    value: d.value.clone(),
                })
                .collect(),
            _ => default_slots(),
        });
        hw_layout = id;
    }
    let in_range = |v: u8, n: u8| if v < n { v } else { 0 };
    Effective {
        mode,
        preset,
        layout,
        layout_error,
        rules,
        turn,
        turn_every,
        fps,
        zoom: percent_factor(s.zoom, ZOOM_RANGE),
        text_scale: percent_factor(s.text_size, TEXT_SCALE_RANGE),
        lighting: s.lighting.clone().filter(|_| caps.live.is_some()),
        brightness: s.brightness.filter(|_| caps.brightness).map(|b| b.min(100)),
        wallpaper: in_range(s.wallpaper, caps.builtin_wallpapers),
        animation: in_range(s.animation, caps.builtin_animations),
        flash_slot: in_range(s.flash_slot, caps.flash_images.as_ref().map_or(0, |f| f.slots)),
        hw_layout,
        hw_theme,
        slots,
    }
}

/// A saved percentage as a factor within `range`; unset is 1.
fn percent_factor(pct: Option<u16>, range: (f32, f32)) -> f32 {
    pct.map_or(1.0, |p| (f32::from(p) / 100.0).clamp(range.0, range.1))
}

/// A percentage setting within `range` (as factors), or why not.
fn percent_in(name: &str, v: &Value, range: (f32, f32)) -> Result<u16, String> {
    let (lo, hi) = ((range.0 * 100.0).round() as u16, (range.1 * 100.0).round() as u16);
    let n = number(name, v)?.round();
    if n < f64::from(lo) || n > f64::from(hi) {
        return Err(format!("{name} must be {lo} to {hi} (percent)"));
    }
    Ok(n as u16)
}

/// Every signal the hardware-monitor templates read, without duplicates.
pub fn slot_bindings(slots: &[SlotTemplate]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for t in slots {
        for b in candela_lcd::render::template_bindings(&t.label)
            .into_iter()
            .chain(candela_lcd::render::template_bindings(&t.value))
        {
            if !out.contains(&b) {
                out.push(b);
            }
        }
    }
    out
}

/* ───────────────────────── Changing settings ───────────────────────── */

/// Fields `PATCH /api/lcds/{id}` takes.
pub const PATCH_FIELDS: [&str; 16] = [
    "enabled",
    "mode",
    "layout",
    "fps",
    "zoom",
    "text_size",
    "lighting",
    "brightness",
    "wallpaper",
    "animation",
    "flash_slot",
    "hw_monitor",
    "options",
    "rules",
    "turn",
    "burn_in",
];

/// Most layout rules a screen keeps, and programs a rule names.
pub const MAX_RULES: usize = 8;
const MAX_RULE_PROGRAMS: usize = 64;
/// Most layouts shown in turn with the screen's own, and how long each may show.
pub const MAX_TURN: usize = 8;
pub const TURN_RANGE_S: (u16, u16) = (5, 3600);

impl Effective {
    /// The layout to show while the programs `runs` says run: the first rule's
    /// that names one of them, else the one whose `turn` it is (0: the screen's own,
    /// then those of [`Effective::turn`]); without the groups that don't show then
    /// (see [`Layout::shown`]).
    pub fn layout_for(&self, runs: &dyn Fn(&str) -> bool, turn: usize) -> Option<Layout> {
        let own = self.layout.as_ref()?;
        let base = self
            .rules
            .iter()
            .find(|(programs, _)| programs.iter().any(|p| runs(p)))
            .map(|(_, l)| l)
            .or_else(|| self.turn.get(turn.checked_sub(1)?))
            .unwrap_or(own);
        Some(base.shown(runs))
    }

    /// Every layout the settings name: the screen's own, those in turn with it, the rules'.
    fn layouts(&self) -> impl Iterator<Item = &Layout> {
        self.layout.iter().chain(&self.turn).chain(self.rules.iter().map(|(_, l)| l))
    }

    /// The programs whose running changes the dashboard: those its rules and the
    /// groups of its layouts name, without duplicates. None: nothing to look up.
    pub fn programs(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let named = self.rules.iter().flat_map(|(p, _)| p.iter().cloned()).chain(self.layouts().flat_map(Layout::programs));
        for p in named {
            if !out.iter().any(|x| crate::osd::same_program(x, &p)) {
                out.push(p);
            }
        }
        out
    }
}

/// A program list for a rule, tidied: trimmed, without blanks and repeats.
fn rule_programs(v: &Value, at: &str) -> Result<Vec<String>, String> {
    let list = v.as_array().ok_or_else(|| format!("{at}.programs must be a list of program names"))?;
    if list.len() > MAX_RULE_PROGRAMS {
        return Err(format!("at most {MAX_RULE_PROGRAMS} programs in {at}"));
    }
    let mut out: Vec<String> = Vec::new();
    for p in list {
        let p = p.as_str().ok_or_else(|| format!("{at}.programs must be a list of program names"))?.trim();
        if p.len() > MAX_TEXT || p.contains(['\\', '/']) {
            return Err(format!("{p:?} in {at} is not a program's file name, such as \"cs2.exe\""));
        }
        if !p.is_empty() && !out.iter().any(|x| crate::osd::same_program(x, p)) {
            out.push(p.to_string());
        }
    }
    Ok(out)
}

/// `rules` of a `PATCH`: a list of `{ "programs": [...], "layout": <preset id or object> }`.
fn layout_rules(v: &Value) -> Result<Vec<LayoutRule>, String> {
    let list = v.as_array().ok_or("rules must be a list of { programs, layout }")?;
    if list.len() > MAX_RULES {
        return Err(format!("at most {MAX_RULES} layout rules"));
    }
    list.iter()
        .enumerate()
        .map(|(i, r)| {
            let at = format!("rules[{i}]");
            let obj = r.as_object().ok_or_else(|| format!("{at} must be {{ programs, layout }}"))?;
            if let Some(k) = obj.keys().find(|k| !matches!(k.as_str(), "programs" | "layout")) {
                return Err(format!("unknown field {at}.{k}"));
            }
            let programs = rule_programs(obj.get("programs").unwrap_or(&Value::Null), &at)?;
            let layout = obj.get("layout").cloned().unwrap_or(Value::Null);
            resolve_layout(&layout).map_err(|e| format!("{at}.layout: {e}"))?;
            Ok(LayoutRule { programs, layout })
        })
        .collect()
}

/// `turn` of a `PATCH`: `{ "every_s": 15, "layouts": [<preset id or object>, …] }`.
/// Without a layout there is nothing to take turns: none.
fn layout_turn(v: &Value) -> Result<Option<LayoutTurn>, String> {
    let obj = v.as_object().ok_or("turn must be { every_s, layouts } or null")?;
    if let Some(k) = obj.keys().find(|k| !matches!(k.as_str(), "every_s" | "layouts")) {
        return Err(format!("unknown field turn.{k}"));
    }
    let (lo, hi) = TURN_RANGE_S;
    let every_s = obj
        .get("every_s")
        .and_then(Value::as_u64)
        .and_then(|n| u16::try_from(n).ok())
        .filter(|n| (lo..=hi).contains(n))
        .ok_or_else(|| format!("turn.every_s must be {lo} to {hi} (seconds)"))?;
    let layouts = obj.get("layouts").and_then(Value::as_array).ok_or("turn.layouts must be a list of layouts")?;
    if layouts.len() > MAX_TURN {
        return Err(format!("at most {MAX_TURN} layouts in turn with the screen's own"));
    }
    for (i, l) in layouts.iter().enumerate() {
        resolve_layout(l).map_err(|e| format!("turn.layouts[{i}]: {e}"))?;
    }
    Ok((!layouts.is_empty()).then(|| LayoutTurn { every_s, layouts: layouts.clone() }))
}

fn number(name: &str, v: &Value) -> Result<f64, String> {
    v.as_f64()
        .filter(|f| f.is_finite())
        .ok_or_else(|| format!("{name} must be a number"))
}

fn index(name: &str, v: &Value) -> Result<u8, String> {
    v.as_u64()
        .and_then(|n| u8::try_from(n).ok())
        .ok_or_else(|| format!("{name} must be a whole number from 0"))
}

fn slot_templates(v: &Value) -> Result<Vec<SlotTemplate>, String> {
    let list = v
        .as_array()
        .ok_or("hw_monitor.slots must be a list of {\"label\", \"value\"} objects")?;
    if list.len() > MAX_SLOTS {
        return Err(format!("at most {MAX_SLOTS} hardware-monitor slots"));
    }
    list.iter()
        .enumerate()
        .map(|(i, s)| {
            let t: SlotTemplate = serde_json::from_value(s.clone())
                .map_err(|e| format!("hw_monitor.slots[{i}]: {e}"))?;
            if t.label.len() > MAX_TEXT || t.value.len() > MAX_TEXT {
                return Err(format!("hw_monitor.slots[{i}]: templates are at most {MAX_TEXT} bytes"));
            }
            Ok(t)
        })
        .collect()
}

fn merge_hw_monitor(cur: &HwMonitorSettings, patch: &Value) -> Result<HwMonitorSettings, String> {
    let Some(obj) = patch.as_object() else {
        return Err("hw_monitor must be an object (or null for the defaults)".into());
    };
    let mut hw = cur.clone();
    for (k, v) in obj {
        match k.as_str() {
            "layout" => {
                hw.layout = match v {
                    Value::Null => None,
                    Value::String(s) => Some(s.clone()),
                    _ => return Err("hw_monitor.layout must be a layout id".into()),
                }
            }
            "theme" => hw.theme = if v.is_null() { None } else { Some(index("hw_monitor.theme", v)?) },
            "slots" => hw.slots = if v.is_null() { None } else { Some(slot_templates(v)?) },
            other => return Err(format!("unknown field hw_monitor.{other}")),
        }
    }
    Ok(hw)
}

/// Applies a `PATCH` body (without `options`) to saved settings. `null` resets a
/// field to the screen's default; `hw_monitor` is merged field by field; `layout`
/// and `hw_monitor.slots` are replaced as a whole.
pub fn apply_patch(cur: &LcdSettings, patch: &Map<String, Value>) -> Result<LcdSettings, String> {
    let mut s = cur.clone();
    for (k, v) in patch {
        let null = v.is_null();
        match k.as_str() {
            "options" => {}
            "enabled" => {
                s.enabled = null || v.as_bool().ok_or("enabled must be true or false")?;
            }
            "mode" => {
                s.mode = if null {
                    None
                } else {
                    Some(serde_json::from_value(v.clone()).map_err(|e| format!("mode: {e}"))?)
                }
            }
            "layout" => {
                s.layout = match v {
                    Value::Null => None,
                    Value::String(_) | Value::Object(_) => Some(v.clone()),
                    _ => return Err("layout must be a preset id, a layout object or null".into()),
                }
            }
            "fps" => {
                s.fps = if null {
                    None
                } else {
                    let f = number("fps", v)?;
                    if f <= 0.0 {
                        return Err("fps must be above 0".into());
                    }
                    Some(f as f32)
                }
            }
            "zoom" => s.zoom = if null { None } else { Some(percent_in("zoom", v, ZOOM_RANGE)?) },
            "text_size" => {
                s.text_size = if null {
                    None
                } else {
                    Some(percent_in("text_size", v, TEXT_SCALE_RANGE)?)
                }
            }
            "lighting" => s.lighting = lighting::parse(v)?,
            "brightness" => {
                s.brightness = if null {
                    None
                } else {
                    Some(number("brightness", v)?.round().clamp(0.0, 100.0) as u8)
                }
            }
            "wallpaper" => s.wallpaper = if null { 0 } else { index("wallpaper", v)? },
            "animation" => s.animation = if null { 0 } else { index("animation", v)? },
            "flash_slot" => s.flash_slot = if null { 0 } else { index("flash_slot", v)? },
            "hw_monitor" => {
                s.hw_monitor = if null {
                    HwMonitorSettings::default()
                } else {
                    merge_hw_monitor(&s.hw_monitor, v)?
                }
            }
            "rules" => s.rules = if null { Vec::new() } else { layout_rules(v)? },
            "turn" => s.turn = if null { None } else { layout_turn(v)? },
            "burn_in" => s.burn_in = if null { None } else { Some(v.as_bool().ok_or("burn_in must be true, false or null")?) },
            other => return Err(format!("unknown field {other}")),
        }
    }
    Ok(s)
}

/// [`check_settings`] for a change from `saved`: only what changed is checked, so
/// settings the screen can't use now (its dashboard's, while that is unavailable) stay
/// as they are and don't stand in the way of the others.
pub fn check_change(saved: &LcdSettings, next: &mut LcdSettings, info: &LcdInfo, caps: &LcdCapabilities) -> Result<(), String> {
    fn changed<T: Clone + PartialEq>(next: &T, saved: &T, unset: T) -> T {
        if next == saved { unset } else { next.clone() }
    }
    // As saved: a dashboard that isn't offered can be kept, not newly chosen (but on
    // the X870E Extreme's panel, where installing its firmware brings it).
    let caps = settings_caps(saved, info, caps);
    let mut probe = LcdSettings {
        mode: changed(&next.mode, &saved.mode, None),
        layout: changed(&next.layout, &saved.layout, None),
        fps: changed(&next.fps, &saved.fps, None),
        zoom: changed(&next.zoom, &saved.zoom, None),
        text_size: changed(&next.text_size, &saved.text_size, None),
        lighting: changed(&next.lighting, &saved.lighting, None),
        brightness: changed(&next.brightness, &saved.brightness, None),
        wallpaper: changed(&next.wallpaper, &saved.wallpaper, 0),
        animation: changed(&next.animation, &saved.animation, 0),
        flash_slot: changed(&next.flash_slot, &saved.flash_slot, 0),
        hw_monitor: changed(&next.hw_monitor, &saved.hw_monitor, HwMonitorSettings::default()),
        rules: changed(&next.rules, &saved.rules, Vec::new()),
        turn: changed(&next.turn, &saved.turn, None),
        ..next.clone()
    };
    check_settings(&mut probe, info, &caps)?;
    if probe.fps.is_some() {
        next.fps = probe.fps;
    }
    Ok(())
}

/// Checks settings against what the screen can do, and clamps the frame rate to
/// its limit. Errors say what is wrong in words for the website.
pub fn check_settings(s: &mut LcdSettings, info: &LcdInfo, caps: &LcdCapabilities) -> Result<(), String> {
    let name = &info.name;
    if let Some(m) = s.mode {
        let modes = available_modes(caps);
        if !modes.contains(&m) {
            let offered: Vec<&str> = modes.iter().map(|m| m.as_str()).collect();
            return Err(format!(
                "{name} can't show {} (it offers {})",
                m.as_str(),
                offered.join(", ")
            ));
        }
    }
    match &caps.live {
        Some(live) => {
            if let Some(v) = &s.layout {
                resolve_layout(v).map_err(|e| format!("layout: {e}"))?;
            }
            for (i, r) in s.rules.iter().enumerate() {
                resolve_layout(&r.layout).map_err(|e| format!("rules[{i}].layout: {e}"))?;
            }
            for (i, l) in s.turn.iter().flat_map(|t| &t.layouts).enumerate() {
                resolve_layout(l).map_err(|e| format!("turn.layouts[{i}]: {e}"))?;
            }
            if let Some(f) = s.fps {
                s.fps = Some(f.clamp(1.0, live.max_fps.max(1.0)));
            }
        }
        None if s.layout.is_some()
            || s.fps.is_some()
            || s.zoom.is_some()
            || s.text_size.is_some()
            || s.lighting.is_some()
            || !s.rules.is_empty()
            || s.turn.is_some() =>
        {
            return Err(format!(
                "{name} can't show dashboards, so it has no layout, frame rate, zoom, text size or colours from the lighting"
            ));
        }
        None => {}
    }
    if s.brightness.is_some() && !caps.brightness {
        return Err(format!("{name} has no brightness control"));
    }
    let check_index = |v: u8, n: u8, what: &str| -> Result<(), String> {
        match (v, n) {
            (0, _) => Ok(()),
            (_, 0) => Err(format!("{name} has no {what}s")),
            (v, n) if v >= n => Err(format!("{what} must be 0 to {}", n - 1)),
            _ => Ok(()),
        }
    };
    check_index(s.wallpaper, caps.builtin_wallpapers, "built-in wallpaper")?;
    check_index(s.animation, caps.builtin_animations, "built-in animation")?;
    check_index(
        s.flash_slot,
        caps.flash_images.as_ref().map_or(0, |f| f.slots),
        "flash slot",
    )?;
    match &caps.hw_monitor {
        None if s.hw_monitor != HwMonitorSettings::default() => {
            return Err(format!("{name} has no built-in hardware monitor"));
        }
        None => {}
        Some(hw) => {
            let layout = match &s.hw_monitor.layout {
                Some(id) => Some(hw.layouts.iter().find(|l| l.id == *id).ok_or_else(|| {
                    let ids: Vec<&str> = hw.layouts.iter().map(|l| l.id.as_str()).collect();
                    format!("hw_monitor.layout must be one of {}", ids.join(", "))
                })?),
                None => None,
            };
            if let Some(t) = s.hw_monitor.theme {
                let themes = match layout {
                    Some(l) if !l.themes.is_empty() => &l.themes,
                    _ => &hw.themes,
                };
                if !themes.contains(&t) {
                    let list: Vec<String> = themes.iter().map(u8::to_string).collect();
                    return Err(format!("hw_monitor.theme must be one of {}", list.join(", ")));
                }
            }
        }
    }
    Ok(())
}

/* ───────────────────────── Readings as signals ───────────────────────── */

/// Descriptions of the values screens report, for the signal catalog.
pub fn reading_desc(name: &str) -> Option<SignalDesc> {
    let (description, unit, range) = match name {
        "aio.coolant_temp" => ("AIO coolant temperature", "°C", [20.0, 60.0]),
        "aio.pump_rpm" => ("AIO pump speed", "RPM", [0.0, 4000.0]),
        "aio.fan_rpm" => ("AIO radiator fan speed", "RPM", [0.0, 3000.0]),
        _ => return None,
    };
    Some(SignalDesc {
        name: name.to_string(),
        description: description.to_string(),
        unit: unit.to_string(),
        range,
    })
}

/* ───────────────────────── The manager ───────────────────────── */

/// The X870E Extreme's panel's id comes from its serial number, or from its path while
/// that can't be read, so the same panel can turn up under another id than its
/// settings are saved under. Then they are moved to it: (old id, new id). Only when it
/// is the only one here, has no settings of its own yet, and it is clear which ones
/// are meant: one other saved panel, or several with the same settings, else the only
/// one of them saved under a serial number.
fn settings_moves(saved: &BTreeMap<String, LcdSettings>, found: &[&LcdInfo], busy: &HashSet<&str>) -> Vec<(String, String)> {
    use candela_lcd::drivers::asus_rog_lcd::{firmware, stream};
    let mut here = found.iter().filter(|i| firmware::is_extreme(i));
    let (Some(panel), None) = (here.next(), here.next()) else {
        return Vec::new();
    };
    let untouched = saved.get(&panel.id).is_none_or(|s| *s == LcdSettings::first(&panel.id));
    if !untouched || busy.iter().any(|id| *id != panel.id && stream::is_extreme_id(id)) {
        return Vec::new();
    }
    let others: Vec<(&String, &LcdSettings)> = saved
        .iter()
        .filter(|(id, s)| **id != panel.id && stream::is_extreme_id(id) && **s != LcdSettings::first(id))
        .collect();
    let by_serial: Vec<&String> = others.iter().map(|(id, _)| *id).filter(|id| !stream::is_path_id(id)).collect();
    let from = match (others.as_slice(), by_serial.as_slice()) {
        ([], _) => return Vec::new(),
        ([(first, s), rest @ ..], _) if rest.iter().all(|(_, r)| r == s) => *first,
        (_, [one]) => *one,
        _ => {
            tracing::warn!(
                "{}: settings of {} such panels are saved under other ids; which are its own isn't clear, so none is used",
                panel.said(),
                others.len()
            );
            return Vec::new();
        }
    };
    tracing::info!("{}: it goes by another id than before; its settings are kept", panel.said());
    vec![(from.clone(), panel.id.clone())]
}

/// Moves settings from the first id of each pair to the second, unless that one has
/// its own by now. Whether anything changed.
pub fn move_settings(lcds: &mut BTreeMap<String, LcdSettings>, moves: &[(String, String)]) -> bool {
    let mut changed = false;
    for (from, to) in moves {
        if lcds.get(to).is_none_or(|s| *s == LcdSettings::first(to))
            && let Some(s) = lcds.remove(from)
        {
            lcds.insert(to.clone(), s);
            changed = true;
        }
    }
    changed
}

/// Whether a screen of this driver is the ASUS motherboard's panel, whose tries are
/// counted by [`panel`].
fn is_panel(driver: &str) -> bool {
    driver == candela_lcd::drivers::asus_rog_lcd::DRIVER
}

struct Managed {
    id: String,
    /// Its driver: the module that has to be installed for it to run.
    driver: String,
    source: LcdSource,
    /// HID path or USB port (`"virtual"` for virtual screens).
    location: String,
    experimental: bool,
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
    /// Its source was turned off (demo mode, native drivers): hidden, and dropped
    /// once its worker has finished.
    retired: bool,
    /// Its worker's end is counted in `LcdManager::retry`.
    counted: bool,
}

impl Managed {
    fn alive(&self) -> bool {
        self.thread.as_ref().is_some_and(|t| !t.is_finished())
    }

    /// Its worker ended with an error (or never began).
    fn ended(&self) -> bool {
        !self.retired && !self.alive() && lock(&self.shared.status).state == LcdState::Error
    }
}

/// A USB device as the screens' detection names its place (`"usb 1-4.2"`, as
/// `candela_lcd::transport::usb::location` does), with its ids and serial number.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UsbSeen {
    pub location: String,
    pub vid: u16,
    pub pid: u16,
    pub serial: Option<String>,
}

/// The USB devices plugged in now (enumeration only: nothing is opened).
fn usb_list() -> Vec<UsbSeen> {
    use nusb::MaybeFuture;
    let Ok(list) = nusb::list_devices().wait() else {
        return Vec::new();
    };
    list.map(|d| {
        let ports: Vec<String> = d.port_chain().iter().map(u8::to_string).collect();
        UsbSeen {
            location: if ports.is_empty() {
                format!("usb {}:{}", d.bus_id(), d.device_address())
            } else {
                format!("usb {}-{}", d.bus_id(), ports.join("."))
            },
            vid: d.vendor_id(),
            pid: d.product_id(),
            serial: d
                .serial_number()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string),
        }
    })
    .collect()
}

/// The ids and serial number of the USB device at `location` (a USB screen's
/// place), if one is plugged in there.
pub fn usb_at(location: &str) -> Option<(u16, u16, Option<String>)> {
    usb_list()
        .into_iter()
        .find(|u| u.location == location)
        .map(|u| (u.vid, u.pid, u.serial))
}

/// Whether the ASUS motherboard's panel is one of these HID interfaces.
fn panel_among(paths: &BTreeSet<String>) -> bool {
    candela_drivers::hid_util::search::list_all().is_ok_and(|api| {
        api.device_list().any(|d| {
            candela_lcd::drivers::asus_rog_lcd::SUPPORTED.iter().any(|e| e.matches_hid(d))
                && paths.contains(d.path().to_string_lossy().as_ref())
        })
    })
}

/// [`crate::devices`]' `claim` for USB screens: each USB model handed back whose
/// place is gone moves to a device of the same ids (and serial number, when it has
/// one of its own) at a place nothing holds (`taken`). Returns the places found.
pub(crate) fn claim_usb(
    models: &mut [crate::handback::Model],
    usb: &[UsbSeen],
    taken: &HashSet<String>,
) -> Vec<String> {
    let mut claimed = Vec::new();
    for m in models.iter_mut().filter(|m| m.bulk) {
        let here = usb.iter().any(|u| m.places.contains(&u.location));
        if here && m.serial.is_none() {
            continue;
        }
        let found = usb.iter().find(|u| {
            (u.vid, u.pid) == (m.vid, m.pid)
                && !m.places.contains(&u.location)
                && !taken.contains(&u.location)
                && !claimed.contains(&u.location)
                && m.serial
                    .as_ref()
                    .is_none_or(|s| u.serial.as_ref() == Some(s))
        });
        if let Some(u) = found {
            tracing::info!(
                "{:04x}:{:04x}, handed back, is plugged in elsewhere: it stays closed",
                m.vid,
                m.pid
            );
            claimed.push(u.location.clone());
            m.places = std::collections::BTreeSet::from([u.location.clone()]);
        }
    }
    claimed
}

/// A copy of one screen's state for the API.
#[derive(Clone)]
pub struct LcdSnapshot {
    pub id: String,
    pub info: LcdInfo,
    pub caps: LcdCapabilities,
    pub options: Vec<DeviceOption>,
    /// The panel is an OLED ([`LcdDevice::oled`]).
    pub oled: bool,
    pub source: LcdSource,
    pub experimental: bool,
    pub status: LcdStatus,
    /// Sequence number of the preview picture, if there is one.
    pub preview: Option<u64>,
    pub readings: Vec<(String, f32)>,
}

/// Why a flash write or erase did not happen.
#[derive(Debug)]
pub enum FlashError {
    /// The screen can't do it now: starting, turned off, busy.
    NotReady(String),
    /// The driver refused (for example a second write within its minimum gap).
    Refused(String),
    /// The driver or the device failed.
    Failed(String),
}

/// The outcome of [`LcdManager::set_option`].
#[derive(Clone, Debug, PartialEq)]
pub struct OptionChange {
    /// The value now in effect (as normalised by the driver): what to save.
    pub value: Value,
}

/// A screen found by a rescan, before it is adopted.
struct Found {
    device: Box<dyn LcdDevice>,
    source: LcdSource,
    location: String,
    experimental: bool,
    /// The device draws its own preview (virtual panel).
    preview: Option<Arc<PreviewStore>>,
    /// Drawn only while someone watches it (a dashboard window).
    viewers: bool,
}

/// How long the service's stop waits for a panel firmware update or a flash write
/// that is under way: longer than either takes when it goes well (a firmware
/// update is a couple of minutes), so only one that hangs is left behind. An
/// alert's shutdown waits as long, and `POST /api/shutdown` tells it.
#[cfg(not(test))]
pub const FLASH_WAIT: Duration = Duration::from_secs(300);
#[cfg(test)]
pub const FLASH_WAIT: Duration = Duration::from_secs(3);

/// What manufacturers' packages have ([`crate::makers`]).
#[derive(Default)]
struct Packages {
    /// The USB ids of their devices: no screen driver of Candela's opens those.
    taken: Vec<(u16, u16)>,
    /// The screens of the open ones.
    screens: Vec<candela_maker::device::MakerScreen>,
}

/// The USB ids in a screen's id (`driver:vid:pid:…`).
fn vid_pid(id: &str) -> (u16, u16) {
    let mut parts = id.split(':').skip(1).map(|p| u16::from_str_radix(p, 16).unwrap_or(0));
    (parts.next().unwrap_or(0), parts.next().unwrap_or(0))
}

/// Owns every LCD screen and its worker.
#[derive(Default)]
pub struct LcdManager {
    lcds: Mutex<Vec<Managed>>,
    /// Screens whose workers ended with an error and that haven't run well since,
    /// by id.
    retry: Mutex<HashMap<String, Retry>>,
    /// The ASUS motherboard panel's tries (shared with its worker).
    panel: Arc<PanelTries>,
    /// How bright the screens are while nobody is there (shared with the workers).
    away: Arc<Away>,
    /// Settings that belong to another id now, until the service saves that (see
    /// [`LcdManager::take_moved`]).
    moved: Mutex<Vec<(String, String)>>,
    /// Screens the last rescan found and couldn't open, by place.
    unopened: Mutex<HashMap<String, Retry>>,
    /// The screens handed back (`crate::handback`), and the hardware their devices
    /// held: closed until they are taken back. Never locked with `lcds`.
    handed: Mutex<crate::handback::Handed>,
    /// Screens taken back that aren't open again yet: when a rescan looks for them
    /// next (once their old worker has ended), and how many looked in vain. Kept
    /// listed meanwhile. Locked after `lcds`.
    returning: Mutex<HashMap<String, (Instant, u32)>>,
    /// Firmware updates of the X870E Extreme's panel; while one runs, rescans
    /// leave the ASUS panels closed.
    pub firmware: firmware::FirmwareJobs,
    /// The lights for the screens in the lighting's colours (see [`lighting`]).
    pub lighting: Arc<lighting::LightingTap>,
    /// What manufacturers' packages have, for the next search.
    packages: Mutex<Packages>,
    /// The panel firmware dialogs' downloads (ASUS's 0109, the community's tools).
    pub downloads: firmware_download::Downloads,
}

/// The pause before looking again for a screen taken back that wasn't found (its
/// maker's app may still hold it); it doubles each time, up to a minute.
const RETURN_PAUSE: Duration = Duration::from_secs(2);

/// Where a screen sits, for telling what goes with it when it is handed back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScreenSeat {
    pub id: String,
    pub name: String,
    pub source: LcdSource,
    /// HID path, USB port or serial port (`"virtual"`, `"window"`).
    pub location: String,
}

/// A screen whose workers keep ending with an error.
#[derive(Clone, Copy, Debug)]
struct Retry {
    /// Workers in a row that ended before they ran [`worker::HEALTHY_AFTER`].
    cycles: u32,
    /// When it may be opened again.
    at: Instant,
    /// It came back or the PC woke: one more try, also when it was given up.
    again: bool,
}

/// Workers in a row that end before they ran well before a screen is given up.
pub const MAX_CYCLES: u32 = 4;
/// The pause before opening a screen again after its second worker in a row
/// ended early; it doubles after the third.
const CYCLE_PAUSE: Duration = Duration::from_secs(30);
/// The first pause before a screen that was found and couldn't be opened is tried again
/// (it may not be ready yet when the PC starts, or be another program's for a while);
/// each is three times the one before, up to the longest, as for lights
/// (`devices/unopened.rs`).
const UNOPENED_PAUSE: Duration = Duration::from_secs(10);
const UNOPENED_LONGEST: Duration = Duration::from_secs(3600);

/// Takes the places of the screens a rescan `failed` to open. A user's starts afresh.
fn unopened_now(before: &mut HashMap<String, Retry>, failed: &[String], user: bool, now: Instant) {
    before.retain(|place, _| !user && failed.contains(place));
    for place in failed {
        let r = before.entry(place.clone()).or_insert(Retry { cycles: 0, at: now, again: false });
        // (Else another rescan came before its turn.)
        if r.at <= now {
            r.at = now + (UNOPENED_PAUSE * 3u32.saturating_pow(r.cycles)).min(UNOPENED_LONGEST);
            r.cycles = r.cycles.saturating_add(1);
        }
    }
}

/// Whether a screen at `location` is among the places the presence check found plugged
/// in (`hotplug.rs`): a HID path or serial port as it is; a USB device by its key
/// (`usb:vid:pid:bus-ports`, `candela_lcd::drivers::usb_key`) for its place
/// (`usb bus-ports`).
fn came_back(location: &str, places: &BTreeSet<String>) -> bool {
    places.contains(location)
        || location.strip_prefix("usb ").is_some_and(|at| {
            places.iter().any(|p| p.starts_with("usb:") && p.rsplit(':').next() == Some(at))
        })
}

/// Whether one of them is due to be tried again.
fn unopened_due(unopened: &HashMap<String, Retry>, now: Instant) -> bool {
    unopened.values().any(|r| r.at <= now)
}

impl LcdManager {
    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<Managed>> {
        lock(&self.lcds)
    }

    /// Which manufacturers' packages the next search takes the screens of.
    pub fn set_makers(&self, makers: &[crate::makers::InUse]) {
        let screens = makers.iter().flat_map(|m| crate::state::lock(&m.screens).clone()).collect();
        *lock(&self.packages) = Packages { taken: crate::makers::found::taken(makers), screens };
    }

    /// Closes the screens that a manufacturer's package takes over, before its own device
    /// is opened on the same connection.
    pub fn make_room(&self, makers: &[crate::makers::InUse]) {
        let taken = crate::makers::found::taken(makers);
        let own = |m: &&mut Managed| {
            matches!(m.source, LcdSource::Hid | LcdSource::Usb | LcdSource::Serial) && !m.retired && taken.contains(&vid_pid(&m.id))
        };
        let mut closing = Vec::new();
        for m in self.lock().iter_mut().filter(own) {
            m.retired = true;
            if m.alive() {
                m.shared.request_stop();
                closing.push(m.id.clone());
            }
        }
        for id in closing {
            self.wait_stopped(&id, Duration::from_secs(3));
        }
    }

    fn shared(&self, id: &str) -> Option<(Arc<Shared>, bool)> {
        self.lock()
            .iter()
            .find(|m| m.id == id && !m.retired)
            .map(|m| (Arc::clone(&m.shared), m.alive()))
    }

    /// [`LcdManager::rescan_with`] as the user's, with no device turned off.
    #[cfg(test)]
    pub fn rescan(&self, cfg: &Config, ov: &Overrides, env: &LcdEnv) -> Vec<String> {
        self.rescan_with(cfg, ov, env, &ScreensOff::default(), true)
    }

    /// Counts the workers that ended with an error since last time, each once, and
    /// forgets the failures of screens that have run well since (see
    /// [`LcdManager::reopen_due`]).
    fn count_ends(&self, lcds: &mut [Managed], retry: &mut HashMap<String, Retry>, now: Instant) {
        for m in lcds.iter_mut().filter(|m| !m.retired) {
            let ran_well = {
                let s = lock(&m.shared.status);
                s.state == LcdState::Running
                    && s.running_since.is_some_and(|t| now.saturating_duration_since(t) >= worker::HEALTHY_AFTER)
            };
            if ran_well {
                retry.remove(&m.id);
            }
            if m.counted || !m.ended() {
                continue;
            }
            m.counted = true;
            if is_panel(&m.driver) {
                let why = lock(&m.shared.status).error.clone().unwrap_or_else(|| "it stopped".into());
                // Without the advice after it ("; rescan ...").
                self.panel.fail(now, Reason::NoAnswer, why.split(';').next().unwrap_or(&why));
                continue;
            }
            let r = retry.entry(m.id.clone()).or_insert(Retry { cycles: 0, at: now, again: false });
            r.cycles += 1;
            // The one more try it had (see `Retry::again`) is used.
            r.again = false;
            r.at = now
                + match r.cycles {
                    1 => Duration::ZERO,
                    2 => CYCLE_PAUSE,
                    _ => CYCLE_PAUSE * 2,
                };
            if r.cycles >= MAX_CYCLES {
                let mut s = lock(&m.shared.status);
                let why = s.error.take().unwrap_or_else(|| "it stopped".into());
                tracing::error!(
                    "{}: it failed again each time it was opened ({} times in a row): {why}; giving it up (rescan to retry)",
                    lock(&m.shared.view).info.said(),
                    r.cycles,
                );
                s.error = Some(format!("it failed again each time it was opened ({} times in a row): {why}", r.cycles));
                s.gave_up = true;
            }
        }
    }

    /// Whether an automatic rescan leaves an ended screen closed for now: it was
    /// given up and has no more try (see [`Retry::again`]), or the pause before it is
    /// opened again isn't over.
    fn held(m: &Managed, retry: &HashMap<String, Retry>, now: Instant) -> bool {
        m.ended()
            && retry
                .get(&m.id)
                .is_some_and(|r| r.at > now || (r.cycles >= MAX_CYCLES && !r.again))
    }

    /// Ended screens with failures behind them get one more try at `at` (see
    /// [`Retry::again`]): those whose place is among `places` (plugged in again), or
    /// all of them.
    fn try_again(&self, places: Option<&BTreeSet<String>>, at: Instant) {
        let lcds = self.lock();
        let mut retry = lock(&self.retry);
        for m in lcds.iter().filter(|m| !m.retired && m.ended()) {
            if places.is_some_and(|p| !came_back(&m.location, p)) {
                continue;
            }
            if let Some(r) = retry.get_mut(&m.id) {
                r.again = true;
                r.at = at;
            }
        }
    }

    /// The settings the last searches found under a panel's former id: (old id, new
    /// id), to save with [`move_settings`]. Each is told once.
    pub fn take_moved(&self) -> Vec<(String, String)> {
        std::mem::take(&mut lock(&self.moved))
    }

    /// Whether the ASUS panel is waiting for its next try or has stopped.
    pub fn panel_in_trouble(&self) -> bool {
        self.panel.in_trouble()
    }

    /// Whether Armoury Crate runs, looked up while [`LcdManager::panel_in_trouble`].
    pub fn armoury(&self, running: bool, now: Instant) {
        self.panel.armoury(running, now);
    }

    /// A firmware update takes the panel over: what was tried before is over.
    pub(crate) fn end_panel_tries(&self) {
        self.panel.clear();
    }

    /// The id of the ASUS panel's screen, and whether its worker runs.
    fn panel_listed(&self) -> Option<(String, bool)> {
        self.lock().iter().find(|m| !m.retired && is_panel(&m.driver)).map(|m| (m.id.clone(), m.alive()))
    }

    /// A search for the ASUS panel in vain: it couldn't be opened (`failed`: why, and
    /// which it is), or it wasn't found though the record knows one or it had trouble
    /// before. That is a try, and it is listed meanwhile, unless it is turned off (`on`).
    fn panel_missing(
        &self,
        failed: Option<(String, Box<dyn LcdDevice>)>,
        on: &dyn Fn(&str) -> bool,
        cfg: &Config,
        env: &LcdEnv,
        now: Instant,
    ) {
        let (reason, why, which) = match failed {
            Some((why, which)) => (Reason::NotOpened, why, which),
            None if self.panel.in_trouble() || !cfg.lcd_patched_firmware.is_empty() => {
                (Reason::NotFound, "no such USB device".into(), candela_lcd::drivers::asus_rog_lcd::absent(false, None))
            }
            None => return self.panel.clear(),
        };
        let listed = self.panel_listed().map(|(id, _)| id);
        if !on(listed.as_ref().unwrap_or(&which.info().id)) {
            return self.panel.clear();
        }
        self.panel.begin(now);
        self.panel.fail(now, reason, &why);
        if listed.is_none() {
            self.list_absent(which, cfg, env);
        }
    }

    /// The ASUS panel is listed though it isn't open: `device` (`asus_rog_lcd::absent`)
    /// says who it is.
    fn list_absent(&self, device: Box<dyn LcdDevice>, cfg: &Config, env: &LcdEnv) {
        let info = device.info().clone();
        let found = Found {
            device,
            source: LcdSource::Hid,
            location: info.location.clone(),
            experimental: true,
            preview: None,
            viewers: false,
        };
        // Without a worker, so nothing is opened.
        let closed = LcdSettings { enabled: false, ..cfg.lcd(&info.id) };
        let mut m = adopt(found, &closed, env, (&self.panel, &self.away), &mut Vec::new());
        m.counted = true;
        m.shared.set_settings(&cfg.lcd(&info.id));
        m.shared.set_state(LcdState::Error, None);
        self.lock().push(m);
    }

    /// Detects screens and starts workers for new ones. Running workers are kept
    /// (and their screens skipped by detection), and so are screens turned off,
    /// which are left alone; workers whose source was turned off are asked to stop.
    /// A screen is off when its own setting says so or its device is off (`off`);
    /// one handed back is too, and detection skips the hardware handed back with it.
    /// Screens whose workers ended with an error are opened again, except, in
    /// automatic rescans (`user` false), those given up or still waiting (see
    /// [`LcdManager::reopen_due`]), which stay listed and closed; a user's rescan
    /// opens them too and counts their failures afresh. Never waits for a worker's
    /// start.
    pub fn rescan_with(&self, cfg: &Config, ov: &Overrides, env: &LcdEnv, off: &ScreensOff, user: bool) -> Vec<String> {
        self.rescan_new(cfg, ov, env, off, user, &BTreeSet::new())
    }

    /// [`LcdManager::rescan_with`], with the HID paths that appeared since the last
    /// look: the ASUS panel among them is plugged in anew.
    pub fn rescan_new(
        &self,
        cfg: &Config,
        ov: &Overrides,
        env: &LcdEnv,
        off: &ScreensOff,
        user: bool,
        new: &BTreeSet<String>,
    ) -> Vec<String> {
        let (demo, hid, experimental) = (ov.demo(cfg), ov.hid(cfg), ov.experimental(cfg));
        let (taken, packaged) = {
            let packages = lock(&self.packages);
            let open = packages.screens.iter().filter(|s| s.is_open()).cloned().collect::<Vec<_>>();
            (packages.taken.clone(), open)
        };
        let source_on = |m: &Managed| match m.source {
            LcdSource::Virtual => demo,
            // (Whether its package may run was settled when its device was opened.)
            LcdSource::Maker => packaged.iter().any(|s| s.id() == m.id),
            LcdSource::Hid | LcdSource::Usb | LcdSource::Serial if taken.contains(&vid_pid(&m.id)) => false,
            LcdSource::Hid | LcdSource::Usb | LcdSource::Serial => {
                hid && (experimental || !m.experimental) && crate::modules::installed(cfg, &m.driver)
            }
            // A window renamed or resized is opened again as it is now.
            LcdSource::Window => {
                let info = lock(&m.shared.view).info.clone();
                cfg.window_screens
                    .iter()
                    .any(|w| w.id == m.id && w.name == info.name && (w.width, w.height) == (info.width, info.height))
            }
        };
        // A user's rescan opens afresh the screens whose worker runs but is in
        // trouble (an error, live pictures stopped): their driver, handle and state
        // are dropped and the screen is found again below, as after a restart.
        let mut reopening: HashSet<String> = if user { self.close_troubled(None, REOPEN_WAIT) } else { HashSet::new() };
        if user {
            self.panel.again(Instant::now());
        } else if !new.is_empty() && hid && self.panel.in_trouble() && panel_among(new) && self.panel.plugged(Instant::now()) {
            // Its old handle is of no use any more.
            if let Some((id, true)) = self.panel_listed() {
                reopening.extend(self.close_troubled(Some(&id), REOPEN_WAIT));
            }
        }
        // Plugged in again: one more try, also for a screen that was given up.
        if !user && !new.is_empty() {
            self.try_again(Some(new), Instant::now());
        }
        // Screens whose source was turned off and quickly on again: keep them if
        // they haven't stopped yet, otherwise give them a moment to finish, so they
        // are opened again by this rescan rather than the next one.
        let deadline = Instant::now() + Duration::from_millis(500);
        loop {
            let waiting = self.lock().iter_mut().any(|m| {
                if m.retired && m.alive() && source_on(m) && m.shared.cancel_stop() {
                    m.retired = false;
                }
                m.retired && m.alive() && source_on(m)
            });
            if !waiting || Instant::now() >= deadline {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let mut notes = Vec::new();
        let listed: Vec<String> = self.lock().iter().filter(|m| !m.retired).map(|m| m.id.clone()).collect();
        let mut handed = lock(&self.handed).clone();
        // Taken back and not open again: listed until it is.
        let returning: HashSet<String> = lock(&self.returning).keys().cloned().collect();
        // On: its own setting, and its device (if it is built into one) is on, and
        // it isn't handed back.
        let on_setting = |id: &str, all: &[String]| {
            cfg.lcd(id).enabled && !off.holds(id, all) && !handed.ids.contains(id)
        };
        // A screen without a worker that is turned off stays listed and closed.
        let left_alone = |m: &Managed| !m.retired && m.thread.is_none() && !on_setting(&m.id, &listed);
        // So does one whose workers keep failing, in automatic rescans.
        let now = Instant::now();
        let held: HashSet<String> = {
            let mut lcds = self.lock();
            let mut retry = lock(&self.retry);
            self.count_ends(&mut lcds, &mut retry, now);
            if user {
                for m in lcds.iter().filter(|m| m.ended()) {
                    retry.remove(&m.id);
                }
            }
            lcds.iter()
                .filter(|m| on_setting(&m.id, &listed) && Self::held(m, &retry, now))
                .map(|m| m.id.clone())
                .collect()
        };
        // The ASUS panel is wanted: not while a firmware update has it, or it is turned
        // off or handed back.
        let asus = candela_lcd::drivers::asus_rog_lcd::DRIVER;
        let listed_panel = self.panel_listed();
        let panel_wanted = hid
            && experimental
            && crate::modules::installed(cfg, asus)
            && !self.firmware.held()
            && !handed.ids.iter().any(|id| id.split(':').next() == Some(asus))
            && listed_panel.as_ref().is_none_or(|(id, _)| on_setting(id, &listed));
        let panel_open = listed_panel.as_ref().is_some_and(|(_, alive)| *alive);
        if !panel_wanted {
            self.panel.clear();
        } else if !panel_open {
            self.panel.wanted(now);
        }
        // Between two tries, and after the last, it isn't even opened.
        let panel_rests = !panel_open && self.panel.rests(now);
        let held: HashSet<String> =
            held.into_iter().chain(listed_panel.filter(|_| panel_rests).map(|(id, _)| id)).collect();
        let kept = |m: &Managed| left_alone(m) || held.contains(&m.id);
        let skip: Vec<(String, String)> = {
            let mut lcds = self.lock();
            for m in lcds.iter_mut() {
                if m.thread.as_ref().is_some_and(|t| t.is_finished())
                    && let Some(t) = m.thread.take()
                {
                    let _ = t.join();
                }
                let on = source_on(m);
                if !on && !m.retired {
                    m.retired = true;
                    if m.alive() {
                        m.shared.request_stop();
                    }
                } else if on && m.alive() && !reopening.contains(&m.id) {
                    if on_setting(&m.id, &listed) {
                        // Turned off and on again before it stopped: it keeps going.
                        m.shared.cancel_stop();
                    } else {
                        m.shared.request_stop();
                    }
                }
            }
            lcds.retain(|m| !(m.retired && m.thread.is_none()));
            lcds.iter()
                .filter(|m| m.thread.is_some() || kept(m))
                .map(|m| (m.id.clone(), m.location.clone()))
                .collect()
        };
        let busy_ids: HashSet<&str> = skip.iter().map(|(id, _)| id.as_str()).collect();
        // Detection leaves alone what is kept, and the hardware handed back, also
        // a USB screen handed back that turns up on another port.
        let mut skip_locations: Vec<String> = skip
            .iter()
            .map(|(_, loc)| loc.clone())
            .chain(handed.paths.iter().cloned())
            .collect();
        if hid && handed.models.iter().any(|m| m.bulk) {
            let taken: HashSet<String> = self
                .lock()
                .iter()
                .map(|m| m.location.clone())
                .chain(skip_locations.iter().cloned())
                .collect();
            let claimed = claim_usb(&mut handed.models, &usb_list(), &taken);
            if !claimed.is_empty() {
                skip_locations.extend(claimed);
                *lock(&self.handed) = handed.clone();
            }
        }

        let mut found: Vec<Found> = Vec::new();
        // Why the ASUS panel couldn't be opened, if it was there, and which it is.
        let mut panel_failed: Option<(String, Box<dyn LcdDevice>)> = None;
        // The places of the screens that couldn't be opened.
        let mut failed: Vec<String> = Vec::new();
        if demo {
            if !busy_ids.contains(AIO_ID) {
                found.push(Found {
                    device: demo::virtual_aio(),
                    source: LcdSource::Virtual,
                    location: "virtual".into(),
                    experimental: false,
                    preview: None,
                    viewers: false,
                });
            }
            if !busy_ids.contains(PANEL_ID) {
                let preview = Arc::new(PreviewStore::default());
                found.push(Found {
                    device: demo::virtual_panel(Arc::clone(&preview)),
                    source: LcdSource::Virtual,
                    location: "virtual".into(),
                    experimental: false,
                    preview: Some(preview),
                    viewers: false,
                });
            }
        }
        for s in &packaged {
            if !busy_ids.contains(s.id().as_str()) {
                let device = crate::makers::screen::MakerLcd::new(s.clone());
                found.push(Found {
                    location: device.info().location.clone(),
                    device: Box::new(device),
                    source: LcdSource::Maker,
                    experimental: false,
                    preview: None,
                    viewers: false,
                });
            }
        }
        // Dashboard windows are always there; they draw only while watched.
        for w in &cfg.window_screens {
            if !busy_ids.contains(w.id.as_str()) {
                found.push(Found {
                    device: window::device(w),
                    source: LcdSource::Window,
                    location: "window".into(),
                    experimental: false,
                    preview: None,
                    viewers: true,
                });
            }
        }
        if hid {
            match candela_drivers::hid_util::search::list_all() {
                Ok(api) => {
                    // Which Extreme panels may show live pictures: the record of
                    // Candela's own firmware updates (`firmware.rs`).
                    // And the ids with settings: a panel whose serial number can't
                    // be read now keeps its own.
                    {
                        use candela_lcd::drivers::asus_rog_lcd::stream;
                        stream::set_patched_panels(&cfg.lcd_patched_firmware);
                        stream::set_saved_screens(cfg.lcds.keys().cloned());
                    }
                    let mut disabled_drivers = crate::modules::not_installed(cfg);
                    if self.firmware.held() || panel_rests {
                        disabled_drivers.push(candela_lcd::drivers::asus_rog_lcd::DRIVER.to_string());
                    }
                    let opts = candela_lcd::DetectOptions {
                        experimental,
                        disabled_drivers,
                        skip_locations: skip_locations.clone(),
                        skip_ids: taken.clone(),
                    };
                    for d in candela_lcd::detect(&api, &opts) {
                        match d.result {
                            Ok(device) => found.push(Found {
                                device,
                                source: if d.supported.usb_bulk { LcdSource::Usb } else { LcdSource::Hid },
                                location: d.location,
                                experimental: d.supported.experimental,
                                preview: None,
                                viewers: false,
                            }),
                            Err(e) => {
                                notes.push(format!("{} {}: {e}", d.supported.vendor, d.supported.name));
                                if is_panel(d.supported.driver) {
                                    let glacial = d.supported.pid != candela_lcd::drivers::asus_rog_lcd::SUPPORTED[0].pid;
                                    let which = candela_lcd::drivers::asus_rog_lcd::absent(glacial, Some(&d.location));
                                    panel_failed = Some((e, which));
                                } else {
                                    failed.push(d.location);
                                }
                            }
                        }
                    }
                }
                Err(e) => {
                    notes.push(format!("USB HID unavailable for LCD screens: {e}"));
                    failed.push("USB HID".into());
                }
            }
            // Screens on USB serial ports: only ports whose ids and serial number
            // name one are opened. And those that are a USB disk, found by their ids;
            // no disk is opened here.
            let opts = candela_lcd::DetectOptions {
                experimental,
                disabled_drivers: crate::modules::not_installed(cfg),
                skip_locations,
                skip_ids: taken,
            };
            let serial = candela_lcd::detect_serial(&opts).into_iter().map(|d| (LcdSource::Serial, d));
            let disks = candela_lcd::detect_disk(&opts).into_iter().map(|d| (LcdSource::Usb, d));
            for (source, d) in serial.chain(disks) {
                match d.result {
                    Ok(device) => found.push(Found {
                        device,
                        source,
                        location: d.location,
                        experimental: d.supported.experimental,
                        preview: None,
                        viewers: false,
                    }),
                    Err(e) => {
                        notes.push(format!("{} {}: {e}", d.supported.vendor, d.supported.name));
                        failed.push(d.location);
                    }
                }
            }
        }
        unopened_now(&mut lock(&self.unopened), &failed, user, Instant::now());

        // Settings under an id the panel had before (see `settings_moves`): from here
        // on it goes by its own; the service saves that (`take_moved`).
        let moves = {
            let found: Vec<&LcdInfo> = found.iter().map(|f| f.device.info()).collect();
            settings_moves(&cfg.lcds, &found, &busy_ids)
        };
        let moved_cfg = (!moves.is_empty()).then(|| {
            let mut c = cfg.clone();
            move_settings(&mut c.lcds, &moves);
            c
        });
        let cfg = moved_cfg.as_ref().unwrap_or(cfg);
        lock(&self.moved).extend(moves);

        // Screens paired with their device (see `pairing`) are paired among those
        // found too: one whose device is off isn't opened though it wasn't listed.
        let found_off = off.to_pair().then(|| {
            let mut screens: Vec<pairing::Screen> = Vec::new();
            let lcds = self.lock();
            let infos = lcds
                .iter()
                .filter(|m| !m.retired)
                .map(|m| lock(&m.shared.view).info.clone())
                .chain(found.iter().map(|f| f.device.info().clone()));
            for info in infos {
                if !screens.iter().any(|s| s.id == info.id) {
                    screens.push(pairing::Screen::of(&info));
                }
            }
            drop(lcds);
            let mut found_off = off.clone();
            found_off.pair(&screens);
            found_off
        });
        let mut seen: HashSet<String> = HashSet::new();
        let mut adopted = Vec::new();
        let all: Vec<String> = listed.iter().cloned().chain(found.iter().map(|f| f.device.info().id.clone())).collect();
        for f in found {
            let id = f.device.info().id.clone();
            if busy_ids.contains(id.as_str()) || !seen.insert(id.clone()) {
                // Already driven (the same screen under another path, mid-replug).
                continue;
            }
            let mut settings = cfg.lcd(&id);
            settings.enabled = settings.enabled
                && on_setting(&id, &all)
                && !found_off.as_ref().is_some_and(|o| o.holds(&id, &all));
            if is_panel(&f.device.info().driver) {
                if settings.enabled {
                    self.panel.begin(now);
                } else {
                    self.panel.clear();
                }
            }
            adopted.push(adopt(f, &settings, env, (&self.panel, &self.away), &mut notes));
        }
        // The ASUS panel should be there and isn't: it was found just now and couldn't
        // be opened, or the record knows one, or it had trouble before. A try in vain.
        if panel_wanted && !panel_open && !panel_rests && !adopted.iter().any(|m| is_panel(&m.driver)) {
            let on = |id: &str| on_setting(id, &[listed.as_slice(), &[id.to_string()]].concat());
            self.panel_missing(panel_failed, &on, cfg, env, now);
        }
        let panel_stays = !panel_open && self.panel.in_trouble();
        let mut lcds = self.lock();
        let keep: HashSet<String> = adopted.iter().map(|m| m.id.clone()).collect();
        // Screens without a worker that weren't found again are gone (unplugged,
        // or their source is off), unless they are turned off and left alone, or
        // held closed.
        lcds.retain(|m| {
            let stays = m.thread.is_some()
                || kept(m)
                || returning.contains(&m.id)
                || (panel_stays && is_panel(&m.driver));
            if !stays && !keep.contains(&m.id) {
                tracing::info!("{}: not found any more; off the list", lock(&m.shared.view).info.said());
            }
            stays && !keep.contains(&m.id)
        });
        lcds.extend(adopted);
        lcds.sort_by(|a, b| a.id.cmp(&b.id));
        {
            // Those taken back that run again are back; the others were looked for.
            let mut returning = lock(&self.returning);
            returning.retain(|id, _| {
                lcds.iter().any(|m| {
                    m.id == *id
                        && !m.retired
                        && !(m.alive()
                            && matches!(
                                lock(&m.shared.status).state,
                                LcdState::Starting | LcdState::Running
                            ))
                        // Its own tries go on from here.
                        && !(panel_stays && is_panel(&m.driver))
                })
            });
            for (id, (at, tries)) in returning.iter_mut() {
                if *at <= now && lcds.iter().any(|m| m.id == *id && m.thread.is_none()) {
                    *tries += 1;
                    *at = now
                        + (RETURN_PAUSE * 2u32.saturating_pow(*tries - 1))
                            .min(Duration::from_secs(60));
                }
            }
        }
        // Failures are kept for the screens that may be opened again only.
        lock(&self.retry).retain(|id, _| lcds.iter().any(|m| m.id == *id && !m.retired && !left_alone(m)));
        let running = lcds.iter().filter(|m| m.alive() && !m.retired).count();
        if running > 0 || !notes.is_empty() {
            tracing::info!("{running} LCD screens active");
        }
        for n in &notes {
            tracing::info!("{n}");
        }
        notes
    }

    pub fn snapshot(&self) -> Vec<LcdSnapshot> {
        self.lock()
            .iter()
            .filter(|m| !m.retired)
            .map(|m| {
                let view = lock(&m.shared.view).clone();
                let mut status = lock(&m.shared.status).clone();
                if is_panel(&m.driver)
                    && let Some(tries) = self.panel.view()
                {
                    status.error = Some(tries.text());
                    status.gave_up = tries.stopped;
                    if !m.alive() {
                        status.state = LcdState::Error;
                    }
                    status.tries = Some(tries);
                }
                LcdSnapshot {
                    id: m.id.clone(),
                    info: view.info,
                    caps: view.caps,
                    options: view.options,
                    oled: view.oled,
                    source: m.source,
                    experimental: m.experimental,
                    status,
                    preview: m.shared.preview.seq(),
                    readings: lock(&m.shared.readings).clone(),
                }
            })
            .collect()
    }

    pub fn get(&self, id: &str) -> Option<LcdSnapshot> {
        self.snapshot().into_iter().find(|s| s.id == id)
    }

    /// Whether a screen whose worker ended with an error (unplugged, or its start
    /// failed) is due to be opened again by a rescan: at once the first time; while
    /// each worker ends again before it ran [`worker::HEALTHY_AFTER`], after 30 s,
    /// then 60 s; after [`MAX_CYCLES`] such workers in a row, never (given up, until
    /// a user's rescan), but for one more try each time it is plugged in again and each
    /// time the PC wakes. A screen that has run that long forgets its failures. Also
    /// when the ASUS panel's next try is due and no worker has it ([`panel`]), or
    /// another screen that was found and couldn't be opened is due: after 10 s, then
    /// after pauses three times as long each, up to an hour.
    pub fn reopen_due(&self, now: Instant) -> bool {
        if unopened_due(&lock(&self.unopened), now) {
            return true;
        }
        let handed = lock(&self.handed).ids.clone();
        let mut lcds = self.lock();
        // Taken back, and its old worker has ended (see `LcdManager::set_handed`).
        let back = lock(&self.returning)
            .iter()
            .any(|(id, (at, _))| *at <= now && lcds.iter().any(|m| m.id == *id && !m.alive()));
        let mut retry = lock(&self.retry);
        self.count_ends(&mut lcds, &mut retry, now);
        let panel_due = self.panel.next().is_some_and(|at| at <= now)
            && !lcds.iter().any(|m| is_panel(&m.driver) && m.alive());
        back || panel_due
            || lcds
                .iter()
                .filter(|m| m.ended() && !handed.contains(&m.id))
                .any(|m| retry.contains_key(&m.id) && !Self::held(m, &retry, now))
    }

    /// The PC woke from sleep: running screens are started afresh in a moment
    /// ([`WOKE_PAUSE`]), with their mode, brightness and a whole picture again.
    /// Nothing is written to flash for it, and a write under way isn't disturbed
    /// (it runs on the same thread).
    pub fn woke(&self) {
        self.woke_at(Instant::now() + WOKE_PAUSE);
    }

    /// The screens follow "Screen off" and "PC locked": dimmed to `level` percent of
    /// what they show, or off at 0; `None`: back as usual, at once.
    pub fn set_away(&self, level: Option<u8>) {
        if self.away.set(level) {
            for m in self.lock().iter() {
                m.shared.wake();
            }
        }
    }

    fn woke_at(&self, at: Instant) {
        self.panel.again(at);
        self.try_again(None, at);
        for m in self.lock().iter().filter(|m| m.source != LcdSource::Window) {
            m.shared.woke(at);
        }
    }

    pub fn len(&self) -> usize {
        self.lock().iter().filter(|m| !m.retired).count()
    }

    /// The preview of a screen, which someone watches now: a dashboard window
    /// nobody watched until now is woken to draw.
    pub fn watch(&self, id: &str) -> Option<Arc<PreviewStore>> {
        let (shared, _) = self.shared(id)?;
        if shared.preview.watch(Instant::now()) {
            shared.wake();
        }
        Some(Arc::clone(&shared.preview))
    }

    /// Whether the screen's worker runs (or still hands the screen back).
    pub fn alive(&self, id: &str) -> bool {
        self.shared(id).is_some_and(|(_, alive)| alive)
    }

    /// Hands new settings to the screen's worker (it applies them on its own).
    pub fn update_settings(&self, id: &str, settings: &LcdSettings) {
        if let Some((shared, alive)) = self.shared(id) {
            // Another mode for the ASUS panel while no worker has it: tried anew.
            if !alive && shared.tries.is_some() && shared.settings().1.mode != settings.mode {
                self.panel.again(Instant::now());
            }
            shared.set_settings(settings);
        }
    }

    /// Asks the worker to hand the screen back and end. Doesn't wait.
    pub fn stop(&self, id: &str) {
        // Also when its worker has ended already: its driver had given up, say.
        candela_lcd::drivers::turned_off(id);
        let Some((shared, alive)) = self.shared(id) else { return };
        if alive {
            shared.request_stop();
        }
        if shared.tries.is_some() {
            self.panel.clear();
            if !alive {
                shared.set_state(LcdState::Stopped, None);
            }
        }
    }

    /// Keeps a worker that was asked to stop but hasn't acted on it yet (for
    /// example while it still starts). Returns `false` when there is no such worker,
    /// so the screen must be opened again by a rescan, and for a screen handed back.
    pub fn resume(&self, id: &str) -> bool {
        if lock(&self.handed).ids.contains(id) {
            return false;
        }
        match self.shared(id) {
            Some((shared, true)) => shared.cancel_stop(),
            _ => false,
        }
    }

    /// Hands back exactly the screens of `handed` and keeps them closed, with the
    /// hardware handed back with them (`crate::handback`); any other screen may be
    /// opened again by the next rescan, and those taken back now stay listed until
    /// one does: rescans look for them as soon as their old workers have ended
    /// ([`LcdManager::reopen_due`]). Running ones are asked to hand their screen
    /// back and end, as turning them off does, and waited for up to `wait`; the
    /// others show as stopped. Returns the names of those still letting go.
    pub fn set_handed(&self, handed: crate::handback::Handed, wait: Duration) -> Vec<String> {
        let ids = handed.ids.clone();
        let before = std::mem::replace(&mut *lock(&self.handed), handed);
        let names: Vec<(String, String)> = {
            let lcds = self.lock();
            let mut returning = lock(&self.returning);
            returning.retain(|id, _| !ids.contains(id));
            for m in lcds
                .iter()
                .filter(|m| before.ids.contains(&m.id) && !ids.contains(&m.id) && !m.retired)
            {
                returning.insert(m.id.clone(), (Instant::now(), 0));
            }
            drop(returning);
            let mut names = Vec::new();
            for m in lcds.iter().filter(|m| ids.contains(&m.id) && !m.retired) {
                if m.alive() {
                    m.shared.request_stop();
                } else {
                    m.shared.set_state(LcdState::Stopped, None);
                    lock(&m.shared.status).gave_up = false;
                }
                if is_panel(&m.driver) {
                    self.panel.clear();
                }
                names.push((m.id.clone(), lock(&m.shared.view).info.name.clone()));
            }
            names
        };
        let deadline = Instant::now() + wait;
        names
            .into_iter()
            .filter(|(id, _)| {
                !self.wait_stopped(id, deadline.saturating_duration_since(Instant::now()))
            })
            .map(|(_, name)| name)
            .collect()
    }

    /// What is handed back now.
    pub fn handed(&self) -> crate::handback::Handed {
        lock(&self.handed).clone()
    }

    /// Waits until the workers of these screens have ended, or `deadline`.
    pub fn wait_let_go(&self, ids: &std::collections::BTreeSet<String>, deadline: Instant) {
        for id in ids {
            self.wait_stopped(id, deadline.saturating_duration_since(Instant::now()));
        }
    }

    /// Every screen listed, and where it sits.
    pub fn seats(&self) -> Vec<ScreenSeat> {
        self.lock()
            .iter()
            .filter(|m| !m.retired)
            .map(|m| ScreenSeat {
                id: m.id.clone(),
                name: lock(&m.shared.view).info.name.clone(),
                source: m.source,
                location: m.location.clone(),
            })
            .collect()
    }

    /// Asks the running workers of the screens in trouble (see [`troubled`]) to hand
    /// their screen back and end, and waits up to `wait` for them; `only`: just that
    /// screen, whatever its state (the user's "Reconnect"). A screen being flashed
    /// is never stopped. Returns the ids asked to stop; the next rescan opens them
    /// afresh: a new handle and a new driver, nothing kept from before.
    fn close_troubled(&self, only: Option<&str>, wait: Duration) -> HashSet<String> {
        let ids: HashSet<String> = {
            let lcds = self.lock();
            lcds.iter()
                .filter(|m| !m.retired && m.alive())
                .filter(|m| match only {
                    Some(id) => m.id == id,
                    None => troubled(&lock(&m.shared.status)) || (is_panel(&m.driver) && self.panel.in_trouble()),
                })
                .filter(|m| !lock(&m.shared.status).flashing)
                .map(|m| {
                    tracing::info!(
                        "{}: closed to be opened afresh ({})",
                        lock(&m.shared.view).info.said(),
                        if only.is_some() { "reconnect asked" } else { "it was in trouble" }
                    );
                    m.shared.request_stop();
                    m.id.clone()
                })
                .collect()
        };
        let deadline = Instant::now() + wait;
        for id in &ids {
            if !self.wait_stopped(id, deadline.saturating_duration_since(Instant::now())) {
                tracing::warn!("{id}: still busy {:.1} s after it was asked to stop", wait.as_secs_f32());
            }
        }
        ids
    }

    /// The user's "Reconnect" for one screen: its worker hands the screen back and
    /// ends (waited for, bounded), so the rescan that follows opens it afresh.
    /// `Err` for a screen not listed, handed back, or being flashed.
    pub fn close_to_reconnect(&self, id: &str) -> Result<(), String> {
        if lock(&self.handed).ids.contains(id) {
            return Err("this screen is handed back; take it back first".into());
        }
        let Some((shared, _)) = self.shared(id) else {
            return Err(format!("no LCD screen {id}"));
        };
        if lock(&shared.status).flashing {
            return Err("this screen's firmware is being written; reconnect it when that is done".into());
        }
        self.close_troubled(Some(id), REOPEN_WAIT);
        // A screen given up on is tried again too.
        lock(&self.retry).remove(id);
        if shared.tries.is_some() {
            if self.panel.in_trouble() {
                self.panel.again(Instant::now());
            } else {
                self.panel.clear();
            }
        }
        Ok(())
    }

    /// Waits up to `timeout` until the screen's worker has ended.
    pub fn wait_stopped(&self, id: &str, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        loop {
            if !self.shared(id).is_some_and(|(_, alive)| alive) {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Changes a driver option; `None` restores its default. A running screen
    /// applies it on its own thread. One that is starting, stopped or failed only
    /// checks the value against the option's description; it is applied when the
    /// screen runs.
    pub fn set_option(&self, id: &str, key: &str, value: Option<Value>) -> Result<OptionChange, String> {
        let (shared, alive) = self.shared(id).ok_or_else(|| format!("no LCD screen {id}"))?;
        let (name, option) = {
            let view = lock(&shared.view);
            let option = view
                .options
                .iter()
                .find(|o| o.key == key)
                .cloned()
                .ok_or_else(|| format!("{} has no option {key}", view.info.name))?;
            (view.info.name.clone(), option)
        };
        let reset = value.is_none();
        let value = value.unwrap_or_else(|| option.default.clone());
        let ready = {
            let st = lock(&shared.status);
            alive && st.state == LcdState::Running && !st.flashing
        };
        if !ready {
            let value = option.check(&value).map_err(|e| e.to_string())?;
            if let Some(o) = lock(&shared.view).options.iter_mut().find(|o| o.key == key) {
                o.value = value.clone();
            }
            return Ok(OptionChange { value });
        }
        let (tx, rx) = mpsc::channel();
        shared.post(Command::SetOption {
            key: key.to_string(),
            value: value.clone(),
            reset,
            reply: tx,
        });
        let options = rx
            .recv_timeout(REPLY_TIMEOUT)
            .map_err(|_| format!("{name} did not answer"))??;
        let value = options
            .iter()
            .find(|o| o.key == key)
            .map_or(value, |o| o.value.clone());
        Ok(OptionChange { value })
    }

    fn flash(
        &self,
        id: &str,
        make: impl FnOnce(mpsc::Sender<DeviceResult<()>>) -> Command,
    ) -> Result<(), FlashError> {
        let (shared, alive) = self
            .shared(id)
            .ok_or_else(|| FlashError::NotReady(format!("no LCD screen {id}")))?;
        let name = lock(&shared.view).info.name.clone();
        {
            let st = lock(&shared.status);
            let busy = |why: String| Err(FlashError::NotReady(why));
            if !alive {
                return busy(format!("{name} is not running (turned off or failed)"));
            }
            match st.state {
                LcdState::Running if st.flashing => return busy(format!("{name} is busy with another flash operation")),
                LcdState::Running => {}
                LcdState::Starting => return busy(format!("{name} is still starting; try again in a few seconds")),
                _ => return busy(format!("{name} is not running")),
            }
        }
        let (tx, rx) = mpsc::channel();
        shared.post(make(tx));
        match rx.recv_timeout(FLASH_TIMEOUT) {
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                Err(FlashError::NotReady(format!("{name} stopped before the flash operation ran")))
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                Err(FlashError::Failed(format!("{name} did not finish the flash operation in time")))
            }
            Ok(Ok(())) => Ok(()),
            Ok(Err(DeviceError::Unsupported(why))) => Err(FlashError::Refused(format!("{name}: {why}"))),
            Ok(Err(e)) => Err(FlashError::Failed(format!("{name}: {e}"))),
        }
    }

    /// **Writes flash.** Stores `image` in flash slot `slot` and shows it. Call only
    /// in direct response to the user's confirmed request; waits for the result.
    pub fn flash_write(&self, id: &str, slot: u8, image: Frame, consent: FlashWriteConsent) -> Result<(), FlashError> {
        self.flash(id, move |reply| Command::FlashWrite {
            slot,
            image,
            consent,
            reply,
        })
    }

    /// **Writes flash.** Erases flash slot `slot`. Like [`LcdManager::flash_write`].
    pub fn flash_erase(&self, id: &str, slot: u8, consent: FlashWriteConsent) -> Result<(), FlashError> {
        self.flash(id, move |reply| Command::FlashErase { slot, consent, reply })
    }

    /// Descriptions of the readings screens report now, for the signal catalog.
    pub fn reading_catalog(&self) -> Vec<SignalDesc> {
        let mut names: Vec<String> = self
            .snapshot()
            .into_iter()
            .flat_map(|s| s.readings.into_iter().map(|(n, _)| n))
            .collect();
        names.sort();
        names.dedup();
        names.iter().filter_map(|n| reading_desc(n)).collect()
    }

    /// Whether a panel firmware update runs or a screen writes its flash now. Ending
    /// the service then would cut it off: a panel without firmware, a slot half
    /// written.
    pub fn flash_busy(&self) -> bool {
        self.firmware.running() || self.lock().iter().any(|m| lock(&m.shared.status).flashing)
    }

    /// Waits until nothing writes flash any more ([`LcdManager::flash_busy`]), at
    /// most `limit`; says so in the log. `true` when nothing does (any more).
    pub fn wait_for_flash(&self, limit: Duration) -> bool {
        if !self.flash_busy() {
            return true;
        }
        tracing::info!(
            "a screen's flash or firmware is being written: waiting up to {} s for it to finish before stopping",
            limit.as_secs()
        );
        let deadline = Instant::now() + limit;
        while self.flash_busy() {
            if Instant::now() >= deadline {
                tracing::warn!(
                    "the flash or firmware write is still running after {} s: stopping without it",
                    limit.as_secs()
                );
                return false;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        tracing::info!("the flash or firmware write finished");
        true
    }

    /// Stops every worker and waits up to `wait` for them to hand their screens back.
    /// A worker still busy after that (a screen stuck in a slow start) is left to
    /// finish on its own. A flash or firmware write under way is waited for first,
    /// for up to [`FLASH_WAIT`].
    pub fn stop_all(&self, wait: Duration) {
        self.wait_for_flash(FLASH_WAIT);
        let mut lcds = std::mem::take(&mut *self.lock());
        for m in &lcds {
            m.shared.request_stop();
        }
        let deadline = Instant::now() + wait;
        while lcds.iter().any(Managed::alive) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        for m in &mut lcds {
            if let Some(t) = m.thread.take() {
                if t.is_finished() {
                    let _ = t.join();
                } else {
                    tracing::warn!("{}: still busy at shutdown, not waiting for it", m.id);
                }
            }
        }
    }
}

/// Restores a found screen's saved options, then starts its worker (unless the
/// screen is turned off, when the device is closed again right away). `with`: the
/// ASUS panel's tries, and how bright the screens are while nobody is there.
fn adopt(f: Found, settings: &LcdSettings, env: &LcdEnv, with: (&Arc<PanelTries>, &Arc<Away>), notes: &mut Vec<String>) -> Managed {
    let (tries, away) = with;
    let Found {
        mut device,
        source,
        location,
        experimental,
        preview,
        viewers,
    } = f;
    // Drivers only store option values before `start`, so this does no I/O.
    let mut applied = BTreeMap::new();
    let mut own_notes = Vec::new();
    for (key, value) in &settings.options {
        match device.set_option(key, value) {
            Ok(()) => {
                applied.insert(key.clone(), value.clone());
            }
            Err(e) => own_notes.push(format!("could not restore option {key} = {value}: {e}")),
        }
    }
    notes.extend(own_notes.iter().map(|n| format!("{}: {n}", device.info().said())));
    let view = View {
        info: device.info().clone(),
        caps: device.capabilities(),
        options: device.options(),
        oled: device.oled(),
    };
    let id = view.info.id.clone();
    let driver = view.info.driver.clone();
    let (name, said) = (view.info.name.clone(), view.info.said());
    if source != LcdSource::Window {
        tracing::info!(
            "{said}: {}; mode chosen: {}, in effect: {}",
            if settings.enabled {
                "opened"
            } else if is_panel(&driver) && tries.in_trouble() {
                "not open, listed all the same"
            } else {
                "turned off, left closed"
            },
            settings.mode.map_or("none", LcdModeName::as_str),
            effective(settings, &view.info, &view.caps).mode.as_str()
        );
    }
    let self_preview = preview.is_some();
    let store = preview.unwrap_or_else(|| {
        Arc::new(if viewers {
            PreviewStore::for_viewers()
        } else {
            PreviewStore::default()
        })
    });
    let tries = is_panel(&driver).then(|| Arc::clone(tries));
    // A dashboard window is on the monitor: it doesn't follow.
    let away = if source == LcdSource::Window { Arc::default() } else { Arc::clone(away) };
    let shared = Arc::new(Shared::new(view, store, settings.clone(), tries, away));
    lock(&shared.status).notes = own_notes;
    let thread = if settings.enabled {
        let (sh, env) = (Arc::clone(&shared), env.clone());
        match std::thread::Builder::new()
            .name(format!("lcd-{name}"))
            .spawn(move || worker::run(device, sh, env, self_preview, applied))
        {
            Ok(t) => Some(t),
            Err(e) => {
                notes.push(format!("{said}: cannot start its thread: {e}"));
                shared.set_state(LcdState::Error, Some(e.to_string()));
                None
            }
        }
    } else {
        shared.set_state(LcdState::Stopped, None);
        drop(device);
        None
    };
    Managed {
        id,
        driver,
        source,
        location,
        experimental,
        shared,
        thread,
        retired: false,
        counted: false,
    }
}

/// Screens and helpers for tests in this crate.
#[cfg(test)]
pub(crate) mod testing;

#[cfg(test)]
mod tests;
